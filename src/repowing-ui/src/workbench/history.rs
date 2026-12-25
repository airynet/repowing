use super::*;
use crate::preferences::HistoryColumns;
use gpui_kit::component::{
    IndexPath, WindowExt,
    select::{SearchableVec, Select, SelectItem, SelectState},
};
use std::collections::BTreeSet;

pub(super) fn commit_scope(revision: &str) -> bool {
    matches!(revision.len(), 40 | 64) && revision.bytes().all(|c| c.is_ascii_hexdigit())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    Incoming,
    Outgoing,
}

#[derive(Default)]
pub(super) struct Loaded {
    pub commits: Vec<Commit>,
    pub has_more: bool,
    pub markers: HashMap<String, Direction>,
    pub sync: Option<BranchSync>,
    pub revision: Option<String>,
    pub warning: Option<AppError>,
}

impl Loaded {
    pub(super) fn shows_branch(&self, branch: &Branch) -> bool {
        let Some(revision) = self.revision.as_deref() else {
            return branch.current;
        };
        let prefix = if branch.remote {
            "refs/remotes/"
        } else {
            "refs/heads/"
        };
        revision.strip_prefix(prefix) == Some(branch.name.as_str())
    }
}

#[derive(Default, Clone)]
pub(super) struct Query {
    pub text: String,
    pub filters: HistoryFilters,
    pub file: Option<HistoryPath>,
}
impl Query {
    pub(super) fn single_file(&self) -> Option<&str> {
        self.file
            .as_ref()
            .filter(|f| !f.directory)
            .map(|f| f.path.as_str())
    }

    pub fn is_empty(&self) -> bool {
        self.file.is_none() && self.text.is_empty() && !self.filtered()
    }
    pub fn filtered(&self) -> bool {
        self.filters != HistoryFilters::default()
    }
}

#[derive(Clone)]
struct Revision {
    hash: String,
    label: SharedString,
}

impl SelectItem for Revision {
    type Value = String;
    fn value(&self) -> &String {
        &self.hash
    }
    fn title(&self) -> SharedString {
        self.label.clone()
    }
}

#[derive(Default)]
pub(super) struct Selection {
    pub rows: BTreeSet<usize>,
    anchor: Option<usize>,
    cursor: Option<usize>,
}

impl Selection {
    pub(super) fn update(&mut self, index: usize, modifiers: Modifiers) {
        self.cursor = Some(index);
        let extend = modifiers.control || modifiers.platform;
        if !extend {
            self.rows.clear();
        }
        if modifiers.shift
            && let Some(anchor) = self.anchor
        {
            self.rows.extend(anchor.min(index)..=anchor.max(index));
        } else {
            if !extend || !self.rows.remove(&index) {
                self.rows.insert(index);
            }
            self.anchor = Some(index);
        }
    }
}

impl Workbench {
    pub(super) fn install_history(&mut self, mut page: Loaded) {
        if let Some(error) = page.warning.take() {
            self.log(&format!("无法标记传入和传出提交：{}", error.message));
        }
        // A branch click can read newer tips than the last repository refresh.
        // Use the full comparison, even when history is filtered or paged.
        if let Some(sync) = page.sync.take()
            && let Some(repo) = &mut self.repo
            && let Some(branch) = repo
                .branches
                .iter_mut()
                .find(|b| !b.remote && page.shows_branch(b))
        {
            if branch.current {
                repo.ahead = sync.ahead;
                repo.behind = sync.behind;
            }
            let tracked = !branch.upstream_ref.is_empty() && branch.sync.is_some();
            branch.sync = (tracked || !page.markers.is_empty()).then_some(sync);
        }
        self.history = page;
    }

