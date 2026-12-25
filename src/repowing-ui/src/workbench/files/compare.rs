pub(in crate::workbench) mod alignment;
mod removed;
pub(super) mod snapshot;

use super::*;
use alignment::{Alignment, Block, Marks};
use gpui_kit::{
    base::{
        ElementExt as _,
        input::{LineDecorationCollection, RopeExt},
    },
    component::{Size as InputSize, input::Editor},
};
use review::Source;
use std::{rc::Rc, time::Duration};

struct Reference {
    label: &'static str,
    text: String,
    modified_is_disk: bool,
}

fn normalize(text: &str) -> String {
    text.strip_prefix('\u{feff}')
        .unwrap_or(text)
        .replace("\r\n", "\n")
}

// A complete single-file patch has one hunk including all context lines.
pub(super) fn patch_sides(patch: &str) -> Option<[String; 2]> {
    let mut old = String::new();
    let mut new = String::new();
    let mut in_hunk = false;
    let mut previous = None;
    for line in patch.split_inclusive('\n') {
        if line.starts_with("@@ ") {
            if in_hunk {
                return None;
            }
            in_hunk = true;
            continue;
        }
        if !in_hunk {
            continue;
        }
        let sign = *line.as_bytes().first()?;
        match sign {
            b'+' => new.push_str(&line[1..]),
            b'-' => old.push_str(&line[1..]),
            b' ' => {
                old.push_str(&line[1..]);
                new.push_str(&line[1..]);
            }
            b'\\' => {
                let sign = previous?;
                if sign != b'+' && old.ends_with('\n') {
                    old.pop();
                }
                if sign != b'-' && new.ends_with('\n') {
                    new.pop();
                }
            }
            _ => return None,
        }
        previous = Some(sign);
    }
    in_hunk.then_some([old, new])
}

// Never reconstruct an editable buffer from a diff: attributes, EOL conversion
// and a partial index can make the right side differ from the worktree.
fn reference(patch: &str, disk: &str, source: &Source) -> Option<Reference> {
    let [old, new] = patch_sides(patch)?;
    let new = normalize(&new);
    let modified_is_disk = new == normalize(disk);
    let (label, text) = match source {
        Source::Changes(true, _) if !modified_is_disk => ("暂存区", new),
        Source::Changes(false, _) if modified_is_disk => ("暂存区", normalize(&old)),
        Source::Head | Source::Changes(true, _) if modified_is_disk => ("HEAD", normalize(&old)),
        _ => return None,
    };
    Some(Reference {
        label,
        text,
        modified_is_disk,
    })
}

pub(in crate::workbench) fn matches_saved_patch(patch: &str, disk: &str, baseline: &str) -> bool {
    reference(patch, disk, &Source::Changes(false, None)).is_some_and(|r| r.text == baseline)
}

impl Tabs {
    pub(in crate::workbench) fn draft_save(&self, cx: &App) -> Option<(String, String, String)> {
        let tab = self.current().filter(|t| t.dirty)?;
        let baseline = tab
            .comparison
            .as_ref()?
            .read(cx)
            .left
            .read(cx)
            .value()
            .to_string();
        Some((
            tab.original.clone(),
            tab.disk_text(&tab.editor.read(cx).value()),
            baseline,
        ))
    }

    pub(in crate::workbench) fn mark_saved(&mut self, text: String, cx: &App) {
        if let Some(tab) = self.current_mut() {
            tab.original = text;
            tab.dirty = tab.disk_text(&tab.editor.read(cx).value()) != tab.original;
        }
    }

    pub(in crate::workbench) fn search_draft(&self, cx: &mut App) -> bool {
        if let Some(tab) = self.current().filter(|t| t.dirty && t.comparison.is_some()) {
            tab.editor.update(cx, |e, cx| e.open_search(false, cx));
            return true;
        }
        false
    }

    pub(in crate::workbench) fn keep_draft_visible(&mut self) {
        if let Some(tab) = self.current_mut()
            && tab.dirty
            && tab.comparison.is_none()
            && matches!(tab.mode, Mode::Review(_))
        {
            tab.mode = Mode::Text;
            tab.version = reload::digest(tab.original.as_bytes());
            tab.declined = None;
        }
    }

