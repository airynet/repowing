use super::*;
use std::ops::Range;

const STASHES: &str = "section/stashes";

fn group_heading(
    key: impl Into<ElementId>,
    title: &'static str,
    folded: bool,
    cx: &App,
) -> Stateful<Div> {
    panels::item(key, false, cx)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(12.))
        .child(
            Icon::new(if folded {
                IconName::ChevronRight
            } else {
                IconName::ChevronDown
            })
            .small(),
        )
        .child(title)
}

fn group_count(count: usize, cx: &App) -> Div {
    div()
        .font_weight(FontWeight::NORMAL)
        .text_color(cx.theme().success)
        .child(count.to_string())
}

// Keep only indices into the repository snapshot. Folders cover the whole
// sorted range, whereas Shift selection counts only files outside folds.
pub(in crate::workbench) struct Section {
    group: Group,
    title: &'static str,
    folded: bool,
    files: Vec<usize>,
    order: Vec<usize>,
    rows: Vec<tree::Row>,
}

impl Section {
    fn build(s: &Workbench, repo: &Repository) -> Vec<Self> {
        [
            (Group::Conflicts, "未合并的更改"),
            (Group::Staged, "暂存的更改"),
            (Group::Working, "工作区更改"),
        ]
        .into_iter()
        .filter_map(|(group, title)| {
            let mut files = (0..repo.files.len())
                .filter(|&i| group.contains(&repo.files[i]))
                .collect::<Vec<_>>();
            if files.is_empty() {
                return None;
            }
            let key = group.key();
            let folded = s.layout.collapsed.contains(&key);
            let rows = if folded {
                Vec::new()
            } else {
                s.tree_rows(
                    &mut files,
                    |&i| &repo.files[i].path,
                    &key,
                    &s.layout.collapsed,
                )
            };
            // Shift uses consecutive visible ordinals. Append the files in
            // folded subtrees for whole-group selection, including offscreen rows.
            let mut order: Vec<_> = rows
                .iter()
                .filter_map(|row| match row {
                    tree::Row::File { index, .. } => Some(files[*index]),
                    _ => None,
                })
                .collect();
            for row in &rows {
                if let tree::Row::Folder(folder) = row
                    && folder.folded
                {
                    order.extend_from_slice(&files[folder.files.clone()]);
                }
            }
            Some(Self {
                group,
                title,
                folded,
                files,
                order,
                rows,
            })
        })
        .collect()
    }

    fn header(&self, cx: &mut Context<Workbench>) -> AnyElement {
        let group = self.group;
        let key = group.key();
        h_flex()
            .w_full()
            .flex_none()
            .pr_2()
            .child(
                div().flex_1().min_w_0().child(
                    group_heading(SharedString::from(key.clone()), self.title, self.folded, cx)
                        .test_support()
                        .child(if group == Group::Conflicts {
                            div().child(self.files.len().to_string())
                        } else {
                            group_count(self.files.len(), cx)
                        })
                        .on_click(cx.listener(move |s, _, _, cx| s.toggle_changes(&key, cx))),
                ),
            )
            .into_any_element()
    }
}

impl Workbench {
    // A list position counts group headers and folders. A selection ordinal
    // counts only the visible files within one group.
    fn change_at(&self, mut position: usize) -> Option<(&Section, usize)> {
        for section in self.change_sections.get()? {
            position = position.checked_sub(1)?;
            match section.rows.get(position) {
                Some(tree::Row::File { ordinal, .. }) => return Some((section, *ordinal)),
                Some(tree::Row::Folder(_)) => return None,
                None => position -= section.rows.len(),
            }
        }
        None
    }

    pub(super) fn choose_change(
        &mut self,
        position: usize,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        if let Some((section, ordinal)) = self.change_at(position) {
            self.select_change(section.group, ordinal, modifiers);
            self.change_cursor = Some(position);
            cx.notify();
        }
    }

    pub(super) fn open_change(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some((section, ordinal)) = self.change_cursor.and_then(|p| self.change_at(p)) else {
            return;
        };
        let Some(repo) = &self.repo else { return };
        let file = &repo.files[section.order[ordinal]];
        let group = section.group;
        let path = file.path.clone();
        if group == Group::Conflicts {
            self.open_conflict(path, w, cx);
        } else {
            let original = file
                .original_path
                .clone()
                .filter(|_| matches!(group.status(file), "R" | "C"));
            self.diff(
                path,
                review::Source::Changes(group == Group::Staged, original),
                w,
                cx,
            );
        }
    }

    pub(in crate::workbench) fn select_all_changes(&mut self, cx: &mut Context<Self>) {
        let Some((section, _)) = self.change_cursor.and_then(|p| self.change_at(p)) else {
            return;
        };
        let mut selection = history::Selection::default();
        selection.update(0, Modifiers::default());
        selection.rows.extend(1..section.order.len());
        self.file_selection = Some((section.group, selection));
        cx.notify();
    }

