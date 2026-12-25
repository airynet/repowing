mod blocks;
mod composition;
mod marks;
mod scroll;
mod undo;
mod view;

use super::*;
use blocks::{Choice, Draft, has_markers};
use gpui_kit::component::input::{EditorState, InputEditsEvent, LineDecorationCollection};

pub(super) struct Merge {
    pub path: String,
    pub(super) prefer_cjk: bool,
    source_cjk: bool,
    file: ConflictFile,
    draft: Draft,
    editor: Entity<EditorState>,
    composition: Option<std::ops::Range<usize>>,
    marks: LineDecorationCollection,
    edited_lines: LineDecorationCollection,
    sources: [Entity<EditorState>; 3],
    source_rows: Vec<std::ops::Range<usize>>,
    source_marks: [LineDecorationCollection; 3],
    current: usize,
    full: bool,
    show_base: bool,
    scroll: scroll::Sync,
    deleted: bool,
    stale: bool,
    history: undo::History,
    manual_file: bool,
    issue: Option<&'static str>,
}

fn result_issue(file: &ConflictFile, text: &str) -> Option<&'static str> {
    git::conflict_result_issue(file.result.as_deref(), text)
        .or_else(|| has_markers(text, file.marker_size).then_some("仍有冲突标记，请先处理"))
}

impl Merge {
    fn blocked(&self, cx: &App) -> bool {
        self.stale || self.composing(cx) || (!self.deleted && self.issue.is_some())
    }

    pub(super) fn content(&self) -> Option<String> {
        (!self.deleted).then(|| self.draft.text.clone())
    }

    #[cfg(test)]
    pub(super) fn result_editor(&self) -> Entity<EditorState> {
        self.editor.clone()
    }

    #[cfg(test)]
    pub(super) fn progress(&self) -> (usize, usize, usize) {
        (
            self.current,
            self.draft.pending(),
            self.draft
                .blocks
                .iter()
                .filter(|b| b.choice == Choice::Manual)
                .count(),
        )
    }

    fn select(&mut self, w: &mut Window, cx: &mut Context<Workbench>) {
        self.history.break_group();
        if let Some(block) = self.draft.blocks.get(self.current) {
            self.editor
                .update(cx, |v, cx| v.set_selected_range(block.range.clone(), cx));
            self.reveal_conflict(w, cx);
        }
        self.highlight(cx);
        cx.notify();
    }

    fn set_sources(&mut self, w: &mut Window, cx: &mut Context<Workbench>) {
        let (values, rows) = if self.draft.blocks.is_empty() {
            let versions = [&self.file.ours, &self.file.base, &self.file.theirs];
            (
                versions.map(|v| match v.as_deref() {
                    None => "此版本没有文件".to_owned(),
                    Some("") => "（空文件）".to_owned(),
                    Some(text) => text.to_owned(),
                }),
                Vec::new(),
            )
        } else {
            self.draft.sources(self.full, self.show_base)
        };
        self.source_rows = rows;
        for (source, text) in self.sources.iter().zip(values) {
            source.update(cx, |v, cx| v.set_value(text, w, cx));
        }
        self.select(w, cx);
    }

    fn refresh_result(
        &mut self,
        selection: Option<std::ops::Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        self.update_result_state();
        let reveal = self.draft.blocks.get(self.current).is_some_and(|b| {
            selection
                .as_ref()
                .is_none_or(|r| b.range.start <= r.start && r.start <= b.range.end)
        });
        self.editor.update(cx, |v, cx| {
            // History belongs to the merge, including choices without a text edit.
            // set_value silently resets GPUI's independent text-only history.
            v.set_value(self.draft.text.clone(), w, cx);
            if let Some(range) =
                selection.or_else(|| self.draft.blocks.get(self.current).map(|b| b.range.clone()))
            {
                v.set_selected_range(range, cx);
            }
            if !self.deleted {
                v.focus(w, cx);
            }
        });
        if reveal {
            self.reveal_conflict(w, cx);
        }
        self.highlight(cx);
        cx.notify();
    }

