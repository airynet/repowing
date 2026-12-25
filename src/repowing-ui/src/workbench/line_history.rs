//! Line numbers refer to the displayed buffer. Git history starts at a
//! committed path and line, which can both differ from the visible ones.
mod view;

use super::*;
use gpui_kit::{
    base::input::RopeExt,
    component::{
        WindowExt,
        diff::{DiffEvent, DiffLinePosition, DiffSide},
        input::{EditorState, InputEditsEvent},
    },
};
use std::{collections::VecDeque, path::Path, sync::Arc, time::Duration};

pub(super) use view::{editor_marker, gutter, marker};

#[derive(Clone, PartialEq)]
pub(super) enum Target {
    Editor(Entity<EditorState>, usize),
    Patch(Entity<DiffState>, DiffLinePosition),
}

impl Target {
    fn line(&self) -> usize {
        match self {
            Self::Editor(_, line) => *line,
            Self::Patch(_, pos) => pos.line(),
        }
    }
}

#[derive(PartialEq)]
enum Source {
    Revision(String),
    Local {
        head: String,
        original: String,
        draft: Option<SharedString>,
    },
}

#[derive(PartialEq)]
struct Input {
    repository: String,
    path: String,
    source: Source,
}

#[derive(Clone, PartialEq)]
struct Origin {
    path: String,
    hash: String,
    line: usize,
    modified: bool,
}

struct Annotations {
    input: Input,
    lines: Vec<Option<Origin>>,
}

impl Input {
    fn read(self, root: &Path) -> AppResult<Annotations> {
        let entries = match &self.source {
            Source::Revision(hash) => git::revision_line_annotations(root, &self.path, hash)?,
            Source::Local { original, .. } => git::line_annotations(root, &self.path, original)?,
        };
        let mut lines = entries
            .into_iter()
            .map(|a| {
                if a.hash.bytes().all(|b| b == b'0') {
                    a.previous.map(|p| Origin {
                        path: p.path,
                        hash: p.hash,
                        line: p.line,
                        modified: true,
                    })
                } else {
                    Some(Origin {
                        path: a.original_path,
                        hash: a.hash,
                        line: a.original_line,
                        modified: false,
                    })
                }
            })
            .collect::<Vec<_>>();
        if let Source::Local {
            original,
            draft: Some(draft),
            ..
        } = &self.source
        {
            let saved = original
                .strip_prefix('\u{feff}')
                .unwrap_or(original)
                .replace("\r\n", "\n");
            lines = map_draft(&saved, draft, lines);
        }
        Ok(Annotations { input: self, lines })
    }
}

// Zip only the overlap of a replacement. Extra inserted lines have no
// predecessor, even when the next line has identical-looking attribution.
fn map_draft(saved: &str, draft: &str, mut lines: Vec<Option<Origin>>) -> Vec<Option<Origin>> {
    let diff = similar::TextDiff::configure()
        .timeout(Duration::from_millis(150))
        .diff_lines(saved, draft);
    let mut result = vec![None; diff.new_slices().len()];
    for op in diff.ops() {
        for (before, after) in op.old_range().zip(op.new_range()) {
            if let Some(Some(mut origin)) = lines.get_mut(before).map(Option::take) {
                origin.modified |= op.tag() != similar::DiffTag::Equal;
                result[after] = Some(origin);
            }
        }
    }
    result
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Waiting,
    Preview,
    History,
}

struct Popup {
    target: Target,
    tab: EntityId,
    anchor: Bounds<Pixels>,
    bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    mode: Mode,
    scroll: ScrollHandle,
    origin: Option<Origin>,
    pages: Vec<Arc<LineHistoryPage>>,
    error: Option<String>,
    pending: Option<Task<()>>,
    _listeners: Vec<Subscription>,
}

impl Popup {
    fn entries(&self) -> impl Iterator<Item = &LineHistoryEntry> {
        self.pages.iter().flat_map(|p| &p.entries)
    }
}

#[derive(Default)]
pub(super) struct History {
    popup: Option<Popup>,
    timer: Option<Task<()>>,
    annotations: Option<Annotations>,
    pages: VecDeque<(Origin, usize, Arc<LineHistoryPage>)>,
}

impl History {
    pub(super) fn is_open(&self) -> bool {
        self.popup.as_ref().is_some_and(|p| p.mode != Mode::Waiting)
    }
}

