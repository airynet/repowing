mod body;
mod controls;
pub(super) use controls::block_buttons;
mod search;
mod whitespace;
pub(super) use whitespace::equivalent_text;

use super::*;
use gpui_kit::component::diff::{
    DiffDecoration, DiffHunkSeparator, DiffLinePosition, DiffLineRange, DiffParseOptions, DiffSide,
    DiffSpanHighlight,
};
use std::{ops::Range, sync::Arc};

type Highlights = Arc<[DiffSpanHighlight]>;

pub(super) const HIGHLIGHT_LIMIT: usize = 4096;

// A run of adjacent matches on one source line needs only one painted
// background. Keep the active match separate, even in the middle of a run.
pub(super) fn paint_ranges(
    ranges: impl Iterator<Item = Range<usize>>,
    active: Option<usize>,
) -> impl Iterator<Item = (Range<usize>, bool)> {
    let mut matches = ranges.enumerate().peekable();
    std::iter::from_fn(move || {
        let (index, mut range) = matches.next()?;
        let current = Some(index) == active;
        if !current {
            while let Some((_, next)) =
                matches.next_if(|(i, next)| Some(*i) != active && next.start == range.end)
            {
                range.end = next.end;
            }
        }
        Some((range, current))
    })
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Source {
    Changes(bool, Option<String>),
    Commit(String, Option<String>),
    Head,
    Stash {
        hash: String,
        untracked: Option<String>,
        original: Option<String>,
    },
    Comparison(String, String),
}

impl Source {
    pub(super) fn load_file(&self, root: &std::path::Path, path: &str) -> AppResult<FileDiff> {
        let mut data = match self {
            Source::Commit(hash, original) => {
                git::diff_with_original(root, path, false, Some(hash), original.as_deref())
            }
            Source::Stash {
                hash,
                untracked,
                original,
            } => git::diff_with_original(
                root,
                path,
                false,
                Some(untracked.as_ref().unwrap_or(hash)),
                original.as_deref(),
            ),
            Source::Changes(staged, original) => {
                git::diff_with_original(root, path, *staged, None, original.as_deref())
            }
            Source::Head => git::compare_worktree_file(root, path),
            Source::Comparison(..) => unreachable!(),
        }?;
        if self.mutable() && !data.binary && !data.truncated {
            data.worktree = git::read_worktree_file(root, path)
                .ok()
                .filter(|file| !file.binary && !file.truncated)
                .map(|file| file.content);
        }
        Ok(data)
    }

    pub(super) fn mutable(&self) -> bool {
        matches!(self, Self::Changes(..) | Self::Head)
    }

    pub(super) fn caption(&self) -> String {
        match self {
            Self::Changes(true, _) => "已暂存".into(),
            Self::Changes(false, _) => "工作区".into(),
            Self::Head => "对比 HEAD".into(),
            Self::Commit(hash, _) => hash.chars().take(8).collect(),
            Self::Stash { hash, .. } => {
                format!("储藏 {}", hash.chars().take(8).collect::<String>())
            }
            Self::Comparison(..) => "比较".into(),
        }
    }
}

#[derive(Clone)]
struct Display {
    state: Entity<DiffState>,
    snapshot: Option<Arc<files::Snapshot>>,
}

impl Display {
    fn split(&self, cx: &App) -> Option<&Arc<files::Snapshot>> {
        self.snapshot
            .as_ref()
            .filter(|_| self.state.read(cx).mode() == DiffMode::Split)
    }

    fn reveal(&self, position: DiffLinePosition, cx: &mut App) {
        if let Some(snapshot) = self.split(cx) {
            snapshot.reveal(&position, cx);
        } else {
            self.state
                .update(cx, |view, cx| view.scroll_to_line(position, cx));
        }
    }
}

pub(super) struct Review {
    pub(super) data: FileDiff,
    pub(super) source: Source,
    display: Option<Display>,
    target: Option<DiffLinePosition>,
    body: std::cell::RefCell<Option<Entity<body::Body>>>,
    pub(super) find: Option<Entity<search::Find>>,
    changes: Vec<Hunk>,
    current: usize,
    collapsed: bool,
    original: Option<whitespace::Original>,
    filtering: Option<Task<()>>,
}

impl Review {
    pub(super) fn snapshot_path(&self, cx: &App) -> Option<String> {
        // A comparison tab's label can include both hashes and a newer name.
        let [file] = self.display.as_ref()?.state.read(cx).files() else {
            return None;
        };
        Some(file.path().to_string())
    }

    // Unified reviews only need the patch viewer. Build the paired editors
    // once, on the first switch to a complete single-file split view.
    fn prepare_split(&mut self, window: &mut Window, cx: &mut App) {
        let Some(display) = &mut self.display else {
            return;
        };
        if display.snapshot.is_some()
            || self.source.mutable()
            || self.changes.is_empty()
            || self.data.truncated
            || self.data.patch.is_none()
        {
            return;
        }
        let [file] = display.state.read(cx).files() else {
            return;
        };
        let path = file.path().clone();
        display.snapshot = files::Snapshot::new(
            &path,
            &self.data.content,
            self.changes.iter().map(Hunk::block).collect(),
            self.source.clone(),
            self.target.as_ref(),
            window,
            cx,
        );
        if let Some(find) = &self.find {
            find.update(cx, |find, _| find.display = display.clone());
        }
    }

    // The commit query was collected against the original patch. Its rows
    // must never be zipped with a filtered view's shorter source iterator.
    fn commit_matches<'a>(
        &self,
        detail: Option<&'a commit_search::Detail>,
        cx: &App,
    ) -> Option<&'a Highlights> {
        let display = self.display.as_ref()?;
        let files = match &self.original {
            Some(original) => &original.files[..],
            None => display.state.read(cx).files(),
        };
        detail?.highlights(&self.source, &self.data, files)
    }

    #[cfg(test)]
    pub(super) fn current_hunk(&self) -> usize {
        self.current
    }

    #[cfg(test)]
    pub(super) fn shown_hunks(&self) -> Vec<(usize, Option<usize>)> {
        self.changes
            .iter()
            .map(|h| (h.anchor.line(), h.operation))
            .collect()
    }

    pub(super) fn can_edit(&self) -> bool {
        self.source.mutable()
            && self.data.worktree.is_some()
            && !self.data.binary
            && !self.data.truncated
            && (self.display.is_some() || self.data.content.is_empty())
    }

    pub(super) fn projected(&self, cx: &App) -> bool {
        self.filtered() || self.find.as_ref().is_some_and(|f| f.read(cx).open)
    }
    pub(super) fn filtered(&self) -> bool {
        self.original.is_some() || self.filtering.is_some()
    }
    pub(super) fn blocks(&self) -> Option<Vec<files::Block>> {
        self.data
            .patch
            .as_ref()
            .map(|_| self.changes.iter().map(Hunk::block).collect())
    }
    pub(super) fn resume_editing(&mut self, w: &mut Window, cx: &mut App) {
        if let Some(find) = &self.find
            && find.read(cx).open
        {
            find.update(cx, |v, cx| v.hide(w, cx));
        }
        self.restore_full(cx);
    }
}