    fn change(&mut self, event: &InputEditsEvent, w: &mut Window, cx: &mut Context<Workbench>) {
        let Some((_, after)) = event.edits().last() else {
            return;
        };
        let text = after.to_string();
        let selection = self.composition.take();
        let whole = matches!(event.edits(), [(edit, _)] if edit.start_byte == 0
            && edit.old_end_byte == self.draft.text.len() && edit.new_end_byte == text.len());
        if self.draft.text == text {
            if selection.is_some() {
                cx.notify();
            }
            return;
        }
        if whole {
            let (old, end) = composition::replacement(
                &self.draft.text,
                &text,
                selection.as_ref(),
                self.editor.read(cx).selected_range().end,
            );
            if selection.as_ref() == Some(&old) && old.start == end {
                self.restore_selection(old, w, cx);
                return;
            }
            let plain =
                selection.is_none() && old == (0..self.draft.text.len()) && end == text.len();
            self.record_edit(old.clone(), end, plain);
            self.draft.edited(old, end, text.len());
        } else {
            let first = &event.edits()[0].0;
            self.record_edit(
                first.start_byte..first.old_end_byte,
                first.new_end_byte,
                selection.is_none() && event.edits().len() == 1,
            );
            for (edit, after) in event.edits() {
                self.draft.edited(
                    edit.start_byte..edit.old_end_byte,
                    edit.new_end_byte,
                    after.len(),
                );
            }
        }
        self.draft.text = text;
        self.manual_file = self.draft.blocks.is_empty();
        self.update_result_state();
        self.highlight(cx);
        cx.notify();
    }

    fn update_result_state(&mut self) {
        self.issue = result_issue(&self.file, &self.draft.text);
        self.prefer_cjk = self.source_cjk || long_lines::needs_cjk_font(&self.draft.text);
    }
}

impl Workbench {
    pub(super) fn active_merge(&self) -> Option<&Merge> {
        self.conflict
            .as_ref()
            .filter(|_| self.tabs.merge_selected && self.tabs.active.is_none())
    }

    // The workbench remains usable while this tab is open. An abort or an
    // external resolution can remove the conflict while a draft still exists.
    pub(super) fn reconcile_merge(&mut self, repo: &Repository, cx: &App) {
        let Some(merge) = &mut self.conflict else {
            return;
        };
        if repo
            .files
            .iter()
            .any(|f| f.conflicted && f.path == merge.path)
        {
            return;
        }
        if merge.dirty() || merge.composing(cx) {
            merge.stale = true;
        } else {
            self.conflict = None;
            self.tabs.merge_selected = false;
        }
    }

    pub(super) fn open_conflict(&mut self, path: String, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(merge) = &self.conflict {
            if merge.composing(cx) {
                return;
            }
            if merge.path == path && !merge.stale {
                self.show_merge(w, cx);
                return;
            }
            if merge.dirty() {
                self.confirm_as(
                    ButtonVariant::Danger,
                    "放弃未保存的合并结果并切换文件？",
                    &merge.path.clone(),
                    w,
                    cx,
                    move |s, w, cx| s.load_conflict(path, w, cx),
                );
                return;
            }
        }
        self.load_conflict(path, w, cx);
    }

    fn load_conflict(&mut self, path: String, w: &mut Window, cx: &mut Context<Self>) {
        let source = path.clone();
        self.read(
            "读取冲突版本…",
            w,
            cx,
            move |root| {
                let file = git::read_conflict(root, &source)?;
                let draft = Draft::new(&file);
                let source_cjk = [
                    file.ours.as_deref(),
                    file.base.as_deref(),
                    file.theirs.as_deref(),
                ]
                .into_iter()
                .flatten()
                .any(long_lines::needs_cjk_font);
                Ok((file, draft, source_cjk))
            },
            move |s, (file, draft, source_cjk), w, cx| {
                let language = files::language(&path);
                let editor = cx.new(|cx| {
                    EditorState::new(w, cx)
                        .language(language)
                        .line_number(true)
                        .soft_wrap(false)
                        .folding(false)
                        .default_value(draft.text.clone())
                });
                let marks = marks::collection(&editor, cx);
                cx.subscribe_in(&editor, w, |s, editor, event: &InputEditsEvent, w, cx| {
                    if let Some(merge) = &mut s.conflict
                        && merge.editor == *editor
                    {
                        merge.change(event, w, cx);
                    }
                })
                .detach();
                let sources = std::array::from_fn(|_| {
                    cx.new(|cx| {
                        EditorState::new(w, cx)
                            .language(language)
                            .line_number(false)
                            .soft_wrap(false)
                            .folding(false)
                    })
                });
                let mut merge = Merge {
                    path,
                    source_cjk,
                    prefer_cjk: source_cjk || long_lines::needs_cjk_font(&draft.text),
                    deleted: file.result.is_none(),
                    stale: false,
                    issue: result_issue(&file, &draft.text),
                    full: true,
                    show_base: false,
                    scroll: scroll::Sync::default(),
                    history: undo::History::new(&draft, file.result.is_none()),
                    edited_lines: marks::collection(&editor, cx),
                    file,
                    draft,
                    editor,
                    composition: None,
                    marks,
                    source_marks: sources
                        .each_ref()
                        .map(|source| marks::collection(source, cx)),
                    sources,
                    source_rows: Vec::new(),
                    current: 0,
                    manual_file: false,
                };
                merge.track_scroll(cx);
                merge.track_composition(w, cx);
                merge.set_sources(w, cx);
                s.conflict = Some(merge);
                s.show_merge(w, cx);
            },
        );
    }

