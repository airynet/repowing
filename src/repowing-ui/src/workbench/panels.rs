use super::*;
use crate::ui::menu::ContextMenuExt;
use gpui_kit::component::checkbox::Checkbox;
use std::collections::HashSet;

enum BranchRow {
    Heading {
        key: &'static str,
        label: &'static str,
        folded: bool,
        searching: bool,
    },
    Folder {
        key: String,
        depth: usize,
        folded: bool,
    },
    Branch(usize, usize),
}

pub(super) fn tree_indent(depth: usize, grouped: bool) -> Pixels {
    px(12. + 14. * (usize::from(grouped) + depth.min(7)) as f32)
}

pub(super) fn item(id: impl Into<ElementId>, active: bool, cx: &App) -> Stateful<Div> {
    ui::row(h_flex().id(id), active, cx)
        .px_3()
        .gap_2()
        .w_full()
        .h(px(30.))
        .flex_none()
        .cursor_pointer()
}

impl Workbench {
    pub(super) fn branches(
        &self,
        repo: &Repository,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let query = self.filter.read(cx).value().trim().to_lowercase();
        let mut rows = Vec::new();
        let mut folders = HashSet::new();
        let mut visible = Vec::new();
        for remote in [false, true] {
            let title = if remote {
                "远程分支"
            } else {
                "本地分支"
            };
            let prefix = if remote {
                "refs/remotes/"
            } else {
                "refs/heads/"
            };
            let key = if remote {
                "section/remote"
            } else {
                "section/local"
            };
            let folded = query.is_empty() && self.layout.collapsed.contains(key);
            rows.push(BranchRow::Heading {
                key,
                label: title,
                folded,
                searching: !query.is_empty(),
            });
            if folded {
                continue;
            }
            'branch: for (i, b) in repo.branches.iter().enumerate() {
                if b.remote != remote
                    || (!query.is_empty() && !b.name.to_lowercase().contains(&query))
                {
                    continue;
                }
                let mut depth = 0;
                for (end, _) in b.name.match_indices('/') {
                    let key = format!("{prefix}{}", &b.name[..end]);
                    let folded = query.is_empty() && self.layout.collapsed.contains(&key);
                    if folders.insert(key.clone()) {
                        rows.push(BranchRow::Folder { key, depth, folded });
                    }
                    if folded {
                        continue 'branch;
                    }
                    depth += 1;
                }
                visible.push((rows.len(), i));
                rows.push(BranchRow::Branch(i, depth));
            }
        }
        let no_match = !query.is_empty() && visible.is_empty();
        let list = uniform_list(
            "branches",
            rows.len(),
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| s.branch_row(&rows[index], cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_focus(&self.branch_focus)
        .track_scroll(&self.branch_scroll)
        .w_full()
        .flex_1()
        .min_h_0();
        v_flex()
            .flex_1()
            .min_h_0()
            .capture_key_down(cx.listener(move |s, event: &KeyDownEvent, w, cx| {
                s.branch_key(&visible, event, w, cx)
            }))
            .child(
                div()
                    .px_2()
                    .pb_1()
                    .child(ui::search(&self.filter).id("branch-search").small()),
            )
            .when(no_match, |d| d.child(ui::hint("没有匹配的分支", cx)))
            .child(list)
            .child(ui::scrollbar(&self.branch_scroll))
    }

    fn branch_key(
        &mut self,
        visible: &[(usize, usize)],
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some()
            || event.prefer_character_input
            || event.keystroke.modifiers != Modifiers::default()
            || visible.is_empty()
        {
            return;
        }
        let input = self.filter.read(cx);
        let searching = input.focus_handle(cx).is_focused(w);
        if (!searching && !self.branch_focus.is_focused(w)) || input.is_composing() {
            return;
        }
        let Some(repo) = self.repo.as_ref() else {
            return;
        };
        let key = event.keystroke.key.as_str();
        if searching && !matches!(key, "enter" | "up" | "down") {
            return;
        }
        let last = visible.len() - 1;
        let current = if searching {
            None
        } else {
            visible
                .iter()
                .position(|&(_, i)| self.history.shows_branch(&repo.branches[i]))
        };
        let target = match key {
            "home" => 0,
            "end" => last,
            "up" => current.map_or(last, |i| i.saturating_sub(1)),
            "down" => current.map_or(0, |i| (i + 1).min(last)),
            "enter" => current.unwrap_or(0),
            _ => return,
        };
        cx.stop_propagation();
        let (row, i) = visible[target];
        let reference = branches::reference(&repo.branches[i]);
        w.focus(&self.branch_focus, cx);
        self.branch_scroll
            .scroll_to_item(row, ScrollStrategy::Nearest);
        self.branch(Some(reference), w, cx);
    }

    pub(super) fn toggle_section(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.layout.collapsed.remove(key) {
            self.layout.collapsed.insert(key.to_owned());
        }
        self.persist(cx);
    }

    fn branch_row(&self, row: &BranchRow, cx: &mut Context<Self>) -> AnyElement {
        let Some(repo) = self.repo.as_ref() else {
            return div().into_any_element();
        };
        match *row {
            BranchRow::Heading {
                key,
                label,
                folded,
                searching,
            } => item(key, false, cx)
                .test_support()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.theme().muted_foreground)
                .child(
                    Icon::new(if folded {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    })
                    .small(),
                )
                .child(label)
                .when(key == "section/local", |row| {
                    let owner = menus::Menu(cx.weak_entity(), self.layout_id);
                    let disabled = self.busy.is_some() || !repo.has_head;
                    let switching = !disabled && repo.operation.is_none();
                    row.context_menu(&self.popup, move |menu, _, _| {
                        menu.item(
                            owner
                                .action("新建并切换分支", Workbench::create_and_switch)
                                .disabled(!switching),
                        )
                        .item(
                            owner
                                .action("本地分支管理", |s, w, cx| {
                                    s.manage(management::Request::Branches, w, cx)
                                })
                                .disabled(disabled),
                        )
                    })
                })
                .when(searching, |d| d.cursor_default())
                .when(!searching, |d| {
                    d.on_click(cx.listener(move |s, _, _, cx| {
                        s.toggle_section(key, cx);
                    }))
                })
                .into_any_element(),
            BranchRow::Folder {
                ref key,
                depth,
                folded,
            } => {
                let key = key.clone();
                let folder = key.as_str();
                item(SharedString::from(key.clone()), false, cx)
                    .test_support()
                    .pl(tree_indent(depth, true))
                    .child(
                        Icon::new(if folded {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .small(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_ellipsis()
                            .child(folder.rsplit('/').next().unwrap().to_owned()),
                    )
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.toggle_section(&key, cx);
                    }))
                    .into_any_element()
            }
            BranchRow::Branch(i, depth) => {
                let b = &repo.branches[i];
                let revision = branches::reference(b);
                let favorite = self
                    .prefs
                    .favorite_branches
                    .get(&repo.path)
                    .is_some_and(|set| set.contains(&revision));
                let active = self.history.shows_branch(b);
                let target = b.clone();
                let branch = b.clone();
                let owner = menus::Menu(cx.weak_entity(), self.layout_id);
                let locked = self.busy.is_some();

                item(("branch", i), active, cx)
                    .test_support()
                    .pl(tree_indent(depth, true))
                    .child(
                        Icon::new(if b.remote {
                            IconName::Cloud
                        } else {
                            IconName::GitBranch
                        })
                        .small(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(b.name.rsplit('/').next().unwrap().to_owned()),
                    )
                    .when(favorite, |d| {
                        d.child(
                            Icon::new(IconName::Star)
                                .small()
                                .text_color(cx.theme().warning),
                        )
                    })
                    .children(branches::sync_badge(b, cx))
                    .when(b.current, |d| {
                        d.child(
                            Icon::new(IconName::Check)
                                .small()
                                .text_color(cx.theme().success),
                        )
                    })
                    .on_click(cx.listener(move |s, event: &ClickEvent, w, cx| {
                        w.focus(&s.branch_focus, cx);
                        if event.click_count() == 2 && !target.current {
                            s.checkout_target(&target, w, cx);
                        } else {
                            s.branch(Some(revision.clone()), w, cx);
                        }
                    }))
                    .context_menu(&self.popup, move |menu, _, cx| {
                        owner.branch_menu(menu, &branch, locked, favorite, cx)
                    })
                    .into_any_element()
            }
        }
    }

    pub(super) fn center_header(&self, cx: &App) -> Div {
        // Only the top row carries the tab bar background.
        ui::panel_tab_bar(cx)
            .px_3()
            .gap_2()
            .when(self.has_file_tabs(), |bar| bar.bg(cx.theme().background))
    }

    pub(super) fn history_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let scope = self
            .history
            .revision
            .as_deref()
            .map(|r| {
                r.trim_start_matches("refs/heads/")
                    .trim_start_matches("refs/remotes/")
            })
            .unwrap_or("HEAD");
        let scope = self
            .query
            .file
            .as_ref()
            .map_or(scope, |file| file.path.as_str());
        let count = self.history.commits.len();
        let list = uniform_list(
            "commits",
            count,
            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let c = &s.history.commits[i];
                        let owner = menus::Menu(cx.weak_entity(), s.layout_id);
                        let commit = c.clone();
                        let active = s.selection.rows.contains(&i);
                        let [author, date, hash] = s.prefs.history_columns.widths();
                        item(("commit", i), active, cx)
                            .test_support()
                            .h(px(34.))
                            .pr(ui::PADDING)
                            .when_some(s.lanes.get(i), |d, lane| d.child(lane.draw()))
                            .when(hash > 0, |row| {
                                row.child(
                                    div()
                                        .id(("hash-column", i))
                                        .test_support()
                                        .w(px(hash as f32))
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .text_size(px(
                                            f32::from(s.prefs.font_px()).min(f32::from(hash) / 4.5)
                                        ))
                                        .font_family(crate::theme::MONO_FONT)
                                        .text_color(cx.theme().link)
                                        .child(c.hash.chars().take(8).collect::<String>()),
                                )
                            })
                            .when_some(s.history.markers.get(&c.hash), |row, direction| {
                                let (id, label) = match direction {
                                    history::Direction::Incoming => ("incoming", "↓ 传入"),
                                    history::Direction::Outgoing => ("outgoing", "↑ 传出"),
                                };
                                row.child(
                                    div()
                                        .id((id, i))
                                        .test_support()
                                        .flex_none()
                                        .text_size(px(12.))
                                        .px_1()
                                        .rounded(ui::RADIUS)
                                        .bg(cx.theme().accent)
                                        .child(label),
                                )
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(70.))
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(c.subject.clone()),
                            )
                            .when(author > 0, |row| {
                                row.child(
                                    div()
                                        .id(("author-column", i))
                                        .test_support()
                                        .w(px(author as f32))
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(c.author.clone()),
                                )
                            })
                            .when(date > 0, |row| {
                                row.child(
                                    div()
                                        .id(("date-column", i))
                                        .test_support()
                                        .w(px(date as f32))
                                        .text_ellipsis()
                                        .whitespace_nowrap()
                                        .text_size(px(12.))
                                        .text_color(cx.theme().muted_foreground)
                                        .child(c.date.chars().take(10).collect::<String>()),
                                )
                            })
                            .on_click(cx.listener(move |s, event: &ClickEvent, w, cx| {
                                s.select_commit(i, event.modifiers(), w, cx)
                            }))
                            .context_menu(&s.popup, move |menu, _, cx| {
                                owner.commit_menu(menu, i, &commit, cx)
                            })
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_focus(&self.history_focus)
        .track_scroll(&self.history_scroll)
        .on_key_down(cx.listener(Self::history_key))
        .flex_1()
        .min_h_0()
        .w_full();
        v_flex()
            .size_full()
            .child(
                self.center_header(cx)
                    .id("history-header")
                    .test_support()
                    .child(Icon::new(IconName::GitCommitHorizontal))
                    .child(match &self.query.file {
                        Some(file) if file.directory => "目录历史",
                        Some(_) => "文件历史",
                        None => "提交历史",
                    })
                    .when(
                        self.query.file.is_some()
                            || self
                                .history
                                .revision
                                .as_deref()
                                .is_some_and(history::commit_scope),
                        |d| {
                            d.child(
                                tool(
                                    "leave-file-history",
                                    IconName::ArrowLeft,
                                    "返回当前分支历史",
                                )
                                .disabled(self.busy.is_some())
                                .on_click(cx.listener(|s, _, w, cx| s.branch(None, w, cx))),
                            )
                        },
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_ellipsis()
                            .text_color(cx.theme().muted_foreground)
                            .child(scope.to_string()),
                    )
                    .child(
                        div()
                            .w(px(185.))
                            .min_w(px(90.))
                            .flex_shrink(1.)
                            .child(ui::search(&self.search).id("search").small()),
                    )
                    .child(
                        tool("find", IconName::ArrowRight, "搜索历史")
                            .disabled(self.busy.is_some())
                            .on_click(cx.listener(|s, _, w, cx| s.search_history(false, w, cx))),
                    )
                    .child(
                        tool(
                            "filters",
                            IconName::ListFilter,
                            "筛选与显示 · 作者、日期、路径和列宽",
                        )
                        .disabled(self.busy.is_some())
                        .on_click(cx.listener(|s, _, w, cx| s.filters_dialog(w, cx))),
                    ),
            )
            .when(count == 0, |d| {
                d.child(ui::hint(
                    if self.query.is_empty() {
                        "暂无提交"
                    } else {
                        "没有匹配的提交"
                    },
                    cx,
                ))
            })
            .child(list)
            .child(ui::scrollbar(&self.history_scroll))
            .child(
                h_flex()
                    .gap_2()
                    .px_3()
                    .h(px(32.))
                    .flex_none()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("已加载 {count} 条提交"))
                    .when(self.query.filtered(), |row| {
                        row.child(
                            ui::button("reset-filters")
                                .ghost()
                                .xsmall()
                                .label("清除筛选")
                                .disabled(self.busy.is_some())
                                .on_click(cx.listener(|s, _, w, cx| {
                                    s.filtered_history(false, HistoryFilters::default(), w, cx)
                                })),
                        )
                    })
                    .when(self.selection.rows.len() > 1, |row| {
                        row.child(format!("选中 {} 条", self.selection.rows.len()))
                    })
                    .when(
                        self.query.single_file().is_none() && self.selection.rows.len() == 2,
                        |row| {
                            row.child(
                                ui::button("compare")
                                    .xsmall()
                                    .label("比较提交")
                                    .disabled(self.busy.is_some())
                                    .on_click(cx.listener(|s, _, w, cx| s.compare_selected(w, cx))),
                            )
                        },
                    )
                    .child(div().flex_1())
                    .when(self.history.has_more, |d| {
                        d.child(
                            ui::button("more")
                                .ghost()
                                .xsmall()
                                .label("加载更多")
                                .disabled(self.busy.is_some())
                                .on_click(cx.listener(|s, _, w, cx| s.search_history(true, w, cx))),
                        )
                    }),
            )
    }