    // Other tabs may still show their Git snapshot. Keep a single writable
    // draft per file, even when annotations and both diffs are open.
    pub(in crate::workbench) fn draft_elsewhere(&self) -> bool {
        self.current()
            .is_some_and(|t| !t.dirty && self.draft_index(&t.path).is_some())
    }

    pub(in crate::workbench) fn live(&self, cx: &App) -> Option<Entity<Comparison>> {
        let r = self.review()?;
        (!r.projected(cx) && !self.draft_elsewhere())
            .then(|| self.current()?.comparison.clone())
            .flatten()
    }
}

impl Workbench {
    // The document stays in the review tab. In particular, never replace an
    // existing dirty editor with the index version or a refreshed disk copy.
    pub(in crate::workbench) fn attach_comparison(
        &mut self,
        explicit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.current_mut() else {
            return;
        };
        if tab.comparison.is_some() {
            return;
        }
        let Mode::Review(review) = &tab.mode else {
            return;
        };
        if !review.can_edit() {
            return;
        }
        let Some(disk) = review.data.worktree.as_deref() else {
            return;
        };
        let before = if review.data.content.is_empty() {
            Reference {
                label: "HEAD",
                text: normalize(disk),
                modified_is_disk: true,
            }
        } else if let Some(before) = reference(&review.data.content, disk, &review.source) {
            before
        } else {
            return;
        };
        // A partial index and the file are different documents. Show the real
        // staged patch first. Clicking its modified side edits the disk version.
        if !before.modified_is_disk && !explicit && !tab.dirty {
            return;
        }
        if !tab.dirty && tab.original != disk {
            tab.original = disk.to_owned();
            let text = disk.strip_prefix('\u{feff}').unwrap_or(disk);
            let text = if crlf(disk) {
                text.replace("\r\n", "\n")
            } else {
                text.to_owned()
            };
            tab.editor.update(cx, |v, cx| v.set_value(text, w, cx));
        }
        let right = tab.editor.clone();
        let unified = self.prefs.unified;
        let wrap = unified && !self.prefs.disable_unified_wrap;
        let git_blocks = if !tab.dirty && before.modified_is_disk {
            review.blocks()
        } else {
            None
        };
        let pair = cx.new(|cx| {
            Comparison::new(
                &tab.path,
                right,
                before.label,
                before.text,
                review.source.clone(),
                w,
                cx,
            )
        });
        pair.update(cx, |p, cx| {
            p.unified = unified;
            p.wrap = wrap;
            p.right
                .update(cx, |state, cx| state.set_soft_wrap(wrap, w, cx));
            p.git_blocks = git_blocks;
            p.align(false, cx);
        });
        cx.observe(&pair, |_, _, cx| cx.notify()).detach();
        tab.comparison = Some(pair);
    }

    pub(in crate::workbench) fn sync_compare_layout(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let unified = self.prefs.unified;
        let wrap = unified && !self.prefs.disable_unified_wrap;
        for tab in &self.tabs.items {
            if let Some(pair) = &tab.comparison {
                pair.update(cx, |p, cx| {
                    p.right
                        .update(cx, |state, cx| state.set_soft_wrap(wrap, w, cx));
                    if p.unified != unified || p.wrap != wrap {
                        p.unified = unified;
                        p.wrap = wrap;
                        if !unified {
                            p.ignore = false;
                            // The original pane was hidden while the user scrolled.
                            p.mirror_x(1, p.right.read(cx).scroll_offset().x, cx);
                            p.scroll_to(p.right.read(cx).scroll_y_f64(), cx);
                        }
                        p.align(false, cx);
                    }
                });
            }
        }
    }

