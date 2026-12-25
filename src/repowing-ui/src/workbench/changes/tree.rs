use super::*;
use std::{collections::BTreeSet, ops::Range};

// A Git file path never contains a stand-alone "." component. Keep the
// repository row distinct from both the group heading and real directories.
pub(super) const ROOT: &str = ".";

pub(super) enum Row {
    Folder(Folder),
    File {
        index: usize,
        depth: usize,
        ordinal: usize,
    },
}

pub(super) struct Folder {
    pub(super) path: String,
    key: String,
    name: String,
    depth: usize,
    pub(super) folded: bool,
    pub(super) files: Range<usize>,
}

// Sorting by path components makes each directory one continuous range,
// even when another file shares its prefix. A folded folder still owns all
// descendants for its context menu. Only visible files get a Shift ordinal.
fn rows<'a, T>(
    files: &mut [T],
    path: impl Fn(&T) -> &'a str,
    root: &str,
    scope: &str,
    compact: bool,
    collapsed: &BTreeSet<String>,
) -> Vec<Row> {
    if files.is_empty() {
        return Vec::new();
    }
    files.sort_by(|a, b| path(a).split('/').cmp(path(b).split('/')));
    let key = format!("{scope}{ROOT}");
    let folded = collapsed.contains(&key);
    let mut rows = Vec::with_capacity(if folded { 1 } else { files.len() + 1 });
    rows.push(Row::Folder(Folder {
        path: ROOT.to_owned(),
        key,
        name: root.to_owned(),
        depth: 0,
        folded,
        files: 0..files.len(),
    }));
    if folded {
        return rows;
    }
    let mut ordinal = 0;
    let mut stack = vec![(0..files.len(), 0, 1)];
    while let Some((range, offset, depth)) = stack.pop() {
        let mut index = range.start;
        while index < range.end {
            let first = path(&files[index]);
            let Some(slash) = first[offset..].find('/') else {
                rows.push(Row::File {
                    index,
                    depth,
                    ordinal,
                });
                ordinal += 1;
                index += 1;
                continue;
            };
            let mut end = offset + slash;
            let prefix = &first[..=end];
            let count = files[index..range.end].partition_point(|f| path(f).starts_with(prefix));
            let next = index + count;
            let last = path(&files[next - 1]);
            let mut key = format!("{scope}{}", &first[..end]);
            while compact && !collapsed.contains(&key) {
                let Some(slash) = first[end + 1..].find('/') else {
                    break;
                };
                let child = end + 1 + slash;
                if !last.starts_with(&first[..=child]) {
                    break;
                }
                end = child;
                key = format!("{scope}{}", &first[..end]);
            }
            let folded = collapsed.contains(&key);
            rows.push(Row::Folder(Folder {
                path: first[..end].to_owned(),
                key,
                name: first[offset..end].to_owned(),
                files: index..next,
                depth,
                folded,
            }));
            if folded {
                index = next;
            } else {
                if next < range.end {
                    stack.push((next..range.end, offset, depth));
                }
                stack.push((index..next, end + 1, depth + 1));
                break;
            }
        }
    }
    rows
}