    pub(super) fn changes_visible(&self) -> bool {
        !self.layout.hide_right
            && self.active_detail().is_none()
            && self.active_comparison().is_none()
    }

    fn right_tabs(&self, repo: &Repository, cx: &mut Context<Self>) -> Div {
        let comparing = self.active_comparison().is_some();
        let three_tabs = self.selected.is_some() && self.commit_comparison.is_some();
        let width = self.layout.right_width.unwrap_or(360.);
        let narrow = three_tabs
            || (self.selected.is_some() || self.commit_comparison.is_some()) && width < 352.;
        let short = three_tabs && width < 340.;
        let active = self.active_detail().is_some();
        ui::panel_tab_bar(cx)
            .when(narrow, |bar| bar.pr_1())
            .when(self.commit_comparison.is_some(), |bar| {
                bar.child(
                    ui::tab("comparison-tab-frame", comparing, cx)
                        .when(!narrow, |tab| tab.pr_1())
                        .child(
                            ui::tab_title("comparison-tab", cx)
                                .when(narrow, |b| b.xsmall())
                                .label(if short { "比较" } else { "比较提交" })
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.view_load = None;
                                    if let Some(pair) = &mut s.commit_comparison {
                                        pair.active = true;
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            ui::close_button("close-comparison", "关闭比较提交")
                                .disabled(self.busy.is_some())
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.view_load = None;
                                    s.commit_comparison = None;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when_some(self.selected.as_ref(), |bar, detail| {
                bar.child(
                    ui::tab("detail-tab-frame", active, cx)
                        .when(!narrow, |tab| tab.pr_1())
                        .child(
                            ui::tab_title("detail-tab", cx)
                                .when(narrow, |button| button.xsmall())
                                .label(if short {
                                    "详情"
                                } else if detail.is_stash() {
                                    "储藏详情"
                                } else {
                                    "提交详情"
                                })
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.view_load = None;
                                    if let Some(pair) = &mut s.commit_comparison {
                                        pair.active = false;
                                    }
                                    if let Some(detail) = &mut s.selected {
                                        detail.active = true;
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            ui::close_button("close-detail", "关闭详情").on_click(cx.listener(
                                |s, _, _, cx| {
                                    s.view_load = None;
                                    s.selected = None;
                                    s.selection = history::Selection::default();
                                    cx.notify();
                                },
                            )),
                        ),
                )
            })
            .child(
                ui::tab("changes-tab-frame", !active && !comparing, cx).child(
                    ui::tab_title("git-changes-tab", cx)
                        .when(narrow, |button| button.xsmall())
                        .label(if short { "变更" } else { "Git 变更" })
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.view_load = None;
                            if let Some(pair) = &mut s.commit_comparison {
                                pair.active = false;
                            }
                            if let Some(detail) = &mut s.selected {
                                detail.active = false;
                            }
                            cx.notify();
                        })),
                ),
            )
            .child(div().flex_1())
            .child(
                self.compact_button(cx)
                    .when(narrow, |button| button.xsmall()),
            )
            .when(!active && !comparing, |bar| {
                bar.child(
                    tool("stash-create", IconName::Archive, "储藏全部更改")
                        .when(narrow, |button| button.xsmall())
                        .disabled(
                            self.busy.is_some() || !stash::available(repo) || repo.files.is_empty(),
                        )
                        .on_click(cx.listener(|s, _, w, cx| s.create_stash(None, w, cx))),
                )
            })
    }

    pub(super) fn changes(&self, repo: &Repository, cx: &mut Context<Self>) -> AnyElement {
        let mut pane = v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(self.right_tabs(repo, cx).id("right-tab-bar").test_support());
        if let Some(pair) = self.active_comparison() {
            return pane
                .child(self.comparison_panel(pair, cx))
                .into_any_element();
        }
        if let Some(detail) = self.active_detail() {
            return pane.child(self.commit_panel(detail, cx)).into_any_element();
        }

        let locked = self.busy.is_some();
        let drafts::CommitState {
            staged,
            conflicts,
            partial,
            disabled,
        } = self.commit_state(repo);
        let rows = self.change_groups(repo, cx);
        if let Some(operation) = &repo.operation {
            pane = pane.child(self.operation_controls(repo, operation, conflicts, cx));
        }
        if repo.files.is_empty() {
            pane = pane.child(ui::hint("工作区干净", cx).flex_none());
        }
        pane.child(rows)
            .child(ui::scrollbar(&self.change_scroll))
            .child(
                v_flex()
                    .flex_none()
                    .p_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        div().id("message").test_support().child(
                            Textarea::new(
                                self.busy_message
                                    .as_ref()
                                    .map_or_else(|| self.editor(repo), |(_, copy)| copy),
                            )
                            .aria_label("提交信息")
                            .small()
                            .disabled(locked),
                        ),
                    )
                    .child(self.draft_controls(repo, cx))
                    .when(partial > 0 && !conflicts && repo.operation.is_none(), |d| {
                        d.child(
                            div()
                                .id("partial-commit")
                                .test_support()
                                .text_size(px(12.))
                                .child(format!("{partial} 个文件仅提交已暂存部分")),
                        )
                    })
                    .when(conflicts, |d| d.child("打开未合并的文件，处理冲突并暂存"))
                    .child(
                        Checkbox::new("staged-only")
                            .small()
                            .label("仅提交已暂存的更改")
                            .checked(self.staged_only())
                            .disabled(locked)
                            .on_change(cx.listener(Self::set_staged_only)),
                    )
                    .child(
                        ui::button("commit")
                            .primary()
                            .tooltip(self.prefs.shortcuts.hint(Shortcut::Submit, "确认提交范围"))
                            .label(if self.amend {
                                "修改最近提交"
                            } else if staged || self.staged_only() {
                                "提交暂存更改"
                            } else {
                                "提交全部更改"
                            })
                            .disabled(disabled || self.editor(repo).read(cx).is_composing())
                            .on_click(cx.listener(|s, _, w, cx| s.commit(w, cx))),
                    ),
            )
            .into_any_element()
    }
}