    pub(super) fn refresh_history_rows(&mut self, mut page: Loaded) {
        let previous = &self.history.commits;
        let same = self.history.revision == page.revision
            && page.commits.len() <= previous.len()
            && (page.has_more || page.commits.len() == previous.len())
            && page
                .commits
                .iter()
                .zip(previous)
                .all(|(new, old)| new.hash == old.hash);
        if same {
            if page.commits.len() < previous.len() {
                page.has_more = self.history.has_more;
                page.commits
                    .extend(self.history.commits.drain(page.commits.len()..));
            }
            self.install_history(page);
            return;
        }
        // Keep selections by hash when new commits shift the visible rows.
        let positions: HashMap<_, _> = page
            .commits
            .iter()
            .enumerate()
            .map(|(i, c)| (c.hash.as_str(), i))
            .collect();
        let remap = |i: usize| positions.get(previous.get(i)?.hash.as_str()).copied();
        let selection = &mut self.selection;
        selection.anchor = selection.anchor.and_then(remap);
        selection.cursor = selection.cursor.and_then(remap);
        selection.rows = selection.rows.iter().copied().filter_map(remap).collect();
        if self
            .selected
            .as_ref()
            .is_some_and(|d| !d.is_stash() && !positions.contains_key(d.commit.hash.as_str()))
        {
            self.selected = None;
        }
        self.install_history(page);
        self.lanes = if self.query.is_empty() {
            graph::rows(&self.history.commits)
        } else {
            vec![]
        };
    }

    pub(super) fn select_commit(
        &mut self,
        index: usize,
        modifiers: Modifiers,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() || index >= self.history.commits.len() {
            return;
        }
        self.view_load = None;
        w.focus(&self.history_focus, cx);
        self.history_scroll
            .scroll_to_item(index, ScrollStrategy::Nearest);
        let selection = &mut self.selection;
        selection.update(index, modifiers);
        if selection.rows.len() == 1 && self.query.single_file().is_none() {
            let commit = self.history.commits[*selection.rows.first().unwrap()].clone();
            self.inspect(commit, w, cx);
        } else {
            self.selected = None;
        }
        cx.notify();
    }

