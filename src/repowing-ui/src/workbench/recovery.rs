use super::*;

impl Workbench {
    pub(super) fn operation_controls(
        &self,
        repo: &Repository,
        operation: &str,
        conflicts: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let locked = self.busy.is_some();
        let empty = operation == "cherry-pick" && repo.files.iter().all(|f| f.untracked);
        let label = match operation {
            "merge" => "正在合并",
            "cherry-pick" => "正在挑拣",
            "revert" => "正在还原",
            "rebase" => "正在变基",
            _ => "Git 操作中",
        };
        h_flex()
            .px_3()
            .pb_2()
            .gap_1()
            .flex_none()
            .child(div().flex_1().text_ellipsis().child(label))
            .child(
                ui::button("continue-operation")
                    .small()
                    .primary()
                    .disabled(locked || conflicts)
                    .label(if empty {
                        "跳过空提交"
                    } else {
                        "继续操作"
                    })
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.finish_operation(false, empty, w, cx)),
                    ),
            )
            .child(
                ui::button("abort-operation")
                    .small()
                    .disabled(locked)
                    .label("中止")
                    .on_click(cx.listener(|s, _, w, cx| s.finish_operation(true, false, w, cx))),
            )
    }

    fn finish_operation(
        &mut self,
        abort: bool,
        skip: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = &self.repo else { return };
        let Some(operation) = repo.operation.clone() else {
            return;
        };
        let expected = (
            repo.branch.clone(),
            repo.head.clone(),
            Some(operation.clone()),
        );
        let (title, detail, op) = if abort {
            (
                "中止当前 Git 操作？",
                format!("中止 {operation} 将尝试恢复操作前的状态。解决冲突时所做的修改可能丢失。"),
                GitOperation::Abort { operation },
            )
        } else if skip {
            (
                "跳过空提交？",
                "当前挑拣没有产生待提交的更改。".into(),
                GitOperation::SkipEmptyCherryPick,
            )
        } else {
            (
                "继续当前 Git 操作？",
                format!("将使用暂存区中的内容继续 {operation}。"),
                GitOperation::Continue { operation },
            )
        };
        self.confirm_changes(title, detail, abort, w, cx, move |s, w, cx, fingerprint| {
            s.mutate(
                "正在处理 Git 操作…",
                w,
                cx,
                move |root, task| {
                    let actual = git::repository(root)?;
                    if (actual.branch, actual.head, actual.operation) != expected
                        || (!abort && actual.files.iter().any(|f| f.conflicted))
                        || git::change_fingerprint(root, abort)? != fingerprint
                    {
                        return Err(AppError::new("Git 操作、分支或文件已变化，请重新确认", ""));
                    }
                    git::execute_operation_task(root, op, task)
                },
                Mutation::Local,
            );
        });
    }
}
