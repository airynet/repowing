use super::*;
use crate::ui::menu::PopupMenu;

#[derive(Clone, Copy)]
pub(super) enum Action {
    Detach,
    Pick,
    Revert,
    Mixed,
    Hard,
}

impl menus::Menu {
    pub(super) fn commit_menu(
        &self,
        mut menu: PopupMenu,
        index: usize,
        commit: &Commit,
        cx: &mut App,
    ) -> PopupMenu {
        let Some(view) = self.0.upgrade() else {
            return menu;
        };
        let state = view.read(cx);
        if state.busy.is_some() || state.layout_id != self.1 {
            return menu;
        }
        let file = state.query.single_file().is_some();
        if file && !state.selection.rows.contains(&index) {
            view.update(cx, |s, cx| {
                s.selection.update(index, Modifiers::default());
                s.selected = None;
                cx.notify();
            });
        }
        let state = view.read(cx);
        let Some(repo) = &state.repo else { return menu };
        let multiple = file && state.selection.rows.len() > 1;
        let pair = state.selection.rows.len() == 2;
        let blocked =
            multiple || repo.operation.is_some() || repo.files.iter().any(|f| f.conflicted);
        let local = !blocked && !repo.detached && repo.has_head;
        let current = local
            && state.history.revision.as_deref().is_none_or(|r| {
                r.starts_with("refs/tags/") || r.strip_prefix("refs/heads/") == Some(&repo.branch)
            });
        let squash = current && state.squash_range(&commit.hash).is_some();
        let action = |label: &'static str, kind| {
            let commit = commit.clone();
            self.action(label, move |s, w, cx| {
                s.history_action(&commit, kind, None, w, cx)
            })
        };
        let details = commit.clone();
        let tag = commit.hash.clone();
        let branch = commit.hash.clone();
        let tree = commit.hash.clone();
        let target = commit.hash.clone();
        menu = menu
            .item(
                self.action("查看提交详情", move |s, w, cx| {
                    s.inspect(details.clone(), w, cx)
                })
                .disabled(multiple),
            )
            .when(file, |menu| {
                menu.item(
                    self.action("比较", |s, w, cx| s.file_comparison_dialog(true, w, cx))
                        .disabled(!pair),
                )
                .item(
                    self.action("比较提交", |s, w, cx| {
                        s.file_comparison_dialog(false, w, cx)
                    })
                    .disabled(!pair),
                )
            })
            .item(action("签出提交（分离 HEAD）", Action::Detach).disabled(blocked))
            .separator()
            .item(
                self.action("新建分支", move |s, w, cx| {
                    s.create_from("提交".into(), branch.clone(), w, cx)
                })
                .disabled(blocked),
            )
            .item(
                self.action("新建标签", move |s, w, cx| {
                    s.new_tag(tag.clone(), w, cx)
                })
                .disabled(multiple),
            )
            .item(
                self.action("新建工作树", move |s, w, cx| {
                    s.worktree_at(tree.clone(), w, cx)
                })
                .disabled(blocked),
            )
            .separator();
        for (label, kind, enabled) in [
            ("挑拣到当前分支", Action::Pick, local),
            ("还原提交", Action::Revert, current),
        ] {
            if enabled && commit.parents.len() > 1 {
                let owner = self.clone();
                let commit = commit.clone();
                menu = menu.submenu(label, move |mut menu| {
                    for (i, parent) in commit.parents.iter().enumerate() {
                        let commit = commit.clone();
                        let number = (i + 1) as u32;
                        menu = menu.item(owner.action(
                            format!("主线 {number} · {}", &parent[..10]),
                            move |s, w, cx| s.history_action(&commit, kind, Some(number), w, cx),
                        ));
                    }
                    menu
                });
            } else {
                menu = menu.item(action(label, kind).disabled(!enabled));
            }
        }
        menu.item(action("重置并保留工作区（mixed）", Action::Mixed).disabled(!current))
            .item(
                action("重置并丢弃更改（hard）", Action::Hard)
                    .danger()
                    .disabled(!current),
            )
            .item(
                self.action("合并所选提交（Squash）", move |s, w, cx| {
                    s.squash_selected(&target, w, cx)
                })
                .disabled(!squash),
            )
    }
}

