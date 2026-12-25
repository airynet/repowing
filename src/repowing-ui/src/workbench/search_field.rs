use super::*;
use gpui_kit::component::input::{Enter, IndentInline, OutdentInline};

// InputState strips literal tabs. Keep a single visible row of a Textarea
// so copied code, including leading tabs, can be searched verbatim.
pub(super) fn state(w: &mut Window, cx: &mut Context<TextareaState>) -> TextareaState {
    TextareaState::new(w, cx).rows(1).soft_wrap(false)
}

pub(super) fn field<F: Fn(&Enter, &mut Window, &mut App) + 'static>(
    input: &Entity<TextareaState>,
    id: &'static str,
    label: &'static str,
    on_enter: F,
) -> impl IntoElement + use<F> {
    let editor = input.clone();
    div()
        .id(id)
        .test_support()
        .flex_1()
        .min_w_0()
        .capture_action(move |enter: &Enter, w, cx| {
            cx.stop_propagation();
            on_enter(enter, w, cx);
        })
        .capture_action(|_: &IndentInline, w, cx| {
            cx.stop_propagation();
            w.focus_next(cx);
        })
        .capture_action(|_: &OutdentInline, w, cx| {
            cx.stop_propagation();
            w.focus_prev(cx);
        })
        .child(
            Textarea::new(input)
                .small()
                .aria_label(label)
                .on_paste(move |item, w, cx| {
                    let Some(text) = item.text().filter(|s| s.contains(['\r', '\n'])) else {
                        return false;
                    };
                    // Match single-line paste for line breaks. Replace the
                    // selection as one undoable edit, including any tabs.
                    let text = text.replace("\r\n", " ").replace(['\r', '\n'], " ");
                    editor.update(cx, |v, cx| v.replace(text, w, cx));
                    true
                }),
        )
}