    pub(in crate::workbench) fn live_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pair = self.tabs.live(cx)?;
        let copy = self.tabs.busy_editor.as_ref().map(|(_, e)| e);
        let owner = cx.weak_entity();
        let tab = self.tabs.current()?;
        Some(pair.read(cx).panel(&pair, owner, copy, tab.dirty, cx))
    }

    pub(in crate::workbench) fn ignoring_whitespace(&self, r: &review::Review, cx: &App) -> bool {
        r.filtered() || self.tabs.live(cx).is_some_and(|p| p.read(cx).ignore)
    }

    pub(in crate::workbench) fn toggle_draft_whitespace(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(pair) = self.tabs.live(cx)
            && (self.tabs.current().unwrap().dirty || pair.read(cx).ignore)
        {
            pair.update(cx, |p, cx| {
                p.ignore = !p.ignore;
                p.align(false, cx);
            });
            true
        } else {
            false
        }
    }

    pub(in crate::workbench) fn focus_review_line(
        &mut self,
        line: usize,
        offset: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        if let Some(draft) = self
            .tabs
            .current()
            .and_then(|t| self.tabs.draft_index(&t.path))
        {
            self.tabs.active = Some(draft);
            self.tabs.reveal();
        }
        if let Some(review) = self.tabs.review_mut() {
            review.resume_editing(w, cx);
        }
        self.attach_comparison(true, w, cx);
        if let Some(tab) = self
            .tabs
            .current()
            .filter(|t| t.dirty || t.comparison.is_some())
        {
            let editor = tab.editor.clone();
            editor.update(cx, |v, cx| {
                let row = line
                    .saturating_sub(1)
                    .min(v.text().lines_len().saturating_sub(1));
                let start = v.text().line_start_offset(row);
                let end = v.text().line_end_offset(row);
                let at = v
                    .value()
                    .floor_char_boundary(start.saturating_add(offset).min(end));
                v.set_selected_range(at..at, cx);
                v.focus(w, cx);
            });
        }
        cx.notify();
    }
}

impl Tab {
    #[cfg(test)]
    pub(in crate::workbench) fn compare_x(&self, cx: &App) -> [Pixels; 2] {
        let pair = self.comparison.as_ref().unwrap().read(cx);
        [&pair.left, &pair.right].map(|e| e.read(cx).scroll_offset().x)
    }

    #[cfg(test)]
    pub(in crate::workbench) fn compare_info(
        &self,
        cx: &App,
    ) -> (String, (usize, usize), [f64; 2]) {
        let pair = self.comparison.as_ref().unwrap().read(cx);
        (
            pair.left.read(cx).value().to_string(),
            pair.layout.counts,
            [
                pair.left.read(cx).scroll_y_f64(),
                pair.right.read(cx).scroll_y_f64(),
            ],
        )
    }
}

pub(in crate::workbench) struct Comparison {
    pub(super) prefer_cjk: bool,
    source: Source,
    label: &'static str,
    left: Entity<EditorState>,
    right: Entity<EditorState>,
    decorations: [LineDecorationCollection; 2],
    pending: Option<Task<()>>,
    layout: Alignment,
    git_blocks: Option<Vec<Block>>,
    scroll_y: [f64; 2],
    scroll_x: [Pixels; 2],
    mirrored_x: Option<usize>,
    unified: bool,
    wrap: bool,
    removed: removed::Rows,
    ignore: bool,
    current: usize,
    hover: Option<usize>,
    pending_reveal: Option<Reveal>,
}

enum Reveal {
    Change,
    Line { side: usize, line: usize },
}

fn readonly_editor(
    path: &str,
    text: String,
    searchable: bool,
    w: &mut Window,
    cx: &mut App,
) -> Entity<EditorState> {
    cx.new(|cx| {
        EditorState::new(w, cx)
            .language(language(path))
            .line_number(true)
            .searchable(searchable)
            .replaceable(false)
            .soft_wrap(false)
            .folding(false)
            .default_value(text)
    })
}

