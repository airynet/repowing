use super::*;
use gpui_kit::component::{WindowExt, diff::DiffSpanHighlight, input::Enter};

struct Row {
    position: DiffLinePosition,
    first: usize,
    // The backend limits displayed patches to 8 MiB. Keep offsets compact
    // even when a single-character query hits every byte of a large patch.
    spans: Vec<Range<u32>>,
}

#[derive(Default)]
struct Matches {
    rows: Vec<Row>,
    count: usize,
    painted: std::cell::OnceCell<Highlights>,
}

impl Matches {
    fn collect(files: &[DiffFile], query: &str) -> Result<Self, regex::Error> {
        let mut hits = Self::default();
        if query.is_empty() {
            return Ok(hits);
        }
        let pattern = regex::RegexBuilder::new(&regex::escape(query))
            .case_insensitive(true)
            .build()?;
        // GPUI supplies unchanged context once, on the modified side, and
        // removed lines before additions, independent of layout and folding.
        for (position, line) in files.iter().flat_map(DiffFile::source_lines) {
            let spans: Vec<_> = pattern
                .find_iter(line)
                .map(|m| m.start() as u32..m.end() as u32)
                .collect();
            if spans.is_empty() {
                continue;
            }
            let first = hits.count;
            hits.count += spans.len();
            hits.rows.push(Row {
                position,
                first,
                spans,
            });
        }
        Ok(hits)
    }

    fn row(&self, index: usize) -> Option<&Row> {
        let end = self.rows.partition_point(|r| r.first <= index);
        self.rows.get(end.checked_sub(1)?)
    }

    fn highlights(&self, index: usize) -> Vec<DiffSpanHighlight> {
        // Bound the per-frame cost for extremely frequent matches. All matches
        // remain navigable and the active span is always in the painted window.
        let start = index
            .saturating_sub(HIGHLIGHT_LIMIT / 2)
            .min(self.count.saturating_sub(HIGHLIGHT_LIMIT));
        let end = start + HIGHLIGHT_LIMIT;
        let mut spans = Vec::new();
        let first_row = self
            .rows
            .partition_point(|r| r.first + r.spans.len() <= start);
        for row in &self.rows[first_row..] {
            if row.first >= end {
                break;
            }
            let from = start.saturating_sub(row.first);
            let to = (end - row.first).min(row.spans.len());
            let ranges = row.spans[from..to]
                .iter()
                .map(|r| r.start as usize..r.end as usize);
            let active = index.checked_sub(row.first + from);
            for (range, current) in paint_ranges(ranges, active) {
                let span = DiffSpanHighlight::new(row.position.clone(), range);
                spans.push(if current {
                    span.with_background(rgb(0xffc35b))
                        .with_foreground(rgb(0x241a08))
                        .with_underline()
                } else {
                    span
                });
            }
        }
        spans
    }
}

pub(in crate::workbench) struct Find {
    pub(super) open: bool,
    input: Entity<TextareaState>,
    pub(super) display: Display,
    hits: Matches,
    current: usize,
    pending: Option<Task<()>>,
    failed: bool,
}

impl Find {
    pub(in crate::workbench) fn composing(&self, cx: &App) -> bool {
        self.open && self.input.read(cx).is_composing()
    }

    fn new(display: Display, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| search_field::state(w, cx).placeholder("在差异中查找…"));
        cx.subscribe(&input, |s, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                s.search(true, cx);
            }
        })
        .detach();
        Self {
            open: false,
            input,
            display,
            hits: Matches::default(),
            current: 0,
            pending: None,
            failed: false,
        }
    }

    fn show(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            self.open = true;
            self.search(true, cx);
        }
        self.input.update(cx, |v, cx| {
            v.focus(w, cx);
            v.select_all(w, cx);
        });
        self.reveal(cx);
        cx.notify();
    }

    pub(super) fn hide(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        self.pending = None;
        self.hits = Matches::default();
        w.focus(&self.display.state.focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn search(&mut self, reveal: bool, cx: &mut Context<Self>) {
        // Dropping the foreground task cancels the delivery of a stale result,
        // including a query that raced with a Git refresh on the same tab.
        self.pending = None;
        self.hits = Matches::default();
        self.current = 0;
        self.failed = false;
        cx.notify();
        let query = self.input.read(cx).value();
        if !self.open || query.is_empty() {
            return;
        }
        let files = self.display.state.read(cx).files().to_vec();
        self.pending = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { Matches::collect(&files, &query) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.pending = None;
                match result {
                    Ok(hits) => s.hits = hits,
                    Err(_) => s.failed = true,
                }
                if reveal {
                    s.reveal(cx);
                }
                cx.notify();
            });
        }));
    }

    fn navigate(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.hits.count;
        if count == 0 {
            return;
        }
        self.current = (self.current + if forward { 1 } else { count - 1 }) % count;
        self.hits.painted.take();
        self.reveal(cx);
        cx.notify();
    }

    pub(super) fn reveal(&self, cx: &mut App) {
        if let Some(row) = self.hits.row(self.current) {
            self.display.reveal(row.position.clone(), cx);
        }
    }

    pub(super) fn highlights(&self) -> Option<&Highlights> {
        (self.hits.count > 0).then(|| {
            self.hits
                .painted
                .get_or_init(|| self.hits.highlights(self.current).into())
        })
    }

    #[cfg(test)]
    pub(in crate::workbench) fn result(&self) -> (usize, usize, Option<DiffLinePosition>) {
        (
            self.current,
            self.hits.count,
            self.hits.row(self.current).map(|row| row.position.clone()),
        )
    }
}

