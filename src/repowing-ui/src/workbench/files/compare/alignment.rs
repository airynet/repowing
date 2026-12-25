use gpui_kit::{
    App,
    base::input::{LineDecoration, LineDecorationProvider, Spacer, SpacerProvider},
    rgba,
};
use similar::{DiffTag, TextDiff};
use std::{ops::Range, time::Duration};

#[derive(Default, Clone)]
pub(super) struct Marks {
    added: bool,
    pub(super) focus: Option<Range<usize>>,
    pub(super) target: Option<usize>,
    bands: Vec<Range<usize>>,
    pub(super) gaps: Vec<(usize, usize)>,
    lines: usize,
}

impl LineDecorationProvider for Marks {
    fn line_decorations(&self, visible: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        use gpui_kit::component::ActiveTheme;
        let color = rgba(if self.added { 0x26a26936 } else { 0xdf464636 }).into();
        let start = self.bands.partition_point(|band| band.end <= visible.start);
        self.bands[start..]
            .iter()
            .take_while(|b| b.start < visible.end)
            .flat_map(|b| b.start.max(visible.start)..b.end.min(visible.end))
            .map(|row| {
                let active = self
                    .focus
                    .as_ref()
                    .is_some_and(|range| range.contains(&row));
                LineDecoration::new(row).with_background(if self.target == Some(row) {
                    cx.theme().link.opacity(0.28)
                } else if active {
                    rgba(if self.added { 0x26a26973 } else { 0xdf464673 }).into()
                } else {
                    color
                })
            })
            .collect()
    }
}

impl SpacerProvider for Marks {
    fn spacers(&self, lines: Range<usize>, _: &App) -> Vec<Spacer> {
        self.gaps
            .iter()
            .filter_map(|&(line, count)| {
                let gap = if line < self.lines {
                    Spacer::above(line, count)
                } else {
                    Spacer::below(self.lines.saturating_sub(1), count)
                };
                lines.contains(&gap.line()).then_some(gap)
            })
            .collect()
    }
}

pub(in crate::workbench) type Block = [Range<usize>; 2];

#[derive(Default)]
pub(super) struct Alignment {
    pub(super) blocks: Vec<Block>,
    pub(super) counts: (usize, usize),
    pub(super) sides: [Marks; 2],
}

impl Alignment {
    #[cfg(test)]
    pub(super) fn compute(left: &str, right: &str) -> Self {
        let blocks = Self::changes(left, right);
        Self::layout([left, right], blocks, false, false)
    }

    pub(super) fn changes(left: &str, right: &str) -> Vec<Block> {
        // This is a visual, time-bounded comparison of two buffers. Git's
        // patch indices alone are authoritative for staging and discarding.
        let diff = TextDiff::configure()
            .timeout(Duration::from_millis(150))
            .diff_lines(left, right);
        diff.ops()
            .iter()
            .filter(|op| op.tag() != DiffTag::Equal)
            .map(|op| [op.old_range(), op.new_range()])
            .collect()
    }

    pub(super) fn layout(
        [left, right]: [&str; 2],
        mut blocks: Vec<Block>,
        unified: bool,
        ignore: bool,
    ) -> Self {
        if ignore {
            let lines = [left, right].map(|s| s.split_inclusive('\n').collect::<Vec<_>>());
            blocks.retain(|[a, b]| {
                let part = |i: usize, range: Range<usize>| {
                    lines[i].get(range).unwrap_or_default().iter().copied()
                };
                !crate::workbench::review::equivalent_text(part(0, a.clone()), part(1, b.clone()))
            });
        }
        let mut counts = (0, 0);
        let mut sides = [left, right].map(|text| Marks {
            lines: text.split('\n').count(),
            ..Marks::default()
        });
        sides[1].added = true;
        for [old, new] in &blocks {
            counts.0 += old.len();
            counts.1 += new.len();
            if unified {
                if !old.is_empty() {
                    sides[1].gaps.push((new.start, old.len()));
                }
                if !new.is_empty() {
                    sides[1].bands.push(new.clone());
                }
                continue;
            }
            let height = old.len().max(new.len());
            for (marks, range) in sides.iter_mut().zip([old, new]) {
                if height > range.len() {
                    marks.gaps.push((range.end, height - range.len()));
                }
                if !range.is_empty() {
                    marks.bands.push(range.clone());
                }
            }
        }
        Self {
            counts,
            sides,
            blocks,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insertions_and_deletions_align_shared_lines_without_changing_text() {
        let result = Alignment::compute("A\nB\nC\nD\nE\n", "B\n1\n2\nC\nD\n");
        let [left, right] = result.sides;
        assert_eq!(result.counts, (2, 2));
        assert_eq!(left.bands, [0..1, 4..5]);
        assert_eq!(left.gaps, [(2, 2)]);
        assert_eq!(right.bands.as_slice(), std::slice::from_ref(&(1..3)));
        assert_eq!(right.gaps, [(0, 1), (5, 1)]);
    }

    #[test]
    fn empty_files_and_missing_final_newlines_do_not_add_phantom_changes() {
        assert_eq!(Alignment::compute("", "").counts, (0, 0));
        assert_eq!(Alignment::compute("", "new").counts, (0, 1));
        assert_eq!(Alignment::compute("old\n", "").counts, (1, 0));
        assert_eq!(Alignment::compute("end", "end\n").counts, (1, 1));
        let result = Alignment::compute("one\ntwo", "one\ntwo");
        assert_eq!(result.counts, (0, 0));
        assert!(result.sides.iter().all(|side| side.gaps.is_empty()));
    }
}