impl Comparison {
    fn new(
        path: &str,
        right: Entity<EditorState>,
        label: &'static str,
        text: String,
        source: Source,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let prefer_cjk = long_lines::needs_cjk_font(&text);
        let left = readonly_editor(path, text, source.mutable(), w, cx);
        right.update(cx, |v, cx| {
            v.set_folding(false, w, cx);
            v.set_active_line_only_when_focused(true, w, cx);
        });
        let decorations = [&left, &right].map(|editor| {
            editor.update(cx, |v, cx| {
                v.create_line_decorations_collection(Rc::new(Marks::default()), cx)
            })
        });
        cx.on_release(|pair, cx| {
            for collection in &pair.decorations {
                collection.dispose(cx);
            }
        })
        .detach();
        for (index, editor) in [&left, &right].into_iter().enumerate() {
            cx.observe(editor, move |s, _, cx| s.sync_scroll(index, cx))
                .detach();
        }
        if source.mutable() {
            cx.subscribe(&right, |s, _, _: &InputEditsEvent, cx| {
                s.git_blocks = None;
                s.align(true, cx)
            })
            .detach();
        }
        Self {
            prefer_cjk,
            pending_reveal: source.mutable().then_some(Reveal::Change),
            source,
            label,
            left,
            right,
            decorations,
            pending: None,
            layout: Alignment::default(),
            git_blocks: None,
            unified: false,
            wrap: false,
            removed: removed::Rows::default(),
            ignore: false,
            hover: None,
            current: 0,
            scroll_y: [0., 0.],
            scroll_x: [px(0.); 2],
            mirrored_x: None,
        }
    }

    pub(in crate::workbench) fn summary(&self) -> (usize, usize, usize, usize) {
        (
            self.layout.counts.1,
            self.layout.counts.0,
            self.current,
            self.layout.blocks.len(),
        )
    }

    fn mirror_x(&mut self, index: usize, x: Pixels, cx: &mut Context<Self>) {
        let peer = 1 - index;
        let editor = [&self.left, &self.right][peer];
        self.scroll_x[index] = x;
        if self.mirrored_x != Some(peer) && editor.read(cx).scroll_offset().x == x {
            return;
        }
        self.mirrored_x = Some(peer);
        editor.update(cx, |editor, cx| {
            // The only horizontal setter also queues a vertical offset.
            // Preserve the precise value after applying any simultaneous Y delta.
            let y = editor.scroll_y_f64();
            editor.set_scroll_offset(point(x, px(y as f32)), cx);
            editor.set_scroll_y_f64(y, cx);
        });
    }

    fn sync_scroll(&mut self, index: usize, cx: &mut Context<Self>) {
        if index == 1 && self.unified && self.pending.is_none() && self.wrap_removed(cx) {
            let marks = Rc::new(self.layout.sides[1].clone());
            self.right
                .update(cx, |v, cx| v.set_spacer_provider(Some(marks), cx));
            self.highlight(None, cx);
        }
        let editors = [&self.left, &self.right];
        let source = editors[index].read(cx);
        let x = source.scroll_offset().x;
        let y = source.scroll_y_f64();
        let moved_y = self.scroll_y[index] != y;
        self.scroll_y[index] = y;
        if self.unified {
            cx.notify();
        } else if moved_y {
            // set_scroll_y_f64 is deferred until layout. Mirroring with it
            // lets an older frame overwrite a newer wheel event in reverse.
            // Apply the delta now and remember the actual (clamped) offset
            // so the peer's notification cannot start another scroll.
            let peer = 1 - index;
            let delta = y - editors[peer].read(cx).scroll_y_f64();
            if delta != 0.0 {
                self.scroll_y[peer] = editors[peer].update(cx, |v, cx| {
                    v.scroll_by_y_f64(delta, cx);
                    if self.mirrored_x == Some(peer) {
                        v.set_scroll_y_f64(v.scroll_y_f64(), cx);
                    }
                    v.scroll_y_f64()
                });
            }
        }
        if !self.unified && self.scroll_x[index] != x {
            self.mirror_x(index, x, cx);
        }
        if moved_y {
            self.highlight(None, cx);
        }
    }

