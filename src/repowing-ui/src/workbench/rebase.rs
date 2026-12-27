use super::*;
use crate::ui::menu::DropdownMenu;

pub(super) fn available(repo: &Repository) -> bool {
    repo.has_head && !repo.detached && repo.operation.is_none() && repo.files.is_empty()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Verb {
    Pick,
    Fixup,
    Drop,
}

impl Verb {
    fn name(self) -> &'static str {
        match self {
            Self::Pick => "pick",
            Self::Fixup => "fixup",
            Self::Drop => "drop",
        }
    }
}

struct Step {
    index: usize,
    verb: Verb,
}

pub(super) struct Plan {
    branch: String,
    head: String,
    // The original history stays newest first. Only steps move, in execution order.
    history: Vec<Commit>,
    steps: Vec<Step>,
}

impl Plan {
    fn new(branch: String, head: String, commits: Vec<Commit>) -> AppResult<Self> {
        let history: Vec<_> = commits
            .into_iter()
            .take(50)
            .take_while(|c| c.parents.len() == 1)
            .collect();
        if history.first().is_none_or(|c| c.hash != head) {
            return Err(AppError::new(
                "没有可整理的连续普通提交",
                "根提交和合并提交不能加入整理计划。",
            ));
        }
        let mut plan = Self {
            branch,
            head,
            history,
            steps: Vec::new(),
        };
        plan.reset(plan.history.len().min(5));
        Ok(plan)
    }

    pub(super) fn reset(&mut self, count: usize) {
        if (1..=self.history.len()).contains(&count) {
            self.steps = (0..count)
                .rev()
                .map(|index| Step {
                    index,
                    verb: Verb::Pick,
                })
                .collect();
        }
    }

    fn invalid(&self) -> Option<&'static str> {
        match self
            .steps
            .iter()
            .find(|s| s.verb != Verb::Drop)
            .map(|s| s.verb)
        {
            None => Some("至少保留一个提交"),
            Some(Verb::Fixup) => Some("第一条未丢弃的提交必须保留"),
            _ => None,
        }
    }

    pub(super) fn operation(&self) -> Option<GitOperation> {
        if self.invalid().is_some() {
            return None;
        }
        // The base is tied to the original range, even when its oldest commit was moved or dropped.
        let base = self.history[self.steps.len() - 1].parents[0].clone();
        Some(GitOperation::Rebase {
            expected_branch: self.branch.clone(),
            expected_head: self.head.clone(),
            target: String::new(),
            expected_target: base,
            plan: self
                .steps
                .iter()
                .map(|step| {
                    (
                        step.verb.name().to_owned(),
                        self.history[step.index].hash.clone(),
                    )
                })
                .collect(),
        })
    }
}

impl Workbench {
    pub(super) fn rebase_branch(
        &mut self,
        target: &Branch,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = &self.repo else { return };
        if !available(repo) || target.remote || target.current {
            return;
        }
        let branch = repo.branch.clone();
        let head = repo.head.clone();
        let name = target.name.clone();
        let tip = target.tip.clone();
        self.read(
            "正在比较变基目标…",
            w,
            cx,
            move |root| {
                let preview = git::preview_rebase(root, &branch, &head, &name, &tip)?;
                Ok((branch, head, name, preview))
            },
            |s, (branch, head, name, preview), w, cx| {
                if preview.target_only == 0 {
                    s.notice(Notice::Info, format!("{branch} 已包含 {name} 的全部提交，无需变基"));
                    return;
                }
                let detail = format!(
                    "当前   {branch} · {}   独有 {} 项提交\n目标   {name} · {}   独有 {} 项提交\n将保留合并关系。变基可能改写共享历史，发生冲突时可继续或中止。",
                    &head[..12], preview.current_only, &preview.target_tip[..12], preview.target_only
                );
                let op = GitOperation::Rebase {
                    expected_branch: branch,
                    expected_head: head,
                    target: name,
                    expected_target: preview.target_tip,
                    plan: Vec::new(),
                };
                s.confirm_as(ButtonVariant::Danger, "将当前分支变基到目标分支？", &detail, w, cx, move |s, w, cx| {
                    s.run_rebase(op, w, cx)
                });
            },
        );
    }

    pub(super) fn organize(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else { return };
        if !available(repo) {
            return;
        }
        let branch = repo.branch.clone();
        let head = repo.head.clone();
        self.read(
            "正在读取可整理的提交…",
            w,
            cx,
            move |root| {
                let actual = git::repository(root)?;
                if !available(&actual) || actual.head != head || actual.branch != branch {
                    return Err(AppError::new("分支或工作区已变化，请先刷新", ""));
                }
                let history = git::scoped_history(root, 0, Some(&head), false)?;
                Plan::new(branch, head, history.commits)
            },
            |s, plan, _, _| {
                s.show_history_tab();
                s.selected = None;
                s.selection = history::Selection::default();
                s.management = Some(management::Page::Organize(plan));
            },
        );
    }

