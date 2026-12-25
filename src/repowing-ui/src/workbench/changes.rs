mod list;
mod tree;

pub(super) use list::Section;
pub(super) use tree::CommitRows;

use super::*;
use crate::ui::menu::{ContextMenuExt, PopupMenu};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Conflicts,
    Staged,
    Working,
}

impl Group {
    fn contains(self, file: &FileStatus) -> bool {
        match self {
            Self::Conflicts => file.conflicted,
            Self::Staged => !file.conflicted && file.staged,
            Self::Working => !file.conflicted && (file.unstaged || file.untracked),
        }
    }

    fn status(self, file: &FileStatus) -> &str {
        match self {
            Self::Conflicts => "U",
            Self::Staged => &file.index_status,
            Self::Working if file.untracked => "?",
            Self::Working => &file.worktree_status,
        }
    }

    fn key(self) -> String {
        format!("changes/{}/", self as usize)
    }
}

struct Batch {
    paths: Vec<String>,
    originals: Vec<String>,
    has_untracked: bool,
}

impl Batch {
    fn new<'a>(group: Group, files: impl IntoIterator<Item = &'a FileStatus>) -> Rc<Self> {
        let mut paths = vec![];
        let mut originals = vec![];
        let mut has_untracked = false;
        for file in files {
            paths.push(file.path.clone());
            has_untracked |= file.untracked;
            if group.status(file) == "R" {
                originals.extend(file.original_path.clone());
            }
        }
        Rc::new(Self {
            paths,
            originals,
            has_untracked,
        })
    }

    fn stage(&self, s: &mut Workbench, unstage: bool, w: &mut Window, cx: &mut Context<Workbench>) {
        let mut paths = self.paths.clone();
        paths.extend(self.originals.iter().cloned());
        paths.sort();
        paths.dedup();
        s.stage(paths, unstage, w, cx);
    }
}

impl menus::Menu {
    fn changes_menu(
        &self,
        menu: PopupMenu,
        group: Group,
        batch: &Rc<Batch>,
        folder: Option<&str>,
        busy: bool,
        stash: bool,
    ) -> PopupMenu {
        // The repository row represents the files in just this group. Its
        // relative path is useful for copying, never as a Git pathspec.
        let root = folder == Some(tree::ROOT);
        let targets = Rc::new(match folder {
            Some(path) => vec![path.to_owned()],
            None => batch.paths.clone(),
        });
        let file = match (folder, targets.as_slice()) {
            (None, [file]) => Some(file),
            _ => None,
        };
        let path_items = |mut menu: PopupMenu| {
            if let Some(file) = file {
                let open = file.clone();
                let choose = file.clone();
                menu = menu
                    .item(
                        self.action("打开", move |s, w, cx| s.open_file(open.clone(), w, cx))
                            .disabled(busy),
                    )
                    .item(
                        self.action("打开方式", move |s, w, cx| {
                            s.open_with(choose.clone(), w, cx)
                        })
                        .disabled(busy),
                    );
            }
            for (label, absolute) in [("复制相对路径", false), ("复制绝对路径", true)] {
                let paths = targets.clone();
                menu = menu.item(self.action(label, move |s, _, cx| {
                    s.copy_paths(paths.iter().map(String::as_str), absolute, cx);
                }));
            }
            menu
        };
        let history = file.cloned().map(|path| {
            self.action("查看文件历史", move |s, w, cx| {
                s.file_history(path.clone(), false, w, cx)
            })
            .disabled(busy || batch.has_untracked)
        });
        if group == Group::Conflicts {
            return if folder.is_some() {
                path_items(menu)
            } else {
                menu.submenu("文件", path_items)
                    .when_some(history, |menu, item| menu.separator().item(item))
            };
        }
        let unstage = group == Group::Staged;
        let stage = batch.clone();
        let store = batch.clone();
        let discard = batch.clone();
        let ignore = batch.clone();
        let ignore_targets = targets.clone();
        menu.item(
            self.action(
                if unstage { "取消暂存" } else { "暂存" },
                move |s, w, cx| stage.stage(s, unstage, w, cx),
            )
            .disabled(busy),
        )
        .item(
            self.action("储藏", move |s, w, cx| {
                s.create_stash(Some(store.paths.clone()), w, cx)
            })
            .disabled(busy || !stash),
        )
        .when(!unstage, |menu| {
            menu.item(
                self.action("撤消更改", move |s, w, cx| {
                    s.discard(discard.paths.clone(), w, cx)
                })
                .danger()
                .disabled(busy),
            )
        })
        .separator()
        .when(folder.is_none(), |menu| {
            menu.submenu("文件", path_items).separator()
        })
        .when_some(history, PopupMenu::item)
        .item(
            self.action("忽略和取消跟踪", move |s, w, cx| {
                let paths = if root {
                    ignore.paths.clone()
                } else {
                    ignore_targets.as_ref().clone()
                };
                s.ignore_entries(paths, w, cx);
            })
            .disabled(busy),
        )
        .when(folder.is_some(), |menu| path_items(menu.separator()))
    }
}

