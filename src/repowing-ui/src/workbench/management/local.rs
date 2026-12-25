use super::*;
use gpui_kit::component::checkbox::Checkbox;
use std::collections::BTreeSet;

struct Row {
    index: usize,
    favorite: bool,
    selected: bool,
    recent: Option<usize>,
    protected: Option<&'static str>,
}

impl Workbench {
    pub(in crate::workbench) fn toggle_favorite(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else { return };
        let set = self
            .prefs
            .favorite_branches
            .entry(repo.path.clone())
            .or_default();
        if !set.remove(key) {
            set.insert(key.to_owned());
            if let Some(Page::Branches { selected, .. }) = &mut self.management
                && let Some(name) = key.strip_prefix("refs/heads/")
            {
                selected.remove(name);
            }
        }
        self.persist(cx);
    }

    pub(super) fn local_branches(
        &self,
        merged: &HashMap<String, String>,
        selected: &BTreeSet<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let repo = self.repo.as_ref().unwrap();
        let favorites = self.prefs.favorite_branches.get(&repo.path);
        let recent = self.prefs.recent_branches.get(&repo.path);
        let query = self.local_filter.read(cx).value().to_lowercase();
        let busy = self.busy.is_some();
        let blocked = busy || repo.operation.is_some() || repo.detached;
        let mut rows: Vec<_> = repo
            .branches
            .iter()
            .enumerate()
            .filter(|(_, b)| !b.remote && b.name.to_lowercase().contains(&query))
            .map(|(index, b)| {
                let favorite = favorites.is_some_and(|set| set.contains(&branches::reference(b)));
                let protected = if b.current {
                    Some("当前")
                } else if b.checked_out {
                    Some("其他工作树")
                } else if favorite {
                    Some("已收藏")
                } else if merged.get(&b.name) != Some(&b.tip) {
                    Some("未合并")
                } else {
                    None
                };
                Row {
                    index,
                    favorite,
                    protected,
                    selected: selected.contains(&b.name),
                    recent: recent.and_then(|names| names.iter().position(|name| name == &b.name)),
                }
            })
            .collect();
        rows.sort_by_key(|r| (!r.favorite, r.recent.unwrap_or(usize::MAX)));
        let count = rows.len();
        let scroll = w.use_state(cx, |_, _| UniformListScrollHandle::new());
        let list = uniform_list(
            "local-branches",
            count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                let Some(repo) = &s.repo else {
                    return Vec::new();
                };
                range
                    .filter_map(|i| {
                        let row = rows.get(i)?;
                        let branch = repo.branches.get(row.index)?;
                        let key = branches::reference(branch);
                        let owner = cx.weak_entity();
                        let name = branch.name.clone();
                        let target = branch.clone();
                        let info = row.protected.unwrap_or(if row.recent.is_some() {
                            "最近签出 · 已合并"
                        } else {
                            "已合并"
                        });
                        Some(
                            h_flex()
                                .h(px(38.))
                                .w_full()
                                .px_3()
                                .gap_2()
                                .border_b_1()
                                .border_color(cx.theme().border)
                                .child(
                                    Checkbox::new(SharedString::from(format!("clean-{name}")))
                                        .checked(row.selected)
                                        .disabled(blocked || row.protected.is_some())
                                        .on_change(move |checked, _, cx| {
                                            let _ = owner.update(cx, |s, cx| {
                                                if let Some(Page::Branches { selected, .. }) =
                                                    &mut s.management
                                                {
                                                    if *checked {
                                                        selected.insert(name.clone());
                                                    } else {
                                                        selected.remove(&name);
                                                    }
                                                    cx.notify();
                                                }
                                            });
                                        }),
                                )
                                .child(
                                    ui::button(SharedString::from(format!("star-{}", branch.name)))
                                        .ghost()
                                        .xsmall()
                                        .icon(
                                            Icon::new(IconName::Star).when(row.favorite, |icon| {
                                                icon.text_color(cx.theme().warning)
                                            }),
                                        )
                                        .tooltip(if row.favorite {
                                            "取消收藏"
                                        } else {
                                            "收藏分支"
                                        })
                                        .disabled(busy)
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            s.toggle_favorite(&key, cx)
                                        })),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_ellipsis()
                                        .child(branch.name.clone()),
                                )
                                .children(branches::sync_badge(branch, cx))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(cx.theme().muted_foreground)
                                        .child(info),
                                )
                                .child(
                                    ui::button(SharedString::from(format!(
                                        "switch-{}",
                                        branch.name
                                    )))
                                    .xsmall()
                                    .label("签出")
                                    .disabled(
                                        busy || repo.operation.is_some()
                                            || branch.current
                                            || branch.checked_out,
                                    )
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.checkout_target(&target, w, cx)
                                    })),
                                ),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(scroll.read(cx))
        .flex_1()
        .min_h_0()
        .w_full();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .p_3()
                    .gap_2()
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(ui::search(&self.local_filter).id("local-filter").small()),
                    )
                    .child(format!("{count} 项")),
            )
            .when(count == 0, |d| d.child(ui::hint("没有匹配的分支", cx)))
            .child(list)
            .child(ui::scrollbar(scroll.read(cx)))
            .child(
                h_flex()
                    .flex_none()
                    .p_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .child("仅清理已合并、未收藏、未签出的本地分支。"),
                    )
                    .child(
                        ui::button("cleanup-branches")
                            .small()
                            .danger()
                            .label(format!("清理所选 ({})", selected.len()))
                            .disabled(blocked || selected.is_empty())
                            .on_click(cx.listener(|s, _, w, cx| s.confirm_cleanup(w, cx))),
                    ),
            )
            .into_any_element()
    }

    fn confirm_cleanup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(repo), Some(Page::Branches { merged, selected })) =
            (&self.repo, &self.management)
        else {
            return;
        };
        if selected.is_empty() || repo.detached || repo.operation.is_some() {
            return;
        }
        let favorites = self.prefs.favorite_branches.get(&repo.path);
        let mut batch = Vec::new();
        for name in selected {
            if favorites.is_some_and(|set| set.contains(&format!("refs/heads/{name}"))) {
                return;
            }
            let Some(tip) = merged.get(name) else { return };
            batch.push((name.clone(), tip.clone()));
        }
        let branch = repo.branch.clone();
        let head = repo.head.clone();
        let detail = format!(
            "已合并到 {branch} · {}。仅删除以下本地分支，保留远程分支。\n{}",
            &head[..10],
            batch
                .iter()
                .map(|(name, tip)| format!("{name}   {}", &tip[..10]))
                .collect::<Vec<_>>()
                .join("\n")
        );
        self.confirm_as(
            ButtonVariant::Danger,
            &format!("清理 {} 个本地分支？", batch.len()),
            &detail,
            w,
            cx,
            move |s, w, cx| {
                s.mutate(
                    "正在清理本地分支…",
                    w,
                    cx,
                    move |root, _| cleanup(root, &branch, &head, batch),
                    Mutation::Local,
                );
            },
        );
    }
}