    fn edit_plan(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Plan)) {
        if self.busy.is_none()
            && let Some(management::Page::Organize(plan)) = &mut self.management
        {
            edit(plan);
            cx.notify();
        }
    }

    fn confirm_plan(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(management::Page::Organize(plan)) = &self.management else {
            return;
        };
        let Some(op) = plan.operation() else { return };
        let count = |verb| plan.steps.iter().filter(|s| s.verb == verb).count();
        let mut detail = format!(
            "{} · {}\n保留 {} 项，合入 {} 项，丢弃 {} 项。将按列表顺序改写提交，请确认这些提交尚未共享。",
            plan.branch,
            &plan.head[..12],
            count(Verb::Pick),
            count(Verb::Fixup),
            count(Verb::Drop)
        );
        if count(Verb::Drop) > 0 {
            detail.push_str("\n丢弃的提交及其更改将从此分支移除。");
        }
        self.confirm_as(
            ButtonVariant::Danger,
            "执行交互式变基？",
            &detail,
            w,
            cx,
            move |s, w, cx| s.run_rebase(op, w, cx),
        );
    }

    fn run_rebase(&mut self, op: GitOperation, w: &mut Window, cx: &mut Context<Self>) {
        self.management = None;
        self.layout.hide_right = false;
        self.mutate(
            "正在变基…",
            w,
            cx,
            move |root, _| git::execute_operation(root, op),
            Mutation::Local,
        );
    }

    pub(super) fn plan_panel(
        &self,
        plan: &Plan,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some();
        let owner = menus::Menu(cx.weak_entity(), self.layout_id);
        let count = plan.steps.len();
        let choices = plan
            .history
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{} 项 · {}", i + 1, c.subject))
            .collect::<Vec<_>>();
        let scroll = w.use_state(cx, |_, _| ScrollHandle::new());
        let mut rows = v_flex()
            .id("rebase-plan")
            .track_scroll(scroll.read(cx))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        for (i, step) in plan.steps.iter().enumerate() {
            let commit = &plan.history[step.index];
            let mut row = h_flex()
                .flex_none()
                .px_3()
                .gap_1()
                .h(px(42.))
                .border_b_1()
                .border_color(cx.theme().border);
            for (id, icon, delta) in [
                ("earlier", IconName::ArrowUp, -1isize),
                ("later", IconName::ArrowDown, 1),
            ] {
                let to = i.checked_add_signed(delta).filter(|n| *n < count);
                row = row.child(
                    ui::button((id, i))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(icon))
                        .tooltip(if delta < 0 { "提前" } else { "推后" })
                        .disabled(busy || to.is_none())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if let Some(to) = to {
                                s.edit_plan(cx, |p| p.steps.swap(i, to));
                            }
                        })),
                );
            }
            row = row
                .child(
                    div()
                        .font_family(crate::theme::MONO_FONT)
                        .text_color(cx.theme().muted_foreground)
                        .child(commit.hash[..8].to_owned()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .when(step.verb == Verb::Drop, |d| {
                            d.text_color(cx.theme().danger).line_through()
                        })
                        .child(commit.subject.clone()),
                );
            for (verb, label, tip) in [
                (Verb::Pick, "保留", "保留为独立提交"),
                (
                    Verb::Fixup,
                    "合入",
                    "合入上一条保留的提交，不保留本条提交信息",
                ),
                (Verb::Drop, "丢弃", "移除此提交及其更改"),
            ] {
                row = row.child(
                    ui::button((verb.name(), i))
                        .xsmall()
                        .label(label)
                        .tooltip(tip)
                        .when(step.verb != verb, |b| b.ghost())
                        .when(step.verb == verb && verb == Verb::Drop, |b| b.danger())
                        .when(step.verb == verb && verb != Verb::Drop, |b| b.primary())
                        .disabled(busy)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.edit_plan(cx, |p| p.steps[i].verb = verb)
                        })),
                );
            }
            rows = rows.child(row);
        }
        let invalid = plan.invalid();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .p_3()
                    .flex_none()
                    .gap_2()
                    .child(Icon::new(IconName::GitBranch).small())
                    .child(div().flex_1().text_ellipsis().child(format!(
                        "{} · {}",
                        plan.branch,
                        &plan.head[..10]
                    )))
                    .child(
                        ui::button("plan-count")
                            .small()
                            .label(format!("最近 {count} 项"))
                            .icon(Icon::new(IconName::ChevronDown))
                            .disabled(busy)
                            .tooltip("更改范围会重置整理计划")
                            .dropdown_menu(&self.popup, cx, move |mut menu, _, _| {
                                for (i, label) in choices.iter().enumerate() {
                                    menu = menu.item(
                                        owner
                                            .action(label.clone(), move |s, _, cx| {
                                                s.edit_plan(cx, |p| p.reset(i + 1))
                                            })
                                            .checked(i + 1 == count),
                                    );
                                }
                                menu
                            }),
                    )
                    .child(
                        ui::button("plan-reset")
                            .ghost()
                            .small()
                            .label("重置计划")
                            .disabled(busy)
                            .on_click(
                                cx.listener(move |s, _, _, cx| s.edit_plan(cx, |p| p.reset(count))),
                            ),
                    ),
            )
            .child(
                div()
                    .px_3()
                    .pb_2()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child("从上到下执行。合入时沿用前一项的提交信息。"),
            )
            .child(rows)
            .child(ui::scrollbar(scroll.read(cx)))
            .child(
                h_flex()
                    .gap_2()
                    .p_3()
                    .flex_none()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .child(invalid.unwrap_or("请先确认这些提交尚未共享。"))
                            .when(invalid.is_some(), |d| d.text_color(cx.theme().danger)),
                    )
                    .child(
                        ui::button("apply-plan")
                            .small()
                            .primary()
                            .label("执行变基")
                            .disabled(busy || invalid.is_some())
                            .on_click(cx.listener(|s, _, w, cx| s.confirm_plan(w, cx))),
                    ),
            )
            .into_any_element()
    }
}