impl Workbench {
    pub(super) fn discard(&mut self, paths: Vec<String>, w: &mut Window, cx: &mut Context<Self>) {
        self.read(
            "正在检查待撤销文件…",
            w,
            cx,
            move |root| git::preview_discard(root, &paths),
            |s, preview, w, cx| {
                let untracked = preview.iter().filter(|file| file.untracked).count();
                let mut detail = String::from("跟踪文件将恢复到暂存版本。");
                if untracked > 0 {
                    detail.push_str(&format!("将永久删除 {untracked} 个未跟踪文件。"));
                }
                detail.push_str("撤销的内容无法通过 repowing 恢复。");
                for file in preview.iter().take(10) {
                    detail.push_str(if file.untracked {
                        "\n删除  "
                    } else {
                        "\n恢复  "
                    });
                    detail.push_str(&file.path);
                }
                if preview.len() > 10 {
                    detail.push_str(&format!("\n另有 {} 项", preview.len() - 10));
                }
                s.confirm_as(
                    ButtonVariant::Danger,
                    &format!("撤销 {} 个文件的工作区更改？", preview.len()),
                    &detail,
                    w,
                    cx,
                    move |s, w, cx| {
                        s.mutate(
                            "正在撤销更改…",
                            w,
                            cx,
                            move |root, _| git::discard_files(root, &preview),
                            Mutation::Local,
                        )
                    },
                );
            },
        )
    }

    fn toggle_changes(&mut self, key: &str, cx: &mut Context<Self>) {
        if key.starts_with("compared/")
            && let Some(pair) = &mut self.commit_comparison
        {
            if !pair.folded.remove(key) {
                pair.folded.insert(key.to_owned());
            }
            pair.rows.take();
            cx.notify();
            return;
        }
        if (key.starts_with("committed/") || key.starts_with("stashed/"))
            && let Some(detail) = &mut self.selected
            && detail.filtering()
        {
            if !detail.folded.remove(key) {
                detail.folded.insert(key.to_owned());
            }
            detail.rows.take();
            cx.notify();
            return;
        }
        // Selection indices refer only to the visible rows in a single group.
        self.reset_changes();
        self.toggle_section(key, cx);
    }

    fn select_change(&mut self, group: Group, index: usize, modifiers: Modifiers) {
        let (previous, selection) = self
            .file_selection
            .get_or_insert_with(|| (group, history::Selection::default()));
        if *previous != group {
            *previous = group;
            *selection = history::Selection::default();
        }
        selection.update(index, modifiers);
    }

    pub(super) fn reset_changes(&mut self) {
        // Both the cursor and selection refer to the current tree layout.
        self.file_selection = None;
        self.change_cursor = None;
        self.invalidate_trees();
    }

    fn invalidate_trees(&mut self) {
        self.change_sections.take();
        if let Some(pair) = &mut self.commit_comparison {
            pair.rows.take();
        }
        if let Some(detail) = &mut self.selected {
            detail.rows.take();
        }
    }

    fn change_row(&self, file: &FileStatus, row: ChangeRow, cx: &mut Context<Self>) -> AnyElement {
        let ChangeRow {
            group,
            position,
            id,
            depth,
            selected,
            stash,
        } = row;
        let busy = self.busy.is_some();
        let status = group.status(file);
        let title = match &file.original_path {
            Some(old) if matches!(status, "R" | "C") => format!("{} → {}", old, file.path),
            _ => file.path.rsplit('/').next().unwrap().to_owned(),
        };
        let owner = menus::Menu(cx.weak_entity(), self.layout_id);
        let active = selected.is_some();
        let context = selected.unwrap_or_else(|| Batch::new(group, [file]));
        let label = panels::item(("file", id), active, cx)
            .test_support()
            .pl(panels::tree_indent(depth, true))
            .child(
                div()
                    .w(px(14.))
                    .text_color(ui::git_color(
                        if file.conflicted { "U" } else { status },
                        cx,
                    ))
                    .child(status.to_string()),
            )
            .child(div().flex_1().text_ellipsis().child(title))
            .on_click(cx.listener(move |s, event: &ClickEvent, w, cx| {
                if s.busy.is_some() {
                    return;
                }
                let modifiers = event.modifiers();
                w.focus(&s.change_focus, cx);
                s.choose_change(position, modifiers, cx);
                if !modifiers.control && !modifiers.platform && !modifiers.shift {
                    s.open_change(w, cx);
                }
            }))
            .context_menu(&self.popup, move |menu, _, _| {
                owner.changes_menu(menu, group, &context, None, busy, stash)
            });
        h_flex()
            .w_full()
            .flex_none()
            .pr_2()
            .child(div().flex_1().min_w_0().child(label))
            .into_any_element()
    }
}

struct ChangeRow {
    group: Group,
    position: usize,
    id: usize,
    depth: usize,
    selected: Option<Rc<Batch>>,
    stash: bool,
}
