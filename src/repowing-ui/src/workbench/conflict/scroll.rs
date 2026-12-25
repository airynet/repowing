use super::*;
use gpui_kit::base::input::RopeExt;

const RESULT: usize = 3;

#[derive(Default)]
struct Offset {
    observed: f64,
    requested: Option<f64>,
    height: Pixels,
}

#[derive(Default)]
pub(super) struct Sync {
    pub(super) paused: bool,
    offsets: [Offset; 4],
}

fn extent(editor: &EditorState) -> f64 {
    let viewport = f64::from(f32::from(editor.input_bounds().size.height));
    (editor.content_height_f64() - viewport).max(0.)
}

fn fraction(editor: &EditorState) -> Option<f64> {
    let max = extent(editor);
    (max > 0.).then(|| (-editor.scroll_y_f64() / max).clamp(0., 1.))
}

impl Merge {
    fn pane(&self, index: usize) -> &Entity<EditorState> {
        self.sources.get(index).unwrap_or(&self.editor)
    }

    fn linked(&self, index: usize) -> bool {
        match index {
            1 => self.show_base,
            // The result is always the whole document. Scrolling filtered rows
            // should not jump the result to a different conflict.
            RESULT => self.full && !self.deleted,
            _ => true,
        }
    }

    pub(super) fn track_scroll(&self, cx: &mut Context<Workbench>) {
        for index in 0..=RESULT {
            cx.observe(self.pane(index), move |s, pane, cx| {
                if let Some(merge) = &mut s.conflict
                    && *merge.pane(index) == pane
                {
                    let editor = pane.read(cx);
                    let height = editor.input_bounds().size.height;
                    let offset = &mut merge.scroll.offsets[index];
                    if index != RESULT
                        && (offset.height != height || offset.observed != editor.scroll_y_f64())
                    {
                        offset.height = height;
                        cx.notify();
                    }
                    merge.scrolled(index, cx);
                }
            })
            .detach();
        }
    }

    fn scrolled(&mut self, index: usize, cx: &mut App) {
        let y = self.pane(index).read(cx).scroll_y_f64();
        let offset = &mut self.scroll.offsets[index];
        // GPUI notifies immediately, then applies the requested offset during
        // layout. Don't relay the first notification or the rounded echo.
        if (offset.observed - y).abs() < 0.5 {
            return;
        }
        offset.observed = y;
        if offset
            .requested
            .take()
            .is_some_and(|target| (target - y).abs() < 1.)
            || self.scroll.paused
            || !self.linked(index)
        {
            return;
        }
        if let Some(progress) = fraction(self.pane(index).read(cx)) {
            self.follow(progress, Some(index), cx);
        }
    }

    fn follow(&mut self, progress: f64, origin: Option<usize>, cx: &mut App) {
        for index in 0..=RESULT {
            if !self.linked(index) || Some(index) == origin {
                continue;
            }
            self.position(index, -progress * extent(self.pane(index).read(cx)), cx);
        }
    }

    fn position(&mut self, index: usize, target: f64, cx: &mut App) {
        let y = self.pane(index).read(cx).scroll_y_f64();
        let offset = &mut self.scroll.offsets[index];
        offset.observed = y;
        if (y - target).abs() >= 0.5 {
            offset.requested = Some(target);
            self.pane(index)
                .update(cx, |v, cx| v.set_scroll_y_f64(target, cx));
        }
    }

    pub(super) fn reveal_conflict(&self, w: &Window, cx: &Context<Workbench>) {
        self.after_layout(w, cx, |merge, cx| {
            let Some(block) = merge.draft.blocks.get(merge.current) else {
                return;
            };
            let centered = |editor: &EditorState, row: usize| {
                let height = f64::from(f32::from(editor.line_height()?));
                let viewport = f64::from(f32::from(editor.input_bounds().size.height));
                Some((viewport * 0.5 - height * (row as f64 + 0.5)).clamp(-extent(editor), 0.))
            };
            let editor = merge.editor.read(cx);
            let row = editor.text().offset_to_point(block.range.start).row;
            if let Some(y) = centered(editor, row) {
                merge.position(RESULT, y, cx);
            }
            let row = merge.source_rows[merge.current].start;
            for index in 0..RESULT {
                if merge.linked(index)
                    && let Some(y) = centered(merge.pane(index).read(cx), row)
                {
                    merge.position(index, y, cx);
                }
            }
        });
    }

    fn progress_from_view(&self, cx: &App) -> Option<f64> {
        [RESULT, 0, 2, 1]
            .into_iter()
            .filter(|&i| self.linked(i))
            .find_map(|i| fraction(self.pane(i).read(cx)))
    }

    #[cfg(test)]
    pub(in crate::workbench) fn scroll_fractions(&self, cx: &App) -> [Option<f64>; 4] {
        std::array::from_fn(|i| fraction(self.pane(i).read(cx)))
    }
    fn after_layout(
        &self,
        w: &Window,
        cx: &Context<Workbench>,
        action: impl FnOnce(&mut Merge, &mut App) + 'static,
    ) {
        let editor = self.editor.entity_id();
        let current = self.current;
        let view = cx.weak_entity();
        // The first callback runs before the new layout. Read the measured
        // heights in the following frame, after all editors have been placed.
        w.on_next_frame(move |w, _| {
            w.on_next_frame(move |_, cx| {
                let _ = view.update(cx, |s, cx| {
                    if let Some(merge) = &mut s.conflict
                        && merge.editor.entity_id() == editor
                        && merge.current == current
                    {
                        action(merge, cx);
                    }
                });
            })
        });
    }
}

impl Workbench {
    pub(super) fn reflow_merge(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(merge) = &self.conflict else { return };
        if merge.scroll.paused {
            return;
        }
        let progress = merge.progress_from_view(cx);
        merge.after_layout(w, cx, move |merge, cx| {
            if !merge.scroll.paused
                && let Some(progress) = progress.or_else(|| merge.progress_from_view(cx))
            {
                merge.follow(progress, None, cx);
            }
        });
    }
}
