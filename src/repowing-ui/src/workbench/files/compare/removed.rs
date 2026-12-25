use super::*;

// Deleted text never enters the editable buffer. Reserve the rows it needs
// beside the next worktree line, including soft wraps when the pane resizes.
#[derive(Default)]
pub(super) struct Rows {
    metrics: Option<(Pixels, Pixels, SharedString)>,
    wrapped: HashMap<usize, Vec<(usize, String)>>,
}

impl Rows {
    pub(super) fn height(&self, at: usize, fallback: usize) -> usize {
        self.wrapped.get(&at).map_or(fallback, Vec::len)
    }

    pub(super) fn row(&self, at: usize, n: usize) -> Option<(usize, bool, String)> {
        let rows = self.wrapped.get(&at)?;
        let (line, text) = rows.get(n)?;
        Some((*line, n == 0 || rows[n - 1].0 != *line, text.clone()))
    }
}

impl Comparison {
    pub(super) fn wrap_removed(&mut self, cx: &App) -> bool {
        if !self.unified || !self.wrap || self.layout.counts.0 == 0 {
            return false;
        }
        let right = self.right.read(cx);
        let width = right.input_bounds().size.width - right.line_number_width() - px(8.);
        let size = cx.theme().mono_font_size;
        let family = cx.theme().mono_font_family.clone();
        if width < size || self.removed.metrics.as_ref() == Some(&(width, size, family.clone())) {
            return false;
        }
        self.removed.metrics = Some((width, size, family.clone()));
        self.removed.wrapped.clear();
        let mut wrapper = cx.text_system().line_wrapper(font(family), size);
        let left = self.left.read(cx).text();
        let gaps = &mut self.layout.sides[1].gaps;
        gaps.clear();
        for [old, new] in &self.layout.blocks {
            if old.is_empty() {
                continue;
            }
            let mut rows = Vec::new();
            for line in old.clone() {
                let text = left.slice_line(line).to_string().replace('\t', "    ");
                let mut start = 0;
                for boundary in wrapper.wrap_line(
                    &[LineFragment::text(&text)],
                    width,
                    IndentAdjustment::NoIndent,
                ) {
                    rows.push((line, text[start..boundary.ix].to_owned()));
                    start = boundary.ix;
                }
                rows.push((line, text[start..].to_owned()));
            }
            gaps.push((new.start, rows.len()));
            if rows.len() > old.len() {
                self.removed.wrapped.insert(new.start, rows);
            }
        }
        true
    }
}