    pub(super) fn leave_merge(&mut self, reload: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(merge) = &self.conflict else { return };
        if merge.composing(cx) {
            return;
        }
        let path = merge.path.clone();
        let act = move |s: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
            if reload {
                s.load_conflict(path, w, cx);
            } else {
                s.conflict = None;
                s.tabs.merge_selected = false;
                cx.notify();
            }
        };
        if merge.dirty() {
            self.confirm_as(
                ButtonVariant::Danger,
                "放弃未保存的合并结果？",
                &merge.path.clone(),
                w,
                cx,
                act,
            );
        } else {
            act(self, w, cx);
        }
    }

    fn toggle_block(&mut self, index: usize, side: Choice, w: &mut Window, cx: &mut Context<Self>) {
        let Some(merge) = &mut self.conflict else {
            return;
        };
        let Some(block) = merge.draft.blocks.get(index) else {
            return;
        };
        if self.busy.is_some() || merge.composing(cx) || block.choice == Choice::Manual {
            return;
        }
        let next = block.choice.toggle(side);
        if merge.choose(next, Some(index), cx) {
            merge.refresh_result(None, w, cx);
        }
    }

    fn take_merge(&mut self, choice: Choice, all: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.conflict.as_ref().is_some_and(|m| m.composing(cx)) {
            return;
        }
        if let Some(merge) = &self.conflict
            && merge.manual_file
        {
            self.confirm_as(
                ButtonVariant::Danger,
                "替换手工编辑的合并结果？",
                &format!("{}\n选择完整版本会覆盖刚才编辑的内容。", merge.path),
                w,
                cx,
                move |s, w, cx| s.apply_merge_choice(choice, all, w, cx),
            );
        } else {
            self.apply_merge_choice(choice, all, w, cx);
        }
    }

    fn apply_merge_choice(
        &mut self,
        choice: Choice,
        all: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(merge) = &mut self.conflict else {
            return;
        };
        if !merge.composing(cx) && merge.choose(choice, (!all).then_some(merge.current), cx) {
            merge.refresh_result(None, w, cx);
        }
    }

    fn accept_merge(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(merge) = &self.conflict else { return };
        if self.busy.is_some() || merge.blocked(cx) {
            return;
        }
        let pending = merge.draft.pending();
        let detail = if merge.deleted {
            format!("将删除 {} 并暂存这次删除。", merge.path)
        } else if pending > 0 {
            format!(
                "有 {pending} 处未选择任一方，将保留共同祖先的内容（可能为空），不保留双方在这些位置的修改。\n{}",
                merge.path
            )
        } else {
            merge.path.clone()
        };
        self.confirm(
            "保存合并结果并暂存？",
            &detail,
            w,
            cx,
            |s, w, cx| s.write_merge(w, cx),
        );
    }

    fn write_merge(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(merge) = &self.conflict else { return };
        if merge.blocked(cx) || merge.draft.text != merge.editor.read(cx).value().as_str() {
            self.error(AppError::new("合并结果仍在变化，请重新确认", ""));
            cx.notify();
            return;
        }
        let path = merge.path.clone();
        let expected = merge.file.fingerprint.clone();
        let content = merge.content();
        self.read(
            "保存并暂存合并结果…",
            w,
            cx,
            move |root| {
                let saved = git::save_conflict(root, &path, &expected, content)?;
                let staged = git::stage_conflict(root, &path, &saved.fingerprint);
                Ok((saved, staged, actions::snapshot(root)))
            },
            |s, (saved, staged, snapshot), w, cx| {
                match staged {
                    Ok(result) => {
                        s.conflict = None;
                        s.log(&result.message);
                        s.notice(Notice::Success, "已保存合并结果并暂存");
                    }
                    Err(error) => {
                        if let Some(merge) = &mut s.conflict {
                            merge.file.fingerprint = saved.fingerprint;
                            merge.file.result = saved.result;
                            merge.mark_saved();
                        }
                        s.error(AppError::new(
                            "已保存合并结果，暂存失败",
                            format!("{}\n{}", error.message, error.details),
                        ));
                    }
                }
                s.install_snapshot(snapshot, w, cx);
                if s.conflict.is_some() && !s.refresh_required {
                    s.show_merge(w, cx);
                }
            },
        );
    }
}
