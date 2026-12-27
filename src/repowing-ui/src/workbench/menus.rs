use super::*;
use crate::ui::menu::{DropdownMenu, PopupMenuItem};

#[derive(Clone, Copy)]
pub(super) enum Panel {
    Left,
    Right,
    Output,
    Reset,
}

#[derive(Clone)]
pub(super) struct Menu(pub WeakEntity<Workbench>, pub usize);

impl Menu {
    pub(super) fn action(
        &self,
        title: impl Into<SharedString>,
        f: impl Fn(&mut Workbench, &mut Window, &mut Context<Workbench>) + 'static,
    ) -> PopupMenuItem {
        let owner = self.0.clone();
        let layout_id = self.1;
        PopupMenuItem::new(title, move |w, cx| {
            let _ = owner.update(cx, |s, cx| {
                if s.layout_id == layout_id {
                    f(s, w, cx);
                }
            });
        })
    }
}

impl Workbench {
    pub(super) fn remote_menu(
        &self,
        repo: &Repository,
        selected: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let menu = Menu(cx.weak_entity(), self.layout_id);
        let remotes: Vec<_> = repo.remotes.iter().map(|r| r.name.clone()).collect();
        let selected = selected.to_owned();
        let path = repo.path.clone();
        ui::button("push-target")
            .small()
            .ghost()
            .label(selected.clone())
            .icon(Icon::new(IconName::ChevronDown))
            .tooltip("选择推送目标，拉取仍使用当前分支的上游")
            .disabled(self.busy.is_some())
            .dropdown_menu(&self.popup, cx, move |mut popup, _, _| {
                for name in &remotes {
                    let target = name.clone();
                    let path = path.clone();
                    popup = popup.item(
                        menu.action(name.clone(), move |s, _, cx| {
                            s.prefs.push_remotes.insert(path.clone(), target.clone());
                            s.persist(cx);
                        })
                        .checked(name == &selected),
                    );
                }
                popup
            })
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn menus(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let file = Menu(cx.weak_entity(), self.layout_id);
        let repository = file.clone();
        let view = file.clone();
        let busy = self.busy.is_some();
        let opened = self.repo.is_some();
        let font_px = self.prefs.font_px();
        let keys = &self.prefs.shortcuts;
        let open = keys.display(Shortcut::OpenRepository);
        let refresh = keys.display(Shortcut::Refresh);
        let terminal = keys.display(Shortcut::OpenTerminal);
        let recent = self.prefs.recent.clone();
        let pinned = self.prefs.pinned.clone();
        let is_pinned = self.repo.as_ref().is_some_and(|r| pinned.contains(&r.path));
        let startup = self
            .repo
            .as_ref()
            .is_some_and(|r| self.prefs.startup.as_ref() == Some(&r.path));
        let organize = !busy && self.repo.as_ref().is_some_and(rebase::available);
        let lease = self.repo.as_ref().is_some_and(|repo| {
            repo.has_head && !repo.detached && repo.operation.is_none() && !repo.remotes.is_empty()
        });
        h_flex()
            .flex_none()
            .gap(ui::GAP)
            // Exclude the menu strip from the title bar's native drag area. Consume
            // presses too, in case Windows still has the previous caption hit test.
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                w.prevent_default();
                cx.stop_propagation();
            })
            .child(
                ui::button("file-menu")
                    .ghost()
                    .small()
                    .label("文件")
                    .dropdown_menu(&self.popup, cx, move |menu, _, _| {
                        menu.item(
                            file.action("打开仓库", Workbench::choose)
                                .shortcut(open.clone())
                                .disabled(busy),
                        )
                        .when(!recent.is_empty() && !busy, |menu| {
                            let file = file.clone();
                            let recent = recent.clone();
                            let pinned = pinned.clone();
                            menu.submenu("最近打开", move |mut menu| {
                                for path in &recent {
                                    let open = path.clone();
                                    menu = menu.item(
                                        file.action(path.clone(), move |s, w, cx| {
                                            s.switch(Some(open.clone()), w, cx)
                                        })
                                        .when(pinned.contains(path), |item| {
                                            item.icon(Icon::new(IconName::Pin))
                                        }),
                                    );
                                }
                                menu
                            })
                        })
                        .item(
                            file.action("初始化仓库", |s, w, cx| {
                                s.create_dialog(false, w, cx)
                            })
                            .disabled(busy),
                        )
                        .item(
                            file.action("克隆仓库", |s, w, cx| s.create_dialog(true, w, cx))
                                .disabled(busy),
                        )
                        .separator()
                        .item(file.action("设置", Workbench::open_settings).disabled(busy))
                        .item(
                            file.action("关闭仓库", |s, w, cx| s.switch(None, w, cx))
                                .disabled(!opened || busy),
                        )
                        .item(file.action("退出", Workbench::exit))
                    }),
            )
            .child(
                ui::button("repo-menu")
                    .ghost()
                    .small()
                    .label("仓库")
                    .disabled(!opened)
                    .dropdown_menu(&self.popup, cx, move |menu, _, cx| {
                        menu.item(
                            repository
                                .action("刷新", Workbench::refresh)
                                .shortcut(refresh.clone())
                                .disabled(busy),
                        )
                        .item(
                            repository
                                .action("固定当前仓库", |s, _, cx| {
                                    if let Some(r) = &s.repo {
                                        s.prefs.toggle_pin(&r.path);
                                        s.persist(cx);
                                    }
                                })
                                .checked(is_pinned),
                        )
                        .item(
                            repository
                                .action("启动时打开此仓库", |s, _, cx| {
                                    if let Some(r) = &s.repo {
                                        s.prefs.startup = (s.prefs.startup.as_ref()
                                            != Some(&r.path))
                                        .then(|| r.path.clone());
                                        s.persist(cx);
                                    }
                                })
                                .checked(startup),
                        )
                        .separator()
                        .item(
                            repository
                                .action("远程库管理", |s, w, cx| {
                                    s.manage(management::Request::Remotes, w, cx)
                                })
                                .disabled(busy),
                        )
                        .item(
                            repository
                                .action("本地标签", |s, w, cx| {
                                    s.manage(management::Request::Tags, w, cx)
                                })
                                .disabled(busy),
                        )
                        .item(
                            repository
                                .action("工作树管理", |s, w, cx| {
                                    s.manage(management::Request::Trees, w, cx)
                                })
                                .disabled(busy),
                        )
                        .item(
                            repository
                                .action("Reflog 恢复", |s, w, cx| {
                                    s.manage(management::Request::Log(Default::default()), w, cx)
                                })
                                .disabled(busy),
                        )
                        .separator()
                        .when(organize, |menu| {
                            let owner = repository.clone();
                            let targets = owner
                                .0
                                .upgrade()
                                .and_then(|view| {
                                    view.read(cx).repo.as_ref().map(|r| {
                                        r.branches
                                            .iter()
                                            .filter(|b| !b.current && !b.remote)
                                            .cloned()
                                            .collect::<Vec<_>>()
                                    })
                                })
                                .unwrap_or_default();
                            menu.when(!targets.is_empty(), |menu| {
                                menu.submenu("变基当前分支到", move |mut menu| {
                                    for target in &targets {
                                        let branch = target.clone();
                                        menu = menu.item(
                                            owner.action(branch.name.clone(), move |s, w, cx| {
                                                s.rebase_branch(&branch, w, cx)
                                            }),
                                        );
                                    }
                                    menu
                                })
                            })
                        })
                        .item(
                            repository
                                .action("整理提交", Workbench::organize)
                                .disabled(!organize),
                        )
                        .item(
                            repository
                                .action("受保护推送", Workbench::lease_push)
                                .danger()
                                .disabled(busy || !lease),
                        )
                    }),
            )
            .child(
                ui::button("view-menu")
                    .ghost()
                    .small()
                    .label("视图")
                    .dropdown_menu(&self.popup, cx, move |menu, _, _| {
                        menu.submenu("界面和命令行字号", {
                            let view = view.clone();
                            move |mut menu| {
                                for size in 11..=16 {
                                    menu = menu.item(
                                        view.action(format!("{size} px"), move |s, w, cx| {
                                            s.set_font_px(size, w, cx)
                                        })
                                        .checked(size == font_px),
                                    );
                                }
                                menu
                            }
                        })
                        .item(
                            view.action("重置面板布局", |s, _, cx| {
                                s.toggle(Panel::Reset, cx)
                            }),
                        )
                        .separator()
                        .item(
                            view.action("打开命令行", |s, w, cx| {
                                s.open_terminal(false, w, cx)
                            })
                            .shortcut(terminal.clone())
                            .disabled(!opened || busy),
                        )
                        .item(
                            view.action("新建命令行", |s, w, cx| s.open_terminal(true, w, cx))
                                .disabled(!opened || busy),
                        )
                    }),
            )
    }

    pub(super) fn toggle(&mut self, panel: Panel, cx: &mut Context<Self>) {
        match panel {
            Panel::Left => self.layout.hide_left = !self.layout.hide_left,
            Panel::Right => self.layout.hide_right = !self.layout.hide_right,
            Panel::Output => self.layout.hide_output = !self.layout.hide_output,
            Panel::Reset => {
                self.layout = Layout::default();
                self.reset_changes();
                self.layout_id += 1;
            }
        }
        if matches!(panel, Panel::Left | Panel::Reset) {
            self.update_tree(false, cx);
        }
        self.persist(cx);
    }
}
