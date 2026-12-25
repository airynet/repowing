use super::*;
use crate::ui::menu::{ContextMenuExt, DropdownMenu, PopupMenu};
use gpui_kit::component::spinner::Spinner;

#[derive(Clone, Copy)]
enum OptionKey {
    HideIgnored,
    IncludeIgnored,
    Content,
    Regex,
}

impl Workbench {
    pub(in crate::workbench) fn sidebar(
        &self,
        repo: &Repository,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let files = self.directory.visible;
        let header = ui::panel_tab_bar(cx)
            .id("sidebar-tab-bar")
            .test_support()
            .mb(ui::GAP)
            .children(
                [
                    (false, "show-branches", "分支"),
                    (true, "show-files", "目录"),
                ]
                .map(|(active, id, label)| {
                    ui::tab(("sidebar-tab", usize::from(active)), files == active, cx).child(
                        ui::tab_title(id, cx)
                            .label(label)
                            .on_click(cx.listener(move |s, _, _, cx| s.show_directory(active, cx))),
                    )
                }),
            )
            .child(div().flex_1())
            .when(!files, |row| {
                row.child(
                    tool("new-branch", IconName::Plus, "从 HEAD 新建分支")
                        .xsmall()
                        .disabled(self.busy.is_some() || !repo.has_head)
                        .on_click(cx.listener(|s, _, w, cx| s.new_branch(w, cx))),
                )
            })
            .when(files, |row| {
                row.child(
                    tool("collapse-directory", IconName::ChevronsUp, "折叠目录")
                        .xsmall()
                        .on_click(cx.listener(|s, _, _, cx| {
                            let tree = &mut s.directory;
                            tree.viewport = Viewport::default();
                            if tree.query.is_empty() {
                                s.layout.expanded_directories.clear();
                                s.persist(cx);
                            } else if let Some(results) = &tree.results {
                                tree.folded = results
                                    .children
                                    .keys()
                                    .filter(|p| !p.is_empty())
                                    .cloned()
                                    .collect();
                            }
                            s.update_tree(false, cx);
                        })),
                )
                .child(
                    tool("reload-directory", IconName::RefreshCw, "刷新仓库和目录")
                        .xsmall()
                        .disabled(self.busy.is_some())
                        .on_click(cx.listener(|s, _, w, cx| s.refresh(w, cx))),
                )
            });
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(header)
            .child(if files {
                self.directory_panel(cx)
            } else {
                self.branches(repo, cx).into_any_element()
            })
            .into_any_element()
    }