impl Render for Find {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.hits.count == 0;
        let label = if self.pending.is_some() {
            "查找中…".to_owned()
        } else if self.failed {
            "查询过长".to_owned()
        } else if self.input.read(cx).value().is_empty() {
            String::new()
        } else if empty {
            "无匹配".to_owned()
        } else {
            format!("{} / {}", self.current + 1, self.hits.count)
        };
        h_flex()
            .w_full()
            .flex_none()
            .gap_1()
            .py_1()
            .px_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(Icon::new(IconName::Search).small())
            .child(search_field::field(
                &self.input,
                "diff-query",
                "在差异中查找",
                cx.listener(|s, e: &Enter, _, cx| s.navigate(!e.shift, cx)),
            ))
            .child(
                div()
                    .px_1()
                    .text_color(cx.theme().muted_foreground)
                    .child(label),
            )
            .child(
                tool(
                    "diff-find-prev",
                    IconName::ChevronUp,
                    "上一个匹配 (Shift+Enter)",
                )
                .disabled(empty)
                .on_click(cx.listener(|s, _, _, cx| s.navigate(false, cx))),
            )
            .child(
                tool(
                    "diff-find-next",
                    IconName::ChevronDown,
                    "下一个匹配 (Enter)",
                )
                .disabled(empty)
                .on_click(cx.listener(|s, _, _, cx| s.navigate(true, cx))),
            )
            .child(
                tool("diff-find-close", IconName::X, "关闭查找 (Esc)")
                    .on_click(cx.listener(|s, _, w, cx| s.hide(w, cx))),
            )
    }
}

impl Review {
    pub(in crate::workbench) fn restore_find(&mut self, previous: &mut Self, cx: &mut App) {
        if let Some(display) = &self.display
            && let Some(find) = previous.find.take()
        {
            find.update(cx, |s, cx| {
                s.display = display.clone();
                // Reopening a commit result must not scroll away from its
                // changed line when the tab's own Ctrl+F job completes.
                if !matches!(self.source, Source::Commit(..) | Source::Stash { .. }) {
                    s.search(true, cx);
                } else if s.pending.is_some()
                    || previous.original.is_some()
                    || self.data.content != previous.data.content
                {
                    s.search(false, cx);
                }
            });
            self.find = Some(find);
        }
    }
}

