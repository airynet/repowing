//! One modal host for forms, pickers and decisions. Kit owns the scrollable
//! body, focus trap, cancellation veto and focus restoration.
use super::*;
use gpui_kit::component::{
    WindowExt,
    button::ButtonVariant,
    dialog::{AlertDialog, DialogEntrance, DialogFooter},
    v_flex,
};

/// The dialog body scrolls as a unit, keeping each field at its natural height.
pub fn fields() -> Div {
    v_flex().w_full().min_w_0().flex_none().gap(SPACE)
}

pub fn open(
    w: &mut Window,
    cx: &mut App,
    build: impl Fn(AlertDialog, &mut Window, &mut App) -> AlertDialog + 'static,
) {
    w.open_alert_dialog(cx, move |dialog, w, cx| {
        let dialog = dialog
            .centered()
            .width(px(480.))
            .entrance(DialogEntrance::FadeSlide)
            .p(PADDING)
            .gap(PADDING)
            .rounded(RADIUS)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .text_size(cx.theme().mono_font_size)
            .shadow(floating_shadow())
            .close_button(true)
            .cancel_text("取消")
            .ok_text("确定");
        build(dialog, w, cx)
    });
}

/// Index 0 is always Cancel. No implicit action on Enter, Escape, or close.
/// Only activating a specific button can authorize a mutation.
pub fn choose(
    title: &str,
    detail: &str,
    options: &[(&'static str, ButtonVariant)],
    w: &mut Window,
    cx: &mut App,
) -> async_channel::Receiver<usize> {
    let options = options.to_vec();
    let (tx, rx) = async_channel::bounded(1);
    let title = SharedString::from(title.to_owned());
    let detail = SharedString::from(detail.to_owned());
    open(w, cx, move |dialog, _, cx| {
        let cancel = tx.clone();
        let footer = DialogFooter::new().gap(SPACE).children(
            std::iter::once(("取消", ButtonVariant::Default))
                .chain(options.iter().copied())
                .enumerate()
                .map(|(i, (label, variant))| {
                    let tx = tx.clone();
                    button(("decision-action", i))
                        .label(label)
                        .with_variant(variant)
                        .min_w(px(72.))
                        .on_click(move |_, w, cx| {
                            if tx.try_send(i).is_ok() {
                                tx.close();
                                w.close_dialog(cx);
                            }
                        })
                }),
        );
        dialog
            .width(px(520.))
            .title(title.clone())
            .icon(Icon::new(IconName::TriangleAlert).text_color(cx.theme().warning))
            .child(
                div()
                    .id("decision")
                    .test_support()
                    .role(Role::Group)
                    .aria_label(title.clone())
                    .w_full()
                    .min_w_0()
                    .child(
                        div()
                            .id("decision-detail")
                            .test_support()
                            .role(Role::Label)
                            .aria_label(detail.clone())
                            .child(detail.clone()),
                    ),
            )
            .footer(footer)
            .on_close(move |_, _, _| {
                let _ = cancel.try_send(0);
                cancel.close();
            })
    });
    rx
}
