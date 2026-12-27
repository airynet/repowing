use super::*;
use gpui_kit::{base::Radio, component::scroll::ScrollableElement};

const ROW_HEIGHT: Pixels = px(36.);
const DIVIDER_HEIGHT: Pixels = px(11.);

impl Picker {
    fn row(&self, index: usize, item: &Choice, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let selected = self.selected == index;
        let disabled = item.disabled.is_some();
        let label = item
            .method
            .as_ref()
            .map_or(
                if cfg!(target_os = "macos") {
                    "Finder"
                } else {
                    "文件管理器"
                },
                label,
            )
            .to_owned();
        let tip = match &item.method {
            Some(OpenMethod::System { id, .. }) => id.clone(),
            Some(OpenMethod::Custom { path }) => path.clone(),
            _ => item.disabled.unwrap_or(&label).to_owned(),
        };
        let icon = if let Some(image) = &item.icon {
            img(image.clone())
                .size(px(16.))
                .flex_none()
                .into_any_element()
        } else {
            Icon::new(match &item.method {
                None => IconName::FolderOpen,
                Some(OpenMethod::Editor) => IconName::FilePenLine,
                Some(OpenMethod::Preview) => IconName::Eye,
                Some(OpenMethod::Hex) => IconName::Binary,
                _ => IconName::AppWindow,
            })
            .size(px(16.))
            .into_any_element()
        };
        let color = cx.theme().link;
        let owner = cx.weak_entity();
        Radio::new(("open-choice", index))
            .set_position(index + 1, self.choices.len())
            .flex()
            .flex_row()
            .when(!disabled && !self.busy, |r| r.cursor_pointer())
            .accessibility_label(label.clone())
            .checked(selected)
            .disabled(disabled || self.busy)
            .tab_stop(false)
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .w_full()
            .flex_none()
            .h(ROW_HEIGHT)
            .px(px(10.))
            .gap(px(12.))
            .items_center()
            .when(selected, |row| row.bg(cx.theme().list_active))
            .when(!disabled && !selected, |row| {
                row.hover(|r| r.bg(cx.theme().list_hover))
            })
            .child(
                div()
                    .size(px(13.))
                    .flex_none()
                    .rounded(ui::RADIUS)
                    .border_1()
                    .border_color(if selected {
                        color
                    } else {
                        cx.theme().muted_foreground
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(selected, |d| {
                        d.child(div().rounded(ui::RADIUS).size(px(7.)).bg(color))
                    })
                    .when(disabled, |d| d.opacity(0.5)),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(10.))
                    .when(disabled, |row| row.text_color(cx.theme().muted_foreground))
                    .child(icon)
                    .child(div().min_w_0().flex_1().text_ellipsis().child(label))
                    .when(index == self.default, |row| {
                        row.child(
                            div()
                                .id("open-default-tag")
                                .test_support()
                                .flex_none()
                                .rounded(ui::RADIUS)
                                .border_1()
                                .border_color(color)
                                .text_color(color)
                                .text_size(px(12.))
                                .line_height(px(16.))
                                .px(px(5.))
                                .child("默认"),
                        )
                    })
                    .when_some(item.disabled, |row, hint| {
                        row.child(div().flex_none().child(hint))
                    }),
            )
            .on_change(move |_, _, w, cx| {
                let _ = owner.update(cx, |s, cx| s.select(index, w, cx));
            })
    }

    fn move_selection(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let len = self.choices.len();
        let (start, step) = match event.keystroke.key.as_str() {
            "up" | "left" => (self.selected, len - 1),
            "down" | "right" => (self.selected, 1),
            "home" => (len - 1, 1),
            "end" => (0, len - 1),
            _ => return,
        };
        cx.stop_propagation();
        if let Some(i) = (1..=len)
            .map(|n| (start + n * step) % len)
            .find(|i| self.choices[*i].disabled.is_none())
        {
            self.select(i, w, cx);
        }
    }

    fn tools(&self, cx: &mut Context<Self>) -> Div {
        h_flex()
            .w_full()
            .flex_none()
            .pt(ui::SPACE)
            .justify_between()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                ui::button("choose-application")
                    .small()
                    .ghost()
                    .text_color(cx.theme().link)
                    .icon(IconName::FolderOpen)
                    .label("自定义打开应用")
                    .disabled(self.busy)
                    .on_click(cx.listener(|s, _, _, cx| s.choose(cx))),
            )
            .when(self.saved, |row| {
                row.child(
                    ui::button("reset-open")
                        .small()
                        .ghost()
                        .text_color(cx.theme().link)
                        .icon(IconName::RotateCcw)
                        .label("恢复默认")
                        .disabled(self.busy)
                        .on_click(cx.listener(|s, _, w, cx| s.reset(w, cx))),
                )
            })
    }