fn mode(unified: bool) -> DiffMode {
    if unified {
        DiffMode::Unified
    } else {
        DiffMode::Split
    }
}

#[derive(Clone)]
struct Hunk {
    operation: Option<usize>,
    anchor: DiffLinePosition,
    original: Range<usize>,
    modified: Range<usize>,
}

impl Hunk {
    fn block(&self) -> files::Block {
        [&self.original, &self.modified].map(|range| {
            if range.is_empty() {
                range.clone()
            } else {
                range.start - 1..range.end - 1
            }
        })
    }

    // A unified replacement shows removals before additions. GPUI puts
    // the requested line at the top, so start with the removal if present.
    fn first_line(&self) -> DiffLinePosition {
        if self.original.is_empty() {
            self.anchor.clone()
        } else {
            DiffLinePosition::new(
                self.anchor.path().clone(),
                DiffSide::Original,
                self.original.start,
            )
        }
    }

    fn contains(&self, position: &DiffLinePosition) -> bool {
        let range = match position.side() {
            DiffSide::Original => &self.original,
            DiffSide::Modified => &self.modified,
        };
        self.anchor.path() == position.path() && range.contains(&position.line())
    }
}

// Multi-file comparisons and truncated patches have no single operation
// index. Their visible lines are still valid targets for F8 navigation.
fn read_only_changes(patch: &str, files: &[DiffFile]) -> Vec<Hunk> {
    let mut changes = Vec::<Hunk>::new();
    let mut contiguous = false;
    for ((changed, text), (p, source)) in
        commit_search::hunk_rows(patch).zip(files.iter().flat_map(DiffFile::source_lines))
    {
        if !changed || text != source.as_str() {
            contiguous = false;
            continue;
        }
        let line = p.line();
        if !contiguous
            || !changes.last().is_some_and(|h| {
                h.anchor.path() == p.path()
                    && match p.side() {
                        DiffSide::Original => h.modified.is_empty() && h.original.end == line,
                        DiffSide::Modified => h.modified.is_empty() || h.modified.end == line,
                    }
            })
        {
            changes.push(Hunk {
                operation: None,
                anchor: p.clone(),
                original: 0..0,
                modified: 0..0,
            });
        }
        let h = changes.last_mut().unwrap();
        let range = match p.side() {
            DiffSide::Original => &mut h.original,
            DiffSide::Modified => {
                if h.modified.is_empty() {
                    h.anchor = p;
                }
                &mut h.modified
            }
        };
        if range.start == range.end {
            range.start = line;
        }
        range.end = line + 1;
        contiguous = true;
    }
    changes
}

