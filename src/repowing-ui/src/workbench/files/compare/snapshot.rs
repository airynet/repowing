use super::*;
use gpui_kit::{
    base::input::{TextDecoration, TextDecorationCollection},
    component::diff::{DiffLinePosition, DiffSide, DiffSpanHighlight},
};
use std::sync::Arc;

// Both buffers belong to the Git revision. Keep them separate from the
// tab's writable editor, even when a draft is open for the same path.
pub(in crate::workbench) struct Snapshot {
    pair: Entity<Comparison>,
    find: [TextDecorationCollection; 2],
    commit: [TextDecorationCollection; 2],
}

impl Snapshot {
    pub(in crate::workbench) fn new(
        path: &str,
        patch: &str,
        blocks: Vec<Block>,
        source: Source,
        target: Option<&DiffLinePosition>,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<Self>> {
        // Retain a BOM in the read-only buffers: search spans use byte
        // offsets in the original Git line, including its leading bytes.
        let [old, new] = patch_sides(patch)?.map(|s| s.replace("\r\n", "\n"));
        let mut layout = Alignment::layout([&old, &new], blocks, false, false);
        if let Some(pos) = target {
            layout.sides[usize::from(pos.side() == DiffSide::Modified)].target =
                Some(pos.line() - 1);
        }
        let right = readonly_editor(path, new, false, w, cx);
        let pair = cx.new(|cx| {
            let mut pair = Comparison::new(path, right, "变更前", old, source, w, cx);
            pair.apply_layout(layout, cx);
            pair
        });
        let editors = {
            let pair = pair.read(cx);
            [pair.left.clone(), pair.right.clone()]
        };
        let mut layer = || {
            editors.each_ref().map(|editor| {
                editor.update(cx, |e, cx| e.create_decorations_collection(Vec::new(), cx))
            })
        };
        // The first collection takes precedence when the queries overlap.
        Some(Arc::new(Self {
            pair,
            find: layer(),
            commit: layer(),
        }))
    }

    pub(in crate::workbench) fn panel(&self, owner: WeakEntity<Workbench>, cx: &App) -> AnyElement {
        self.pair.read(cx).panel(&self.pair, owner, None, false, cx)
    }

    pub(in crate::workbench) fn editors<'a>(&self, cx: &'a App) -> [&'a EditorState; 2] {
        let pair = self.pair.read(cx);
        [&pair.left, &pair.right].map(|editor| editor.read(cx))
    }

    pub(in crate::workbench) fn navigate_history_line(
        &self,
        key: &str,
        w: &Window,
        cx: &mut App,
    ) -> bool {
        let right = self.pair.read(cx).right.clone();
        let editor = right.read(cx);
        if !editor.has_selection_focus(w, cx) || editor.text().len() == 0 {
            return false;
        }
        let text = editor.text();
        let current = text.offset_to_point(editor.cursor()).row;
        // The blank editor row after the final newline isn't a Git line.
        let last = text.offset_to_point(text.len() - 1).row;
        let row = match key {
            "home" => 0,
            "end" => last,
            "up" => current.saturating_sub(1),
            "down" => (current + 1).min(last),
            _ => return false,
        };
        let offset = text.line_start_offset(row);
        right.update(cx, |e, cx| e.set_selected_range(offset..offset, cx));
        true
    }

    pub(in crate::workbench) fn reveal(&self, position: &DiffLinePosition, cx: &mut App) {
        self.pair.update(cx, |pair, cx| {
            pair.pending_reveal = Some(Reveal::Line {
                side: usize::from(position.side() == DiffSide::Modified),
                line: position.line() - 1,
            });
            pair.reveal_pending(cx);
        });
    }

    pub(in crate::workbench) fn highlights(
        &self,
        commit: &[DiffSpanHighlight],
        find: &[DiffSpanHighlight],
        cx: &mut App,
    ) {
        for (spans, layer, search) in [(commit, &self.commit, false), (find, &self.find, true)] {
            let texts = self.editors(cx).map(|editor| editor.text());
            let mut marks = [Vec::new(), Vec::new()];
            for span in spans {
                let pos = span.position();
                let side = usize::from(pos.side() == DiffSide::Modified);
                let start = texts[side].line_start_offset(pos.line() - 1);
                let range = span.span();
                let style = HighlightStyle {
                    color: span.foreground(),
                    background_color: Some(
                        span.background()
                            .unwrap_or_else(|| cx.theme().warning.opacity(0.35)),
                    ),
                    underline: (search && span.foreground().is_some()).then(|| UnderlineStyle {
                        thickness: px(1.),
                        ..Default::default()
                    }),
                    ..Default::default()
                };
                marks[side].push(TextDecoration::new(
                    start + range.start..start + range.end,
                    style,
                ));
            }
            for (collection, marks) in layer.iter().zip(marks) {
                collection.set(marks, cx);
            }
        }
    }

    #[cfg(test)]
    pub(in crate::workbench) fn target_rows(&self, cx: &App) -> [Option<usize>; 2] {
        self.pair
            .read(cx)
            .layout
            .sides
            .each_ref()
            .map(|marks| marks.target)
    }

    #[cfg(test)]
    pub(in crate::workbench) fn find_ranges(&self, cx: &App) -> [Vec<std::ops::Range<usize>>; 2] {
        self.find.each_ref().map(|layer| layer.get_ranges(cx))
    }
}