impl Workbench {
    pub(in crate::workbench) fn open_diff_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.tabs.review_mut() else {
            return;
        };
        let Some(display) = &review.display else {
            return;
        };
        let find = review.find.get_or_insert_with(|| {
            let find = cx.new(|cx| Find::new(display.clone(), w, cx));
            cx.observe(&find, |_, _, cx| cx.notify()).detach();
            find
        });
        find.update(cx, |s, cx| s.show(w, cx));
        cx.notify();
    }

    pub(in crate::workbench) fn can_jump(&self, w: &Window, cx: &App) -> bool {
        if let Some(pair) = self.tabs.live(cx) {
            return pair.read(cx).summary().3 > 0
                && (w.context_stack().iter().any(|c| c.contains("RepowingFile"))
                    || self.change_focus.is_focused(w)
                    || self
                        .tabs
                        .review()
                        .and_then(|r| r.display.as_ref())
                        .is_some_and(|v| v.state.focus_handle(cx).contains_focused(w, cx)));
        }
        self.tabs.review().is_some_and(|review| {
            !review.changes.is_empty()
                && review.display.as_ref().is_some_and(|display| {
                    display.state.focus_handle(cx).contains_focused(w, cx)
                        || (matches!(review.source, Source::Changes(..))
                            && self.change_focus.is_focused(w))
                })
        })
    }

    pub(in crate::workbench) fn review_shortcuts(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.tabs.review() else {
            return;
        };
        if event.keystroke.key == "escape"
            && !self.popup.read(cx).is_open()
            && !self.refresh_required
            && !w.has_active_dialog(cx)
            && !self.terminal_focused(w, cx)
            && !self.change_focus.is_focused(w)
            && !self.directory_focus.is_focused(w)
            && !self.dir_filter.read(cx).focus_handle(cx).is_focused(w)
            && !self
                .selected
                .as_ref()
                .is_some_and(|d| d.input.read(cx).focus_handle(cx).is_focused(w))
            && let Some(find) = &review.find
            && find.read(cx).open
        {
            cx.stop_propagation();
            find.update(cx, |s, cx| s.hide(w, cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DiffFile, DiffSide, Matches};

    #[test]
    fn search_tracks_utf8_offsets_across_files_without_matching_headers() {
        let files = DiffFile::parse(concat!(
            "diff --git a/key b/key\n--- a/key\n+++ b/key\n@@ -1,2 +1,2 @@ key\n",
            " 😀KEY\n-旧Key\n+新key\n",
            "diff --git a/next b/next\n--- a/next\n+++ b/next\n@@ -1 +1 @@\n",
            "-old\n+key\n",
        ))
        .unwrap();
        let hits = Matches::collect(&files, "key").unwrap();
        let highlights = hits.highlights(2);
        assert_eq!(hits.count, 4);
        assert_eq!(highlights[0].span(), 4..7);
        assert_eq!(highlights[1].span(), 3..6);
        assert_eq!(highlights[1].position().side(), DiffSide::Original);
        assert_eq!(highlights[2].position().side(), DiffSide::Modified);
        assert_eq!(highlights[3].position().path().as_str(), "next");
        assert_eq!(Matches::collect(&files, "").unwrap().count, 0);
    }

    #[test]
    fn search_combines_only_touching_inactive_spans_on_the_same_line() {
        let files = DiffFile::parse(
            "--- a/f\n+++ b/f\n@@ -1 +1,2 @@\n-字字\n+字字字字字\t字😀字字\n+字字\n",
        )
        .unwrap();
        let hits = Matches::collect(&files, "字").unwrap();
        let spans = hits.highlights(4);
        assert_eq!(hits.count, 12);
        assert_eq!(
            spans.iter().map(|s| s.span()).collect::<Vec<_>>(),
            [0..6, 0..6, 6..9, 9..15, 16..19, 23..29, 0..6]
        );
        assert_eq!(spans[0].position().side(), DiffSide::Original);
        assert_eq!(spans[6].position().line(), 2);
        for (n, span) in spans.iter().enumerate() {
            assert_eq!(span.background().is_some(), n == 2);
        }
    }

    #[test]
    fn search_highlight_budget_for_separated_matches_counts_occurrences() {
        let patch = format!(
            "--- a/f\n+++ b/f\n@@ -1 +1 @@\n-abc\n+{}\n",
            "中 ".repeat(8200)
        );
        let hits = Matches::collect(&DiffFile::parse(&patch).unwrap(), "中").unwrap();
        assert_eq!(hits.count, 8200);
        for index in [0, 4100, 8199] {
            let spans = hits.highlights(index);
            assert_eq!(spans.len(), 4096);
            let active = spans.iter().find(|s| s.background().is_some()).unwrap();
            assert_eq!(active.span(), index * 4..index * 4 + 3);
        }
    }

    #[test]
    fn search_keeps_every_match_reachable_beyond_the_highlight_limit() {
        let patch = format!(
            "--- a/f\n+++ b/f\n@@ -1 +1 @@\n-{}\n+{}\n",
            "a".repeat(5000),
            "a".repeat(6000)
        );
        let hits = Matches::collect(&DiffFile::parse(&patch).unwrap(), "a").unwrap();
        assert_eq!(hits.count, 11000);
        for index in [0, 2500, 4999, 5000, 7700, 10999] {
            let spans = hits.highlights(index);
            assert!(spans.len() <= 3);
            assert_eq!(spans.iter().map(|s| s.span().len()).sum::<usize>(), 4096);
            let mut active = spans.iter().filter(|span| span.background().is_some());
            let current = active.next().unwrap();
            assert!(active.next().is_none());
            let row = hits.row(index).unwrap();
            assert_eq!(current.position(), &row.position);
            let offset = index - row.first;
            assert_eq!(current.span(), offset..offset + 1);
        }
    }
}
