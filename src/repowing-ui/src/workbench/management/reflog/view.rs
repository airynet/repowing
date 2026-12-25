use super::*;
use gpui_kit::base::Radio;

fn short_hash(hash: &str) -> &str {
    hash.get(..10).unwrap_or(hash)
}

fn time_label(date: &str) -> String {
    date.get(5..16).unwrap_or(date).replace('T', " ")
}

impl Log {
    fn highlighted(&self, text: impl Into<String>, cx: &App) -> StyledText {
        let text = text.into();
        let style = HighlightStyle {
            background_color: Some(cx.theme().warning.opacity(0.32)),
            color: Some(cx.theme().foreground),
            ..Default::default()
        };
        let spans = self
            .pattern
            .iter()
            .flat_map(|re| re.find_iter(&text))
            .map(|m| (m.range(), style))
            .collect::<Vec<_>>();
        StyledText::new(text).with_highlights(spans)
    }

    fn hash_text(&self, hash: &str, cx: &App) -> Div {
        let short = short_hash(hash);
        let shown = if self
            .pattern
            .as_ref()
            .is_some_and(|re| re.is_match(hash) && !re.is_match(short))
        {
            hash
        } else {
            short
        };
        div()
            .min_w_0()
            .text_ellipsis()
            .font_family(cx.theme().mono_font_family.clone())
            .text_color(cx.theme().link)
            .child(self.highlighted(shown, cx))
    }

    fn title(&self, row: &Row) -> String {
        let e = &row.entry;
        let caption = if let Some((from, to)) = e.switched_branches() {
            format!("{from} → {to}")
        } else if matches!(row.kind, Operation::Commit | Operation::Amend) || e.action.is_empty() {
            e.subject.clone()
        } else {
            e.action.clone()
        };
        if self
            .pattern
            .as_ref()
            .is_some_and(|re| !re.is_match(&caption) && re.is_match(&e.action))
        {
            e.action.clone()
        } else {
            caption
        }
    }
}

