use super::*;
use gpui_kit::component::checkbox::Checkbox;

pub(super) struct Amendment {
    editor: Entity<TextareaState>,
    original: String,
}

pub(super) struct CommitState {
    pub staged: bool,
    pub conflicts: bool,
    pub partial: usize,
    pub disabled: bool,
}

fn key(repo: &Repository) -> (String, String) {
    (repo.path.clone(), repo.head.clone())
}

pub(super) fn message_editor(
    original: &str,
    w: &mut Window,
    cx: &mut Context<Workbench>,
) -> Entity<TextareaState> {
    let editor = cx.new(|cx| {
        TextareaState::new(w, cx)
            .rows(3)
            .placeholder("输入提交信息…")
            .default_value(original.to_owned())
    });
    #[cfg(windows)]
    ime::track_message(&editor, w, cx);
    #[cfg(not(windows))]
    {
        let mut composing = false;
        cx.observe(&editor, move |_, editor, cx| {
            let active = editor.read(cx).is_composing();
            if active != composing {
                composing = active;
                cx.notify();
            }
        })
        .detach();
    }
    editor
}

impl Workbench {
    // Disabling a GPUI input drops its undo stack. Lock a temporary copy
    // instead, keeping the original editor for a pending IME cancellation.
    pub(super) fn sync_busy_message(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self
            .repo
            .as_ref()
            .filter(|_| self.busy.is_some() && self.changes_visible())
            .map(|repo| self.editor(repo))
            .filter(|editor| !editor.read(cx).is_composing())
        else {
            self.busy_message = None;
            return;
        };
        let id = editor.entity_id();
        if self
            .busy_message
            .as_ref()
            .is_some_and(|(owner, _)| *owner == id)
        {
            return;
        }
        let source = editor.read(cx);
        let text = source.value();
        let selection = source.selected_range();
        let offset = source.scroll_offset();
        let copy = cx.new(|cx| {
            let mut copy = TextareaState::new(w, cx)
                .rows(3)
                .placeholder("输入提交信息…")
                .default_value(text);
            copy.set_selected_range(selection, cx);
            copy.set_scroll_offset(offset, cx);
            copy
        });
        self.busy_message = Some((id, copy));
    }

    pub(super) fn commit_state(&self, repo: &Repository) -> CommitState {
        let staged = repo.files.iter().any(|f| f.staged);
        let conflicts = repo.files.iter().any(|f| f.conflicted);
        let partial = repo.files.iter().filter(|f| f.staged && f.unstaged).count();
        let disabled = self.busy.is_some()
            || conflicts
            || repo.operation.is_some()
            || (!self.amend && (repo.files.is_empty() || (self.staged_only() && !staged)));
        CommitState {
            staged,
            conflicts,
            partial,
            disabled,
        }
    }

    pub(super) fn can_commit_shortcut(&self, w: &Window, cx: &App) -> bool {
        let Some(repo) = &self.repo else {
            return false;
        };
        let editor = self.editor(repo).read(cx);
        self.changes_visible()
            && (editor.focus_handle(cx).is_focused(w)
                || !w
                    .context_stack()
                    .iter()
                    .any(|context| context.contains("Input")))
            && !self.commit_state(repo).disabled
            && !editor.value().trim().is_empty()
    }
    pub(super) fn replace_repo(&mut self, repo: Repository, cx: &mut Context<Self>) {
        self.install_repo(repo, false, cx);
    }

    pub(super) fn install_repo(&mut self, repo: Repository, quiet: bool, cx: &mut Context<Self>) {
        self.reconcile_merge(&repo, cx);
        if self.selected.as_ref().is_some_and(|d| {
            d.is_stash() && !repo.stashes.iter().any(|stash| stash.hash == d.commit.hash)
        }) {
            self.selected = None;
        }
        let changes = !quiet
            || self
                .repo
                .as_ref()
                .is_none_or(|old| old.files != repo.files || old.head != repo.head);
        if changes {
            self.reset_changes();
        }
        if self.repo.as_ref().is_none_or(|old| {
            old.path != repo.path || old.head != repo.head || old.branch != repo.branch
        }) {
            self.amend = false;
        }
        // A multi-branch cleanup can fail after deleting only part of its selection.
        // Reconcile against a successful read, including the next refresh after a read failure.
        let trimmed = self
            .prefs
            .recent_branches
            .get_mut(&repo.path)
            .is_some_and(|recent| {
                let count = recent.len();
                recent.retain(|name| repo.branches.iter().any(|b| !b.remote && b.name == *name));
                count != recent.len()
            });
        self.repo = Some(repo);
        if quiet {
            // Existing documents are checked when they become active. Never
            // silently replace one just because the window regained focus.
            self.tabs.invalidate_annotations();
        } else {
            self.tabs.invalidate();
        }
        if changes {
            self.reload_directory(cx);
        }
        if trimmed {
            self.persist(cx);
        }
    }