    fn directory_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let tree = &self.directory;
        let owner = menus::Menu(cx.weak_entity(), self.layout_id);
        let settings = [
            ("显示已忽略项", OptionKey::HideIgnored, !tree.hide_ignored),
            (
                "搜索已忽略项",
                OptionKey::IncludeIgnored,
                tree.include_ignored,
            ),
            ("搜索文件内容", OptionKey::Content, tree.search_content),
            ("正则匹配", OptionKey::Regex, tree.regex),
        ];
        let controls = h_flex()
            .px_2()
            .gap_1()
            .pb_2()
            .flex_none()
            .child(
                div().flex_1().min_w_0().child(
                    ui::search(&self.dir_filter)
                        .id("directory-search")
                        .small()
                        .cleanable(false)
                        .when(!tree.query.is_empty(), |field| {
                            field.suffix(
                                ui::close_button("clear-directory", "清空搜索")
                                    .tab_stop(false)
                                    .on_click(
                                        cx.listener(|s, _, w, cx| s.clear_directory_query(w, cx)),
                                    ),
                            )
                        }),
                ),
            )
            .child(
                tool("directory-settings", IconName::Settings, "目录与搜索选项")
                    .xsmall()
                    .dropdown_menu(&self.popup, cx, move |mut menu, _, _| {
                        for (label, key, checked) in settings {
                            menu = menu.item(
                                owner
                                    .action(label, move |s, w, cx| {
                                        let t = &mut s.directory;
                                        match key {
                                            OptionKey::HideIgnored => {
                                                t.hide_ignored = !t.hide_ignored
                                            }
                                            OptionKey::IncludeIgnored => {
                                                t.include_ignored = !t.include_ignored
                                            }
                                            OptionKey::Regex => t.regex = !t.regex,
                                            OptionKey::Content => {
                                                t.search_content = !t.search_content;
                                                let label = if t.search_content {
                                                    "搜索文件名或内容"
                                                } else {
                                                    "搜索文件名"
                                                };
                                                s.dir_filter.update(cx, |input, cx| {
                                                    input.set_placeholder(label, w, cx)
                                                });
                                            }
                                        }
                                        s.search_files(false, cx);
                                    })
                                    .checked(checked),
                            );
                        }
                        menu
                    }),
            );
        let list = uniform_list(
            "directory-tree",
            tree.rows.len(),
            cx.processor(|s, range: std::ops::Range<usize>, w, cx| {
                let focused = s.directory_focus.is_focused(w);
                range
                    .filter_map(|i| {
                        s.directory
                            .rows
                            .get(i)
                            .map(|row| s.directory_row(i, row, focused, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&tree.viewport.scroll)
        .track_focus(&self.directory_focus)
        .on_key_down(cx.listener(Self::directory_key))
        .w_full()
        .flex_1()
        .min_h_0();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(controls)
            .when(tree.selection_count() > 0, |panel| {
                panel.child(self.directory_selection_bar(tree.selection_count(), cx))
            })
            .when_some(tree.results.as_ref(), |panel, result| {
                panel
                    .child(ui::hint(format!("匹配 {} 个文件", result.count), cx).pt_0())
                    .when(result.incomplete, |panel| {
                        panel.child(
                            ui::hint("部分内容被截断或无法读取，结果可能不完整。", cx)
                                .pt_0()
                                .text_color(cx.theme().warning),
                        )
                    })
            })
            .when(
                !tree.query.is_empty()
                    && tree.job.is_some()
                    && tree.rows.is_empty()
                    && !tree.refreshing,
                |panel| panel.child(ui::hint("正在搜索…", cx).pt_0()),
            )
            .when_some(tree.error.as_ref(), |panel, message| {
                panel
                    .child(
                        ui::hint(message.clone(), cx)
                            .pt_0()
                            .text_color(cx.theme().danger),
                    )
                    .child(
                        ui::button("retry-directory")
                            .xsmall()
                            .label("重试")
                            .on_click(cx.listener(|s, _, _, cx| s.update_tree(false, cx))),
                    )
            })
            .child(list)
            .child(ui::scrollbar(&tree.viewport.scroll))
            .into_any_element()
    }

    fn directory_selection_bar(&self, count: usize, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .px_2()
            .pb_1()
            .gap_1()
            .flex_none()
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .child(format!("已选 {count} 项")),
            )
            .child(
                tool(
                    "copy-directory-paths",
                    IconName::Copy,
                    "复制相对路径，每项一行",
                )
                .xsmall()
                .on_click(cx.listener(|s, _, _, cx| s.copy_directory_paths(false, cx))),
            )
            .child(
                tool("clear-directory-selection", IconName::X, "清除选择")
                    .xsmall()
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.directory.selection = None;
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    fn directory_row(
        &self,
        index: usize,
        row: &Row,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let indent = px(8. + (row.depth.min(8) as f32) * 13.);
        let Some(entry) = &row.entry else {
            return div()
                .h(px(ROW_HEIGHT))
                .pl(indent + px(19.))
                .text_color(cx.theme().muted_foreground)
                .child("此目录为空")
                .into_any_element();
        };
        let selected = match &self.directory.selection {
            Some(selection) => selection.rows.contains(&index),
            None => self
                .tabs
                .current()
                .is_some_and(|tab| tab.path == entry.path),
        };
        let cursor = focused
            && self
                .directory
                .viewport
                .cursor
                .as_ref()
                .is_some_and(|c| c.path == entry.path);
        let entry = entry.clone();
        let clicked = entry.clone();
        let owner = menus::Menu(cx.weak_entity(), self.layout_id);
        let busy = self.busy.is_some();
        let status = entry.status.clone();
        let unavailable = entry.protected;
        let indicator = div().w(px(13.)).flex_none();
        let indicator = if self
            .directory
            .job
            .as_ref()
            .is_some_and(|job| job.loading_directory.as_ref() == Some(&entry.path))
        {
            indicator
                .id(("directory-loading", index))
                .test_support()
                .role(Role::ProgressIndicator)
                .aria_label(format!("正在读取 {}", entry.name))
                .child(
                    Spinner::new()
                        .icon(IconName::LoaderCircle)
                        .xsmall()
                        .ease(|t| t),
                )
                .into_any_element()
        } else {
            indicator
                .when(entry.expandable, |d| {
                    d.child(
                        Icon::new(if row.open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .xsmall(),
                    )
                })
                .into_any_element()
        };
        panels::item(("directory-item", index), selected, cx)
            .test_support()
            .h(px(ROW_HEIGHT))
            .pl(indent)
            .when(cursor, |d| {
                d.border_l_1()
                    .border_color(cx.theme().primary)
                    .pl(indent - px(1.))
            })
            .pr(ui::PADDING)
            .gap_1()
            .when(entry.ignored || unavailable, |d| {
                d.text_color(cx.theme().muted_foreground)
            })
            .child(indicator)
            .child(
                Icon::new(if entry.directory {
                    if row.open {
                        IconName::FolderOpen
                    } else {
                        IconName::Folder
                    }
                } else {
                    IconName::File
                })
                .small(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .child(entry.name.clone()),
            )
            .when(unavailable, |d| {
                d.child(div().text_size(px(11.)).child(if entry.directory {
                    "不可展开"
                } else {
                    "链接或特殊文件"
                }))
            })
            .when(entry.ignored, |d| {
                d.child(div().text_size(px(11.)).child("忽略"))
            })
            .when(!status.is_empty(), |d| {
                d.child(div().text_color(ui::git_color(&status, cx)).child(status))
            })
            .on_click(cx.listener(move |s, event: &ClickEvent, w, cx| {
                if s.directory
                    .entry(index)
                    .is_none_or(|e| e.path != clicked.path)
                {
                    return;
                }
                w.focus(&s.directory_focus, cx);
                let modifiers = event.modifiers();
                if modifiers.control || modifiers.platform || modifiers.shift {
                    let active = || {
                        s.tabs
                            .current()
                            .and_then(|tab| s.directory.index_of(&tab.path))
                    };
                    let anchor = if s.directory.selection.is_some() {
                        None
                    } else if modifiers.shift {
                        s.directory.cursor_index().or_else(active)
                    } else {
                        active()
                    };
                    s.directory.select(index, modifiers, anchor);
                    s.directory.reveal(index);
                    cx.notify();
                } else {
                    s.activate_directory_row(index, w, cx);
                }
            }))
            .context_menu(&self.popup, move |menu, _, cx| {
                if let Some(view) = owner.0.upgrade() {
                    let tree = &view.read(cx).directory;
                    if tree.selection_count() > 1
                        && tree
                            .selection
                            .as_ref()
                            .is_some_and(|s| s.rows.contains(&index))
                    {
                        return owner.directory_selection_menu(menu, tree.selection_count());
                    }
                }
                owner.directory_menu(menu, &entry, busy)
            })
            .into_any_element()
    }
}

impl menus::Menu {
    fn directory_selection_menu(&self, menu: PopupMenu, count: usize) -> PopupMenu {
        menu.item(self.action(format!("复制 {count} 项相对路径"), |s, _, cx| {
            s.copy_directory_paths(false, cx)
        }))
        .item(self.action(format!("复制 {count} 项完整路径"), |s, _, cx| {
            s.copy_directory_paths(true, cx)
        }))
    }

    fn directory_menu(&self, mut menu: PopupMenu, entry: &DirectoryEntry, busy: bool) -> PopupMenu {
        let path = entry.path.clone();
        if !entry.directory && !entry.protected {
            let open = path.clone();
            let compare = path.clone();
            menu = menu
                .item(
                    self.action("打开文件", move |s, w, cx| {
                        s.open_entry(open.clone(), w, cx)
                    })
                    .disabled(busy),
                )
                .item(
                    self.action("与 HEAD 比较", move |s, w, cx| {
                        s.compare_file(compare.clone(), w, cx)
                    })
                    .disabled(busy || !entry.can_compare),
                )
                .separator();
        }
        let absolute = path.clone();
        menu = menu
            .item(self.action("复制相对路径", move |s, _, cx| {
                s.copy_paths(std::iter::once(path.as_str()), false, cx);
            }))
            .item(self.action("复制完整路径", move |s, _, cx| {
                s.copy_paths(std::iter::once(absolute.as_str()), true, cx);
            }));
        if entry.protected {
            return menu;
        }
        self.entry_operations(menu, entry, busy)
    }
}
