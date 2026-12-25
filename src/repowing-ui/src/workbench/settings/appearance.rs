use super::*;
use gpui_kit::component::Selectable;

fn preview(light: bool) -> Div {
    let colors = crate::theme::palette(light);
    let line = |width| {
        div()
            .w(px(width))
            .h(px(5.))
            .rounded_full()
            .bg(colors.muted_foreground.opacity(0.55))
    };
    let sidebar = v_flex()
        .h_full()
        .w(px(76.))
        .p_2()
        .gap_2()
        .bg(colors.sidebar)
        .child(line(48.))
        .child(line(32.))
        .child(line(41.));
    let commits = v_flex()
        .flex_1()
        .h_full()
        .justify_center()
        .bg(colors.background)
        .children(
            [92., 66., 106.]
                .into_iter()
                .enumerate()
                .map(|(index, width)| {
                    h_flex()
                        .w_full()
                        .h(px(20.))
                        .px_3()
                        .gap_2()
                        .when(index == 0, |row| row.bg(colors.selection))
                        .child(div().size(px(6.)).rounded_full().bg(colors.link))
                        .child(line(width))
                }),
        );
    v_flex()
        .w_full()
        .rounded(ui::RADIUS)
        .overflow_hidden()
        .child(div().h(px(14.)).bg(colors.title_bar))
        .child(h_flex().w_full().h(px(76.)).child(sidebar).child(commits))
        .child(div().h(px(7.)).bg(colors.status_bar))
}

impl Settings {
    fn theme_button(&self, light: bool, cx: &mut Context<Self>) -> Button {
        let (id, name, icon) = if light {
            ("theme-light", "浅色主题", IconName::Sun)
        } else {
            ("theme-dark", "深色主题", IconName::Moon)
        };
        let selected = self.light == light;
        ui::button(id)
            .flex_1()
            .h(px(150.))
            .p(ui::SPACE)
            .accessibility_label(name)
            .aria_selected(selected)
            .selected(selected)
            .bg(cx.theme().sidebar)
            .border_color(cx.theme().border)
            .text_color(cx.theme().foreground)
            .when(selected, |b| {
                b.border_color(cx.theme().ring).bg(cx.theme().accent)
            })
            .child(
                v_flex().w_full().gap_2().child(preview(light)).child(
                    h_flex()
                        .w_full()
                        .px_1()
                        .gap_2()
                        .child(Icon::new(icon).small())
                        .child(div().flex_1().child(name))
                        .when(selected, |row| {
                            row.child(
                                Icon::new(IconName::CircleCheck)
                                    .small()
                                    .text_color(cx.theme().link),
                            )
                        }),
                ),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                s.light = light;
                cx.notify();
            }))
    }

    pub(super) fn appearance_page(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .w_full()
            .gap(ui::INSET)
            .child(view::heading("主题"))
            .child(
                h_flex()
                    .w_full()
                    .gap(ui::PADDING)
                    .child(self.theme_button(false, cx))
                    .child(self.theme_button(true, cx)),
            )
            .child(view::divider(cx))
            .child(
                h_flex()
                    .justify_between()
                    .child(view::heading("界面和命令行字号"))
                    .child(view::note("默认 13 px", cx)),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(ui::SPACE)
                    .children((11..=16u8).map(|size| {
                        ui::button(("font-size", usize::from(size)))
                            .flex_1()
                            .aria_selected(self.font_px == size)
                            .when(self.font_px == size, |b| b.primary())
                            .label(format!("{size} px"))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.font_px = size;
                                cx.notify();
                            }))
                    })),
            )
            .child(
                h_flex()
                    .w_full()
                    .h(px(56.))
                    .gap_4()
                    .px_4()
                    .rounded(ui::RADIUS)
                    .bg(cx.theme().sidebar)
                    .text_size(px(f32::from(self.font_px)))
                    .child("提交历史")
                    .child(
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_color(cx.theme().muted_foreground)
                            .child("git log --oneline"),
                    ),
            )
    }
}
