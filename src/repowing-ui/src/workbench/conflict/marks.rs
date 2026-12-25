use super::*;
use gpui_kit::base::input::{LineDecoration, LineDecorationProvider, RopeExt};
use std::{ops::Range, rc::Rc};

#[derive(Clone, Copy)]
pub(super) enum Shade {
    Rejected,
    Accepted,
    Original,
}

impl Shade {
    pub fn color(self, cx: &App) -> Hsla {
        let (dark, light) = match self {
            Self::Rejected => (0x422829, 0xfce9e9),
            Self::Accepted => (0x225b49, 0xc4e6d4),
            Self::Original => (0x21382a, 0xe6f4e9),
        };
        rgb(if cx.theme().is_dark() { dark } else { light }).into()
    }

    pub fn source(choice: Choice, side: Choice) -> Self {
        if side == Choice::Base {
            Self::Original
        } else if choice.includes(side) {
            Self::Accepted
        } else {
            Self::Rejected
        }
    }
}

#[derive(Default)]
struct Bands(Vec<(Range<usize>, Shade)>);

impl LineDecorationProvider for Bands {
    fn line_decorations(&self, visible: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let start = self
            .0
            .partition_point(|(range, _)| range.end <= visible.start);
        self.0[start..]
            .iter()
            .take_while(|(range, _)| range.start < visible.end)
            .flat_map(|(range, shade)| {
                let color = shade.color(cx);
                (range.start.max(visible.start)..range.end.min(visible.end))
                    .map(move |row| LineDecoration::new(row).with_background(color))
            })
            .collect()
    }
}

pub(super) fn collection(editor: &Entity<EditorState>, cx: &mut App) -> LineDecorationCollection {
    editor.update(cx, |v, cx| {
        v.create_line_decorations_collection(Rc::new(Bands::default()), cx)
    })
}

impl Merge {
    pub(super) fn highlight(&self, cx: &mut App) {
        for (marks, side) in
            self.source_marks
                .iter()
                .zip([Choice::Ours, Choice::Base, Choice::Theirs])
        {
            let bands = self
                .source_rows
                .iter()
                .zip(&self.draft.blocks)
                .map(|(rows, block)| (rows.clone(), Shade::source(block.choice, side)))
                .collect();
            marks.set_provider(Rc::new(Bands(bands)), cx);
        }
        let text = self.editor.read(cx).text();
        let rows = |range: &Range<usize>| {
            let first = text.offset_to_point(range.start).row;
            let last = text.offset_to_point(range.end);
            let end = last.row + usize::from(last.column != 0 || range.is_empty());
            first..end
        };
        let bands = self
            .draft
            .blocks
            .iter()
            .filter(|b| !b.range.is_empty())
            .map(|b| {
                let shade = if b.choice == Choice::Base {
                    Shade::Original
                } else {
                    Shade::Accepted
                };
                (rows(&b.range), shade)
            })
            .collect();
        let edited = self
            .draft
            .edits
            .iter()
            .map(|span| (rows(span), Shade::Accepted))
            .collect();
        self.marks.set_provider(Rc::new(Bands(bands)), cx);
        self.edited_lines.set_provider(Rc::new(Bands(edited)), cx);
    }
}
