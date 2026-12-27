use super::*;
use crate::{preferences::ConflictLayout, ui::menu::DropdownMenu};
use gpui_kit::component::{
    Size as InputSize,
    checkbox::Checkbox,
    input::{Editor, Redo, Undo},
};

const LAYOUTS: [(&str, ConflictLayout); 3] = [
    ("混合视图", ConflictLayout::Mixed),
    ("三列视图", ConflictLayout::Columns),
    ("堆叠视图", ConflictLayout::Stacked),
];

impl Workbench {
    pub(in crate::workbench) fn merge_panel(
        &self,
        merge: &Merge,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let locked = self.busy.is_some() || merge.composing(cx);
        let n = merge.draft.blocks.len();
        let pending = merge.draft.pending();
        let manual_count = merge
            .draft
            .blocks
            .iter()
            .filter(|b| b.choice == Choice::Manual)
            .count();
        let border = cx.theme().border;
        let row = || {
            h_flex()
                .w_full()
                .flex_none()
                .px_2()
                .gap_1()
                .py(px(3.))
                .border_b_1()
                .border_color(border)
        };
        let path = merge.path.clone();
        let toolbar = row()
            .child(
                div()
                    .id("merge-path")
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(path.clone())
                    .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx)),
            )
            .child(
                tool(
                    "merge-undo",
                    IconName::Undo2,
                    if cfg!(target_os = "macos") {
                        "撤销合并编辑 (⌘Z)"
                    } else {
                        "撤销合并编辑 (Ctrl+Z)"
                    },
                )
                .disabled(locked || !merge.history.can_undo())
                .on_click(cx.listener(|s, _, w, cx| s.merge_history(false, w, cx))),
            )
            .child(
                tool(
                    "merge-redo",
                    IconName::Redo2,
                    if cfg!(target_os = "macos") {
                        "重做合并编辑 (⇧⌘Z)"
                    } else {
                        "重做合并编辑 (Ctrl+Shift+Z / Ctrl+Y)"
                    },
                )
                .disabled(locked || !merge.history.can_redo())
                .on_click(cx.listener(|s, _, w, cx| s.merge_history(true, w, cx))),
            )
            .children(self.external_editor_button(&merge.path, locked || merge.dirty(), cx))
            .child(
                ui::button("reload-merge")
                    .small()
                    .ghost()
                    .label("重新读取")
                    .disabled(locked)
                    .on_click(cx.listener(|s, _, w, cx| s.leave_merge(true, w, cx))),
            )
            .child(
                ui::button("accept-merge")
                    .small()
                    .primary()
                    .icon(IconName::Check)
                    .label("接受合并")
                    .tooltip("保存合并结果并暂存")
                    .disabled(self.busy.is_some() || merge.blocked(cx))
                    .when_some(merge.issue.filter(|_| !merge.deleted), |b, hint| {
                        b.tooltip(hint)
                    })
                    .on_click(cx.listener(|s, _, w, cx| s.accept_merge(w, cx))),
            );
        let mut nav = row().flex_wrap();
        if n > 0 {
            nav = nav
                .child(
                    h_flex()
                        .child(
                            tool("prev-conflict", IconName::ChevronUp, "上一处冲突")
                                .disabled(locked || n < 2)
                                .on_click(cx.listener(|s, _, w, cx| {
                                    s.navigate_conflict(false, false, w, cx)
                                })),
                        )
                        .child(
                            tool("next-conflict", IconName::ChevronDown, "下一处冲突")
                                .disabled(locked || n < 2)
                                .on_click(cx.listener(|s, _, w, cx| {
                                    s.navigate_conflict(true, false, w, cx)
                                })),
                        ),
                )
                .child(
                    Checkbox::new("source-scope")
                        .small()
                        .label("仅显示冲突")
                        .checked(!merge.full)
                        .disabled(locked)
                        .on_change(cx.listener(|s, checked: &bool, w, cx| {
                            if let Some(m) = &mut s.conflict {
                                m.full = !checked;
                                m.set_sources(w, cx);
                            }
                        })),
                );
            for (id, label, side) in [
                ("all-theirs", "全部采用传入", Choice::Theirs),
                ("all-ours", "全部采用当前", Choice::Ours),
            ] {
                nav = nav.child(
                    ui::button(id)
                        .xsmall()
                        .label(label)
                        .tooltip("保留已手工编辑的冲突块")
                        .disabled(
                            locked
                                || merge
                                    .draft
                                    .blocks
                                    .iter()
                                    .all(|b| b.choice == side || b.choice == Choice::Manual),
                        )
                        .on_click(cx.listener(move |s, _, w, cx| s.take_merge(side, true, w, cx))),
                );
            }
        } else {
            for (id, label, side, version) in [
                (
                    "take-theirs",
                    "采用传入文件",
                    Choice::Theirs,
                    &merge.file.theirs,
                ),
                ("take-ours", "采用当前文件", Choice::Ours, &merge.file.ours),
                ("take-base", "恢复祖先", Choice::Base, &merge.file.base),
            ] {
                if side == Choice::Base && version.is_none() {
                    continue;
                }
                nav = nav.child(
                    ui::button(id)
                        .xsmall()
                        .label(if version.is_none() {
                            format!("{label}（删除）")
                        } else {
                            label.into()
                        })
                        .disabled(locked)
                        .on_click(cx.listener(move |s, _, w, cx| s.take_merge(side, false, w, cx))),
                );
            }
        }
        nav = nav
            .child(div().flex_1())
            .child(self.layout_controls(merge, locked, cx));

        let status = row()
            .gap_2()
            .flex_wrap()
            .text_size(px(12.))
            .text_color(cx.theme().muted_foreground)
            .when(n > 0, |d| {
                d.child(format!("第 {} 处 / 共 {n} 处", merge.current + 1))
            })
            .when(pending > 0, |d| {
                d.child(
                    div()
                        .text_color(cx.theme().warning)
                        .child(format!("{pending} 处未确认")),
                )
                .child(
                    ui::button("pending-conflict")
                        .xsmall()
                        .ghost()
                        .label("下一处未确认")
                        .text_color(cx.theme().link)
                        .disabled(locked)
                        .on_click(
                            cx.listener(|s, _, w, cx| s.navigate_conflict(true, true, w, cx)),
                        ),
                )
            })
            .when(manual_count > 0, |d| {
                d.child(format!("手动修改 {manual_count} 处"))
            })
            .when_else(
                merge.deleted,
                |d| {
                    d.child(
                        div()
                            .text_color(cx.theme().danger)
                            .child("接受合并后将删除此文件"),
                    )
                },
                |d| {
                    if let Some(issue) = merge.issue {
                        d.child(div().text_color(cx.theme().danger).child(issue))
                    } else if n == 0 {
                        d.child("可选择完整文件或直接编辑合并结果")
                    } else if pending == 0 {
                        d.child(div().text_color(cx.theme().success).child("所有冲突已处理"))
                    } else {
                        d
                    }
                },
            );
        let status = if merge.stale {
            row()
                .text_size(px(12.))
                .text_color(cx.theme().warning)
                .child("该冲突已结束，无法暂存。关闭前可复制草稿。")
        } else {
            status
        };
        v_flex()
            .id("merge-panel")
            .test_support()
            .track_focus(&self.document_focus)
            .size_full()
            .min_w_0()
            .overflow_x_hidden()
            .overflow_y_scroll()
            .capture_key_down(cx.listener(Self::merge_shortcuts))
            .capture_action(cx.listener(|s, _: &Undo, w, cx| {
                cx.stop_propagation();
                s.merge_history(false, w, cx);
            }))
            .capture_action(cx.listener(|s, _: &Redo, w, cx| {
                cx.stop_propagation();
                s.merge_history(true, w, cx);
            }))
            .child(toolbar)
            .child(nav)
            .child(status)
            .child(self.merge_panes(merge, cx))
    }

    fn layout_controls(&self, merge: &Merge, locked: bool, cx: &mut Context<Self>) -> AnyElement {
        let owner = menus::Menu(cx.weak_entity(), self.layout_id);
        let layout = self.prefs.conflict_layout;
        let sync = !merge.scroll.paused;
        let base = merge.show_base;
        let label = LAYOUTS.iter().find(|(_, mode)| *mode == layout).unwrap().0;
        tool("merge-options", IconName::Settings, "合并布局与滚动设置")
            .xsmall()
            .label(label)
            .disabled(locked)
            .dropdown_menu(&self.popup, cx, move |mut menu, _, _| {
                for (title, mode) in LAYOUTS {
                    menu = menu.item(
                        owner
                            .action(title, move |s, w, cx| {
                                if s.prefs.conflict_layout != mode {
                                    s.prefs.conflict_layout = mode;
                                    s.reflow_merge(w, cx);
                                    s.persist(cx);
                                    cx.notify();
                                }
                            })
                            .checked(layout == mode),
                    );
                }
                menu.separator()
                    .item(
                        owner
                            .action("同步滚动", |s, w, cx| {
                                if let Some(m) = &mut s.conflict {
                                    m.scroll.paused = !m.scroll.paused;
                                    s.reflow_merge(w, cx);
                                    cx.notify();
                                }
                            })
                            .checked(sync),
                    )
                    .item(
                        owner
                            .action("显示共同祖先", |s, w, cx| {
                                if let Some(m) = &mut s.conflict {
                                    m.show_base = !m.show_base;
                                    m.set_sources(w, cx);
                                }
                            })
                            .checked(base),
                    )
            })
            .into_any_element()
    }

    fn merge_panes(&self, merge: &Merge, cx: &mut Context<Self>) -> AnyElement {
        let theirs = self.source_pane(merge, 2, cx);
        let ours = self.source_pane(merge, 0, cx);
        let result = self.result_pane(merge, cx);
        let base = merge.show_base.then(|| self.source_pane(merge, 1, cx));
        let rows = match self.prefs.conflict_layout {
            ConflictLayout::Mixed => 2,
            ConflictLayout::Columns => 1 + usize::from(merge.show_base),
            ConflictLayout::Stacked => 3 + usize::from(merge.show_base),
        };
        let column = v_flex()
            .flex_1()
            .min_h(px(76. * rows as f32))
            .gap(px(1.))
            .bg(cx.theme().border);
        let row = h_flex()
            .items_stretch()
            .w_full()
            .flex_1()
            .min_h_0()
            .gap(px(1.));
        match self.prefs.conflict_layout {
            ConflictLayout::Mixed => column
                .child(row.child(theirs).children(base).child(ours))
                .child(result),
            ConflictLayout::Columns => column
                .when_some(base, |d, base| {
                    d.child(v_flex().h(relative(0.27)).child(base))
                })
                .child(row.child(theirs).child(result).child(ours)),
            ConflictLayout::Stacked => column
                .child(theirs)
                .children(base)
                .child(ours)
                .child(result),
        }
        .into_any_element()
    }

    fn pane(title: &'static str, accent: Hsla, cx: &App) -> Div {
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .flex_none()
                    .h(px(28.))
                    .gap_2()
                    .bg(cx.theme().sidebar)
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(div().w(px(3.)).h_full().bg(accent))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title)),
            )
    }

    fn source_pane(&self, merge: &Merge, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let (pane, label, side, color) = [
            ("merge-ours", "当前", Choice::Ours, rgb(0x007acc).into()),
            (
                "merge-ancestor",
                if merge.source_rows.is_empty() {
                    "共同祖先"
                } else {
                    "共同祖先（冲突段）"
                },
                Choice::Base,
                cx.theme().warning,
            ),
            ("merge-theirs", "传入", Choice::Theirs, cx.theme().link),
        ][i];
        let choices = !merge.source_rows.is_empty() && side != Choice::Base;
        Self::pane(label, color, cx)
            .child(
                h_flex()
                    .id(pane)
                    .test_support()
                    .items_stretch()
                    .flex_1()
                    .min_h_0()
                    .when(choices, |d| {
                        d.child(self.choice_gutter(merge, i, side, label, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .when(choices, |d| d.ml(-InputSize::Small.input_px().min(px(6.))))
                            .child(
                                Editor::new(&merge.sources[i])
                                    .readonly(true)
                                    .aria_label(label)
                                    .appearance(false)
                                    .small()
                                    .h(relative(1.)),
                            ),
                    ),
            )
            .into_any_element()
    }

    // Only create controls for visible blocks. Positions use the same physical
    // line height and vertical scroll offset as the read-only source editor.
    fn choice_gutter(
        &self,
        merge: &Merge,
        i: usize,
        side: Choice,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let source = merge.sources[i].clone();
        let state = source.read(cx);
        let height = state
            .line_height()
            .unwrap_or(cx.theme().mono_font_size * 1.5);
        let offset = state.scroll_y_f64();
        let view_height = state.input_bounds().size.height;
        let first = (-offset / f64::from(f32::from(height))).floor() as usize;
        let last = first
            + if view_height > px(0.) {
                (view_height / height).ceil() as usize + 1
            } else {
                64
            };
        let start = merge.source_rows.partition_point(|r| r.end <= first);
        let mut gutter = div()
            .relative()
            .flex_none()
            .w(px(28.))
            .overflow_hidden()
            .on_scroll(move |event, _, cx| {
                let delta = event.delta.pixel_delta(height);
                source.update(cx, |state, cx| {
                    state.scroll_by_y_f64(f64::from(f32::from(delta.y)), cx);
                });
            });
        for (index, rows) in merge.source_rows.iter().enumerate().skip(start) {
            if rows.start >= last {
                break;
            }
            let choice = merge.draft.blocks[index].choice;
            let selected = choice.includes(side);
            let manual = choice == Choice::Manual;
            let y = offset + f64::from(f32::from(height)) * rows.start as f64;
            let id = if side == Choice::Ours {
                "take-ours"
            } else {
                "take-theirs"
            };
            let tip = if manual {
                "此处已手动编辑".into()
            } else {
                format!(
                    "第 {} 处{}采用{label}",
                    index + 1,
                    if selected { "取消" } else { "" }
                )
            };
            gutter = gutter.child(
                v_flex()
                    .absolute()
                    .top(InputSize::Small.input_py() + px(y as f32))
                    .w_full()
                    .h(height * rows.len() as f32)
                    .bg(marks::Shade::source(choice, side).color(cx))
                    .border_l_2()
                    .border_color(if index == merge.current {
                        cx.theme().link
                    } else {
                        transparent_black()
                    })
                    .child(
                        h_flex().h(height).w_full().justify_center().child(
                            Checkbox::new((id, index))
                                .small()
                                .checked(selected)
                                .accessibility_label(tip.clone())
                                .tooltip(tip)
                                .disabled(self.busy.is_some() || merge.composing(cx) || manual)
                                .on_change(cx.listener(move |s, _, w, cx| {
                                    s.toggle_block(index, side, w, cx)
                                })),
                        ),
                    ),
            );
        }
        gutter
    }

    fn result_pane(&self, merge: &Merge, cx: &mut Context<Self>) -> AnyElement {
        Self::pane("合并结果", cx.theme().success, cx)
            .child(
                div()
                    .id("merge-result")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .when(!merge.deleted, |d| {
                        d.child(
                            Editor::new(&merge.editor)
                                .aria_label("合并结果")
                                .readonly(self.busy.is_some())
                                .appearance(false)
                                .small()
                                .h(relative(1.)),
                        )
                    })
                    .when(merge.deleted, |d| {
                        d.p_4()
                            .child("此版本没有文件。选择存在的版本可以恢复文件并编辑。")
                    }),
            )
            .into_any_element()
    }

    fn navigate_conflict(
        &mut self,
        forward: bool,
        pending: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(merge) = &mut self.conflict else {
            return;
        };
        if merge.composing(cx) {
            return;
        }
        let n = merge.draft.blocks.len();
        for step in 1..=n {
            let i = (merge.current + if forward { step } else { n - step }) % n;
            if !pending || merge.draft.blocks[i].choice == Choice::Base {
                merge.current = i;
                merge.select(w, cx);
                break;
            }
        }
    }
}