impl Workbench {
    pub(super) fn history_action(
        &mut self,
        target: &Commit,
        action: Action,
        mainline: Option<u32>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = &self.repo else { return };
        if self.busy.is_some()
            || repo.operation.is_some()
            || (!matches!(action, Action::Detach) && (repo.detached || !repo.has_head))
        {
            return;
        }
        let expected_branch = repo.branch.clone();
        let expected_head = repo.head.clone();
        let commit = target.hash.clone();
        let mut detail = format!(
            "{} · {}\n{}\n{}",
            repo.name, repo.branch, commit, target.subject
        );
        if let Some(n) = mainline {
            let Some(parent) = n
                .checked_sub(1)
                .and_then(|i| target.parents.get(i as usize))
            else {
                return;
            };
            detail.push_str(&format!("\n主线父提交 {n} · {parent}"));
        }
        let (title, warning, op) = match action {
            Action::Detach => (
                "签出提交并分离 HEAD？",
                "后续提交需要新建分支才能保留。",
                GitOperation::Checkout { commit },
            ),
            Action::Pick => (
                "挑拣到当前分支？",
                "将应用所选提交的更改并创建提交，需要干净的工作区。",
                GitOperation::CherryPick {
                    commit,
                    mainline,
                    expected_branch,
                    expected_head,
                },
            ),
            Action::Revert => (
                "还原所选提交？",
                "将在当前分支创建反向提交，需要干净的工作区。",
                GitOperation::Revert {
                    commit,
                    mainline,
                    expected_branch,
                    expected_head,
                },
            ),
            Action::Mixed => (
                "重置当前分支并保留工作区？",
                "分支和暂存区将重置到所选提交。工作区内容保留，差异变为未暂存更改。",
                GitOperation::Reset {
                    commit,
                    mode: ResetMode::Mixed,
                    expected_branch,
                    expected_head,
                },
            ),
            Action::Hard => (
                "重置分支并丢弃本地更改？",
                "重置分支、暂存区和工作区。未提交的修改将丢失，阻碍检出的未跟踪文件也可能被删除。请先备份需要的内容。",
                GitOperation::Reset {
                    commit,
                    mode: ResetMode::Hard,
                    expected_branch,
                    expected_head,
                },
            ),
        };
        detail.push_str(&format!("\n{warning}"));
        let branch = repo.branch.clone();
        let head = repo.head.clone();
        let hash = target.hash.clone();
        self.read(
            "正在核对目标提交…",
            w,
            cx,
            move |root| {
                if matches!(action, Action::Mixed | Action::Hard | Action::Revert)
                    && !git::current_branch_contains_commit(root, &branch, &head, &hash)?
                {
                    return Err(AppError::new("所选提交不在当前分支的历史中", hash));
                }
                let fingerprint = git::change_fingerprint(root, true)?;
                Ok((branch, head, fingerprint))
            },
            move |s, (branch, head, fingerprint), w, cx| {
                s.confirm_as(
                    if matches!(action, Action::Hard) {
                        ButtonVariant::Danger
                    } else {
                        ButtonVariant::Primary
                    },
                    title,
                    &detail,
                    w,
                    cx,
                    move |s, w, cx| {
                        s.mutate(
                            "正在处理所选提交…",
                            w,
                            cx,
                            move |root, task| {
                                let repo = git::repository(root)?;
                                if repo.branch != branch
                                    || repo.head != head
                                    || repo.operation.is_some()
                                    || repo.files.iter().any(|f| f.conflicted)
                                    || git::change_fingerprint(root, true)? != fingerprint
                                {
                                    return Err(AppError::new(
                                        "当前分支、提交或文件已变化，请重新确认",
                                        "",
                                    ));
                                }
                                git::execute_operation_task(root, op, task)
                            },
                            if matches!(action, Action::Revert | Action::Pick) {
                                Mutation::Cancellable
                            } else {
                                Mutation::Local
                            },
                        );
                    },
                );
            },
        );
    }

    // Squash only a contiguous first-parent suffix ending at HEAD.
    pub(super) fn squash_range(&self, target: &str) -> Option<Vec<&Commit>> {
        let repo = self.repo.as_ref()?;
        if repo.detached
            || repo.operation.is_some()
            || !repo.files.is_empty()
            || self.selection.rows.len() < 2
        {
            return None;
        }
        let mut next = repo.head.as_str();
        let mut range = vec![];
        for &index in &self.selection.rows {
            let commit = self.history.commits.get(index)?;
            if commit.hash != next || commit.parents.len() > 1 {
                return None;
            }
            range.push(commit);
            next = commit.parents.first().map_or("", String::as_str);
        }
        range.iter().any(|c| c.hash == target).then_some(range)
    }

    pub(super) fn squash_selected(&mut self, target: &str, w: &mut Window, cx: &mut Context<Self>) {
        let (Some(repo), Some(range)) = (&self.repo, self.squash_range(target)) else {
            return;
        };
        let branch = repo.branch.clone();
        let head = repo.head.clone();
        let commits: Vec<_> = range.iter().map(|c| c.hash.clone()).collect();
        let message = range
            .iter()
            .rev()
            .map(|c| c.subject.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        self.view_load = None;
        let owner = cx.weak_entity();
        let editor = cx.new(|cx| TextareaState::new(w, cx).rows(5));
        editor.update(cx, |v, cx| v.set_value(message, w, cx));
        let description = format!(
            "将 {branch} 末尾的 {} 项提交合并为一个，保留最终文件内容。此操作会改写历史，请确认这些提交尚未共享。",
            commits.len()
        );
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let owner = owner.clone();
            let editor = editor.clone();
            let commits = commits.clone();
            let branch = branch.clone();
            let head = head.clone();
            dialog
                .title("合并所选提交")
                .description(description.clone())
                .child(
                    div()
                        .id("squash-message")
                        .test_support()
                        .child(Textarea::new(&editor).aria_label("合并后的提交信息")),
                )
                .confirm()
                .ok_variant(ButtonVariant::Danger)
                .ok_text("改写并合并")
                .on_ok(move |_, w, cx| {
                    let message = editor.read(cx).value().trim().to_owned();
                    if message.is_empty() {
                        return Self::invalid_field(
                            &owner,
                            &editor,
                            "请输入合并后的提交信息",
                            w,
                            cx,
                        );
                    }
                    let op = GitOperation::Squash {
                        commits: commits.clone(),
                        message,
                        expected_branch: branch.clone(),
                        expected_head: head.clone(),
                    };
                    let _ = owner.update(cx, |s, cx| {
                        s.mutate(
                            "正在合并提交…",
                            w,
                            cx,
                            move |root, _| git::execute_operation(root, op),
                            Mutation::Local,
                        )
                    });
                    true
                })
        });
    }
}
