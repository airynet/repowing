use super::*;
use crate::ui::menu::PopupMenu;
use repowing_core::git::TRASH;

impl menus::Menu {
    pub(super) fn entry_operations(
        &self,
        menu: PopupMenu,
        item: &DirectoryEntry,
        busy: bool,
    ) -> PopupMenu {
        let directory = item.directory;
        let reveal = item.path.clone();
        let choose = item.path.clone();
        let external = item.path.clone();
        let rename = item.path.clone();
        let remove = item.path.clone();
        let ignore = item.path.clone();
        let history = item.path.clone();
        let blame = item.path.clone();
        menu.item(
            self.action(
                if cfg!(target_os = "macos") {
                    "在 Finder 中显示"
                } else {
                    "在文件管理器中显示"
                },
                move |s, w, cx| {
                    s.reveal_entry(reveal.clone(), w, cx);
                },
            )
            .disabled(busy),
        )
        .item(
            self.action("打开方式", move |s, w, cx| {
                s.open_with(choose.clone(), w, cx)
            })
            .disabled(busy),
        )
        .when(!directory, |menu| {
            menu.item(
                self.action("用外部编辑器打开", move |s, w, cx| {
                    s.launch_editor(external.clone(), w, cx);
                })
                .disabled(busy),
            )
        })
        .separator()
        .item(
            self.action("查看历史记录", move |s, w, cx| {
                s.file_history(history.clone(), directory, w, cx)
            })
            .disabled(busy || !item.tracked && !item.committed),
        )
        .when(!directory, |menu| {
            menu.item(
                self.action("批注（Git Blame）", move |s, w, cx| {
                    s.show_blame(blame.clone(), w, cx)
                })
                .disabled(busy || !item.committed),
            )
        })
        .separator()
        .item(
            self.action("重命名", move |s, w, cx| {
                s.rename_entry(rename.clone(), directory, w, cx)
            })
            .disabled(busy),
        )
        .item(
            self.action("忽略并取消跟踪", move |s, w, cx| {
                s.ignore_entry(ignore.clone(), w, cx)
            })
            .disabled(busy || !item.can_ignore),
        )
        .item(
            self.action(format!("移入{TRASH}"), move |s, w, cx| {
                s.recycle_entry(remove.clone(), directory, w, cx)
            })
            .disabled(busy)
            .danger(),
        )
    }
}

fn within(path: &str, root: &str) -> bool {
    path == root
        || path
            .strip_prefix(root)
            .is_some_and(|suffix| suffix.starts_with('/'))
}

impl Workbench {
    pub(in crate::workbench) fn reveal_entry(
        &mut self,
        path: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read(
            "正在定位文件…",
            w,
            cx,
            move |root| git::worktree_entry_path(root, &path),
            |_, path, _, cx| cx.reveal_path(&path),
        );
    }

    fn pending_entry(&mut self, path: &str, ignore: bool, cx: &mut Context<Self>) -> bool {
        let blocked = self
            .tabs
            .unsaved()
            .into_iter()
            .find(|file| within(file, path) || (ignore && file == ".gitignore"));
        if let Some(file) = blocked {
            self.tabs.activate(&file);
            self.error(AppError::new("请先保存或关闭相关文件的编辑", file));
            cx.notify();
            return true;
        }
        false
    }