// Git sends the complete display diff and a second patch split at unchanged
// lines. Index only the latter. Never guess an index from a folded display.
fn positions(path: &str, patch: &str) -> Option<Vec<Hunk>> {
    patch
        .lines()
        .filter(|s| s.starts_with("@@ "))
        .enumerate()
        .map(|(index, line)| {
            let mut words = line.split_whitespace().skip(1);
            let parse = |range: &str| -> Option<Range<usize>> {
                let (start, count) = range.get(1..)?.split_once(',')?;
                let start = start.parse::<usize>().ok()?;
                Some(start..start.checked_add(count.parse().ok()?)?)
            };
            let original = parse(words.next()?)?;
            let modified = parse(words.next()?)?;
            let anchor = if modified.is_empty() {
                DiffLinePosition::new(path.to_owned(), DiffSide::Original, original.start)
            } else {
                DiffLinePosition::new(path.to_owned(), DiffSide::Modified, modified.start)
            };
            Some(Hunk {
                operation: Some(index),
                anchor,
                original,
                modified,
            })
        })
        .collect()
}

impl Workbench {
    pub(super) fn diff(
        &mut self,
        path: String,
        source: Source,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = source.clone();
        self.load(
            "读取差异…",
            w,
            cx,
            move |root| target.load_file(root, &path),
            move |s, data, w, cx| s.show_diff(data, source, w, cx),
        );
    }

    pub(super) fn show_diff(
        &mut self,
        data: FileDiff,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.install_diff(data, source, true, window, cx);
    }

    pub(super) fn install_diff(
        &mut self,
        data: FileDiff,
        source: Source,
        activate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.install_diff_at(data, source, activate, None, window, cx);
    }

    pub(super) fn show_line_diff(
        &mut self,
        data: FileDiff,
        source: Source,
        line: usize,
        deleted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = if deleted {
            DiffSide::Original
        } else {
            DiffSide::Modified
        };
        self.install_diff_at(data, source, true, Some((side, line)), window, cx);
    }