    fn align(&mut self, debounce: bool, cx: &mut Context<Self>) {
        let git_blocks = self.git_blocks.clone();
        let left = self.left.read(cx).text().clone();
        let right = self.right.read(cx).text().clone();
        let (unified, ignore) = (self.unified, self.ignore);
        self.highlight(None, cx);
        self.pending = Some(cx.spawn(async move |this, cx| {
            if debounce {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
            let layout = cx
                .background_executor()
                .spawn(async move {
                    let (a, b) = (left.to_string(), right.to_string());
                    let blocks = git_blocks.unwrap_or_else(|| Alignment::changes(&a, &b));
                    Alignment::layout([&a, &b], blocks, unified, ignore)
                })
                .await;
            let _ = this.update(cx, |p, cx| {
                p.pending = None;
                p.apply_layout(layout, cx);
            });
        }));
        cx.notify();
    }

    fn apply_layout(&mut self, layout: Alignment, cx: &mut Context<Self>) {
        self.current = self.current.min(layout.blocks.len().saturating_sub(1));
        self.layout = layout;
        self.removed = removed::Rows::default();
        self.wrap_removed(cx);
        for ((editor, collection), marks) in [&self.left, &self.right]
            .into_iter()
            .zip(&self.decorations)
            .zip(&self.layout.sides)
        {
            let marks = Rc::new(marks.clone());
            collection.set_provider(marks.clone(), cx);
            editor.update(cx, |v, cx| v.set_spacer_provider(Some(marks), cx));
        }
        self.reveal_pending(cx);
        cx.notify();
    }

    pub(in crate::workbench) fn jump(&mut self, forward: bool, cx: &mut Context<Self>) {
        let len = self.layout.blocks.len();
        if len == 0 {
            return;
        }
        self.current = (self.current + if forward { 1 } else { len - 1 }) % len;
        self.pending_reveal = Some(Reveal::Change);
        self.reveal_pending(cx);
        cx.notify();
    }

    pub(in crate::workbench) fn undo_block(
        &mut self,
        block: &Block,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending.is_some() || !self.layout.blocks.contains(block) {
            return;
        }
        let old = self.left.read(cx).text().clone();
        let replacement = old
            .slice(old.line_start_offset(block[0].start)..old.line_start_offset(block[0].end))
            .to_string();
        self.right.update(cx, |e, cx| {
            let range = e.text().line_start_offset(block[1].start)
                ..e.text().line_start_offset(block[1].end);
            e.set_selected_range(range, cx);
            e.replace(replacement, w, cx);
            e.focus(w, cx);
        });
    }

    fn reveal_pending(&mut self, cx: &mut App) {
        // A Git comparison or a search result can arrive before the first layout.
        if self.pending.is_some() || self.pending_reveal.is_none() {
            return;
        }
        let Some(height) = self.right.read(cx).line_height() else {
            return;
        };
        let row = match self.pending_reveal.take() {
            Some(Reveal::Line { side, line }) => {
                Self::display_row([&self.left, &self.right][side].read(cx), line)
            }
            Some(Reveal::Change) => {
                let Some(block) = self.layout.blocks.get(self.current) else {
                    return;
                };
                self.block_start(block, self.right.read(cx))
            }
            None => return,
        };
        let y = -(row.saturating_sub(3) as f64) * f64::from(f32::from(height));
        self.scroll_to(y, cx);
    }

    // Navigation and mode changes target the same layout pass on both sides.
    fn scroll_to(&self, y: f64, cx: &mut App) {
        self.right.update(cx, |v, cx| v.set_scroll_y_f64(y, cx));
        if !self.unified {
            self.left.update(cx, |v, cx| v.set_scroll_y_f64(y, cx));
        }
    }

    fn highlight(&mut self, hover: Option<usize>, cx: &mut Context<Self>) {
        if hover == self.hover {
            return;
        }
        self.hover = hover;
        for (i, collection) in self.decorations.iter().enumerate() {
            let mut marks = self.layout.sides[i].clone();
            marks.focus = hover.map(|index| self.layout.blocks[index][i].clone());
            collection.set_provider(Rc::new(marks), cx);
        }
        cx.notify();
    }

    fn display_row(editor: &EditorState, line: usize) -> usize {
        let map = editor.display_map();
        if line >= editor.text().lines_len() {
            map.display_row_count()
        } else {
            map.buffer_line_to_display_row(line)
        }
    }

    // Both panes have the same display rows. Include the blank part of the
    // shorter side so a deletion can be followed across to its actions.
    fn block_start(&self, block: &Block, editor: &EditorState) -> usize {
        if self.unified {
            self.removed_rows(block, editor).start
        } else {
            let [old, new] = block;
            Self::display_row(editor, new.end).saturating_sub(old.len().max(new.len()))
        }
    }

    fn hit(&self, point: Point<Pixels>, cx: &App) -> Option<usize> {
        if self.pending.is_some() {
            return None;
        }
        let editor = self.right.read(cx);
        let bounds = editor.input_bounds();
        if point.y < bounds.top() || point.y >= bounds.bottom() {
            return None;
        }
        let height = editor.line_height()?;
        let row =
            ((point.y - bounds.origin.y - editor.scroll_offset().y) / height).floor() as usize;
        let blocks = &self.layout.blocks;
        let index = blocks.partition_point(|b| Self::display_row(editor, b[1].end) <= row);
        (row >= self.block_start(blocks.get(index)?, editor)).then_some(index)
    }

    fn removed_rows(&self, block: &Block, editor: &EditorState) -> std::ops::Range<usize> {
        let line = block[1].start;
        let end = Self::display_row(editor, line);
        end.saturating_sub(self.removed.height(line, block[0].len()))..end
    }

    fn deletions(&self, cx: &App) -> Vec<AnyElement> {
        let right = self.right.read(cx);
        let left = self.left.read(cx);
        let Some(height) = right.line_height() else {
            return Vec::new();
        };
        let offset = right.scroll_offset();
        let first = (-offset.y / height).floor() as usize;
        let last = first + (right.input_bounds().size.height / height).ceil() as usize + 1;
        let mut rows = Vec::new();
        let start = self
            .layout
            .blocks
            .partition_point(|b| self.removed_rows(b, right).end <= first);
        for (i, b) in self.layout.blocks.iter().enumerate().skip(start) {
            let range = self.removed_rows(b, right);
            if range.start >= last {
                break;
            }
            for row in range.start.max(first)..range.end.min(last) {
                let n = row - range.start;
                let (line, first_row, text) =
                    self.removed.row(b[1].start, n).unwrap_or_else(|| {
                        let line = b[0].start + n;
                        (
                            line,
                            true,
                            left.text()
                                .slice_line(line)
                                .to_string()
                                .replace('\t', "    "),
                        )
                    });
                let active = self.hover == Some(i);
                rows.push(
                    h_flex()
                        .id(if first_row {
                            ("deleted-line", line)
                        } else {
                            ("deleted-continuation", row)
                        })
                        .test_support()
                        .absolute()
                        .left_0()
                        .w_full()
                        .top(InputSize::Small.input_py() + offset.y + height * row as f32)
                        .h(height)
                        .line_height(height)
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(cx.theme().mono_font_size)
                        .font_family(cx.theme().mono_font_family.clone())
                        .bg(if active {
                            rgba(0xdf464673)
                        } else {
                            rgba(0xdf464636)
                        })
                        .child(
                            div()
                                .flex_none()
                                .w(right.line_number_width()
                                    + InputSize::Small.input_px().min(px(6.)))
                                .text_right()
                                .pr_1()
                                .text_color(cx.theme().danger)
                                .when(first_row, |d| d.child(format!("{} −", line + 1))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .child(div().relative().left(offset.x).child(text)),
                        )
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .into_any_element(),
                );
            }
        }
        rows
    }

    fn panel(
        &self,
        pair: &Entity<Self>,
        owner: WeakEntity<Workbench>,
        copy: Option<&Entity<EditorState>>,
        dirty: bool,
        cx: &App,
    ) -> AnyElement {
        let snapshot = !self.source.mutable();
        let staged = matches!(self.source, Source::Changes(true, None)) && self.label == "HEAD";
        let actions = copy.is_none()
            && (matches!(self.source, Source::Changes(false, None)) || (staged && !dirty));
        let handle = pair.downgrade();
        let leave = handle.clone();
        let mut row = h_flex()
            .size_full()
            .id("compare-editors")
            .test_support()
            .when(!snapshot, |row| row.key_context("RepowingFile"))
            .when(actions, |row| {
                row.on_mouse_move(move |event, _, cx| {
                    let _ = handle.update(cx, |pair, cx| {
                        let hit = pair.hit(event.position, cx);
                        pair.highlight(hit, cx);
                    });
                })
                .on_hover(move |over, _, cx| {
                    if !over {
                        let _ = leave.update(cx, |p, cx| p.highlight(None, cx));
                    }
                })
            });
        let ids = if snapshot {
            ["snapshot-original", "snapshot-modified"]
        } else {
            ["reference-editor", "file-editor"]
        };
        let labels = [self.label, if snapshot { "变更后" } else { "工作区" }];
        for (side, editor) in [&self.left, copy.unwrap_or(&self.right)]
            .into_iter()
            .enumerate()
        {
            if side == 0 && self.unified {
                continue;
            }
            let history = side == 1 && !self.unified && copy.is_none();
            let mut pane = div()
                .id(ids[side])
                .test_support()
                .relative()
                .overflow_hidden()
                .flex_1()
                .min_w_0()
                .h_full()
                .when(side == 0, |d| {
                    d.border_r_1().border_color(cx.theme().border)
                })
                .child(
                    Editor::new(editor)
                        .when(history, |e| e.gutter_style(line_history::gutter()))
                        .aria_label(labels[side])
                        .small()
                        .appearance(false)
                        .readonly(snapshot || side == 0 || copy.is_some())
                        .h(relative(1.)),
                )
                .when(history, |p| {
                    p.child(line_history::editor_marker(owner.clone(), editor, true))
                })
                .when(self.unified && copy.is_none(), |p| {
                    p.children(self.deletions(cx))
                });
            if side == 1
                && actions
                && let Some(index) = self.hover
            {
                let state = editor.read(cx);
                let height = state.line_height().unwrap_or(px(20.));
                let block = &self.layout.blocks[index];
                let display_row = self.block_start(block, state);
                let top = InputSize::Small.input_py()
                    + state.scroll_offset().y
                    + height * display_row as f32;
                pane = pane.child(review::block_buttons(
                    owner.clone(),
                    staged,
                    block.clone(),
                    top,
                ));
            }
            row = row.child(pane);
        }
        let handle = pair.downgrade();
        row.on_prepaint(move |_, _, cx| {
            // set_scroll_offset is deferred. Remember the peer's actual
            // position after layout so a shorter line cannot pull us back.
            let _ = handle.update(cx, |pair, cx| {
                // The first layout after a mode switch may not emit a scroll event.
                pair.reveal_pending(cx);
                if let Some(peer) = pair.mirrored_x.take() {
                    pair.scroll_x[peer] =
                        [&pair.left, &pair.right][peer].read(cx).scroll_offset().x;
                }
            });
        })
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Source, reference};

    #[test]
    fn reference_handles_bom_crlf_partial_staging_and_missing_newlines() {
        let patch = concat!(
            "--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n \u{feff}same\r\n",
            "-old\n\\ No newline at end of file\n+index\n\\ No newline at end of file\n"
        );
        let disk = "\u{feff}same\r\nindex";
        let work = Source::Changes(false, None);
        let staged = Source::Changes(true, None);
        let before = reference(patch, disk, &work).unwrap();
        assert_eq!(
            (before.label, before.text.as_str()),
            ("暂存区", "same\nold")
        );
        let before = reference(patch, disk, &staged).unwrap();
        assert_eq!((before.label, before.text.as_str()), ("HEAD", "same\nold"));
        let before = reference(patch, "other", &staged).unwrap();
        assert!(!before.modified_is_disk);
        assert!(reference("", "other", &staged).is_none());
        assert_eq!(
            (before.label, before.text.as_str()),
            ("暂存区", "same\nindex")
        );
        assert!(reference(patch, "other", &work).is_none());
        assert!(reference(patch, "other", &Source::Head).is_none());
        assert!(reference(&patch.repeat(2), disk, &Source::Head).is_none());
        assert!(reference("old mode 100755\nnew mode 100644\n", disk, &Source::Head).is_none());
    }
}