    pub(super) fn actions(&self, cx: &mut Context<Self>) -> Div {
        let hint = if self.is_directory() {
            "文件夹仅本次生效".to_owned()
        } else if self.ext.is_empty() {
            "无后缀文件仅本次生效".to_owned()
        } else {
            format!(".{} 文件 · 仅限 repowing", self.ext)
        };
        let disabled = self.busy || self.choices[self.selected].disabled.is_some();
        h_flex()
            .w_full()
            .flex_none()
            .gap(px(8.))
            .child(
                div()
                    .id("open-scope")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(hint.clone())
                    .flex_1()
                    .min_w_0()
                    .text_color(cx.theme().muted_foreground)
                    .text_ellipsis()
                    .child(hint),
            )
            .child(
                ui::button("open-once")
                    .flex_none()
                    .min_w(px(74.))
                    .label("仅本次")
                    .disabled(disabled)
                    .on_click(cx.listener(|s, _, w, cx| s.submit(false, w, cx))),
            )
            .when(!self.ext.is_empty(), |row| {
                row.child(
                    ui::button("remember-open")
                        .primary()
                        .px(ui::PADDING)
                        .flex_none()
                        .label("设为默认并打开")
                        .disabled(disabled)
                        .on_click(cx.listener(|s, _, w, cx| s.submit(true, w, cx))),
                )
            })
    }
}

impl Render for Picker {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let path = self.path.clone();
        let available = w.viewport_size().height * 0.85
            - px(200.)
            - px(32.) * f32::from(u8::from(self.dirty) + u8::from(self.error.is_some()));
        let rows = ((available - DIVIDER_HEIGHT) / ROW_HEIGHT).floor().max(3.);
        let height = ROW_HEIGHT * rows + DIVIDER_HEIGHT;
        let mut choices = v_flex()
            .id("open-choices")
            .test_support()
            .role(Role::RadioGroup)
            .aria_label("选择打开方式")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::move_selection))
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .min_h(px(105.))
            .max_h(height);
        for (index, item) in self.choices.iter().enumerate() {
            choices = choices.child(
                v_flex()
                    .flex_none()
                    .when(index == self.builtins, |d| {
                        d.child(
                            div()
                                .h(px(1.))
                                .bg(cx.theme().border)
                                .mx(px(10.))
                                .my((DIVIDER_HEIGHT - px(1.)) * 0.5),
                        )
                    })
                    .child(self.row(index, item, cx)),
            );
        }
        let notice = if self.loading {
            Some("正在查询系统应用…".to_owned())
        } else {
            self.warning.clone()
        };
        v_flex()
            .id("open-with-dialog")
            .test_support()
            .w_full()
            .text_size(cx.theme().mono_font_size)
            .child(
                div()
                    .id("open-file-path")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(path.clone())
                    .px(ui::GAP)
                    .pb(px(8.))
                    .pt(px(4.))
                    .text_color(cx.theme().muted_foreground)
                    .text_ellipsis()
                    .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx))
                    .child(self.path.clone()),
            )
            .when_some(self.error.clone(), |d, reason| {
                d.child(
                    div()
                        .id("open-failed")
                        .test_support()
                        .px(ui::GAP)
                        .pb_2()
                        .text_color(cx.theme().danger)
                        .child(reason),
                )
            })
            .when(self.dirty, |d| {
                d.child(
                    div()
                        .px(ui::GAP)
                        .pb_2()
                        .text_color(cx.theme().muted_foreground)
                        .child("外部应用将读取磁盘版本，未保存的编辑仍保留在此窗口。"),
                )
            })
            .child(
                v_flex()
                    .relative()
                    .child(choices.when_some(notice, |d, msg| {
                        d.child(
                            div()
                                .mx(px(10.))
                                .py(px(8.))
                                .text_color(cx.theme().muted_foreground)
                                .when(self.choices.len() == self.builtins, |p| {
                                    p.border_t_1().border_color(cx.theme().border)
                                })
                                .child(msg),
                        )
                    }))
                    .vertical_scrollbar(&self.scroll),
            )
            .child(self.tools(cx))
    }
}
