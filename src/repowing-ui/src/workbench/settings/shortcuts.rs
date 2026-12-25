use super::*;

#[derive(PartialEq)]
enum Group {
    Workbench,
    Editor,
    History,
    Terminal,
}

fn group(action: Shortcut) -> Group {
    use Shortcut::*;
    match action {
        OpenRepository | QuickOpen | Refresh | Submit | OpenTerminal => Group::Workbench,
        SaveFile | Find | Replace | PreviousDiff | NextDiff => Group::Editor,
        SelectChanges | ChildCommit | ParentCommit => Group::History,
        TerminalSuggestions
        | TerminalPrevious
        | TerminalNext
        | TerminalAccept
        | TerminalAcceptPrediction
        | TerminalDismiss
        | TerminalExecute
        | TerminalInterrupt => Group::Terminal,
    }
}

impl Settings {
    pub(super) fn bind_recording(
        focus: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.on_blur(focus, w, |s, _, cx| {
            s.recording = None;
            cx.notify();
        })
        .detach();
        let target = focus.clone();
        let weak = cx.weak_entity();
        cx.intercept_keystrokes(move |event, w, cx| {
            if !target.is_focused(w)
                || w.has_active_prompt()
                || event.input_preference == InputPreference::CharacterInput
            {
                return;
            }
            let _ = weak.update(cx, |s, cx| {
                let Some(action) = s.recording else {
                    return;
                };
                cx.stop_propagation();
                let key = &event.keystroke;
                if key.is_modifier_key() {
                    return;
                }
                s.shortcut_error = None;
                if key.key == "escape" && !key.modifiers.modified() {
                    s.recording = None;
                } else {
                    match s.shortcuts.assign(action, key) {
                        Ok(()) => s.recording = None,
                        Err(error) => s.shortcut_error = Some(error),
                    }
                }
                cx.notify();
            });
        })
    }

    fn shortcut_group(&self, title: &'static str, category: Group, cx: &mut Context<Self>) -> Div {
        let actions = Shortcut::ALL
            .iter()
            .copied()
            .filter(|&action| group(action) == category);
        v_flex()
            .w_full()
            .flex_none()
            .child(
                div()
                    .h(px(25.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().link)
                    .child(title),
            )
            .children(actions.map(|action| {
                let active = self.recording == Some(action);
                h_flex()
                    .h(px(30.))
                    .w_full()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(action.label()),
                    )
                    .child(
                        ui::button(("shortcut", action as usize))
                            .small()
                            .h(px(25.))
                            .w(px(150.))
                            .when(active, |b| b.primary())
                            .accessibility_label(format!("修改「{}」快捷键", action.label()))
                            .label(if active {
                                "按下新组合".to_owned()
                            } else {
                                self.shortcuts.display(action)
                            })
                            .tooltip(self.shortcuts.hint(action, action.label()))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.recording = Some(action);
                                s.shortcut_error = None;
                                w.focus(&s.shortcut_focus, cx);
                                cx.notify();
                            })),
                    )
            }))
    }

    pub(super) fn shortcuts_page(&self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let scroll = w.use_state(cx, |_, _| ScrollHandle::new());
        let column = || v_flex().flex_1().min_w_0().gap(ui::INSET);
        let columns = h_flex()
            .w_full()
            .items_start()
            .gap(px(28.))
            .child(
                column()
                    .child(self.shortcut_group("工作台", Group::Workbench, cx))
                    .child(self.shortcut_group("编辑器", Group::Editor, cx)),
            )
            .child(
                column()
                    .child(self.shortcut_group("变更与历史", Group::History, cx))
                    .child(self.shortcut_group("命令行", Group::Terminal, cx)),
            );
        v_flex()
            .size_full()
            .track_focus(&self.shortcut_focus)
            .gap(ui::SPACE)
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(cx.theme().muted_foreground)
                            .child("点击键位后按下新组合，按 Esc 取消录制。"),
                    )
                    .child(
                        ui::button("shortcut-reset")
                            .small()
                            .label("恢复默认")
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.recording = None;
                                s.shortcut_error = None;
                                s.shortcuts = Shortcuts::default();
                                cx.notify();
                            })),
                    ),
            )
            .when_some(self.shortcut_error.as_ref(), |d, error| {
                d.child(
                    div()
                        .id("shortcut-error")
                        .test_support()
                        .flex_none()
                        .text_color(cx.theme().danger)
                        .text_ellipsis()
                        .child(error.clone()),
                )
            })
            .child(
                div()
                    .id("shortcut-list")
                    .flex_1()
                    .min_h_0()
                    .track_scroll(scroll.read(cx))
                    .pr(ui::PADDING)
                    .overflow_y_scroll()
                    .child(columns),
            )
            .child(ui::scrollbar(scroll.read(cx)))
    }
}
