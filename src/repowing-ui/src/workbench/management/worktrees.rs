use super::*;

fn state(tree: &WorktreeInfo) -> String {
    let status = match tree.dirty {
        _ if tree.prunable => "记录已失效",
        None => "状态不可读",
        Some(true) => "有未提交更改",
        Some(false) => "干净",
    };
    [
        tree.main.then_some("主工作树"),
        tree.current.then_some("当前打开"),
        tree.locked.then_some("已锁定"),
        Some(status),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

impl Workbench {
    pub(super) fn worktree_list(
        &self,
        trees: &[WorktreeInfo],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let repo = self.repo.as_ref().unwrap();
        let busy = self.busy.is_some();
        let scroll = w.use_state(cx, |_, _| ScrollHandle::new());
        let mut rows = v_flex()
            .id("worktrees")
            .track_scroll(scroll.read(cx))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        let stale = trees
            .iter()
            .filter(|tree| tree.prunable && !tree.locked)
            .map(|tree| tree.path.clone())
            .collect::<Vec<_>>();
        for (i, tree) in trees.iter().enumerate() {
            let path = tree.path.clone();
            let expected = tree.clone();
            let blocked = busy || tree.current || tree.prunable || tree.dirty.is_none();
            let remove_blocked = blocked || tree.main || tree.locked || tree.dirty != Some(false);
            let name = format!(
                "{}   ·   {}",
                tree.branch.as_deref().unwrap_or("分离 HEAD"),
                tree.head.chars().take(10).collect::<String>()
            );
            let warning = format!(
                "{}\n本地分支保留。目录中被 Git 忽略的文件也可能被删除。",
                expected.path
            );
            rows = rows.child(
                v_flex()
                    .flex_none()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .p_3()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(Icon::new(IconName::GitBranch).small())
                            .child(
                                div()
                                    .flex_1()
                                    .text_ellipsis()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(name),
                            )
                            .child(
                                ui::button(("open-tree", i))
                                    .small()
                                    .label("打开")
                                    .disabled(blocked)
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.switch(Some(path.clone()), w, cx)
                                    })),
                            )
                            .child(
                                ui::button(("remove-tree", i))
                                    .small()
                                    .label("移除")
                                    .disabled(remove_blocked)
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        let op = GitOperation::RemoveWorktree {
                                            expected: expected.clone(),
                                        };
                                        s.confirm_as(
                                            ButtonVariant::Danger,
                                            "移除工作树目录？",
                                            &warning,
                                            w,
                                            cx,
                                            move |s, w, cx| s.run_management(op, w, cx),
                                        );
                                    })),
                            ),
                    )
                    .child(div().child(tree.path.clone()))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(cx.theme().muted_foreground)
                            .child(state(tree)),
                    ),
            );
        }
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .p_3()
                    .gap_2()
                    .flex_none()
                    .child(
                        ui::button("create-tree")
                            .small()
                            .label("从 HEAD 新建")
                            .disabled(busy || !repo.has_head)
                            .on_click(cx.listener(|s, _, w, cx| s.new_worktree(w, cx))),
                    )
                    .child(
                        ui::button("prune-trees")
                            .small()
                            .label(format!("清理失效记录 ({})", stale.len()))
                            .disabled(busy || stale.is_empty())
                            .on_click(cx.listener(move |s, _, w, cx| {
                                let op = GitOperation::PruneWorktrees {
                                    expected: stale.clone(),
                                };
                                s.confirm_as(
                                    ButtonVariant::Danger,
                                    "清理以下失效工作树记录？",
                                    &stale.join("\n"),
                                    w,
                                    cx,
                                    move |s, w, cx| s.run_management(op, w, cx),
                                );
                            })),
                    ),
            )
            .child(rows)
            .child(ui::scrollbar(scroll.read(cx)))
            .into_any_element()
    }

    fn new_worktree(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(repo) = &self.repo {
            self.worktree_at(repo.head.clone(), w, cx);
        }
    }

    pub(in crate::workbench) fn worktree_at(
        &mut self,
        commit: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.view_load = None;
        let name = cx.new(|cx| InputState::new(w, cx).placeholder("新分支名称"));
        let directory = cx.new(|cx| InputState::new(w, cx).placeholder("工作树目录的完整路径"));
        let owner = cx.weak_entity();
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let owner = owner.clone();
            let name = name.clone();
            let directory = directory.clone();
            let commit = commit.clone();
            dialog
                .title("新建工作树")
                .description(format!("从 {commit} 创建新分支和工作树。"))
                .child(
                    ui::dialog::fields()
                        .child(Input::new(&name).id("tree-branch"))
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&directory).id("tree-path")),
                                )
                                .child(repositories::directory_button("browse", directory.clone())),
                        ),
                )
                .confirm()
                .ok_text("新建")
                .on_ok(move |_, w, cx| {
                    for (field, hint) in [
                        (&name, "请输入新分支名称"),
                        (&directory, "请输入工作树目录"),
                    ] {
                        if field.read(cx).value().trim().is_empty() {
                            return Self::invalid_field(&owner, field, hint, w, cx);
                        }
                    }
                    let op = GitOperation::CreateWorktree {
                        commit: commit.clone(),
                        name: name.read(cx).value().trim().to_owned(),
                        directory: directory.read(cx).value().trim().to_owned(),
                    };
                    let _ = owner.update(cx, |s, cx| s.run_management(op, w, cx));
                    true
                })
        });
    }
}