impl Workbench {
    pub(super) fn tree_rows<'a, T>(
        &self,
        files: &mut [T],
        path: impl Fn(&T) -> &'a str,
        scope: &str,
        collapsed: &BTreeSet<String>,
    ) -> Vec<Row> {
        let Some(repo) = &self.repo else {
            return Vec::new();
        };
        let root = if repo.name.is_empty() {
            "仓库根目录"
        } else {
            &repo.name
        };
        rows(
            files,
            path,
            root,
            scope,
            !self.prefs.expand_change_folders,
            collapsed,
        )
    }

    pub(in crate::workbench) fn compact_button(&self, cx: &mut Context<Self>) -> Button {
        let expanded = self.prefs.expand_change_folders;
        tool(
            "compact-changes",
            if expanded {
                IconName::FolderTree
            } else {
                IconName::Folders
            },
            if expanded {
                "合并单链目录"
            } else {
                "逐层显示目录"
            },
        )
        .on_click(cx.listener(|s, _, _, cx| {
            s.prefs.expand_change_folders = !s.prefs.expand_change_folders;
            s.reset_changes();
            s.persist(cx);
        }))
    }

    pub(super) fn folder_row(
        &self,
        folder: &Folder,
        group: Option<Group>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let key = folder.key.clone();
        panels::item(SharedString::from(key.clone()), false, cx)
            .pl(panels::tree_indent(folder.depth, group.is_some()))
            .child(
                Icon::new(if folder.folded {
                    IconName::ChevronRight
                } else {
                    IconName::ChevronDown
                })
                .small(),
            )
            .child(div().flex_1().text_ellipsis().child(folder.name.clone()))
            .when(
                !matches!(group, Some(Group::Staged | Group::Working)),
                |row| {
                    row.child(
                        div()
                            .text_size(px(11.))
                            .text_color(cx.theme().muted_foreground)
                            .child(folder.files.len().to_string()),
                    )
                },
            )
            .on_click(cx.listener(move |s, _, _, cx| s.toggle_changes(&key, cx)))
    }

    pub(in crate::workbench) fn comparison_rows(
        &self,
        pair: &commit_comparison::Comparison,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let listing = pair.rows.get_or_init(|| {
            let mut files = (0..pair.commits.files.len()).collect::<Vec<_>>();
            let rows = self.tree_rows(
                &mut files,
                |&i| &pair.commits.files[i].path,
                "compared/",
                &pair.folded,
            );
            if let Some(selected) = pair.selected
                && let Some(row) = rows.iter().position(
                    |row| matches!(row, Row::File { index, .. } if files[*index] == selected),
                )
            {
                pair.scroll.scroll_to_item(row, ScrollStrategy::Nearest);
            }
            CommitRows { files, rows }
        });
        uniform_list(
            "comparison-files",
            listing.rows.len(),
            cx.processor(|s, range: Range<usize>, _, cx| {
                let Some(pair) = s.active_comparison() else {
                    return Vec::new();
                };
                let Some(listing) = pair.rows.get() else {
                    return Vec::new();
                };
                range
                    .map(|i| match &listing.rows[i] {
                        Row::Folder(folder) => s
                            .folder_row(folder, None, cx)
                            .test_support()
                            .into_any_element(),
                        Row::File { index, depth, .. } => {
                            let file_index = listing.files[*index];
                            let file = &pair.commits.files[file_index];
                            let label = file
                                .path
                                .rsplit('/')
                                .next()
                                .unwrap_or(&file.path)
                                .to_owned();
                            let tip = match &file.original_path {
                                Some(old) => format!("{old} → {}", file.path),
                                None => file.path.clone(),
                            };
                            panels::item(
                                ("compared", *index),
                                pair.selected == Some(file_index),
                                cx,
                            )
                            .test_support()
                            .pl(panels::tree_indent(*depth, false))
                            .child(Icon::new(IconName::FileText).small())
                            .child(div().flex_1().min_w_0().text_ellipsis().child(label))
                            .child(
                                div()
                                    .text_color(ui::git_color(&file.status, cx))
                                    .child(file.status.clone()),
                            )
                            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.open_compared_file(file_index, w, cx)
                            }))
                            .into_any_element()
                        }
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&pair.scroll)
        .w_full()
        .flex_1()
        .min_h_0()
        .into_any_element()
    }

    pub(in crate::workbench) fn commit_rows(
        &self,
        detail: &commit_search::Detail,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let listing = detail.rows.get_or_init(|| {
            let mut files = detail.visible_indices();
            let collapsed = if detail.filtering() {
                &detail.folded
            } else {
                &self.layout.collapsed
            };
            let rows = self.tree_rows(
                &mut files,
                |&i| &detail.files[i].path,
                if detail.is_stash() {
                    "stashed/"
                } else {
                    "committed/"
                },
                collapsed,
            );
            CommitRows { files, rows }
        });
        uniform_list(
            ("commit-files", detail.input.entity_id()),
            listing.rows.len(),
            cx.processor(|s, range: Range<usize>, _, cx| {
                let Some(detail) = &s.selected else {
                    return Vec::new();
                };
                let Some(listing) = detail.rows.get() else {
                    return Vec::new();
                };
                range
                    .map(|i| match &listing.rows[i] {
                        Row::Folder(folder) => s
                            .folder_row(folder, None, cx)
                            .test_support()
                            .into_any_element(),
                        Row::File { index, depth, .. } => {
                            let file = &detail.files[listing.files[*index]];
                            let source = detail.source(listing.files[*index]);
                            let path = file.path.clone();
                            let name = path.rsplit('/').next().unwrap().to_owned();
                            panels::item(("committed", *index), false, cx)
                                .test_support()
                                .pl(panels::tree_indent(*depth, false))
                                .child(file.status.clone())
                                .child(div().flex_1().text_ellipsis().child(name))
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    s.diff(path.clone(), source.clone(), w, cx)
                                }))
                                .into_any_element()
                        }
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&detail.scroll)
        .w_full()
        .flex_1()
        .min_h_0()
        .into_any_element()
    }
}

pub(in crate::workbench) struct CommitRows {
    files: Vec<usize>,
    rows: Vec<Row>,
}

#[cfg(test)]
mod tests {
    use super::{Row, rows};

    #[test]
    fn repository_root_is_a_separate_level_only_for_nonempty_trees() {
        let build = |files: &mut [&'static str], compact, collapsed| {
            rows(
                files,
                |&path| path,
                "项目 A",
                "changes/2/",
                compact,
                &collapsed,
            )
        };
        assert!(build(&mut [], true, Default::default()).is_empty());
        for compact in [false, true] {
            let mut files = ["项目 A/src/main.rs"];
            let tree = build(&mut files, compact, Default::default());
            let Row::Folder(root) = &tree[0] else {
                panic!()
            };
            assert_eq!(root.name, "项目 A");
            assert_eq!(root.key, "changes/2/.");
            assert_eq!(root.depth, 0);
            assert!(!root.folded);
            let Row::Folder(child) = &tree[1] else {
                panic!()
            };
            assert_eq!(child.depth, 1);
            assert_eq!(child.name, if compact { "项目 A/src" } else { "项目 A" });
        }
        let mut files = ["src/file.rs", "README.md"];
        let tree = build(&mut files, true, Default::default());
        assert!(matches!(
            tree[1],
            Row::File {
                depth: 1,
                ordinal: 0,
                ..
            }
        ));
        let tree = build(&mut files, true, ["changes/2/.".to_owned()].into());
        assert!(matches!(tree.as_slice(), [Row::Folder(f)] if f.folded && f.files == (0..2)));
    }

    #[test]
    fn compact_paths_stop_at_siblings_files_and_previously_folded_parents() {
        let paths = [
            "src/ui/b/view.rs",
            "src/ui/a/dir/app.rs",
            "src/ui/item",
            "src/ui/a/file",
            "src-ui/readme",
        ]
        .map(str::to_owned);
        let mut files = paths.each_ref();
        let folders = |files: &mut [&String], collapsed| {
            rows(files, |s| s, "repo", "working/", true, &collapsed)
                .into_iter()
                .filter_map(|row| match row {
                    Row::Folder(f) => Some((f.name, f.files, f.folded, f.depth)),
                    Row::File { .. } => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            folders(&mut files, Default::default()),
            [
                ("repo".into(), 0..5, false, 0),
                ("src/ui".into(), 0..4, false, 1),
                ("a".into(), 0..2, false, 2),
                ("dir".into(), 0..1, false, 3),
                ("b".into(), 2..3, false, 2),
                ("src-ui".into(), 4..5, false, 1),
            ]
        );
        assert_eq!(
            folders(&mut files, ["working/src".to_owned()].into()),
            [
                ("repo".into(), 0..5, false, 0),
                ("src".into(), 0..4, true, 1),
                ("src-ui".into(), 4..5, false, 1),
            ]
        );
    }
}
