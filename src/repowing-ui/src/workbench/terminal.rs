mod completion;
mod connection;
mod screen;
mod tabs;

use super::*;
use connection::{Connection, Request};
use gpui_kit::base::ElementExt as _;
use repowing_terminal::TerminalEvent;
pub(super) use tabs::Panels;
#[cfg(all(test, windows))]
pub(super) use tabs::Snapshot;

const INPUT_HEIGHT: Pixels = px(30.);

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
enum Phase {
    Starting,
    Ready,
    Running,
    Ended,
}

struct Console {
    screen_focus: FocusHandle,
    selection: screen::Selection,
    backend: BackendState,
    completion: completion::Completion,
    path: String,
    cwd: String,
    phase: Phase,
    message: String,
    input: Entity<InputState>,
    history: Vec<String>,
    recalled: Option<usize>,
    draft: String,
    vt: vt100::Parser<screen::Replies>,
    connection: Option<Connection>,
}

impl Console {
    fn new(path: String, backend: BackendState, w: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("输入命令或交互回复…"));
        // Cursor and selection changes can invalidate a visible prediction without editing.
        cx.observe(&input, |s, _, cx| {
            if s.completion.pending() {
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&input, |s, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                s.recalled = None;
                s.complete(false, cx);
            } else if matches!(event, InputEvent::Blur) {
                s.completion = Default::default();
                cx.notify();
            } else if matches!(event, InputEvent::Focus) {
                s.selection = Default::default();
                cx.notify();
            }
        })
        .detach();
        Self {
            screen_focus: cx.focus_handle(),
            selection: Default::default(),
            backend,
            completion: Default::default(),
            cwd: path.clone(),
            phase: Phase::Starting,
            message: String::new(),
            input,
            history: vec![],
            recalled: None,
            draft: String::new(),
            vt: screen::parser(),
            connection: Some(Connection::start(path.clone(), w, cx)),
            path,
        }
    }

    fn send(&mut self, request: Request) -> bool {
        if let Some(connection) = &self.connection
            && connection.requests.try_send(request).is_ok()
        {
            self.message.clear();
            true
        } else {
            self.message = "终端暂时无法接收输入，请稍后重试".into();
            false
        }
    }

    fn receive(&mut self, event: TerminalEvent, w: &mut Window, cx: &mut Context<Self>) {
        match event {
            TerminalEvent::Data { data } => {
                self.selection = Default::default();
                self.vt.process(&data);
                let reply = std::mem::take(&mut self.vt.callbacks_mut().0);
                if !reply.is_empty() {
                    self.send(Request::Input(reply));
                }
            }
            TerminalEvent::Ready { cwd } => {
                self.cwd = cwd;
                // A half-written reply must never become a new shell command.
                if self.phase == Phase::Running {
                    self.set_input("", w, cx);
                }
                self.phase = Phase::Ready;
            }
            TerminalEvent::Busy => self.phase = Phase::Running,
            TerminalEvent::Exit { code } => {
                self.finish(format!("会话已结束，退出码 {code}"), w, cx)
            }
            TerminalEvent::Error { message } => self.finish(message, w, cx),
        }
    }

    fn finish(&mut self, message: String, w: &mut Window, cx: &mut Context<Self>) {
        self.completion = Default::default();
        self.phase = Phase::Ended;
        self.message = message;
        self.set_input("", w, cx);
        self.connection = None;
    }

    fn set_input(&self, value: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value(value.to_owned(), w, cx);
            input.set_selected_range(value.len()..value.len(), cx);
        });
    }

    fn recall(&mut self, previous: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.phase != Phase::Ready || self.history.is_empty() {
            return;
        }
        let index = self.recalled.unwrap_or(self.history.len());
        if self.recalled.is_none() {
            self.draft = self.input.read(cx).value().to_string();
        }
        let next = if previous {
            index.saturating_sub(1)
        } else {
            index + 1
        };
        self.recalled = (next < self.history.len()).then_some(next);
        self.completion = Default::default();
        self.set_input(self.history.get(next).unwrap_or(&self.draft), w, cx);
    }

    fn submit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        if input.is_composing() || !matches!(self.phase, Phase::Ready | Phase::Running) {
            return;
        }
        let line = input.value().to_string();
        if self.phase == Phase::Ready && line.trim().is_empty() {
            return;
        }
        if line.chars().any(char::is_control) {
            self.message = "每次只能发送一行不含控制字符的文本".into();
            cx.notify();
            return;
        }
        if self.send(Request::Input(format!("{line}\r"))) {
            if self.phase == Phase::Ready {
                self.history.retain(|v| v != &line);
                if self.history.len() >= 100 {
                    self.history.remove(0);
                }
                self.history.push(line);
            }
            self.phase = Phase::Running;
            self.completion = Default::default();
            self.recalled = None;
            self.draft.clear();
            self.set_input("", w, cx);
            self.vt.screen_mut().set_scrollback(0);
        }
        self.input.update(cx, |input, cx| input.focus(w, cx));
        cx.notify();
    }

    fn interrupt(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.phase == Phase::Running {
            self.send(Request::Input("\x03".into()));
            self.input.update(cx, |i, cx| i.focus(w, cx));
            cx.notify();
        }
    }

    fn scroll(&mut self, delta: isize, cx: &mut Context<Self>) {
        let screen = self.vt.screen_mut();
        self.selection = Default::default();
        screen.set_scrollback(screen.scrollback().saturating_add_signed(delta));
        cx.notify();
    }

    fn can_handle(&self, action: Shortcut, w: &Window, cx: &App) -> bool {
        use Shortcut::*;
        let input = self.input.read(cx);
        if input.is_composing() || !input.focus_handle(cx).is_focused(w) {
            return false;
        }
        match action {
            TerminalExecute => matches!(self.phase, Phase::Ready | Phase::Running),
            TerminalInterrupt => self.phase == Phase::Running && input.selected_range().is_empty(),
            TerminalAcceptPrediction => self.prediction(cx).is_some(),
            TerminalDismiss => self.completion.pending(),
            TerminalPrevious | TerminalNext | TerminalSuggestions | TerminalAccept => {
                self.phase == Phase::Ready
            }
            _ => false,
        }
    }

    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        let screen = self.screen_focus.is_focused(w);
        if screen
            && event.keystroke.key == "c"
            && event.keystroke.modifiers == Modifiers::secondary_key(cx)
        {
            self.copy_selection(cx);
            cx.stop_propagation();
            return;
        }
        if input.is_composing()
            || event.prefer_character_input
            || !(screen || input.focus_handle(cx).is_focused(w))
            || event.keystroke.modifiers != Modifiers::default()
        {
            return;
        }
        let rows = self.vt.screen().size().0.get() as isize;
        match event.keystroke.key.as_str() {
            "pageup" => self.scroll(rows, cx),
            "pagedown" => self.scroll(-rows, cx),
            "escape" if screen => {
                self.selection = Default::default();
                if self.phase != Phase::Ended {
                    self.input.update(cx, |i, cx| i.focus(w, cx));
                }
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }
    fn resize(&mut self, cols: u16, rows: u16, cx: &mut Context<Self>) {
        let size = self.vt.screen().size();
        if size.0.get() == rows && size.1.get() == cols {
            return;
        }
        if self.phase != Phase::Ended && self.send(Request::Size(cols, rows)) {
            self.selection = Default::default();
            self.vt
                .set_size(rows.try_into().unwrap(), cols.try_into().unwrap());
            cx.notify();
        }
    }
}

