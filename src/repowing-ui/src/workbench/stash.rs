use super::*;
use crate::ui::menu::PopupMenu;
use gpui_kit::component::checkbox::Checkbox;
use std::{cell::Cell, rc::Rc};

pub(super) fn available(repo: &Repository) -> bool {
    repo.has_head && repo.operation.is_none() && !repo.files.iter().any(|f| f.conflicted)
}

#[derive(Clone, Copy)]
pub(super) enum Action {
    Apply,
    Pop,
    Drop,
}

impl menus::Menu {
    pub(super) fn stash_menu(
        &self,
        menu: PopupMenu,
        stash: &Stash,
        busy: bool,
        blocked: bool,
    ) -> PopupMenu {
        let hash = stash.hash.clone();
        let action = |label: &'static str, kind| {
            let entry = stash.clone();
            self.action(label, move |s, w, cx| s.confirm_stash(&entry, kind, w, cx))
                .disabled(busy || (blocked && !matches!(kind, Action::Drop)))
        };
        menu.item(
            self.action("查看差异", move |s, w, cx| s.stash(hash.clone(), w, cx))
                .disabled(busy),
        )
        .separator()
        .item(action("应用", Action::Apply))
        .item(action("弹出", Action::Pop))
        .separator()
        .item(action("删除", Action::Drop).danger())
    }
}

// The dialog is open while other Git clients and editors can still modify the repository.
#[derive(Clone)]
struct Target {
    branch: String,
    head: String,
    fingerprint: String,
}

impl Target {
    fn execute(&self, root: &std::path::Path, operation: GitOperation) -> AppResult<ActionResult> {
        let actual = git::repository(root)?;
        if !available(&actual)
            || actual.branch != self.branch
            || actual.head != self.head
            || git::change_fingerprint(root, true)? != self.fingerprint
        {
            return Err(AppError::new("仓库状态已变化，请重新确认储藏操作", ""));
        }
        git::execute_operation(root, operation)
    }
}

impl Workbench {
    pub(super) fn create_stash(
        &mut self,
        files: Option<Vec<String>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = &self.repo else { return };
        if !available(repo) || repo.files.is_empty() || files.as_ref().is_some_and(Vec::is_empty) {
            return;
        }
        let head = repo.head.clone();
        let branch = repo.branch.clone();
        let scope = files.as_ref().map_or_else(
            || format!("全部 {} 个更改", repo.files.len()),
            |paths| {
                format!(
                    "所选 {} 个路径\n{}{}",
                    paths.len(),
                    paths.iter().take(5).cloned().collect::<Vec<_>>().join("\n"),
                    if paths.len() > 5 { "\n…" } else { "" }
                )
            },
        );
        let description = format!("{branch} · {scope}\n储藏并清理对应路径的暂存区和工作区更改。");
        let expected = repo.files.clone();
        self.read(
            "正在核对储藏范围…",
            w,
            cx,
            move |root| {
                let repo = git::repository(root)?;
                if !available(&repo)
                    || repo.branch != branch
                    || repo.head != head
                    || repo.files != expected
                {
                    return Err(AppError::new("储藏范围已变化，请刷新仓库", ""));
                }
                Ok(Target {
                    branch,
                    head,
                    fingerprint: git::change_fingerprint(root, true)?,
                })
            },
            move |_, target, w, cx| {
                let input = cx.new(|cx| InputState::new(w, cx).placeholder("储藏说明（可选）"));
                let include = Rc::new(Cell::new(true));
                let owner = cx.weak_entity();
                ui::dialog::open(w, cx, move |dialog, _, _| {
                    let input = input.clone();
                    let state = include.clone();
                    let selected = files.clone();
                    let owner = owner.clone();
                    let target = target.clone();
                    let checked = include.clone();
                    dialog
                        .title("储藏更改")
                        .description(description.clone())
                        .child(
                            ui::dialog::fields()
                                .child(Input::new(&input).id("stash-message"))
                                .child(
                                    Checkbox::new("stash-untracked")
                                        .label("包含未跟踪文件")
                                        .checked(include.get())
                                        .on_change(move |value, w, _| {
                                            state.set(*value);
                                            w.refresh();
                                        }),
                                ),
                        )
                        .confirm()
                        .ok_text("储藏")
                        .on_ok(move |_, w, cx| {
                            let message = input.read(cx).value().trim().to_owned();
                            let include_untracked = checked.get();
                            let op = match selected.clone() {
                                Some(files) => GitOperation::StashFiles {
                                    message,
                                    include_untracked,
                                    files,
                                },
                                None => GitOperation::StashCreate {
                                    message,
                                    include_untracked,
                                },
                            };
                            let target = target.clone();
                            let _ = owner.update(cx, |s, cx| {
                                s.mutate(
                                    "正在储藏更改…",
                                    w,
                                    cx,
                                    move |root, _| target.execute(root, op),
                                    Mutation::Local,
                                )
                            });
                            true
                        })
                });
            },
        );
    }

    pub(super) fn confirm_stash(
        &mut self,
        entry: &Stash,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = &self.repo else { return };
        let hash = entry.hash.clone();
        let detail = format!(
            "{} · {}\n{}\n{}",
            entry.reference,
            &hash[..8],
            entry.message,
            entry.date
        );
        if matches!(action, Action::Drop) {
            self.confirm_as(
                ButtonVariant::Danger,
                "删除这条储藏？",
                &format!("{detail}\n删除后无法从储藏列表恢复。"),
                w,
                cx,
                move |s, w, cx| {
                    s.mutate(
                        "正在删除储藏…",
                        w,
                        cx,
                        move |root, _| {
                            git::execute_operation(root, GitOperation::StashDrop { hash })
                        },
                        Mutation::Local,
                    );
                },
            );
            return;
        }
        if !available(repo) {
            return;
        }
        let pop = matches!(action, Action::Pop);
        let branch = repo.branch.clone();
        let head = repo.head.clone();
        let (title, note) = if pop {
            ("弹出储藏？", "成功后删除该储藏，冲突时保留。")
        } else {
            ("应用储藏？", "保留原储藏。")
        };
        self.confirm_changes(
            title,
            format!("{detail}\n恢复到 {branch} 的工作区和暂存区。{note}"),
            true,
            w,
            cx,
            move |s, w, cx, fingerprint| {
                let target = Target {
                    branch,
                    head,
                    fingerprint,
                };
                s.mutate(
                    "正在恢复储藏…",
                    w,
                    cx,
                    move |root, _| target.execute(root, GitOperation::StashApply { hash, pop }),
                    Mutation::Local,
                )
            },
        );
    }
}