impl Workbench {
    pub(super) fn sync_line_history(&mut self, w: &mut Window, cx: &mut App) {
        let history = &mut self.line_history;
        if history.annotations.as_ref().is_some_and(|a| {
            self.repo.as_ref().is_none_or(|r| {
                a.input.repository != r.path
                    || matches!(&a.input.source, Source::Local {head, ..} if *head != r.head)
            })
        }) {
            *history = History::default();
        }
        if let Some(popup) = &history.popup
            && (self.busy.is_some()
                || self.refresh_required
                || self.tabs.current_id() != Some(popup.tab)
                || (self.tabs.review().is_some() && self.prefs.unified)
                || self.popup.read(cx).is_open()
                || w.has_active_dialog(cx))
        {
            history.popup = None;
            history.timer = None;
        }
    }

    pub(super) fn dismiss_line_history(&mut self, cx: &mut Context<Self>) {
        self.line_history.timer = None;
        if self.line_history.popup.take().is_some() {
            cx.notify();
        }
    }

    fn line_input(&self, target: &Target, cx: &App) -> Option<Input> {
        let repo = self.repo.as_ref()?;
        let tab = self.tabs.current()?;
        let mut path = match target {
            Target::Editor(..) => tab.path.clone(),
            Target::Patch(_, pos) => pos.path().to_string(),
        };
        let mut revision = None;
        if let Some(review) = self.tabs.review() {
            use review::Source::*;
            if matches!(target, Target::Editor(..)) && !review.source.mutable() {
                path = review.snapshot_path(cx)?;
            }
            revision = match &review.source {
                Commit(hash, _) => Some(hash.clone()),
                Stash {
                    hash, untracked, ..
                } => Some(untracked.as_ref().unwrap_or(hash).clone()),
                Comparison(_, to) => Some(to.clone()),
                Changes(_, original) => {
                    if let Some(old) = original {
                        path = old.clone();
                    }
                    None
                }
                Head => None,
            };
            if let Some(source) = &review.data.history_source {
                revision = Some(source.files.get(&path).unwrap_or(&source.revision).clone());
            }
        }
        let source = match revision {
            Some(hash) => Source::Revision(hash),
            None => {
                let (original, draft) =
                    tab.history_text(matches!(target, Target::Patch(..)), cx)?;
                Source::Local {
                    head: repo.head.clone(),
                    original,
                    draft,
                }
            }
        };
        Some(Input {
            repository: repo.path.clone(),
            path,
            source,
        })
    }

