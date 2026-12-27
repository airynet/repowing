use super::*;
use gpui_kit::base::{SelectableText, TextSelection};

#[derive(Default)]
pub(in crate::workbench) struct Panels {
    groups: HashMap<String, Group>,
}

#[derive(Default)]
struct Group {
    sessions: Vec<(usize, Entity<Console>)>,
    selected: Option<usize>,
    last: usize,
    scroll: ScrollHandle,
}

#[cfg(test)]
#[derive(Debug)]
pub(in crate::workbench) struct Snapshot {
    pub ready: bool,
    pub ended: bool,
    pub screen: String,
    pub input: String,
    pub cwd: String,
    pub message: String,
    pub warning: Option<&'static str>,
    pub size: (u16, u16),
    pub scroll: usize,
}

impl Workbench {
    #[cfg(all(test, windows))]
    pub(in crate::workbench) fn terminal_input(&self, cx: &App) -> Entity<InputState> {
        self.active_terminal().unwrap().read(cx).input.clone()
    }

    #[cfg(test)]
    pub(in crate::workbench) fn terminal_snapshot(&self, cx: &App) -> Option<Snapshot> {
        self.active_terminal().map(|view| {
            let s = view.read(cx);
            let screen = s.vt.screen();
            Snapshot {
                ready: s.phase == Phase::Ready,
                ended: s.phase == Phase::Ended,
                screen: screen.contents(),
                input: s.input.read(cx).value().to_string(),
                cwd: s.cwd.clone(),
                message: s.message.clone(),
                warning: s.warning(cx),
                size: (screen.size().0.get(), screen.size().1.get()),
                scroll: screen.scrollback(),
            }
        })
    }
    fn terminal_group(&self) -> Option<&Group> {
        self.terminals.groups.get(&self.repo.as_ref()?.path)
    }

    fn active_terminal(&self) -> Option<&Entity<Console>> {
        let group = self.terminal_group()?;
        let selected = group.selected?;
        group
            .sessions
            .iter()
            .find(|(n, _)| *n == selected)
            .map(|(_, view)| view)
    }

    pub(in crate::workbench) fn terminal_input_height(&self) -> Pixels {
        if !self.layout.hide_output && !self.refresh_required && self.active_terminal().is_some() {
            INPUT_HEIGHT + ui::GAP
        } else {
            px(0.)
        }
    }

    pub(in crate::workbench) fn terminal_focused(&self, w: &Window, cx: &App) -> bool {
        !self.layout.hide_output
            && self.active_terminal().is_some_and(|v| {
                let s = v.read(cx);
                s.screen_focus.is_focused(w) || s.input.read(cx).focus_handle(cx).is_focused(w)
            })
    }

    pub(in crate::workbench) fn can_handle_terminal(
        &self,
        action: Shortcut,
        w: &Window,
        cx: &App,
    ) -> bool {
        self.active_terminal()
            .is_some_and(|v| v.read(cx).can_handle(action, w, cx))
    }

    pub(in crate::workbench) fn terminal_action(
        &self,
        action: Shortcut,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(view) = self.active_terminal() {
            view.update(cx, |s, cx| match action {
                Shortcut::TerminalExecute => s.submit(w, cx),
                Shortcut::TerminalInterrupt => s.interrupt(w, cx),
                _ => s.completion_key(action, w, cx),
            });
        }
    }

    pub(in crate::workbench) fn pending_terminals(&self, cx: &App) -> Vec<String> {
        self.terminals
            .groups
            .iter()
            .flat_map(|(path, group)| {
                group
                    .sessions
                    .iter()
                    .filter(|(_, v)| matches!(v.read(cx).phase, Phase::Starting | Phase::Running))
                    .map(move |(n, _)| format!("命令行 {n} 仍在运行 · {path}"))
            })
            .collect()
    }

    pub(in crate::workbench) fn show_logs(&mut self) {
        self.layout.hide_output = false;
        if let Some(repo) = &self.repo
            && let Some(group) = self.terminals.groups.get_mut(&repo.path)
        {
            group.selected = None;
        }
    }

    pub(in crate::workbench) fn open_terminal(
        &mut self,
        new: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = &self.repo else { return };
        if self.busy.is_some() || !repowing_terminal::shell_available() {
            return;
        }
        let path = repo.path.clone();
        let group = self.terminals.groups.entry(path.clone()).or_default();
        if new || group.sessions.is_empty() {
            let n = group.sessions.last().map_or(1, |(n, _)| n + 1);
            let view = cx.new(|cx| Console::new(path, self.backend.clone(), w, cx));
            group.sessions.push((n, view));
            group.last = n;
            if group.sessions.len() == 1 {
                self.layout.output_height =
                    Some(self.layout.output_height.unwrap_or(240.).max(150.));
                self.layout_id += 1;
            }
        }
        let last = group.last;
        self.layout.hide_output = false;
        self.choose_terminal(last, w, cx);
        self.persist(cx);
    }

    fn choose_terminal(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else { return };
        let Some(group) = self.terminals.groups.get_mut(&repo.path) else {
            return;
        };
        if let Some(index) = group.sessions.iter().position(|(n, _)| *n == id) {
            group.selected = Some(id);
            group.last = id;
            group.scroll.scroll_to_item(index);
            group.sessions[index]
                .1
                .read(cx)
                .input
                .clone()
                .update(cx, |i, cx| i.focus(w, cx));
            cx.notify();
        }
    }

