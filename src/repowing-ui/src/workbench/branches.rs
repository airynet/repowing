use super::*;
use crate::ui::menu::PopupMenu;

pub(super) fn reference(branch: &Branch) -> String {
    format!(
        "refs/{}/{}",
        if branch.remote { "remotes" } else { "heads" },
        branch.name
    )
}

pub(super) fn sync_label(branch: &Branch, sync: &BranchSync) -> String {
    format!(
        "{} · 传入 {}，传出 {}",
        branch.name, sync.behind, sync.ahead
    )
}

pub(super) fn sync_badge(branch: &Branch, cx: &App) -> Option<impl IntoElement + use<>> {
    let sync = branch.sync.as_ref()?;
    let text = match (sync.behind, sync.ahead) {
        (0, 0) => return None,
        (0, ahead) => format!("↑{ahead}"),
        (behind, 0) => format!("↓{behind}"),
        (behind, ahead) => format!("↓{behind} ↑{ahead}"),
    };
    Some(
        div()
            .id(SharedString::from(format!("sync-{}", branch.name)))
            .test_support()
            .role(Role::Label)
            .aria_label(sync_label(branch, sync))
            .flex_none()
            .whitespace_nowrap()
            .text_color(cx.theme().muted_foreground)
            .text_size(px(12.))
            .child(text),
    )
}

impl menus::Menu {
    pub(super) fn branch_menu(
        &self,
        mut menu: PopupMenu,
        branch: &Branch,
        busy: bool,
        favorite: bool,
        cx: &App,
    ) -> PopupMenu {
        let selected = branch.clone();
        let key = reference(branch);
        let merge = branch.clone();
        let from = branch.clone();
        let change = busy || branch.checked_out && !branch.current;
        menu = menu
            .item(
                self.action(
                    if branch.remote {
                        "创建跟踪分支并签出"
                    } else {
                        "签出"
                    },
                    move |s, w, cx| s.checkout_target(&selected, w, cx),
                )
                .disabled(change || branch.current),
            )
            .item(
                self.action("从此分支新建", move |s, w, cx| {
                    s.create_from(from.name.clone(), from.hash.clone(), w, cx)
                })
                .disabled(busy),
            )
            .item(
                self.action("合并到当前分支", move |s, w, cx| {
                    s.merge_branch(merge.clone(), w, cx)
                })
                .disabled(busy || branch.current),
            )
            .item(
                self.action("收藏分支", move |s, _, cx| {
                    s.toggle_favorite(&key, cx);
                })
                .checked(favorite),
            );
        if branch.remote {
            let tracked = branch.clone();
            return menu.separator().item(
                self.action("移除本地跟踪引用", move |s, w, cx| {
                    s.remove_tracking_branch(tracked.clone(), w, cx)
                })
                .disabled(busy)
                .danger(),
            );
        }
        menu = self.sync_items(menu, branch, busy, cx);
        let target = branch.clone();
        let can_rebase = !busy
            && !target.current
            && self
                .0
                .upgrade()
                .and_then(|view| view.read(cx).repo.as_ref().map(rebase::available))
                .unwrap_or(false);
        menu = menu.item(
            self.action("将当前分支变基到此处", move |s, w, cx| {
                s.rebase_branch(&target, w, cx)
            })
            .disabled(!can_rebase),
        );
        let rename = branch.clone();
        let remove = branch.clone();
        menu = menu.separator().item(
            self.action("重命名", move |s, w, cx| {
                s.rename_branch(rename.clone(), w, cx)
            })
            .disabled(change),
        );
        if !change
            && let Some(owner) = self.0.upgrade()
            && let Some(repo) = &owner.read(cx).repo
        {
            let remotes = repo
                .branches
                .iter()
                .filter(|b| b.remote)
                .map(|b| b.name.clone())
                .collect::<Vec<_>>();
            if !remotes.is_empty() || !branch.upstream_ref.is_empty() {
                let view = self.clone();
                let local = branch.clone();
                menu = menu.submenu("设置上游", move |mut menu| {
                    for remote in &remotes {
                        let name = remote.clone();
                        let target = local.clone();
                        menu = menu.item(
                            view.action(remote.clone(), move |s, w, cx| {
                                s.track_branch(target.clone(), Some(name.clone()), w, cx)
                            })
                            .checked(local.upstream_ref == format!("refs/remotes/{remote}")),
                        );
                    }
                    let target = local.clone();
                    menu.separator().item(
                        view.action("取消跟踪", move |s, w, cx| {
                            s.track_branch(target.clone(), None, w, cx)
                        })
                        .disabled(local.upstream_ref.is_empty()),
                    )
                });
            }
        }
        menu.item(
            self.action("删除本地分支", move |s, w, cx| {
                s.delete_branch(remove.clone(), w, cx)
            })
            .disabled(change || branch.current)
            .danger(),
        )
    }
}