    fn enter_line_history(
        &mut self,
        target: Target,
        anchor: Bounds<Pixels>,
        click: bool,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() || self.refresh_required {
            return;
        }
        let Some(tab) = self.tabs.current_id() else {
            return;
        };
        self.line_history.timer = None;
        if let Some(popup) = self
            .line_history
            .popup
            .as_mut()
            .filter(|p| p.target == target)
        {
            if !click {
                return;
            }
            match popup.mode {
                Mode::History => return self.dismiss_line_history(cx),
                Mode::Preview => {
                    popup.mode = Mode::History;
                    cx.notify();
                    return;
                }
                Mode::Waiting => {}
            }
        }
        // Observe only while the anchor exists. Changing selection within a
        // line is harmless, changing line, editor contents or scroll is not.
        let mut listeners = Vec::new();
        if let Target::Editor(editor, line) = &target {
            let scroll = editor.read(cx).scroll_offset();
            let line = *line;
            listeners.push(cx.observe(editor, move |s, editor, cx| {
                let e = editor.read(cx);
                if e.text().offset_to_point(e.cursor()).row + 1 != line
                    || e.scroll_offset() != scroll
                {
                    s.dismiss_line_history(cx);
                }
            }));
            listeners.push(cx.subscribe(editor, |s, _, _: &InputEditsEvent, cx| {
                s.dismiss_line_history(cx)
            }));
        } else if let Target::Patch(state, _) = &target {
            // Wheel gestures emit Scrolled. Keyboard and scrollbar navigation
            // only notify the DiffState's observers.
            let top = state.read(cx).top_visible_line(DiffSide::Modified);
            listeners.push(cx.observe(state, move |s, state, cx| {
                if state.read(cx).top_visible_line(DiffSide::Modified) != top {
                    s.dismiss_line_history(cx);
                }
            }));
            listeners.push(cx.subscribe(state, |s, _, event: &DiffEvent, cx| {
                if matches!(
                    event,
                    DiffEvent::Scrolled
                        | DiffEvent::SelectionStarted(_)
                        | DiffEvent::SelectionChanged(Some(_))
                ) {
                    s.dismiss_line_history(cx);
                }
            }));
        }
        self.line_history.popup = Some(Popup {
            target,
            tab,
            anchor,
            bounds: Default::default(),
            mode: if click { Mode::History } else { Mode::Waiting },
            scroll: ScrollHandle::default(),
            origin: None,
            pages: Vec::new(),
            error: None,
            pending: None,
            _listeners: listeners,
        });
        if click {
            self.load_line_history(cx);
        } else {
            self.line_history.timer = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let _ = this.update(cx, |s, cx| {
                    if let Some(popup) = &mut s.line_history.popup
                        && popup.mode == Mode::Waiting
                    {
                        popup.mode = Mode::Preview;
                        s.load_line_history(cx);
                    }
                });
            }));
        }
    }

    fn leave_line_history(&mut self, w: &Window, cx: &mut Context<Self>) {
        // GPUI may dispatch the panel's enter before the icon's leave.
        if self.line_history.popup.as_ref().is_some_and(|p| {
            p.anchor.contains(&w.mouse_position()) || p.bounds.get().contains(&w.mouse_position())
        }) {
            return;
        }
        match self.line_history.popup.as_ref().map(|p| p.mode) {
            Some(Mode::Waiting) => self.dismiss_line_history(cx),
            Some(Mode::Preview) => {
                self.line_history.timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(200))
                        .await;
                    let _ = this.update(cx, |s, cx| s.dismiss_line_history(cx));
                }));
            }
            _ => {}
        }
    }

    fn load_line_history(&mut self, cx: &mut Context<Self>) {
        let Some(popup) = &self.line_history.popup else {
            return;
        };
        if popup.pending.is_some() {
            return;
        }
        let line = popup.target.line();
        let Some(input) = self.line_input(&popup.target, cx) else {
            return self.dismiss_line_history(cx);
        };
        if let Some(cached) = &self.line_history.annotations
            && cached.input == input
        {
            self.load_history_page(line, cx);
            return;
        }
        let backend = self.backend.clone();
        let popup = self.line_history.popup.as_mut().unwrap();
        popup.error = None;
        // The popup owns the task. Dropping it cancels delivery even if Git
        // finishes after the user has moved the caret to a different line.
        popup.pending = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let path = input.repository.clone();
                    actions::with_open_repository(&backend, &path, |root| input.read(root))
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                let Some(p) = &mut s.line_history.popup else {
                    return;
                };
                p.pending = None;
                match result {
                    Ok(data) => {
                        s.line_history.annotations = Some(data);
                        s.load_history_page(line, cx);
                    }
                    Err(e) => p.error = Some(e.message),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn load_history_page(&mut self, line: usize, cx: &mut Context<Self>) {
        let history = &mut self.line_history;
        let (Some(annotations), Some(popup)) = (&history.annotations, &mut history.popup) else {
            return;
        };
        cx.notify();
        popup.error = None;
        let Some(origin) = annotations.lines.get(line - 1).cloned().flatten() else {
            return;
        };
        popup.origin = Some(origin.clone());
        let skip = popup.entries().count();
        if let Some((_, _, page)) = history
            .pages
            .iter()
            .find(|(key, offset, _)| key == &origin && *offset == skip)
        {
            popup.pages.push(page.clone());
            return;
        }
        let backend = self.backend.clone();
        let path = annotations.input.repository.clone();
        popup.pending = Some(cx.spawn(async move |this, cx| {
            let key = origin.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    actions::with_open_repository(&backend, &path, |root| {
                        git::line_history(root, &key.path, &key.hash, key.line, skip)
                    })
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                let h = &mut s.line_history;
                let Some(p) = &mut h.popup else { return };
                p.pending = None;
                match result {
                    Ok(page) => {
                        let page = Arc::new(page);
                        if h.pages.len() >= 100 {
                            h.pages.pop_front();
                        }
                        h.pages.push_back((origin, skip, page.clone()));
                        p.pages.push(page);
                    }
                    Err(e) => p.error = Some(e.message),
                }
                cx.notify();
            });
        }));
    }

    fn open_line_change(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self
            .line_history
            .popup
            .as_ref()
            .and_then(|p| p.entries().nth(index))
            .cloned()
        else {
            return;
        };
        self.dismiss_line_history(cx);
        let source = review::Source::Commit(entry.commit.hash.clone(), entry.original_path);
        let target = source.clone();
        self.load(
            "正在读取行变更…",
            w,
            cx,
            move |root| {
                let files = git::commit_files(root, &entry.commit.hash)?;
                let diff = target.load_file(root, &entry.path)?;
                Ok((entry.commit, files, diff))
            },
            move |s, (commit, files, diff), w, cx| {
                s.selection = history::Selection::default();
                if let Some(i) = s.history.commits.iter().position(|c| c.hash == commit.hash) {
                    s.selection.update(i, Modifiers::default());
                }
                s.show_commit(commit, files, w, cx);
                s.show_line_diff(diff, source, entry.line, entry.side == "left", w, cx);
            },
        );
    }
}