    pub(super) fn history_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() || !self.history_focus.is_focused(w) || event.prefer_character_input
        {
            return;
        }
        let Some(last) = self.history.commits.len().checked_sub(1) else {
            return;
        };
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.platform || modifiers.alt {
            return;
        }
        let current = self.selection.cursor;
        let index = match key {
            "home" => 0,
            "end" => last,
            "up" => current.map_or(last, |i| i.saturating_sub(1)),
            "down" => current.map_or(0, |i| (i + 1).min(last)),
            "enter" if !event.is_held => current.unwrap_or(0),
            _ => return,
        };
        cx.stop_propagation();
        self.select_commit(index, modifiers, w, cx);
    }

    pub(super) fn related(
        &mut self,
        hash: String,
        parents: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.load(
            "查找关联提交…",
            w,
            cx,
            move |root| git::related_commits(root, &hash),
            move |s, result, w, cx| {
                let mut commits = if parents {
                    result.parents
                } else {
                    result.children
                };
                match commits.len() {
                    0 => s.notice(
                        Notice::Info,
                        if parents {
                            "此提交没有父级"
                        } else {
                            "没有可见的子级提交"
                        },
                    ),
                    1 => s.goto_commit(commits.remove(0).hash, w, cx),
                    _ => {
                        let owner = cx.weak_entity();
                        let scroll = ScrollHandle::new();
                        ui::dialog::open(w, cx, move |dialog, _, _| {
                            dialog
                                .title(if parents {
                                    "选择父级提交"
                                } else {
                                    "选择子级提交"
                                })
                                .ok_text("关闭")
                                .child(
                                    v_flex()
                                        .id("related-commits")
                                        .max_h(px(280.))
                                        .track_scroll(&scroll)
                                        .overflow_y_scroll()
                                        .children(commits.iter().enumerate().map(|(i, commit)| {
                                            let hash = commit.hash.clone();
                                            let owner = owner.clone();
                                            ui::button(("related", i))
                                                .ghost()
                                                .flex_none()
                                                .w_full()
                                                .child(div().flex_1().text_ellipsis().child(
                                                    format!("{}    {}", &hash[..8], commit.subject),
                                                ))
                                                .on_click(move |_, w, cx| {
                                                    w.close_dialog(cx);
                                                    let _ = owner.update(cx, |s, cx| {
                                                        s.goto_commit(hash.clone(), w, cx)
                                                    });
                                                })
                                        })),
                                )
                                .child(ui::scrollbar(&scroll))
                        });
                    }
                }
            },
        );
    }

    fn goto_commit(&mut self, hash: String, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.history.commits.iter().position(|c| c.hash == hash) {
            self.select_commit(i, Modifiers::default(), w, cx);
            return;
        }
        // An off-page parent or a child on another branch can be browsed
        // directly by object ID, without checking out or rewriting HEAD.
        self.load(
            "定位关联提交…",
            w,
            cx,
            move |root| actions::load_history(root, Some(hash), &Query::default(), 0),
            |s, page, w, cx| {
                s.search.update(cx, |input, cx| input.set_value("", w, cx));
                s.set_history(page, Query::default(), false);
                s.select_commit(0, Modifiers::default(), w, cx);
            },
        );
    }

    pub(super) fn compare_selected(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let rows = &self.selection.rows;
        if rows.len() != 2 {
            return;
        }
        // The log is newest first. Compare from the lower row to the upper row.
        let from = self.history.commits[*rows.last().unwrap()].hash.clone();
        let to = self.history.commits[*rows.first().unwrap()].hash.clone();
        self.compare_revisions(from, to, None, w, cx);
    }

    pub(super) fn file_comparison_dialog(
        &mut self,
        file_only: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.query.single_file() else {
            return;
        };
        let rows = &self.selection.rows;
        if rows.len() != 2 || self.busy.is_some() {
            return;
        }
        let file = path.to_owned();
        let revisions = self
            .history
            .commits
            .iter()
            .map(|c| Revision {
                hash: c.hash.clone(),
                label: format!("{} · {}", &c.hash[..8], c.subject).into(),
            })
            .collect::<Vec<_>>();
        let [from, to] = [*rows.last().unwrap(), *rows.first().unwrap()].map(|i| {
            cx.new(|cx| {
                SelectState::new(
                    SearchableVec::new(revisions.clone()),
                    Some(IndexPath::new(i)),
                    w,
                    cx,
                )
                .searchable(true)
            })
        });
        let owner = cx.weak_entity();
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let owner = owner.clone();
            let file = file.clone();
            let (from, to) = (from.clone(), to.clone());
            dialog
                .title(if file_only {
                    "比较文件版本"
                } else {
                    "比较提交"
                })
                .when(file_only, |d| d.description(file.clone()))
                .child(
                    ui::dialog::fields()
                        .child("起始提交")
                        .child(Select::new(&from).id("compare-from"))
                        .child("目标提交")
                        .child(Select::new(&to).id("compare-to")),
                )
                .confirm()
                .ok_text("确定比较")
                .on_ok(move |_, w, cx| {
                    let (Some(from), Some(to)) = (
                        from.read(cx).selected_value().cloned(),
                        to.read(cx).selected_value().cloned(),
                    ) else {
                        return false;
                    };
                    if from == to {
                        let _ = owner.update(cx, |s, cx| {
                            s.notice(Notice::Warning, "请选择两个不同的提交");
                            cx.notify();
                        });
                        return false;
                    }
                    let _ = owner.update(cx, |s, cx| {
                        if file_only {
                            s.compare_revisions(from, to, Some(file.clone()), w, cx)
                        } else {
                            s.compare_changes(from, to, file.clone(), w, cx)
                        }
                    });
                    true
                })
        });
    }

    fn compare_revisions(
        &mut self,
        from: String,
        to: String,
        file: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (base, target) = (from.clone(), to.clone());
        self.load(
            if file.is_some() {
                "比较文件版本…"
            } else {
                "比较提交…"
            },
            w,
            cx,
            move |root| match file {
                Some(path) => git::compare_file_commits(root, &from, &to, &path),
                None => git::compare_commits(root, &from, &to),
            },
            move |s, data, w, cx| s.show_revision_diff(data, base, target, w, cx),
        );
    }

    pub(super) fn show_revision_diff(
        &mut self,
        mut data: FileDiff,
        from: String,
        to: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        data.path = format!("{}   {} → {}", data.path, &from[..8], &to[..8]);
        self.show_diff(data, review::Source::Comparison(from, to), w, cx);
    }

    pub(super) fn filters_dialog(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.view_load = None;
        let filters = &self.query.filters;
        let file = self.query.file.is_some();
        let inputs = [
            ("作者或邮箱", &filters.author),
            ("起始日期 YYYY-MM-DD", &filters.since),
            ("结束日期 YYYY-MM-DD", &filters.until),
            ("文件或目录的仓库相对路径", &filters.path),
        ]
        .map(|(hint, value)| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(hint)
                    .default_value(value.clone())
            })
        });
        let widths = self
            .prefs
            .history_columns
            .widths()
            .map(|width| cx.new(|cx| InputState::new(w, cx).default_value(width.to_string())));
        let owner = cx.weak_entity();
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let fields = inputs.clone();
            let widths = widths.clone();
            let owner = owner.clone();
            dialog
                .title("筛选与显示")
                .description("日期包含起止两天，留空表示不限。可与搜索框组合使用。")
                .child(
                    ui::dialog::fields()
                        .child(Input::new(&fields[0]).id("author"))
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&fields[1]).id("since")),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(Input::new(&fields[2]).id("until")),
                                ),
                        )
                        .when(!file, |d| {
                            d.child(Input::new(&fields[3]).id("history-path"))
                        })
                        .child("列宽为 65 至 230 像素，填 0 隐藏该列。")
                        .child(
                            h_flex()
                                .gap_2()
                                .children(
                                    [
                                        ("作者", "column-author"),
                                        ("时间", "column-date"),
                                        ("提交编号", "column-hash"),
                                    ]
                                    .into_iter()
                                    .zip(&widths)
                                    .map(
                                        |((label, id), input)| {
                                            v_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .gap_1()
                                                .child(label)
                                                .child(Input::new(input).id(id).small())
                                        },
                                    ),
                                )
                                .child(
                                    ui::button("columns-default")
                                        .small()
                                        .ghost()
                                        .label("重置列宽")
                                        .on_click({
                                            let widths = widths.clone();
                                            move |_, w, cx| {
                                                for (field, value) in widths
                                                    .iter()
                                                    .zip(HistoryColumns::default().widths())
                                                {
                                                    field.update(cx, |input, cx| {
                                                        input.set_value(value.to_string(), w, cx)
                                                    });
                                                }
                                            }
                                        }),
                                ),
                        ),
                )
                .confirm()
                .ok_text("应用")
                .on_ok(move |_, w, cx| {
                    let mut sizes = [0; 3];
                    for (field, size) in widths.iter().zip(&mut sizes) {
                        let Ok(n @ (0 | 65..=230)) = field.read(cx).value().trim().parse::<u16>()
                        else {
                            return Self::invalid_field(
                                &owner,
                                field,
                                "列宽应为 65 至 230 像素，填 0 可隐藏该列",
                                w,
                                cx,
                            );
                        };
                        *size = n;
                    }
                    let [author, since, until, path] = fields
                        .each_ref()
                        .map(|input| input.read(cx).value().trim().to_owned());
                    for (idx, value) in [(1, &since), (2, &until)] {
                        if !value.is_empty()
                            && (value.len() != 10
                                || value.parse::<jiff::civil::Date>().is_err()
                                || (idx == 2 && since > until))
                        {
                            return Self::invalid_field(
                                &owner,
                                &fields[idx],
                                "请使用 YYYY-MM-DD，结束日期不能早于起始日期",
                                w,
                                cx,
                            );
                        }
                    }
                    let _ = owner.update(cx, |s, cx| {
                        let [author_width, date, hash] = sizes;
                        let columns = HistoryColumns {
                            author: author_width,
                            date,
                            hash,
                        };
                        if s.prefs.history_columns != columns {
                            s.prefs.history_columns = columns;
                            s.persist(cx);
                        }
                        let filters = HistoryFilters {
                            author,
                            since,
                            until,
                            path,
                        };
                        if filters != s.query.filters
                            || s.search.read(cx).value().trim() != s.query.text
                        {
                            s.filtered_history(false, filters, w, cx);
                        }
                    });
                    true
                })
        });
    }
}