fn cleanup(
    root: &Path,
    branch: &str,
    head: &str,
    batch: Vec<(String, String)>,
) -> AppResult<ActionResult> {
    let actual = git::repository(root)?;
    if actual.detached
        || actual.branch != branch
        || actual.head != head
        || actual.operation.is_some()
    {
        return Err(AppError::new("当前分支或操作已变化，请重新确认", branch));
    }
    // Reject a stale selection before deleting anything. Git may still change between commands.
    let merged = git::merged_branches(root)?;
    let occupied: BTreeSet<_> = actual
        .branches
        .iter()
        .filter(|b| !b.remote && (b.current || b.checked_out))
        .map(|b| &b.name)
        .collect();
    for (name, tip) in &batch {
        if merged.get(name) != Some(tip) || occupied.contains(name) {
            return Err(AppError::new(
                "所选分支已变化或被工作树占用，请重新确认",
                name,
            ));
        }
    }
    let mut done = Vec::new();
    for (name, expected_tip) in batch {
        let result = git::current_branch_contains_commit(root, branch, head, &expected_tip)
            .and_then(|contained| {
                if !contained {
                    return Err(AppError::new("已合并状态变化", &name));
                }
                git::execute_operation(
                    root,
                    GitOperation::DeleteLocalBranch {
                        name: name.clone(),
                        expected_tip,
                        allow_unmerged: false,
                    },
                )
            });
        if let Err(error) = result {
            return Err(AppError::new(
                format!("已删除 {} 项，清理停止于 {name}", done.len()),
                format!("{}\n{}\n{}", error.message, error.details, done.join("\n")),
            ));
        }
        done.push(name);
    }
    Ok(ActionResult {
        message: format!("已清理 {} 个本地分支", done.len()),
        stdout: done.join("\n"),
        stderr: String::new(),
    })
}
