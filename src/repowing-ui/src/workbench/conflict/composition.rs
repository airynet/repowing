use super::*;
use std::ops::Range;

impl Merge {
    pub(in crate::workbench) fn composing(&self, cx: &App) -> bool {
        self.composition.is_some() || self.editor.read(cx).is_composing()
    }

    pub(super) fn track_composition(&self, w: &mut Window, cx: &mut Context<Workbench>) {
        #[cfg(windows)]
        ime::on_interrupted(&self.editor, w, cx, |s, editor, w, cx| {
            if let Some(merge) = &mut s.conflict
                && merge.editor == editor
                && let Some(range) = merge.composition.take()
            {
                merge.restore_selection(range, w, cx);
            }
        })
        .detach();
        cx.observe_in(&self.editor, w, |s, editor, w, cx| {
            let Some(merge) = s.conflict.as_mut().filter(|m| m.editor == editor) else {
                return;
            };
            if editor.read(cx).is_composing() {
                if merge.composition.is_some() {
                    return;
                }
                merge.composition = ime::original_selection(&editor, merge.draft.text.len(), w, cx);
                merge.history.break_group();
                cx.notify();
            } else if merge.composition.is_some() {
                // A committed candidate emits InputEditsEvent. Empty preedit
                // cancellation can notify without an edit, even over a selection.
                // Wait for the edit first and restore the selection on cancellation.
                cx.defer_in(w, move |s, w, cx| {
                    if let Some(merge) = &mut s.conflict
                        && merge.editor == editor
                        && !editor.read(cx).is_composing()
                        && let Some(range) = merge.composition.take()
                    {
                        merge.restore_selection(range, w, cx);
                    }
                });
            }
        })
        .detach();
    }

    // The draft, history and conflict choices never changed during preedit.
    // Restore only the result pane, without moving focus or scrolling to a block.
    pub(super) fn restore_selection(
        &self,
        range: Range<usize>,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        self.editor.update(cx, |v, cx| {
            let offset = v.scroll_offset();
            v.set_value(self.draft.text.clone(), w, cx);
            v.set_selected_range(range, cx);
            v.set_scroll_offset(offset, cx);
        });
        self.highlight(cx);
        cx.notify();
    }
}

// GPUI emits one whole-document replacement when a candidate is committed.
// Prefer the marked range even for identical surrounding text. A platform can
// also deliver mark and commit in one update before observers see the mark.
pub(super) fn replacement(
    before: &str,
    after: &str,
    marked: Option<&Range<usize>>,
    caret: usize,
) -> (Range<usize>, usize) {
    if let Some(old) = marked
        && let Some(suffix) = before.get(old.end..)
        && let Some(rest) = after.strip_suffix(suffix)
        && rest.len() >= old.start
        && before.get(..old.start) == after.get(..old.start)
    {
        return (old.clone(), rest.len());
    }
    let common = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let prefix = before.floor_char_boundary(common.min(caret));
    let shared = before[prefix..]
        .bytes()
        .rev()
        .zip(after[prefix..].bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let end = before.ceil_char_boundary(before.len() - shared);
    (prefix..end, after.len() - (before.len() - end))
}