    fn change_key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || !self.change_focus.is_focused(w) || event.prefer_character_input {
            return;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let current = self.change_cursor;
        let group = current
            .and_then(|p| self.change_at(p))
            .map(|(section, _)| section);
        match key {
            "escape" if modifiers == Modifiers::default() => {
                self.file_selection = None;
                self.change_cursor = None;
                cx.notify();
            }
            "enter" if modifiers == Modifiers::default() && !event.is_held => {
                self.open_change(w, cx)
            }
            "up" | "down" | "home" | "end"
                if !modifiers.control && !modifiers.platform && !modifiers.alt =>
            {
                let Some(sections) = self.change_sections.get() else {
                    return;
                };
                let count = sections.iter().map(|s| 1 + s.rows.len()).sum();
                let selectable = |&i: &usize| {
                    self.change_at(i).is_some_and(|(section, _)| {
                        !modifiers.shift || group.is_none_or(|g| g.group == section.group)
                    })
                };
                let target = match key {
                    "home" => (0..count).find(selectable),
                    "end" => (0..count).rfind(selectable),
                    "up" => (0..current.unwrap_or(count)).rfind(selectable),
                    _ => (current.map_or(0, |p| p + 1)..count).find(selectable),
                };
                if let Some(position) = target {
                    self.choose_change(position, modifiers, cx);
                    self.change_scroll
                        .scroll_to_item(position, ScrollStrategy::Nearest);
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(in crate::workbench) fn change_groups(
        &self,
        repo: &Repository,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sections = self
            .change_sections
            .get_or_init(|| Section::build(self, repo));
        // Stashes share the viewport, but never participate in file selection.
        let file_rows: usize = sections.iter().map(|section| 1 + section.rows.len()).sum();
        let folded = self.layout.collapsed.contains(STASHES);
        let stash_rows = if repo.stashes.is_empty() {
            0
        } else if folded {
            1
        } else {
            1 + repo.stashes.len()
        };
        let stash = stash::available(repo);
        let selected = self.file_selection.as_ref().and_then(|(group, selection)| {
            let section = sections.iter().find(|sec| sec.group == *group)?;
            let files = selection
                .rows
                .iter()
                .filter_map(|i| section.order.get(*i))
                .map(|&i| &repo.files[i]);
            let batch = Batch::new(*group, files);
            (!batch.paths.is_empty()).then_some((*group, batch))
        });
        uniform_list(
            "change-list",
            file_rows + stash_rows,
            cx.processor(move |s, range: Range<usize>, _, cx| {
                let mut rows = Vec::with_capacity(range.len());
                let (Some(repo), Some(sections)) = (&s.repo, s.change_sections.get()) else {
                    return rows;
                };
                let mut start = 0;
                for section in sections {
                    let group = section.group;
                    if range.contains(&start) {
                        rows.push(section.header(cx));
                    }
                    start += 1;
                    let end = start + section.rows.len();
                    for ix in start.max(range.start)..end.min(range.end) {
                        let row = match &section.rows[ix - start] {
                            tree::Row::Folder(folder) => s.change_folder(group, folder, stash, cx),
                            tree::Row::File {
                                index,
                                depth,
                                ordinal,
                            } => {
                                let active = selected.as_ref().filter(|(selected_group, _)| {
                                    group == *selected_group
                                        && s.file_selection
                                            .as_ref()
                                            .is_some_and(|(_, set)| set.rows.contains(ordinal))
                                });
                                let target = ChangeRow {
                                    group,
                                    position: ix,
                                    id: group as usize * repo.files.len() + ordinal,
                                    depth: *depth,
                                    selected: active.map(|(_, batch)| batch.clone()),
                                    stash,
                                };
                                s.change_row(&repo.files[section.files[*index]], target, cx)
                            }
                        };
                        rows.push(row);
                    }
                    start = end;
                }
                if range.contains(&file_rows) {
                    rows.push(
                        group_heading(STASHES, "储藏", folded, cx)
                            .test_support()
                            .child(group_count(repo.stashes.len(), cx))
                            .on_click(cx.listener(|s, _, _, cx| s.toggle_section(STASHES, cx)))
                            .into_any_element(),
                    );
                }
                let first_stash = file_rows + 1;
                for position in first_stash.max(range.start)..range.end {
                    let i = position - first_stash;
                    rows.push(s.stash_row(i, &repo.stashes[i], !stash, cx));
                }
                rows
            }),
        )
        .track_focus(&self.change_focus)
        .track_scroll(&self.change_scroll)
        .on_key_down(cx.listener(Self::change_key))
        .w_full()
        .flex_1()
        .min_h_0()
        .into_any_element()
    }

    fn stash_row(
        &self,
        index: usize,
        stash: &Stash,
        blocked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hash = stash.hash.clone();
        let entry = stash.clone();
        let owner = menus::Menu(cx.weak_entity(), self.layout_id);
        let busy = self.busy.is_some();
        panels::item(("stash", index), false, cx)
            .test_support()
            .pl(panels::tree_indent(0, true))
            .child(Icon::new(IconName::Archive).small())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .child(stash.message.clone()),
            )
            .on_click(cx.listener(move |s, _, w, cx| s.stash(hash.clone(), w, cx)))
            .context_menu(&self.popup, move |menu, _, _| {
                owner.stash_menu(menu, &entry, busy, blocked)
            })
            .into_any_element()
    }

    fn change_folder(
        &self,
        group: Group,
        folder: &tree::Folder,
        stash: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = menus::Menu(cx.weak_entity(), self.layout_id);
        let range = folder.files.clone();
        let path = folder.path.clone();
        self.folder_row(folder, Some(group), cx)
            .test_support()
            .context_menu(&self.popup, move |menu, _, cx| {
                // Resolve large folder batches only when the menu opens.
                let Some(view) = owner.0.upgrade() else {
                    return menu;
                };
                let s = view.read(cx);
                let Some(repo) = &s.repo else { return menu };
                let Some(indices) = s
                    .change_sections
                    .get()
                    .and_then(|sections| sections.iter().find(|sec| sec.group == group))
                    .and_then(|section| section.files.get(range.clone()))
                else {
                    return menu;
                };
                let batch = Batch::new(group, indices.iter().map(|&i| &repo.files[i]));
                owner.changes_menu(menu, group, &batch, Some(&path), s.busy.is_some(), stash)
            })
            .into_any_element()
    }
}