impl Render for Console {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let phase = self.phase;
        let (line, column) = screen::metrics(cx);
        let status = match phase {
            Phase::Starting => "正在启动…",
            Phase::Ready => repowing_terminal::shell_name(),
            Phase::Running => "运行中",
            Phase::Ended => "已退出",
        };
        let view = cx.weak_entity();
        let size = self.vt.screen().size();
        v_flex()
            .relative()
            .size_full()
            .min_h_0()
            .px_2()
            .pb(ui::GAP)
            .overflow_hidden()
            .capture_key_down(cx.listener(Self::key))
            .child(
                h_flex()
                    .flex_none()
                    .h(px(21.))
                    .gap_2()
                    .text_size(px(11.))
                    .text_color(cx.theme().muted_foreground)
                    .child(status)
                    .child(div().flex_1().min_w_0().text_ellipsis().child(
                        if self.message.is_empty() {
                            self.warning(cx).unwrap_or(&self.cwd).to_owned()
                        } else {
                            self.message.clone()
                        },
                    ))
                    .when(self.selection.active(), |d| {
                        d.child(
                            ui::button("copy-selection")
                                .ghost()
                                .xsmall()
                                .label("复制选区")
                                .tooltip(if cfg!(target_os = "macos") {
                                    "复制选中的输出 (⌘C)"
                                } else {
                                    "复制选中的输出 (Ctrl+C)"
                                })
                                .on_click(cx.listener(|s, _, _, cx| s.copy_selection(cx))),
                        )
                    })
                    .child(
                        ui::button("copy-screen")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Copy))
                            .tooltip("复制当前屏幕")
                            .on_click(cx.listener(|s, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    s.vt.screen().contents(),
                                ))
                            })),
                    )
                    .when(self.vt.screen().scrollback() > 0, |d| {
                        d.child(
                            ui::button("terminal-bottom")
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(IconName::ArrowDownToLine))
                                .tooltip("回到最新输出")
                                .on_click(cx.listener(|s, _, _, cx| s.scroll(isize::MIN, cx))),
                        )
                    }),
            )
            .child(
                v_flex()
                    .id("terminal-screen")
                    .track_focus(&self.screen_focus)
                    .cursor_text()
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|s, _, _, _| s.selection.finish()),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|s, _, _, _| s.selection.finish()),
                    )
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .font_family(crate::theme::MONO_FONT)
                    .text_size(cx.theme().mono_font_size)
                    .line_height(px(line))
                    .on_scroll(cx.listener(move |s, event: &ScrollEvent, _, cx| {
                        let delta = f32::from(event.delta.pixel_delta(px(line)).y) / line;
                        if delta != 0. {
                            s.scroll((delta.signum() * delta.abs().ceil()) as isize, cx);
                        }
                        cx.stop_propagation();
                    }))
                    .on_prepaint(move |bounds, w, cx| {
                        let cols = ((f32::from(bounds.size.width) / column) as u16).clamp(10, 500);
                        let rows = ((f32::from(bounds.size.height) / line) as u16).clamp(2, 200);
                        if (size.0.get(), size.1.get()) != (rows, cols)
                            && bounds.size.width > px(0.)
                            && phase != Phase::Ended
                        {
                            w.defer(cx, move |_, cx| {
                                let _ = view.update(cx, |s, cx| s.resize(cols, rows, cx));
                            });
                        }
                    })
                    .children(self.rows(cx)),
            )
            .child(
                h_flex()
                    .flex_none()
                    .w_full()
                    .h(INPUT_HEIGHT)
                    .gap_1()
                    .when(phase == Phase::Ended, |d| {
                        d.child(
                            ui::button("terminal-restart")
                                .small()
                                .label("重新启动")
                                .on_click(cx.listener(|s, _, w, cx| {
                                    *s = Self::new(s.path.clone(), s.backend.clone(), w, cx);
                                    s.input.update(cx, |input, cx| input.focus(w, cx));
                                    cx.notify();
                                })),
                        )
                    })
                    .when(phase != Phase::Ended, |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .relative()
                                .child(Input::new(&self.input).id("terminal-input").small())
                                .children(self.prediction_view(w, cx)),
                        )
                        .child(
                            ui::button("terminal-submit")
                                .ghost()
                                .small()
                                .label(if phase == Phase::Running {
                                    "回复"
                                } else {
                                    "执行"
                                })
                                .disabled(phase == Phase::Starting)
                                .on_click(cx.listener(|s, _, w, cx| s.submit(w, cx))),
                        )
                        .child(
                            ui::button("terminal-interrupt")
                                .ghost()
                                .small()
                                .label("中止")
                                .disabled(phase != Phase::Running)
                                .on_click(cx.listener(|s, _, w, cx| s.interrupt(w, cx))),
                        )
                    }),
            )
            .children(self.choices(w, cx))
    }
}