    pub(super) fn editor(&self, repo: &Repository) -> &Entity<TextareaState> {
        if self.amend {
            &self.amendments[&key(repo)].editor
        } else {
            &self.drafts[&repo.path]
        }
    }

    pub(super) fn pending_drafts(&self, only: Option<&str>, cx: &App) -> Vec<String> {
        let include = |path: &str| only.is_none_or(|p| p == path);
        let mut pending: Vec<_> = self
            .drafts
            .iter()
            .filter(|(path, input)| include(path) && !input.read(cx).value().trim().is_empty())
            .map(|(path, _)| path.clone())
            .collect();
        for ((path, head), draft) in &self.amendments {
            if include(path) && draft.editor.read(cx).value().as_str() != draft.original {
                pending.push(format!("{path} · 修改 {}", &head[..8]));
            }
        }
        pending
    }

    pub(super) fn clear_committed_draft(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else { return };
        if self.amend {
            self.amendments.remove(&key(repo));
            self.amend = false;
        } else {
            self.drafts[&repo.path].update(cx, |v, cx| v.set_value("", w, cx));
        }
    }

    fn set_amend(&mut self, checked: &bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else { return };
        if !repo.has_head || repo.operation.is_some() || self.busy.is_some() {
            return;
        }
        self.amend = *checked;
        if self.amend {
            self.amendments.entry(key(repo)).or_insert_with(|| {
                let original = repo.head_message.clone();
                let editor = message_editor(&original, w, cx);
                Amendment { editor, original }
            });
        }
        w.focus(&self.editor(repo).read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn staged_only(&self) -> bool {
        self.repo
            .as_ref()
            .is_some_and(|repo| self.prefs.staged_only.contains(&repo.path))
    }

    pub(super) fn set_staged_only(
        &mut self,
        checked: &bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = &self.repo else { return };
        if *checked {
            self.prefs.staged_only.insert(repo.path.clone());
        } else {
            self.prefs.staged_only.remove(&repo.path);
        }
        self.persist(cx);
    }

    pub(super) fn template_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else { return };
        let path = repo.path.clone();
        let template = self.prefs.templates.get(&path).cloned().unwrap_or_default();
        let editor = cx.new(|cx| TextareaState::new(w, cx).rows(6).default_value(template));
        let owner = cx.weak_entity();
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let owner = owner.clone();
            let editor = editor.clone();
            let path = path.clone();
            dialog
                .title("本仓库的提交模板")
                .description("保存后可在提交框中插入。清空模板并保存可移除配置。")
                .child(
                    div()
                        .id("template-body")
                        .test_support()
                        .child(Textarea::new(&editor).aria_label("提交模板")),
                )
                .confirm()
                .ok_text("保存")
                .on_ok(move |_, _, cx| {
                    let value = editor.read(cx).value().to_string();
                    let _ = owner.update(cx, |s, cx| {
                        if value.trim().is_empty() {
                            s.prefs.templates.remove(&path);
                        } else {
                            s.prefs.templates.insert(path.clone(), value);
                        }
                        s.persist(cx);
                    });
                    true
                })
        });
    }

    pub(super) fn draft_controls(
        &self,
        repo: &Repository,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let locked = self.busy.is_some() || self.editor(repo).read(cx).is_composing();
        let narrow = self.layout.right_width.unwrap_or(360.) < 300.;
        h_flex()
            .gap_1()
            .child(
                Checkbox::new("amend")
                    .small()
                    .label("修改最近一次提交")
                    .checked(self.amend)
                    .disabled(locked || !repo.has_head || repo.operation.is_some())
                    .on_change(cx.listener(Self::set_amend)),
            )
            .child(div().flex_1())
            .when(self.prefs.templates.contains_key(&repo.path), |d| {
                d.child(
                    ui::button("insert-template")
                        .xsmall()
                        .ghost()
                        .when_else(
                            narrow,
                            |b| b.icon(IconName::FileText).tooltip("插入模板"),
                            |b| b.label("插入模板"),
                        )
                        .disabled(locked)
                        .on_click(cx.listener(|s, _, w, cx| {
                            if let Some(repo) = &s.repo
                                && let Some(template) = s.prefs.templates.get(&repo.path)
                            {
                                s.editor(repo).update(cx, |v, cx| {
                                    let mut value = v.value().to_string();
                                    if !value.is_empty() && !value.ends_with('\n') {
                                        value.push('\n');
                                    }
                                    value.push_str(template);
                                    v.set_value(value, w, cx);
                                });
                            }
                        })),
                )
            })
            .child(
                tool("edit-template", IconName::Settings, "编辑本仓库的提交模板")
                    .xsmall()
                    .disabled(locked)
                    .on_click(cx.listener(|s, _, w, cx| s.template_dialog(w, cx))),
            )
    }
}