impl Workbench {
    pub(in crate::workbench::management) fn log_pager(
        &self,
        log: &Log,
        cx: &mut Context<Self>,
    ) -> Div {
        let count = log.matched.len();
        let pages = count.div_ceil(PAGE_SIZE);
        let current = (log.query.offset / PAGE_SIZE + 1).min(pages);
        h_flex()
            .gap_1()
            .text_size(px(12.))
            .flex_none()
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{count} 条")),
            )
            .child(
                tool("log-prev", IconName::ChevronLeft, "上一页")
                    .xsmall()
                    .disabled(self.busy.is_some() || log.query.offset == 0)
                    .on_click(cx.listener(|s, _, _, cx| s.turn_log_page(false, cx))),
            )
            .child(format!("{current} / {pages}"))
            .child(
                tool("log-next", IconName::ChevronRight, "下一页")
                    .xsmall()
                    .disabled(self.busy.is_some() || current >= pages)
                    .on_click(cx.listener(|s, _, _, cx| s.turn_log_page(true, cx))),
            )
    }

    fn log_controls(&self, log: &Log, cx: &mut Context<Self>) -> Div {
        let busy = self.busy.is_some();
        let owner = menus::Menu(cx.weak_entity(), self.layout_id);
        let source = log.query.branch.clone();
        let label = source.clone().unwrap_or_else(|| "当前工作树 HEAD".into());
        let op = log.query.operation;
        let sources = std::iter::once(None)
            .chain(
                self.repo
                    .iter()
                    .flat_map(|repo| repo.branches.iter())
                    .filter(|b| !b.remote && !b.hash.is_empty())
                    .map(|b| Some(b.name.clone())),
            )
            .collect::<Vec<_>>();
        let dropdown = |id, label: String| {
            ui::button(id)
                .small()
                .disabled(busy)
                .w_full()
                .tooltip(label.clone())
                .child(div().flex_1().min_w_0().text_ellipsis().child(label))
                .child(Icon::new(IconName::ChevronDown).small())
        };
        let branches =
            dropdown("log-source", label).dropdown_menu(&self.popup, cx, move |mut menu, _, _| {
                for candidate in &sources {
                    let branch = candidate.clone();
                    let label = branch.clone().unwrap_or_else(|| "当前工作树 HEAD".into());
                    menu = menu.item(
                        owner
                            .action(label, move |s, w, cx| {
                                if let Some(Page::Log(log)) = &s.management
                                    && log.query.branch != branch
                                {
                                    let query = Query {
                                        branch: branch.clone(),
                                        offset: 0,
                                        ..log.query.clone()
                                    };
                                    s.manage(Request::Log(query), w, cx);
                                }
                            })
                            .checked(*candidate == source),
                    );
                }
                menu
            });
        let owner = menus::Menu(cx.weak_entity(), self.layout_id);
        let name = |kind: Option<Operation>| kind.map_or("全部操作", Operation::label);
        let operations = dropdown("log-operation", name(op).to_owned()).dropdown_menu(
            &self.popup,
            cx,
            move |mut menu, _, _| {
                for kind in std::iter::once(None).chain(Operation::ALL.into_iter().map(Some)) {
                    menu = menu.item(
                        owner
                            .action(name(kind), move |s, _, cx| s.log_operation(kind, cx))
                            .checked(op == kind),
                    );
                }
                menu
            },
        );
        h_flex()
            .flex_none()
            .flex_wrap()
            .w_full()
            .px_3()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .flex_basis(px(270.))
                    .flex_grow_1()
                    .min_w_0()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(branches))
                    .child(div().w(px(109.)).flex_none().child(operations)),
            )
            .child(
                div().flex_basis(px(265.)).flex_grow(6.).min_w_0().child(
                    ui::search(&self.reflog_filter)
                        .small()
                        .id("log-search")
                        .aria_label("搜索 Reflog")
                        .disabled(busy),
                ),
            )
    }

    pub(in crate::workbench::management) fn log_list(
        &self,
        log: &Log,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut rows = v_flex()
            .id("reflog")
            .test_support()
            .flex_1()
            .min_h_0()
            .track_scroll(&self.reflog_scroll)
            .overflow_y_scroll();
        if log.page().is_empty() {
            let hint = if log.rows.is_empty() {
                "该来源暂无日志"
            } else {
                "未找到匹配的日志"
            };
            rows = rows.child(ui::hint(hint, cx));
        }
        for (i, &index) in log.page().iter().enumerate() {
            rows = rows.child(self.log_row(log, i, index, cx));
        }
        v_flex()
            .flex_1()
            .min_h_0()
            .child(self.log_controls(log, cx))
            .child(rows)
            .child(ui::scrollbar(&self.reflog_scroll))
            .child(self.log_target(log, cx))
            .into_any_element()
    }

    fn log_row(&self, log: &Log, i: usize, index: usize, cx: &mut Context<Self>) -> Div {
        let row = log.at(index);
        let e = &row.entry;
        let active = log.selected_row == Some(index);
        let switch = e.switched_branches().is_some();
        let expanded = active && switch;
        let tint = match row.kind {
            Operation::Commit | Operation::Merge => cx.theme().success,
            Operation::Rebase | Operation::Reset | Operation::Revert => cx.theme().warning,
            _ => cx.theme().link,
        };
        let title = log.title(row);
        let tip = format!(
            "{} · {}\n{}\n{}\n{}",
            row.selector, e.date, e.action, e.hash, e.subject
        );
        let selector = || {
            div()
                .flex_none()
                .max_w(relative(0.42))
                .text_ellipsis()
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .font_family(cx.theme().mono_font_family.clone())
                .child(log.highlighted(&row.selector, cx))
        };
        let first = h_flex()
            .w_full()
            .gap_2()
            .child(
                div()
                    .text_size(px(12.))
                    .w(px(46.))
                    .flex_none()
                    .text_center()
                    .rounded(ui::RADIUS)
                    .bg(tint.opacity(0.15))
                    .text_color(tint)
                    .child(log.highlighted(row.kind.badge(), cx)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .child(log.highlighted(&title, cx)),
            )
            .when(expanded, |d| d.child(selector()))
            .child(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(time_label(&e.date)),
            );
        let entry = v_flex()
            .id(("reflog-entry", i))
            .test_support()
            .w_full()
            .gap_1()
            .px_3()
            .py_2()
            .cursor_pointer()
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .child(first)
            .when(!expanded, |d| {
                let from_match = log
                    .pattern
                    .as_ref()
                    .is_some_and(|re| row.matches_before(re));
                let (id, subject, side) = if from_match {
                    (
                        e.before.as_deref().unwrap_or(&e.hash),
                        row.before_subject.as_deref().unwrap_or_default(),
                        "切出前",
                    )
                } else {
                    (e.hash.as_str(), e.subject.as_str(), "切换后")
                };
                d.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .text_size(px(12.))
                        .text_color(cx.theme().muted_foreground)
                        .child(selector())
                        .child("·")
                        .child(log.hash_text(id, cx))
                        .when(switch, |line| line.child(div().flex_none().child(side)))
                        .when(!subject.is_empty() && subject != title, |line| {
                            line.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .child(log.highlighted(subject, cx)),
                            )
                        }),
                )
            })
            .on_click(cx.listener(move |s, _, w, cx| s.select_log_entry(index, None, w, cx)));
        v_flex()
            .flex_none()
            .w_full()
            .border_b_1()
            .border_color(cx.theme().border)
            .when_else(
                active,
                |d| {
                    d.relative().bg(cx.theme().list_active).child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .h_full()
                            .w(px(3.))
                            .bg(cx.theme().link),
                    )
                },
                |d| {
                    let hover = cx.theme().list_hover;
                    d.hover(move |d| d.bg(hover))
                },
            )
            .child(entry)
            .when(expanded, |d| {
                d.child(
                    v_flex()
                        .px_3()
                        .pb_2()
                        .gap_1()
                        .child(self.log_endpoint(log, index, Side::Before, cx))
                        .child(self.log_endpoint(log, index, Side::After, cx)),
                )
            })
    }

    fn log_endpoint(
        &self,
        log: &Log,
        index: usize,
        side: Side,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let row = log.at(index);
        let before = side == Side::Before;
        let id = if before { "log-before" } else { "log-after" };
        let label = if before { "切出前" } else { "切换后" };
        let Some(hash) = row.hash(side) else {
            return div()
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .child("无法核实切出前的提交，请查看其他日志记录")
                .into_any_element();
        };
        let selected = log.side == Some(side)
            && self
                .selected
                .as_ref()
                .is_some_and(|d| !d.is_stash() && d.commit.hash == hash);
        let subject = if before {
            row.before_subject
                .as_deref()
                .or_else(|| {
                    self.selected
                        .as_ref()
                        .filter(|d| d.commit.hash == hash)
                        .map(|d| d.commit.subject.as_str())
                })
                .unwrap_or("选择后读取提交说明")
        } else {
            &row.entry.subject
        };
        let tip = format!("{label} · {hash}\n{subject}");
        let color = if selected {
            cx.theme().link
        } else {
            cx.theme().muted_foreground
        };
        let owner = cx.weak_entity();
        Radio::new(id)
            .set_position(if before { 1 } else { 2 }, 2)
            .accessibility_label(tip.clone())
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .checked(selected)
            .disabled(self.busy.is_some())
            .w_full()
            .flex()
            .items_center()
            .h(px(24.))
            .gap_2()
            .cursor_pointer()
            .text_size(px(12.))
            .when(!selected, |d| d.text_color(cx.theme().muted_foreground))
            .child(
                h_flex()
                    .size(px(14.))
                    .flex_none()
                    .justify_center()
                    .rounded_full()
                    .border_1()
                    .border_color(color)
                    .when(selected, |d| {
                        d.child(div().size(px(8.)).rounded_full().bg(color))
                    }),
            )
            .child(div().flex_none().child(label))
            .child(log.hash_text(hash, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .child(log.highlighted(subject, cx)),
            )
            .on_change(move |_, _, w, cx| {
                let _ = owner.update(cx, |s, cx| s.select_log_entry(index, Some(side), w, cx));
            })
            .into_any_element()
    }

    fn log_target(&self, log: &Log, cx: &mut Context<Self>) -> Div {
        let selected = log.selected();
        let target = selected.zip(log.side).and_then(|(row, side)| {
            let hash = row.hash(side)?;
            let detail = self
                .selected
                .as_ref()
                .filter(|d| !d.is_stash() && d.commit.hash == hash)?;
            Some((row, side, &detail.commit))
        });
        let mut info = v_flex().flex_1().min_w_0().gap_1();
        let mut button = ui::button("recover-branch")
            .small()
            .primary()
            .icon(IconName::GitBranch)
            .label("创建恢复分支")
            .disabled(self.busy.is_some() || target.is_none());
        if let Some((row, side, commit)) = target {
            let branch = row
                .entry
                .switched_branches()
                .map(|(from, to)| if side == Side::Before { from } else { to });
            let which = if side == Side::Before {
                "切出前"
            } else {
                "切换后"
            };
            let caption = branch.map(|b| format!("{which} · {b}"));
            let hash = commit.hash.clone();
            info = info
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .text_size(px(12.))
                        .child(
                            div()
                                .flex_none()
                                .text_color(cx.theme().muted_foreground)
                                .child("恢复起点"),
                        )
                        .child(log.hash_text(&hash, cx))
                        .when_some(caption.clone(), |d, label| {
                            d.child(div().flex_1().min_w_0().text_ellipsis().child(label))
                        }),
                )
                .child(div().text_ellipsis().child(commit.subject.clone()));
            let initial = branch
                .filter(|b| {
                    side == Side::Before
                        && !b.starts_with('-')
                        && *b != "HEAD"
                        && !(git::validate_hash(b).is_ok() && hash.starts_with(*b))
                        && !self
                            .repo
                            .iter()
                            .flat_map(|r| &r.branches)
                            .any(|br| !br.remote && br.name == *b)
                })
                .unwrap_or_default()
                .to_owned();
            let source = caption.unwrap_or_else(|| row.selector.clone());
            button = button.on_click(cx.listener(move |s, _, w, cx| {
                s.create_branch_dialog(source.clone(), hash.clone(), false, initial.clone(), w, cx)
            }));
        } else {
            let hint = if selected.is_some_and(|r| r.entry.switched_branches().is_some()) {
                "请选择要恢复的提交"
            } else {
                "选择一条日志以查看恢复起点"
            };
            info = info
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .child(hint);
        }
        h_flex()
            .flex_none()
            .px_3()
            .py_2()
            .gap_2()
            .min_h(px(60.))
            .border_t_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .child(info)
            .child(button)
    }
}