impl Workbench {
    fn branch_name(
        &mut self,
        title: &'static str,
        description: String,
        initial: String,
        w: &mut Window,
        cx: &mut Context<Self>,
        submit: impl Fn(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.view_load = None;
        let owner = cx.weak_entity();
        let input = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("本地分支名称")
                .default_value(initial)
        });
        let submit = std::rc::Rc::new(submit);
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let input = input.clone();
            let owner = owner.clone();
            let submit = submit.clone();
            dialog
                .title(title)
                .description(description.clone())
                .child(Input::new(&input).id("branch-name"))
                .confirm()
                .ok_text("确定")
                .on_ok(move |_, w, cx| {
                    let value = input.read(cx).value().trim().to_owned();
                    if value.is_empty() {
                        return Self::invalid_field(&owner, &input, "请输入本地分支名称", w, cx);
                    }
                    let _ = owner.update(cx, |s, cx| submit(s, value, w, cx));
                    true
                })
        });
    }

    pub(super) fn checkout_target(&mut self, b: &Branch, w: &mut Window, cx: &mut Context<Self>) {
        if b.remote {
            let upstream = b.name.clone();
            let local = self
                .repo
                .as_ref()
                .and_then(|r| {
                    r.remotes
                        .iter()
                        .filter_map(|remote| b.name.strip_prefix(&format!("{}/", remote.name)))
                        .min_by_key(|name| name.len())
                })
                .unwrap_or(&b.name)
                .to_owned();
            self.branch_name(
                "创建并签出跟踪分支",
                format!("上游为 {upstream}"),
                local,
                w,
                cx,
                move |s, name, w, cx| {
                    s.checkout(
                        BranchCheckout {
                            name,
                            upstream: Some(upstream.clone()),
                            strategy: None,
                            fingerprint: None,
                        },
                        w,
                        cx,
                    )
                },
            );
        } else {
            self.checkout(
                BranchCheckout {
                    name: b.name.clone(),
                    upstream: None,
                    strategy: None,
                    fingerprint: None,
                },
                w,
                cx,
            );
        }
    }

    pub(super) fn new_branch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(repo) = &self.repo
            && repo.has_head
        {
            self.create_from(repo.branch.clone(), repo.head.clone(), w, cx);
        }
    }

    pub(super) fn create_from(
        &mut self,
        source: String,
        hash: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.create_branch_dialog(source, hash, false, String::new(), w, cx);
    }

    pub(super) fn create_and_switch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(repo) = self
            .repo
            .as_ref()
            .filter(|r| r.has_head && r.operation.is_none())
        {
            self.create_branch_dialog(
                repo.branch.clone(),
                repo.head.clone(),
                true,
                String::new(),
                w,
                cx,
            );
        }
    }

    pub(super) fn create_branch_dialog(
        &mut self,
        source: String,
        hash: String,
        checkout: bool,
        initial: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, effect) = if checkout {
            ("新建并切换分支", "创建后切换到新分支")
        } else {
            ("新建本地分支", "创建后仍留在当前分支")
        };
        self.branch_name(
            title,
            format!(
                "起点为 {source} · {}，{effect}。",
                hash.chars().take(10).collect::<String>()
            ),
            initial,
            w,
            cx,
            move |s, name, w, cx| {
                s.operation(
                    GitOperation::CreateBranch {
                        commit: hash.clone(),
                        name,
                        checkout,
                    },
                    None,
                    w,
                    cx,
                )
            },
        );
    }

    pub(super) fn rename_branch(&mut self, b: Branch, w: &mut Window, cx: &mut Context<Self>) {
        self.branch_name(
            "重命名分支",
            format!("当前名称为 {}", b.name),
            b.name.clone(),
            w,
            cx,
            move |s, new_name, w, cx| {
                s.operation(
                    GitOperation::RenameBranch {
                        name: b.name.clone(),
                        new_name,
                    },
                    Some(b.clone()),
                    w,
                    cx,
                );
            },
        );
    }

    pub(super) fn track_branch(
        &mut self,
        b: Branch,
        upstream: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let detail = format!(
            "{} → {}",
            b.name,
            upstream.as_deref().unwrap_or("不跟踪上游")
        );
        self.confirm(
            "更改本地分支的上游？",
            &detail,
            w,
            cx,
            move |s, w, cx| {
                s.operation(
                    GitOperation::TrackBranch {
                        name: b.name.clone(),
                        upstream,
                    },
                    Some(b),
                    w,
                    cx,
                )
            },
        );
    }

    pub(super) fn merge_branch(&mut self, b: Branch, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else { return };
        if repo.detached || !repo.has_head {
            self.error(AppError::new("请先签出已有提交的本地分支", ""));
            cx.notify();
            return;
        }
        let detail = format!("将 {} · {} 合并到 {}。", b.name, b.hash, repo.branch);
        self.confirm("合并分支？", &detail, w, cx, move |s, w, cx| {
            s.operation(
                GitOperation::Merge {
                    commit: b.hash.clone(),
                },
                Some(b),
                w,
                cx,
            )
        });
    }

    pub(super) fn delete_branch(&mut self, b: Branch, w: &mut Window, cx: &mut Context<Self>) {
        if b.remote || b.current || b.checked_out {
            return;
        }
        let name = b.name.clone();
        self.read(
            "检查分支合并状态…",
            w,
            cx,
            move |root| git::preview_branch_deletion(root, &name),
            move |s, preview, w, cx| {
                let detail = format!(
                    "{} · {}\n{}",
                    b.name,
                    preview.tip,
                    if preview.merged {
                        "已合并到当前分支。"
                    } else {
                        "尚未合并，删除后可能丢失独有提交。"
                    }
                );
                s.confirm_as(
                    ButtonVariant::Danger,
                    "删除本地分支？",
                    &detail,
                    w,
                    cx,
                    move |s, w, cx| {
                        let op = GitOperation::DeleteLocalBranch {
                            name: b.name.clone(),
                            expected_tip: preview.tip,
                            allow_unmerged: !preview.merged,
                        };
                        if preview.merged {
                            s.operation(op, Some(b), w, cx);
                        } else {
                            s.confirm_as(
                                ButtonVariant::Danger,
                                "确认强制删除未合并分支？",
                                &b.name.clone(),
                                w,
                                cx,
                                move |s, w, cx| s.operation(op, Some(b), w, cx),
                            );
                        }
                    },
                );
            },
        );
    }

    fn operation(
        &mut self,
        mut op: GitOperation,
        branch: Option<Branch>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = &self.repo else { return };
        let head = (repo.branch.clone(), repo.head.clone());
        let switched = match &op {
            GitOperation::CreateBranch {
                name,
                checkout: true,
                ..
            } => Some(name.clone()),
            _ => None,
        };
        let kind = if matches!(op, GitOperation::Merge { .. }) {
            Mutation::Cancellable
        } else {
            Mutation::Local
        };
        let update = match &op {
            GitOperation::RenameBranch { name, new_name } => {
                Some((name.clone(), Some(new_name.clone())))
            }
            GitOperation::DeleteLocalBranch { name, .. } => Some((name.clone(), None)),
            _ => None,
        };
        self.mutate_then(
            "正在更新分支…",
            w,
            cx,
            move |root, task| {
                let actual = git::repository(root)?;
                if (actual.branch, actual.head) != head {
                    return Err(AppError::new("当前分支或 HEAD 已变化，请重新确认", ""));
                }
                if let Some(expected) = branch {
                    let target = reference(&expected);
                    if !actual.branches.iter().any(|b| {
                        reference(b) == target
                            && b.tip == expected.tip
                            && b.upstream_ref == expected.upstream_ref
                            && b.checked_out == expected.checked_out
                    }) {
                        return Err(AppError::new("目标分支已变化，请重新确认", target));
                    }
                    if let GitOperation::Merge { commit } = &mut op {
                        *commit = git::resolve_commit(root, &target)?;
                        if !commit.starts_with(&expected.hash) {
                            return Err(AppError::new("合并目标已变化", target));
                        }
                    }
                }
                git::execute_operation_task(root, op, task)
            },
            kind,
            move |s, cx| {
                if let Some(name) = switched
                    && let Some(repo) = &s.repo
                {
                    s.prefs.remember_branch(&repo.path, &name);
                    s.persist(cx);
                }
                if let Some((name, new_name)) = update
                    && let Some(repo) = &s.repo
                {
                    s.prefs
                        .update_local_branch(&repo.path, &name, new_name.as_deref());
                    s.persist(cx);
                }
            },
        );
    }
}
