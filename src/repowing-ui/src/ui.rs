//! Shared styles for application controls. Kit also reads these through Theme.
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        h_flex,
        input::{Input, InputState},
        scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode},
    },
    prelude::FluentBuilder as _,
    *,
};
use std::time::Duration;
pub mod dialog;
pub mod menu;
pub mod toast;

pub fn floating_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow {
        inset: false,
        color: rgba(0x00000030).into(),
        offset: point(px(0.), px(4.)),
        blur_radius: px(16.),
        spread_radius: px(-3.),
    }]
}

pub const RADIUS: Pixels = px(4.);
pub const GAP: Pixels = px(4.);
pub const SPACE: Pixels = px(8.);
pub const INSET: Pixels = px(12.);
pub const PADDING: Pixels = px(16.);
pub const STATUS_HEIGHT: Pixels = px(27.);
const PANEL_HEADER_HEIGHT: Pixels = px(36.);
pub const MOTION: Duration = Duration::from_millis(180);
pub const FAST: Duration = Duration::from_millis(120);

// The handle supplies the list bounds, so fixed headers and footers stay clear.
// Keep each call site's element ID independent when several lists are visible.
#[track_caller]
pub fn scrollbar(scroll: &(impl ScrollbarHandle + Clone)) -> Scrollbar {
    Scrollbar::vertical(scroll).mode(ScrollbarMode::Always)
}

pub fn button(id: impl Into<ElementId>) -> Button {
    Button::new(id)
        .rounded(RADIUS)
        .tooltip_show_delay(Duration::from_millis(500))
}

pub fn close_button(id: impl Into<ElementId>, label: &'static str) -> Button {
    button(id)
        .ghost()
        .xsmall()
        .icon(IconName::X)
        .accessibility_label(label)
        .tooltip(label)
}

pub fn panel_tab_bar(cx: &App) -> Div {
    h_flex()
        .w_full()
        .h(PANEL_HEADER_HEIGHT)
        .flex_none()
        .pr_2()
        .bg(cx.theme().tab_bar)
        .border_b_1()
        .border_color(cx.theme().border)
}

// Only the frame paints selection and hover. The title stays transparent
// over its entire hit area, while close buttons keep their own feedback.
pub fn tab(id: impl Into<ElementId>, selected: bool, cx: &App) -> Stateful<Div> {
    let hover = cx.theme().list_hover;
    h_flex()
        .id(id)
        .h(PANEL_HEADER_HEIGHT - px(1.))
        .flex_none()
        .border_r_1()
        .border_color(cx.theme().border)
        .when_else(
            selected,
            |tab| tab.bg(cx.theme().tab_active),
            |tab| tab.hover(move |d| d.bg(hover)),
        )
}

pub fn tab_title(id: impl Into<ElementId>, cx: &App) -> Button {
    button(id)
        .custom(ButtonCustomVariant::new(cx))
        .rounded(px(0.))
        .small()
        .h_full()
}

pub fn search(state: &Entity<InputState>) -> Input {
    Input::new(state)
        .prefix(Icon::new(IconName::Search).small())
        .cleanable(true)
}

pub fn hint(label: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .flex_none()
        .px(INSET)
        .py(SPACE)
        .text_size((cx.theme().mono_font_size - px(1.)).max(px(11.)))
        .text_color(cx.theme().muted_foreground)
        .child(label.into())
}

/// Hovering the selected row must not make it look unselected.
pub fn row(row: Stateful<Div>, selected: bool, cx: &App) -> Stateful<Div> {
    let hover = cx.theme().list_hover;
    row.when_else(
        selected,
        |row| row.bg(cx.theme().list_active),
        |row| row.hover(move |d| d.bg(hover)),
    )
}

pub fn git_color(status: &str, cx: &App) -> Hsla {
    match status {
        "U" | "D" => cx.theme().danger,
        "A" | "?" => cx.theme().success,
        _ => cx.theme().warning,
    }
}
