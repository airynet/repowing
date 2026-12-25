use super::*;

#[derive(Clone)]
struct Lease {
    branch: String,
    head: String,
    remote: String,
    url: String,
    tip: String,
}

impl Workbench {
    pub(super) fn lease_push(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else { return };
        if self.busy.is_some() || repo.detached || !repo.has_head || repo.operation.is_some() {
            return;
        }
        let Some(remote) = self
            .push_remote(repo)
            .and_then(|name| repo.remotes.iter().find(|r| r.name == name))
        else {
            return;
        };
        if remote.push_urls.len() != 1 || remote.fetch_urls != remote.push_urls {
            self.error(AppError::new(
                "受保护推送要求唯一且相同的收发地址",
                &remote.name,
            ));
            cx.notify();
            return;
        }
        let branch = repo.branch.clone();
        let head = repo.head.clone();
        let url = remote.push_url.clone();
        let remote = remote.name.clone();
        let Some(task) = self.begin_task(cx) else {
            return;
        };
        self.read(
            "正在校验远程同名分支…",
            w,
            cx,
            move |root| {
                let tip = git::remote_branches_task(root, &remote, Some(&task))?
                    .into_iter()
                    .find(|b| b.name == branch)
                    .ok_or_else(|| AppError::new("远程没有同名分支，请使用普通推送", &branch))?
                    .hash;
                Ok(Lease {
                    branch,
                    head,
                    remote,
                    url,
                    tip,
                })
            },
            |s, lease, w, cx| {
                if lease.tip == lease.head {
                    s.notice(Notice::Info, "远程分支已经是当前提交");
                    return;
                }
                s.confirm_lease(lease, w, cx);
            },
        );
    }

    fn confirm_lease(&mut self, lease: Lease, w: &mut Window, cx: &mut Context<Self>) {
        let owner = cx.weak_entity();
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("输入完整本地分支名"));
        let details = format!(
            "{}\n{}/{}   {} → {}\n可能覆盖他人的提交。请输入 {} 确认。",
            lease.url,
            lease.remote,
            lease.branch,
            lease.tip.chars().take(12).collect::<String>(),
            lease.head.chars().take(12).collect::<String>(),
            lease.branch
        );
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let owner = owner.clone();
            let input = input.clone();
            let expected = lease.clone();
            dialog
                .title("覆盖远程同名分支")
                .description(details.clone())
                .child(Input::new(&input).id("confirm-branch"))
                .confirm()
                .ok_variant(ButtonVariant::Danger)
                .ok_text("受保护推送")
                .on_ok(move |_, w, cx| {
                    if input.read(cx).value().as_str() != expected.branch {
                        return Self::invalid_field(
                            &owner,
                            &input,
                            "输入的名称与目标分支不一致",
                            w,
                            cx,
                        );
                    }
                    let op = GitOperation::LeasePush {
                        expected_branch: expected.branch.clone(),
                        expected_head: expected.head.clone(),
                        remote: expected.remote.clone(),
                        expected_url: expected.url.clone(),
                        expected_remote: expected.tip.clone(),
                    };
                    let _ = owner.update(cx, |s, cx| {
                        s.mutate(
                            "正在受保护推送…",
                            w,
                            cx,
                            move |root, task| git::execute_operation_task(root, op, task),
                            Mutation::Cancellable,
                        );
                    });
                    true
                })
        });
    }
}
