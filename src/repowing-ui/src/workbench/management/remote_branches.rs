use super::remotes::verify_remote;
use super::*;

impl Workbench {
    pub(super) fn query_remote_branches(
        &mut self,
        remote: Remote,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self.begin_task(cx) else {
            return;
        };
        let expected = remote.clone();
        self.read("正在查询远程分支…",w,cx,move |root| {
            verify_remote(root,&expected)?;
            git::remote_branches_task(root,&expected.name,Some(&task))
        },move |s,heads,w,cx| {
            if !matches!(&s.management,Some(Page::RemoteBranches(current,_)) if *current == remote) {
                s.local_filter.update(cx, |input,cx| input.set_value("",w,cx));
            }
            s.management=Some(Page::RemoteBranches(remote,heads));
        });
    }

    pub(super) fn remote_branch_list(
        &self,
        remote: &Remote,
        heads: &[RemoteBranch],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = self.local_filter.read(cx).value().to_lowercase();
        let indices = heads
            .iter()
            .enumerate()
            .filter(|(_, head)| head.name.to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let count = indices.len();
        let scroll = w.use_state(cx, |_, _| UniformListScrollHandle::new());
        let list = uniform_list(
            "remote-branch-list",
            count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                let Some(Page::RemoteBranches(remote, heads)) = &s.management else {
                    return Vec::new();
                };
                range
                    .filter_map(|i| {
                        let index = *indices.get(i)?;
                        let head = heads.get(index)?;
                        Some(s.remote_branch_row(index, remote, head, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(scroll.read(cx))
        .flex_1()
        .min_h_0()
        .w_full();
        v_flex()
            .min_h_0()
            .flex_1()
            .child(
                h_flex()
                    .flex_none()
                    .p_3()
                    .gap_2()
                    .child(div().flex_1().text_ellipsis().child(remote.name.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(ui::search(&self.local_filter).small().id("remote-filter")),
                    )
                    .child(format!("{count} / {}", heads.len())),
            )
            .when(remote.fetch_urls != remote.push_urls, |d| {
                d.child(
                    div()
                        .px_3()
                        .pb_2()
                        .text_color(cx.theme().muted_foreground)
                        .child("提取与推送地址不同，无法在此删除服务器分支。"),
                )
            })
            .when(count == 0, |d| {
                d.child(ui::hint(
                    if heads.is_empty() {
                        "远程没有分支"
                    } else {
                        "没有匹配的分支"
                    },
                    cx,
                ))
            })
            .child(list)
            .child(ui::scrollbar(scroll.read(cx)))
            .into_any_element()
    }

    fn remote_branch_row(
        &self,
        index: usize,
        remote: &Remote,
        head: &RemoteBranch,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let busy = self.busy.is_some() || self.refresh_required;
        let target = remote.clone();
        let fetch = head.clone();
        let url = remote.push_url.clone();
        let delete = head.clone();
        let can_delete = remote.fetch_urls == remote.push_urls
            && remote.push_urls.len() == 1
            && self.repo.as_ref().is_some_and(|r| r.operation.is_none());
        h_flex()
            .h(px(40.))
            .w_full()
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .child(head.name.clone()),
            )
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .font_family(crate::theme::MONO_FONT)
                    .child(head.hash.chars().take(10).collect::<String>()),
            )
            .child(
                ui::button(("fetch-remote-branch", index))
                    .xsmall()
                    .label("获取并浏览")
                    .disabled(busy)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        let remote = target.clone();
                        let branch = fetch.name.clone();
                        let reference = format!("refs/remotes/{}/{branch}", remote.name);
                        s.mutate(
                            "正在获取远程分支…",
                            w,
                            cx,
                            move |root, task| {
                                verify_remote(root, &remote)?;
                                git::refresh_remote_branch(root, &remote.name, &branch, task)
                            },
                            Mutation::BrowseRemote(reference),
                        );
                    })),
            )
            .child(
                ui::button(("delete-remote-branch", index))
                    .xsmall()
                    .ghost()
                    .label("删除")
                    .disabled(busy || !can_delete)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        let branch = delete.clone();
                        let url = url.clone();
                        let detail = format!(
                            "{url}\n{}/{} · {}\n将删除服务器上的分支。远程提交已变化时会停止。",
                            branch.remote, branch.name, branch.hash
                        );
                        s.confirm_as(
                            ButtonVariant::Danger,
                            "删除服务器上的分支？",
                            &detail,
                            w,
                            cx,
                            move |s, w, cx| {
                                s.mutate(
                                    "正在删除远程分支…",
                                    w,
                                    cx,
                                    move |root, task| {
                                        git::delete_remote_branch_at(root, &branch, &url, task)
                                    },
                                    Mutation::Cancellable,
                                );
                            },
                        );
                    })),
            )
            .into_any_element()
    }

    pub(in crate::workbench) fn remove_tracking_branch(
        &mut self,
        branch: Branch,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !branch.remote {
            return;
        }
        let detail = format!(
            "{} · {}\n只移除此仓库中的远程跟踪引用。服务器分支保留，下次获取时可能重新出现。",
            branch.name, branch.hash
        );
        self.confirm_as(
            ButtonVariant::Danger,
            "移除本地跟踪引用？",
            &detail,
            w,
            cx,
            move |s, w, cx| {
                let key = branches::reference(&branch);
                s.mutate_then(
                    "正在移除本地跟踪引用…",
                    w,
                    cx,
                    move |root, _| git::delete_tracking_branch_at(root, &branch.name, &branch.tip),
                    Mutation::Local,
                    move |s, cx| {
                        if let Some(repo) = &s.repo
                            && let Some(favorites) = s.prefs.favorite_branches.get_mut(&repo.path)
                            && favorites.remove(&key)
                        {
                            s.persist(cx);
                        }
                    },
                );
            },
        );
    }
}
