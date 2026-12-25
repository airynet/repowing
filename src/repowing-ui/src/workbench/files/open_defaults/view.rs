use super::*;

use super::super::open_with::{label, matches};

impl Defaults {
    fn row(&self, index: usize, format: &Format, cx: &mut Context<Self>) -> AnyElement {
        let saved = self.draft.get(&format.ext);
        let default = preview::default_method(&format.ext);
        let selected = self.index == index;
        let title = label(saved.unwrap_or(&default)).to_owned();
        let suffix = format!(".{}", format.ext);
        ui::row(h_flex().id(("format", index)), selected, cx)
            .test_support()
            .w_full()
            .h(px(30.))
            .pl_2()
            .pr(ui::PADDING)
            .gap_2()
            .cursor_pointer()
            .child(
                div()
                    .w((cx.theme().mono_font_size * 6.5).max(px(85.)))
                    .text_ellipsis()
                    .child(suffix),
            )
            .child(div().flex_1().min_w_0().text_ellipsis().child(format.name))
            .child(
                div()
                    .max_w(px(112.))
                    .text_ellipsis()
                    .text_color(if saved.is_some() {
                        cx.theme().link
                    } else {
                        cx.theme().muted_foreground
                    })
                    .child(title),
            )
            .on_click(cx.listener(move |s, _, w, cx| {
                s.select(index, cx);
                s.search.update(cx, |v, cx| v.focus(w, cx));
            }))
            .into_any_element()
    }