    fn close_terminal(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.terminal_group() else {
            return;
        };
        let Some((_, view)) = group.sessions.iter().find(|(n, _)| *n == id) else {
            return;
        };
        if matches!(view.read(cx).phase, Phase::Starting | Phase::Running) {
            self.confirm_as(
                ButtonVariant::Danger,
                "关闭命令行？",
                "正在运行的命令和子进程将被终止。",
                w,
                cx,
                move |s, w, cx| s.remove_terminal(id, w, cx),
            );
        } else {
            self.remove_terminal(id, w, cx);
        }
    }

    fn remove_terminal(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else { return };
        let Some(group) = self.terminals.groups.get_mut(&repo.path) else {
            return;
        };
        let Some(index) = group.sessions.iter().position(|(n, _)| *n == id) else {
            return;
        };
        let (_, view) = group.sessions.remove(index);
        view.update(cx, |s, _| s.connection = None);
        if group.sessions.is_empty() {
            self.terminals.groups.remove(&repo.path);
            self.layout_id += 1;
            w.focus(&self.output_focus, cx);
        } else if group.last == id {
            group.last = group.sessions[index.min(group.sessions.len() - 1)].0;
            if group.selected == Some(id) {
                let last = group.last;
                self.choose_terminal(last, w, cx);
            }
        }
        cx.notify();
    }

    pub(in crate::workbench) fn output_min_height(&self) -> f32 {
        if self.terminal_group().is_some() {
            150.
        } else {
            85.
        }
    }

    pub(in crate::workbench) fn output_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.active_terminal();
        let logs = active.is_none();
        let scroll = &self.output_scroll;
        if logs && scroll.max_offset().y + scroll.offset().y <= px(1.) {
            scroll.scroll_to_bottom();
        }
        v_flex()
            .size_full()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                ui::panel_tab_bar(cx)
                    .id("output-tab-bar")
                    .test_support()
                    .h(px(32.))
                    .child(
                        ui::tab("logs-tab-frame", logs, cx).h_full().child(
                            ui::tab_title("show-logs", cx)
                                .xsmall()
                                .label("输出")
                                .on_click(cx.listener(|s, _, w, cx| {
                                    s.show_logs();
                                    w.focus(&s.output_focus, cx);
                                    cx.notify();
                                })),
                        ),
                    )
                    .child(
                        h_flex()
                            .id("terminal-tabs")
                            .h_full()
                            .flex_1()
                            .min_w_0()
                            .overflow_x_scroll()
                            .when_some(self.terminal_group(), |d, group| {
                                d.track_scroll(&group.scroll)
                                    .children(group.sessions.iter().map(|&(id, _)| {
                                        ui::tab(
                                            ("terminal-frame", id),
                                            group.selected == Some(id),
                                            cx,
                                        )
                                        .h_full()
                                        .pr_1()
                                        .child(
                                            ui::tab_title(("terminal-tab", id), cx)
                                                .xsmall()
                                                .label(format!("命令行 {id}"))
                                                .on_click(cx.listener(move |s, _, w, cx| {
                                                    s.choose_terminal(id, w, cx)
                                                })),
                                        )
                                        .child(
                                            ui::close_button(("terminal-close", id), "关闭会话")
                                                .on_click(cx.listener(move |s, _, w, cx| {
                                                    s.close_terminal(id, w, cx)
                                                })),
                                        )
                                    }))
                            }),
                    )
                    .when(
                        self.repo.is_some() && repowing_terminal::shell_available(),
                        |d| {
                            d.child(
                                ui::button("new-terminal")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::Plus))
                                    .tooltip(format!(
                                        "新建 {} 命令行",
                                        repowing_terminal::shell_name()
                                    ))
                                    .disabled(self.busy.is_some())
                                    .on_click(
                                        cx.listener(|s, _, w, cx| s.open_terminal(true, w, cx)),
                                    ),
                            )
                        },
                    )
                    .when(logs, |d| {
                        d.child(
                            ui::button("copy-logs")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::Copy))
                                .tooltip("复制全部输出")
                                .disabled(self.output.trim_end().is_empty())
                                .on_click(cx.listener(|s, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        s.output.trim_end().to_owned(),
                                    ));
                                })),
                        )
                        .child(
                            ui::button("logs-bottom")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::ArrowDownToLine))
                                .tooltip("回到底部并跟随新输出")
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.output_scroll.scroll_to_bottom();
                                    cx.notify();
                                })),
                        )
                        .child(
                            ui::button("clear").ghost().xsmall().label("清空").on_click(
                                cx.listener(|s, _, w, cx| {
                                    TextSelection::clear(w, cx);
                                    s.output.clear();
                                    s.output_scroll.scroll_to_bottom();
                                    cx.notify();
                                }),
                            ),
                        )
                    }),
            )
            .child(if let Some(terminal) = active {
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(terminal.clone())
                    .into_any_element()
            } else {
                div()
                    .id("logs")
                    .track_focus(&self.output_focus)
                    .cursor_text()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, w, cx| {
                            w.focus(&s.output_focus, cx);
                        }),
                    )
                    .test_support()
                    .track_scroll(scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_2()
                    .font_family(crate::theme::MONO_FONT)
                    .text_size(cx.theme().mono_font_size - px(1.))
                    .text_color(cx.theme().muted_foreground)
                    .child(SelectableText::new(
                        "output-text",
                        self.output.trim_end().to_owned(),
                    ))
                    .into_any_element()
            })
            .when(logs, |d| d.child(ui::scrollbar(scroll)))
    }
}
