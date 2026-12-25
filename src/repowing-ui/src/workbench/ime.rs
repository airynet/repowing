use super::*;
use gpui_kit::base::input::{InputBaseState, InputModeKind, RopeExt};
use std::ops::Range;

// A preedit silently replaces the selection. The platform mark uses UTF-16,
// but the draft and the unchanged suffix are both measured in UTF-8 bytes.
pub(super) fn original_selection<M: InputModeKind>(
    editor: &Entity<InputBaseState<M>>,
    original_len: usize,
    w: &mut Window,
    cx: &mut App,
) -> Option<Range<usize>> {
    editor.update(cx, |v, cx| {
        let mark = v.marked_text_range(w, cx)?;
        let text = v.text();
        let start = text.offset_utf16_to_offset(mark.start);
        let end = text.offset_utf16_to_offset(mark.end);
        let old_end = original_len.checked_sub(text.len() - end)?;
        (start <= old_end).then_some(start..old_end)
    })
}

#[cfg(windows)]
pub(super) fn on_interrupted<M: InputModeKind>(
    editor: &Entity<InputBaseState<M>>,
    w: &mut Window,
    cx: &mut Context<Workbench>,
    restore: impl Fn(&mut Workbench, Entity<InputBaseState<M>>, &mut Window, &mut Context<Workbench>)
    + Clone
    + 'static,
) -> Subscription {
    // Windows can detach the IME on blur without sending a final empty
    // preedit. Let any candidate committed in this update arrive first.
    cx.subscribe_in(editor, w, move |_, editor, event: &InputEvent, w, cx| {
        if matches!(event, InputEvent::Blur) && editor.read(cx).is_composing() {
            let editor = editor.clone();
            let restore = restore.clone();
            cx.defer_in(w, move |s, w, cx| {
                let input = editor.read(cx);
                if !input.focus_handle(cx).is_focused(w) && input.is_composing() {
                    restore(s, editor, w, cx);
                }
            });
        }
    })
}

#[cfg(windows)]
pub(super) fn track_message(
    editor: &Entity<TextareaState>,
    w: &mut Window,
    cx: &mut Context<Workbench>,
) {
    use gpui_kit::base::input::Undo;

    // Rope snapshots share storage. Keep one per draft, including amendments
    // and programmatic template insertions that don't emit a Change event.
    let mut saved = editor.read(cx).text().clone();
    let mut selection = None;
    cx.observe_in(editor, w, move |_, editor, w, cx| {
        let input = editor.read(cx);
        if input.is_composing() {
            if selection.is_none()
                && let Some(range) = original_selection(&editor, saved.len(), w, cx)
                && let Ok(original) = saved.try_slice(range.clone())
            {
                let original = original.to_string();
                let draft = saved.clone();
                let restore = range.clone();
                let blur = on_interrupted(&editor, w, cx, move |_, editor, w, cx| {
                    // The IME transaction is still open, so restoring the
                    // marked text here makes it a no-op for Undo.
                    editor.update(cx, |v, cx| {
                        if v.is_editable() {
                            v.replace_text_in_range(None, &original, w, cx);
                        } else {
                            // A repository operation can lock the field before blur.
                            v.set_value(draft.to_string(), w, cx);
                        }
                        v.set_selected_range(restore.clone(), cx);
                    });
                });
                selection = Some((range, blur));
                cx.notify();
            }
            return;
        }
        if let Some((range, _)) = selection.take() {
            // Esc can close the transaction as a deletion. Only undo that
            // exact deletion, and only on the editor that received the mark.
            if !range.is_empty() && input.text().len() + range.len() == saved.len() {
                let mut deleted = saved.clone();
                if deleted.try_remove(range.clone()).is_ok() && input.text() == &deleted {
                    input.focus_handle(cx).dispatch_action(&Undo, w, cx);
                    editor.update(cx, |v, cx| {
                        if v.text() != &saved {
                            v.set_value(saved.to_string(), w, cx);
                        }
                        v.set_selected_range(range, cx);
                    });
                }
            }
            cx.notify();
        }
        saved = editor.read(cx).text().clone();
    })
    .detach();
}
