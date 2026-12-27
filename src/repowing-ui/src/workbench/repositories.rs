use super::*;
use gpui_kit::component::{WindowExt, button::ButtonCustomVariant};

impl Workbench {
    pub(super) fn choose(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some("选择仓库…");
        self.view_load = None;
        cx.notify();
        let result = cx.prompt_for_paths(directory_options("打开 Git 仓库"));
        cx.spawn_in(w, async move |this, cx| {
            let selection = result.await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.busy = None;
                match selection {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            s.switch(Some(git::display_path(path)), w, cx);
                        }
                    }
                    Ok(Err(error)) => s.error(AppError::new("打开目录失败", error.to_string())),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn switch(&mut self, path: Option<String>, w: &mut Window, cx: &mut Context<Self>) {
        self.leave(w, cx, move |s, w, cx| {
            if let Some(path) = path {
                s.open(path, w, cx);
            } else {
                s.repo = None;
                s.reset_changes();
                s.reset_files(w, cx);
                s.refresh_required = false;
                s.amend = false;
                s.view_load = None;
                s.layout = s.prefs.defaults.clone();
                s.layout_id += 1;
                s.set_history(history::Loaded::default(), history::Query::default(), false);
                w.set_window_title("repowing · Git 工作台");
                w.focus(&s.recent_focus, cx);
                cx.notify();
            }
        });
    }

    fn leave(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        let mut warnings = Vec::new();
        if let Some(repo) = &self.repo
            && !self.pending_drafts(Some(&repo.path), cx).is_empty()
        {
            warnings.push(format!("{} 的提交草稿将保留在本次会话中。", repo.name));
        }
        let mut pending = self.tabs.unsaved();
        if let Some(merge) = &self.conflict {
            if merge.composing(cx) {
                return;
            }
            if merge.dirty() {
                pending.push(format!("合并结果 · {}", merge.path));
            }
        }
        if !pending.is_empty() {
            warnings.push(format!(
                "离开后将放弃以下未保存的文件编辑。\n{}",
                pending.join("\n")
            ));
        }
        if !warnings.is_empty() {
            self.confirm_as(
                if pending.is_empty() {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Danger
                },
                "离开当前仓库？",
                &warnings.join("\n"),
                w,
                cx,
                action,
            );
        } else {
            action(self, w, cx);
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn exit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.can_close(w, cx) {
            w.remove_window();
        }
    }

    pub(super) fn can_close(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        self.confirm_close(false, w, cx)
    }

    pub(super) fn confirm_close(
        &mut self,
        quitting: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(label) = self.busy {
            if label != "等待确认" {
                let warning = format!("暂时无法退出，{label} 请等待任务结束或取消任务。");
                self.log(&warning);
                self.toasts.show(Notice::Warning, &warning);
                cx.notify();
            }
            return false;
        }
        if w.has_active_dialog(cx) || self.conflict.as_ref().is_some_and(|m| m.composing(cx)) {
            return false;
        }
        let mut pending = self.pending_drafts(None, cx);
        let running = self.pending_terminals(cx);
        let title = if cfg!(target_os = "macos") && !quitting {
            if running.is_empty() {
                "放弃以下未保存的内容并关闭窗口？"
            } else {
                "结束运行中的命令、放弃未保存内容并关闭窗口？"
            }
        } else if running.is_empty() {
            "放弃以下未保存的内容并退出？"
        } else {
            "结束运行中的命令、放弃未保存内容并退出？"
        };
        pending.extend(running);
        pending.extend(self.tabs.unsaved());
        if let Some(merge) = &self.conflict
            && merge.dirty()
        {
            pending.push(format!("合并结果 · {}", merge.path));
        }
        if pending.is_empty() {
            self.remember_window(w, cx);
            return true;
        }
        pending.sort_unstable();
        let detail = pending.join("\n");
        self.confirm_as(
            ButtonVariant::Danger,
            title,
            &detail,
            w,
            cx,
            move |s, w, cx| {
                s.remember_window(w, cx);
                #[cfg(target_os = "macos")]
                if quitting {
                    macos::quit(cx);
                    return;
                }
                w.remove_window();
            },
        );
        false
    }

    fn remember_window(&mut self, w: &Window, cx: &mut Context<Self>) {
        // Use the restore bounds, even if the window is currently maximized.
        let bounds = w.window_bounds();
        let size = bounds.get_bounds().size;
        let width = f32::from(size.width).round() as u32;
        let height = f32::from(size.height).round() as u32;
        if width >= 1050 && height >= 680 {
            self.prefs.window_size = Some([width, height]);
            self.prefs.maximized = matches!(bounds, WindowBounds::Maximized(_));
            self.persist(cx);
        }
    }

    pub(super) fn create_dialog(&mut self, clone: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let path = cx.new(|cx| InputState::new(w, cx).placeholder("目标目录的完整路径"));
        let url = clone
            .then(|| cx.new(|cx| InputState::new(w, cx).placeholder("远程 URL 或本地仓库路径")));
        let owner = cx.weak_entity();
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let path = path.clone();
            let target = path.clone();
            let url = url.clone();
            let owner = owner.clone();
            dialog
                .title(if clone {
                    "克隆仓库"
                } else {
                    "初始化仓库"
                })
                .description(if clone {
                    "目标目录应为空或尚未创建。"
                } else {
                    "将在指定目录中创建 Git 仓库，保留已有文件。"
                })
                .confirm()
                .ok_text(if clone { "克隆" } else { "初始化" })
                .child(
                    ui::dialog::fields()
                        .when_some(url.as_ref(), |d, input| {
                            d.child(Input::new(input).id("clone-url"))
                        })
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&path).id("destination")),
                                )
                                .child(directory_button("browse", target)),
                        ),
                )
                .on_ok(move |_, w, cx| {
                    if let Some(input) = &url
                        && input.read(cx).value().trim().is_empty()
                    {
                        return Self::invalid_field(
                            &owner,
                            input,
                            "请输入远程地址或本地仓库路径",
                            w,
                            cx,
                        );
                    }
                    if path.read(cx).value().trim().is_empty() {
                        return Self::invalid_field(&owner, &path, "请输入目标目录", w, cx);
                    }
                    let path = path.read(cx).value().trim().to_owned();
                    let url = url.as_ref().map(|v| v.read(cx).value().trim().to_owned());
                    let _ = owner.update(cx, |s, cx| s.create_repository(path, url, w, cx));
                    true
                })
        });
    }

    pub(super) fn create_repository(
        &mut self,
        path: String,
        url: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave(w, cx, move |s, w, cx| {
            let destination = path.clone();
            let task = if url.is_some() {
                let Some(task) = s.begin_task(cx) else { return };
                Some(task)
            } else {
                None
            };
            s.run(
                if url.is_some() {
                    "正在克隆仓库…"
                } else {
                    "正在初始化仓库…"
                },
                w,
                cx,
                move || match url {
                    Some(url) => git::clone_repository(&url, &destination, task.as_ref()),
                    None => git::init(&destination),
                },
                move |s, action, w, cx| {
                    s.log(&action.message);
                    s.toasts.show(Notice::Success, &action.message);
                    s.open(path, w, cx);
                },
            );
        });
    }

    pub(super) fn welcome_actions(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let busy = self.busy.is_some();
        v_flex()
            .flex_none()
            .w(px(180.))
            .gap_2()
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("开始"),
            )
            .child(
                ui::button("choose")
                    .w_full()
                    .primary()
                    .icon(Icon::new(IconName::FolderOpen))
                    .label("打开本地仓库")
                    .disabled(busy)
                    .on_click(cx.listener(|s, _, w, cx| s.choose(w, cx))),
            )
            .child(
                ui::button("initialize")
                    .w_full()
                    .label("初始化")
                    .disabled(busy)
                    .on_click(cx.listener(|s, _, w, cx| s.create_dialog(false, w, cx))),
            )
            .child(
                ui::button("clone")
                    .w_full()
                    .label("克隆")
                    .disabled(busy)
                    .on_click(cx.listener(|s, _, w, cx| s.create_dialog(true, w, cx))),
            )
    }

    fn recent_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let count = self.prefs.recent.len();
        if count == 0
            || !self.recent_focus.is_focused(w)
            || event.prefer_character_input
            || event.keystroke.modifiers != Modifiers::default()
        {
            return;
        }
        let cursor = self.recent_cursor.min(count - 1);
        self.recent_cursor = match event.keystroke.key.as_str() {
            "down" => (cursor + 1) % count,
            "up" => (cursor + count - 1) % count,
            "home" => 0,
            "end" => count - 1,
            "enter" if !event.is_held => {
                cx.stop_propagation();
                self.switch(Some(self.prefs.recent[cursor].clone()), w, cx);
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        self.recent_scroll.scroll_to_item(self.recent_cursor);
        cx.notify();
    }

    pub(super) fn recent_list(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let recent = &self.prefs.recent;
        let cursor = self.recent_cursor.min(recent.len().saturating_sub(1));
        let highlight = cx.theme().list_active;
        let button = ButtonCustomVariant::new(cx);
        let list = v_flex()
            .id("recent")
            .test_support()
            .track_focus(&self.recent_focus)
            .on_key_down(cx.listener(Self::recent_key))
            .track_scroll(&self.recent_scroll)
            .w_full()
            .min_h_0()
            .pr(ui::PADDING)
            .gap_2()
            .max_h(px(312.))
            .overflow_y_scroll()
            .when(recent.is_empty(), |d| {
                d.child(ui::hint("暂无最近仓库", cx).id("no-recent").test_support())
            })
            .children(recent.iter().enumerate().map(|(i, path)| {
                let pinned = self.prefs.pinned.contains(path);
                let open = path.clone();
                let pin = path.clone();
                let remove = path.clone();
                h_flex()
                    .id(("recent-row", i))
                    .test_support()
                    .w_full()
                    .gap_1()
                    .flex_none()
                    .rounded(ui::RADIUS)
                    .when(i == cursor, |row| row.bg(highlight))
                    .hover(move |row| row.bg(highlight))
                    .child(
                        ui::button(("recent", i))
                            .custom(button)
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .id(("recent-path", i))
                                    .test_support()
                                    .w_full()
                                    .min_w_0()
                                    .text_left()
                                    .text_ellipsis()
                                    .child(path.clone()),
                            )
                            .tooltip(path.clone())
                            .disabled(self.busy.is_some())
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.switch(Some(open.clone()), w, cx);
                            })),
                    )
                    .child(
                        ui::button(("pin", i))
                            .custom(button.hover_foreground(cx.theme().link))
                            .small()
                            .icon(Icon::new(if pinned {
                                IconName::PinOff
                            } else {
                                IconName::Pin
                            }))
                            .tooltip(if pinned {
                                "取消固定"
                            } else {
                                "固定仓库"
                            })
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.prefs.toggle_pin(&pin);
                                s.persist(cx);
                                w.focus(&s.recent_focus, cx);
                            })),
                    )
                    .child(
                        ui::button(("forget", i))
                            .custom(button.hover_foreground(cx.theme().danger))
                            .small()
                            .icon(Icon::new(IconName::X))
                            .tooltip("从最近打开中移除，保留磁盘文件")
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.prefs.forget(&remove);
                                s.persist(cx);
                                w.focus(&s.recent_focus, cx);
                            })),
                    )
            }));
        v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .border_l_1()
            .border_color(cx.theme().border)
            .pl_6()
            .gap_2()
            .child(
                div()
                    .pl_2p5()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("最近打开"),
            )
            .child(list)
            .child(ui::scrollbar(&self.recent_scroll))
    }
}

pub(super) fn directory_button(id: &'static str, target: Entity<InputState>) -> Button {
    ui::button(id).label("浏览").on_click(move |_, w, cx| {
        let result = cx.prompt_for_paths(directory_options("选择目标目录"));
        let target = target.clone();
        w.spawn(cx, async move |cx| {
            if let Ok(Ok(Some(paths))) = result.await
                && let Some(dir) = paths.first()
            {
                let _ = cx.update(|w, cx| {
                    target.update(cx, |input, cx| {
                        input.set_value(git::display_path(dir), w, cx)
                    })
                });
            }
        })
        .detach();
    })
}

fn directory_options(prompt: &'static str) -> PathPromptOptions {
    PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(prompt.into()),
    }
}