    fn browser(&self, cx: &mut Context<Self>) -> AnyElement {
        let list = uniform_list(
            "format-list",
            self.formats.len(),
            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| s.formats.get(i).map(|f| s.row(i, f, cx)))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .w_full()
        .flex_1()
        .min_h_0();
        let input = self.suffix.read(cx).value();
        let candidate = suffix(&input);
        let invalid = !matches!(input.trim(), "" | ".") && candidate.is_none();
        let exists = candidate
            .as_ref()
            .is_some_and(|ext| common(ext) || self.draft.contains_key(ext));
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_2()
            .child(
                ui::search(&self.search)
                    .id("format-search")
                    .small()
                    .disabled(self.choosing),
            )
            .when(self.formats.is_empty(), |d| {
                d.child(ui::hint("没有匹配的文件格式", cx))
            })
            .child(list)
            .child(ui::scrollbar(&self.scroll))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.suffix)
                                .id("format-suffix")
                                .small()
                                .disabled(self.choosing),
                        ),
                    )
                    .child(
                        ui::button("add-format")
                            .small()
                            .label(if exists {
                                "定位后缀"
                            } else {
                                "添加后缀"
                            })
                            .disabled(self.choosing || candidate.is_none())
                            .on_click(cx.listener(|s, _, w, cx| s.add(w, cx))),
                    ),
            )
            .when(invalid, |d| {
                d.child(
                    div()
                        .id("invalid-suffix")
                        .test_support()
                        .text_color(cx.theme().danger)
                        .child("请输入单个后缀，如 xyz 或 .xyz。"),
                )
            })
            .into_any_element()
    }

    fn option(
        &self,
        id: impl Into<ElementId>,
        method: OpenMethod,
        enabled: bool,
        current: &OpenMethod,
        hint: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chosen = matches(current, &method);
        let name = label(&method).to_owned();
        let tip = if let OpenMethod::Custom { path } = &method {
            path.clone()
        } else {
            name.clone()
        };
        ui::button(id)
            .small()
            .ghost()
            .rounded(px(0.))
            .flex_none()
            .w_full()
            .disabled(!enabled || self.choosing)
            .aria_selected(chosen)
            .when(chosen, |item| item.bg(cx.theme().list_active))
            .tooltip(tip)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(
                        div()
                            .w(px(16.))
                            .when(chosen, |d| d.child(Icon::new(IconName::Check).small())),
                    )
                    .child(div().flex_1().min_w_0().text_ellipsis().child(name))
                    .child(div().text_color(cx.theme().muted_foreground).child(hint)),
            )
            .on_click(cx.listener(move |s, _, _, cx| s.change(method.clone(), cx)))
            .into_any_element()
    }

    fn choices(&self, f: &Format, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let default = preview::default_method(&f.ext);
        let current = self.draft.get(&f.ext).unwrap_or(&default);
        let scroll = w.use_state(cx, |_, _| ScrollHandle::new());
        let mut choices = v_flex()
            .id("format-methods")
            .track_scroll(scroll.read(cx))
            .flex_1()
            .min_h_0()
            .pr(ui::PADDING)
            .gap_1()
            .overflow_y_scroll();
        for (id, method) in [
            ("default-editor", OpenMethod::Editor),
            ("default-preview", OpenMethod::Preview),
            ("default-hex", OpenMethod::Hex),
        ] {
            let enabled = method != OpenMethod::Preview || preview::supported(&f.ext);
            let hint = if !enabled {
                "不支持预览"
            } else if method == default {
                "内置默认"
            } else {
                ""
            };
            choices = choices.child(self.option(id, method, enabled, current, hint, cx));
        }
        choices = choices.child(div().h(px(1.)).bg(cx.theme().border).my_1().flex_none());
        if matches!(current, OpenMethod::System { .. })
            && !self.apps.iter().any(|app| matches(app, current))
        {
            let hint = if self.lookup.is_some() {
                "查询中"
            } else {
                "不可用"
            };
            choices = choices.child(self.option(
                "missing-app",
                current.clone(),
                false,
                current,
                hint,
                cx,
            ));
        }
        for (i, method) in self.apps.iter().enumerate() {
            let hint = if matches!(method, OpenMethod::Custom { .. }) {
                "自定义"
            } else {
                ""
            };
            choices = choices.child(self.option(
                ("default-app", i),
                method.clone(),
                true,
                current,
                hint,
                cx,
            ));
        }
        let notice = if self.lookup.is_some() {
            Some("正在查询系统应用…")
        } else if let Some(warning) = &self.warning {
            Some(warning.as_str())
        } else if !self
            .apps
            .iter()
            .any(|m| matches!(m, OpenMethod::System { .. }))
        {
            Some("系统未提供关联应用")
        } else {
            None
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .h_full()
            .child(
                h_flex()
                    .gap_2()
                    .h(px(26.))
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(format!(".{}   ·   {}", f.ext, f.category)),
                    )
                    .when(f.custom, |row| {
                        row.child(
                            ui::button("remove-format")
                                .small()
                                .ghost()
                                .label("移除后缀")
                                .disabled(self.choosing)
                                .on_click(cx.listener(|s, _, _, cx| s.remove(cx))),
                        )
                    }),
            )
            .child(choices.when_some(notice, |d, msg| {
                d.child(
                    div()
                        .px_2()
                        .text_color(cx.theme().muted_foreground)
                        .child(msg.to_owned()),
                )
            }))
            .child(ui::scrollbar(scroll.read(cx)))
            .child(
                h_flex()
                    .gap_1()
                    .flex_none()
                    .child(
                        ui::button("custom-default")
                            .small()
                            .label("自定义打开应用")
                            .disabled(self.choosing)
                            .on_click(cx.listener(|s, _, _, cx| s.choose(cx))),
                    )
                    .when(*current != default, |row| {
                        row.child(
                            ui::button("reset-default")
                                .small()
                                .ghost()
                                .label("恢复默认")
                                .disabled(self.choosing)
                                .on_click(
                                    cx.listener(move |s, _, _, cx| s.change(default.clone(), cx)),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }
}

impl Render for Defaults {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_2()
            .size_full()
            .min_h_0()
            .text_size(cx.theme().mono_font_size)
            .child(
                h_flex()
                    .gap_3()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    // Enter in the suffix field should only add or locate the
                    // extension, without also confirming the outer dialog.
                    .on_action(
                        cx.listener(|_, _: &gpui_kit::component::dialog::Confirm, _, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    .on_key_down(cx.listener(|s, event: &KeyDownEvent, w, cx| {
                        if !s.search.read(cx).focus_handle(cx).is_focused(w) {
                            return;
                        }
                        let index = match event.keystroke.key.as_str() {
                            "up" => s.index.saturating_sub(1),
                            "down" => s.index + 1,
                            _ => return,
                        };
                        cx.stop_propagation();
                        s.select(index, cx);
                    }))
                    .child(self.browser(cx))
                    .child(div().w(px(1.)).h_full().bg(cx.theme().border))
                    .child(if let Some(f) = self.formats.get(self.index) {
                        self.choices(f, w, cx)
                    } else {
                        div()
                            .flex_1()
                            .text_color(cx.theme().muted_foreground)
                            .child("试试其他后缀或分类名称。")
                            .into_any_element()
                    }),
            )
            .when_some(self.error.clone(), |d, msg| {
                d.child(
                    div()
                        .id("defaults-error")
                        .test_support()
                        .text_color(cx.theme().danger)
                        .child(msg),
                )
            })
    }
}