    pub(in crate::workbench) fn rename_entry(
        &mut self,
        path: String,
        directory: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() || self.pending_entry(&path, false, cx) {
            return;
        }
        let old = path.rsplit('/').next().unwrap_or_default().to_owned();
        let name = cx.new(|cx| InputState::new(w, cx).default_value(old));
        let owner = cx.weak_entity();
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let owner = owner.clone();
            let name = name.clone();
            let path = path.clone();
            dialog
                .title(if directory {
                    "重命名文件夹"
                } else {
                    "重命名文件"
                })
                .description(path.clone())
                .child(Input::new(&name).id("entry-name"))
                .confirm()
                .ok_text("重命名")
                .on_ok(move |_, w, cx| {
                    let value = name.read(cx).value().to_string();
                    if value.trim().is_empty() {
                        return Self::invalid_field(&owner, &name, "名称不能为空", w, cx);
                    }
                    let old = path.clone();
                    let new = match old.rsplit_once('/') {
                        Some((parent, _)) => format!("{parent}/{value}"),
                        None => value.clone(),
                    };
                    let _ = owner.update(cx, |s, cx| {
                        if s.pending_entry(&old, false, cx) || s.pending_entry(&new, false, cx) {
                            return;
                        }
                        let source = old.clone();
                        s.mutate_then(
                            "正在重命名…",
                            w,
                            cx,
                            move |root, _| git::rename_entry(root, &source, directory, &value),
                            Mutation::Local,
                            move |s, cx| s.relocate_entry(&old, Some(&new), cx),
                        );
                    });
                    true
                })
        });
    }

    fn relocate_entry(&mut self, old: &str, new: Option<&str>, cx: &mut Context<Self>) {
        self.tabs.relocate(old, new);
        let mut renamed = Vec::new();
        let expanded = &mut self.layout.expanded_directories;
        let before = expanded.len();
        expanded.retain(|dir| {
            if !within(dir, old) {
                return true;
            }
            if let Some(new) = new {
                renamed.push(format!("{new}{}", &dir[old.len()..]));
            }
            false
        });
        if expanded.len() != before {
            expanded.extend(renamed);
            self.persist(cx);
        }
    }

    pub(in crate::workbench) fn recycle_entry(
        &mut self,
        path: String,
        directory: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pending_entry(&path, false, cx) {
            return;
        }
        let subject = if directory {
            "文件夹及全部子项"
        } else {
            "文件"
        };
        let detail = format!("{path}\n将把此{subject}移入系统{TRASH}。无法回收时操作将停止。");
        let target = path.clone();
        self.read(
            "正在检查回收项目…",
            w,
            cx,
            move |root| git::preview_recycle(root, &target, directory),
            move |s, preview, w, cx| {
                s.confirm_as(
                    ButtonVariant::Danger,
                    &format!("移入{TRASH}？"),
                    &detail,
                    w,
                    cx,
                    move |s, w, cx| {
                        if s.pending_entry(&path, false, cx) {
                            return;
                        }
                        s.mutate_then(
                            if cfg!(target_os = "macos") {
                                "正在移入废纸篓…"
                            } else {
                                "正在移入回收站…"
                            },
                            w,
                            cx,
                            move |root, _| git::recycle_confirmed(root, preview),
                            Mutation::Local,
                            move |s, cx| s.relocate_entry(&path, None, cx),
                        );
                    },
                );
            },
        );
    }

    pub(in crate::workbench) fn ignore_entry(
        &mut self,
        path: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ignore_entries(vec![path], w, cx);
    }

    pub(in crate::workbench) fn ignore_entries(
        &mut self,
        paths: Vec<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.iter().any(|path| self.pending_entry(path, true, cx)) {
            return;
        }
        if self
            .repo
            .as_ref()
            .is_some_and(|repo| repo.operation.is_some())
        {
            self.error(AppError::new("请先完成正在进行的 Git 操作", ""));
            cx.notify();
            return;
        }
        self.read(
            "正在检查跟踪状态…",
            w,
            cx,
            move |root| git::preview_ignore_paths(root, &paths),
            |s, preview, w, cx| {
                let count: usize = preview.iter().map(|entry| entry.tracked_paths.len()).sum();
                let mut detail = format!(
                    "将以下 {} 项添加到仓库根目录的 .gitignore，保留本地文件。",
                    preview.len()
                );
                for entry in preview.iter().take(12) {
                    detail.push('\n');
                    detail.push_str(&entry.path);
                    if entry.directory {
                        detail.push('/');
                    }
                }
                if preview.len() > 12 {
                    detail.push_str(&format!("\n另有 {} 项", preview.len() - 12));
                }
                if count > 0 {
                    detail.push_str(&format!("\n\n将从 Git 索引中移除 {count} 个文件。"));
                    if preview.iter().any(|entry| entry.directory) {
                        detail.push_str("包括目录中未修改的已跟踪文件。");
                        for file in preview
                            .iter()
                            .flat_map(|entry| &entry.tracked_paths)
                            .take(12)
                        {
                            detail.push('\n');
                            detail.push_str(file);
                        }
                        if count > 12 {
                            detail.push_str(&format!("\n另有 {} 个文件", count - 12));
                        }
                    }
                }
                s.confirm_as(
                    ButtonVariant::Danger,
                    "忽略和取消跟踪？",
                    &detail,
                    w,
                    cx,
                    move |s, w, cx| {
                        s.mutate(
                            "正在更新忽略规则…",
                            w,
                            cx,
                            move |root, _| {
                                if git::operation_state(root).is_some() {
                                    return Err(AppError::new("仓库操作已变化，请重新确认", ""));
                                }
                                git::ignore_and_untrack_paths(root, &preview)
                            },
                            Mutation::Local,
                        )
                    },
                );
            },
        );
    }
}