    fn install_diff_at(
        &mut self,
        data: FileDiff,
        source: Source,
        activate: bool,
        target: Option<(DiffSide, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = DiffParseOptions::new().truncated_hunks(data.truncated);
        let files = DiffFile::parse_with(&data.content, options).unwrap_or_default();
        let target = target.and_then(|(side, line)| {
            let file = files
                .iter()
                .find(|f| f.path().as_str() == data.path)
                .or_else(|| files.first().filter(|_| files.len() == 1))?;
            Some(DiffLinePosition::new(file.path().clone(), side, line))
        });
        let mut changes = vec![];
        let display = if files.is_empty() || data.binary {
            None
        } else {
            if files.len() == 1
                && !data.truncated
                && let Some(patch) = data.patch.as_ref()
            {
                changes = positions(files[0].path(), patch).unwrap_or_default();
            } else {
                changes = read_only_changes(&data.content, &files);
            }
            let state = cx.new(|cx| {
                DiffState::new(files, cx)
                    .with_mode(mode(self.prefs.unified))
                    .with_context_lines(Some(6))
            });
            if changes.iter().any(|h| !state.read(cx).has_line(&h.anchor)) {
                changes.clear();
            }
            if activate
                && !(matches!(source, Source::Changes(..)) && self.change_focus.is_focused(window))
            {
                window.focus(&state.focus_handle(cx), cx);
            }
            Some(Display {
                state,
                snapshot: None,
            })
        };
        let mut review = Review {
            data,
            source,
            target,
            display,
            body: Default::default(),
            find: None,
            changes,
            current: 0,
            collapsed: false,
            original: None,
            filtering: None,
        };
        if !self.prefs.unified {
            review.prepare_split(window, cx);
        }
        let first = review
            .target
            .clone()
            .or_else(|| {
                review
                    .commit_matches(self.selected.as_ref(), cx)
                    .and_then(|spans| spans.first())
                    .map(|span| span.position().clone())
            })
            .or_else(|| review.changes.first().map(Hunk::first_line));
        if let Some(first) = first
            && let Some(display) = &review.display
        {
            review.current = review
                .changes
                .iter()
                .position(|h| h.contains(&first))
                .unwrap_or(0);
            if let Some(snapshot) = display.split(cx) {
                snapshot.reveal(&first, cx);
            } else {
                // The patch viewer needs its measured viewport to scroll.
                let measured = display.clone();
                window.on_next_frame(move |window, cx| {
                    measured.reveal(first, cx);
                    window.refresh();
                });
            }
        }
        if activate {
            self.management = None;
        }
        self.tabs.show_review(review, window, cx);
        self.attach_comparison(false, window, cx);
        self.tabs.keep_draft_visible();
    }

    #[cfg(test)]
    pub(super) fn commit_highlights(&self, review: &Review, cx: &App) -> Vec<DiffSpanHighlight> {
        body::visible(
            review.commit_matches(self.selected.as_ref(), cx),
            review.original.as_ref().map(|o| o.hidden.as_ref()),
        )
        .cloned()
        .collect()
    }

    pub(super) fn reveal_commit_match(&mut self, cx: &mut App) {
        if let Some(detail) = &self.selected
            && let Some(review) = self.tabs.review_mut()
            && let Some(display) = &review.display
            && let Some(position) = body::visible(
                review.commit_matches(Some(detail), cx),
                review.original.as_ref().map(|o| o.hidden.as_ref()),
            )
            .next()
            .map(|span| span.position().clone())
        {
            if let Some(i) = review.changes.iter().position(|h| h.contains(&position)) {
                review.current = i;
            }
            display.reveal(position, cx);
        }
    }

    pub(super) fn jump(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(pair) = self.tabs.live(cx) {
            let index = pair.update(cx, |p, cx| {
                p.jump(forward, cx);
                p.summary().2
            });
            if let Some(review) = self.tabs.review_mut() {
                review.collapsed = false;
                review.current = index.min(review.changes.len().saturating_sub(1));
            }
            return;
        }
        let Some(review) = self.tabs.review_mut() else {
            return;
        };
        let len = review.changes.len();
        if len == 0 {
            return;
        }
        review.collapsed = false;
        review.current = (review.current + if forward { 1 } else { len - 1 }) % len;
        if let Some(display) = &review.display {
            display.reveal(review.changes[review.current].first_line(), cx);
        }
        cx.notify();
    }

    pub(super) fn review_panel(
        &self,
        review: &Review,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let header = self.review_header(review, cx);
        let find = review.find.as_ref().filter(|find| find.read(cx).open);
        let content = if review.collapsed {
            div().into_any_element()
        } else if let Some(panel) = self.live_panel(cx) {
            panel
        } else {
            match &review.display {
                Some(display) => review.body(
                    display,
                    self.prefs.unified && !self.prefs.disable_unified_wrap,
                    self.selected.as_ref(),
                    self.tabs.draft_elsewhere(),
                    cx,
                ),
                None => div()
                    .size_full()
                    .id("raw")
                    .overflow_y_scroll()
                    .p_3()
                    .child(if review.data.content.is_empty() {
                        "没有可显示的差异".to_owned()
                    } else {
                        review.data.content.clone()
                    })
                    .into_any_element(),
            }
        };
        v_flex()
            .size_full()
            .child(header)
            .when_some(review.filter_notice(), |d, notice| {
                d.child(
                    div()
                        .px_3()
                        .py_1()
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(cx.theme().muted_foreground)
                        .child(notice),
                )
            })
            .when_some(find, |d, find| d.child(find.clone()))
            .child(
                div()
                    .id("review-content")
                    .test_support()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .when_some(
                        review.display.as_ref().filter(|v| {
                            self.tabs.live(cx).is_some()
                                || review.collapsed
                                || v.split(cx).is_some()
                        }),
                        |d, display| d.track_focus(&display.state.focus_handle(cx)),
                    )
                    .child(content),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::positions;
    use gpui_kit::component::diff::DiffSide;
    #[test]
    fn hunks_keep_backend_order_and_use_the_available_side() {
        let hunks = positions("a", "@@ -2,1 +1,0 @@\n-abc\n@@ -7,0 +7,1 @@\n+def").unwrap();
        let a = &hunks[0].anchor;
        let b = &hunks[1].anchor;
        assert_eq!((a.side(), a.line()), (DiffSide::Original, 2));
        assert_eq!((b.side(), b.line()), (DiffSide::Modified, 7));
        assert!(positions("a", "@@ broken @@").is_none());
    }
}
