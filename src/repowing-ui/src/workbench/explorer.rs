mod navigation;
mod operations;
mod view;

use super::*;
use std::{
    collections::BTreeSet,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

type Children = HashMap<String, Vec<Rc<DirectoryEntry>>>;
const ROW_HEIGHT: f32 = 28.;

struct Job {
    _task: Task<()>,
    cancelled: Arc<AtomicBool>,
    loading_directory: Option<String>,
}

impl Drop for Job {
    fn drop(&mut self) {
        // Dropping the UI continuation alone cannot interrupt a running filesystem scan.
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

struct Row {
    entry: Option<Rc<DirectoryEntry>>,
    depth: usize,
    open: bool,
}

struct Position {
    path: Option<String>,
    index: usize,
    offset: Pixels,
}

struct Cursor {
    index: usize,
    path: String,
}

#[derive(Default)]
struct Viewport {
    scroll: UniformListScrollHandle,
    pending: Option<Position>,
    cursor: Option<Cursor>,
}

impl Viewport {
    fn remember(&mut self, rows: &[Row]) {
        // A refresh can rebuild several partial trees before the old path reappears.
        if self.pending.is_some() || rows.is_empty() {
            return;
        }
        let top = -self.scroll.0.borrow().base_handle.offset().y;
        if top <= px(0.) {
            return;
        }
        let index = (top / px(ROW_HEIGHT)) as usize;
        self.pending = Some(Position {
            path: rows
                .get(index)
                .and_then(|row| row.entry.as_ref())
                .map(|e| e.path.clone()),
            index,
            offset: top - px(ROW_HEIGHT) * index,
        });
    }

    fn restore(&mut self, rows: &[Row]) {
        if let Some(position) = self.pending.take() {
            let index = position
                .path
                .and_then(|path| {
                    rows.iter()
                        .position(|row| row.entry.as_ref().is_some_and(|e| e.path == path))
                })
                .unwrap_or(position.index);
            self.scroll
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), -(px(ROW_HEIGHT) * index + position.offset)));
        }
    }
}

#[derive(Default)]
struct Results {
    children: Children,
    incomplete: bool,
    count: usize,
}

#[derive(Default)]
pub(super) struct Tree {
    visible: bool,
    children: Children,
    hide_ignored: bool,
    query: String,
    search_content: bool,
    regex: bool,
    include_ignored: bool,
    results: Option<Results>,
    folded: BTreeSet<String>,
    rows: Vec<Row>,
    refreshing: bool,
    viewport: Viewport,
    before_search: Option<Viewport>,
    selection: Option<history::Selection>,
    status: HashMap<String, String>,
    job: Option<Job>,
    error: Option<String>,
}

enum Request {
    Children(String),
    Search(DirectorySearch),
}

enum Response {
    Children(String, Vec<DirectoryEntry>),
    Search(DirectorySearchResult),
}

impl Tree {
    #[cfg(test)]
    pub(super) fn displayed(&self) -> Vec<(&str, &str)> {
        self.rows
            .iter()
            .filter_map(|row| {
                row.entry
                    .as_ref()
                    .map(|entry| (entry.path.as_str(), entry.status.as_str()))
            })
            .collect()
    }

    #[cfg(test)]
    pub(super) fn failed(&self) -> bool {
        self.error.is_some()
    }

    #[cfg(test)]
    pub(super) fn incomplete(&self) -> bool {
        self.results.as_ref().is_some_and(|r| r.incomplete)
    }

    fn rebuild(&mut self, expanded: &BTreeSet<String>) -> Option<Request> {
        // Like the changes list, row indices are valid for one visible tree only.
        self.selection = None;
        self.rows.clear();
        let search = !self.query.is_empty();
        let children = if search {
            let Some(results) = self.results.as_ref().filter(|_| !self.refreshing) else {
                return Some(Request::Search(DirectorySearch {
                    query: self.query.clone(),
                    regex: self.regex,
                    search_content: self.search_content,
                    include_ignored: self.include_ignored,
                }));
            };
            &results.children
        } else {
            &self.children
        };
        let mut missing = None;
        let mut stack = vec![("", 0, None)];
        while let Some((path, depth, entry)) = stack.pop() {
            if let Some(entry) = entry {
                let entry: &Rc<DirectoryEntry> = entry;
                let open = entry.expandable
                    && if search {
                        !self.folded.contains(path)
                    } else {
                        expanded.contains(path)
                    };
                self.rows.push(Row {
                    entry: Some(entry.clone()),
                    depth: depth - 1,
                    open,
                });
                if !open {
                    continue;
                }
            }
            let Some(items) = children.get(path) else {
                if !search && missing.is_none() {
                    missing = Some(Request::Children(path.to_string()));
                }
                continue;
            };
            let size = stack.len();
            for item in items.iter().rev() {
                if search || !self.hide_ignored || !item.ignored {
                    stack.push((item.path.as_str(), depth + 1, Some(item)));
                }
            }
            if stack.len() == size && !search {
                self.rows.push(Row {
                    entry: None,
                    depth,
                    open: false,
                });
            }
        }
        if missing.is_none() {
            self.viewport.restore(&self.rows);
        }
        missing
    }

    fn accept(&mut self, mut response: Response) {
        let entries = match &mut response {
            Response::Children(_, entries) => entries,
            Response::Search(result) => &mut result.entries,
        };
        for item in entries {
            if let Some(code) = self.status.get(&item.path) {
                item.status = code.clone();
                item.can_compare =
                    !item.directory && item.can_ignore && matches!(code.as_str(), "M" | "A" | "?");
            }
        }
        match response {
            Response::Children(path, entries) => {
                self.children
                    .insert(path, entries.into_iter().map(Rc::new).collect());
            }
            Response::Search(result) => {
                let mut matches = Results {
                    incomplete: result.incomplete,
                    ..Default::default()
                };
                for entry in result.entries {
                    if !entry.directory {
                        matches.count += 1;
                    }
                    let parent = entry.path.rsplit_once('/').map_or("", |(p, _)| p);
                    matches
                        .children
                        .entry(parent.to_owned())
                        .or_default()
                        .push(Rc::new(entry));
                }
                self.results = Some(matches);
                self.refreshing = false;
            }
        }
    }

    fn index_of(&self, path: &str) -> Option<usize> {
        self.rows
            .iter()
            .position(|row| row.entry.as_ref().is_some_and(|e| e.path == path))
    }

    fn select(&mut self, index: usize, modifiers: Modifiers, anchor: Option<usize>) {
        if index >= self.rows.len() {
            return;
        }
        let selection = self.selection.get_or_insert_with(|| {
            let mut selection = history::Selection::default();
            if let Some(anchor) = anchor {
                selection.update(anchor, Modifiers::default());
            }
            selection
        });
        selection.update(index, modifiers);
        // Empty folders have a placeholder row that must never count as a path.
        selection.rows.retain(|&i| self.rows[i].entry.is_some());
    }

    fn selection_count(&self) -> usize {
        self.selection.as_ref().map_or(0, |s| s.rows.len())
    }
}

impl Workbench {
    fn copy_directory_paths(&self, absolute: bool, cx: &mut App) {
        let Some(selection) = &self.directory.selection else {
            return;
        };
        let files = selection
            .rows
            .iter()
            .filter_map(|&index| self.directory.entry(index).map(|entry| entry.path.as_str()));
        self.copy_paths(files, absolute, cx);
    }

    pub(super) fn copy_paths<'a>(
        &self,
        files: impl Iterator<Item = &'a str>,
        absolute: bool,
        cx: &mut App,
    ) {
        let Some(repo) = &self.repo else { return };
        let root = std::path::Path::new(&repo.path);
        let paths = files
            .map(|path| {
                if absolute && path == "." {
                    repo.path.clone()
                } else if absolute {
                    git::display_path(&root.join(path))
                } else {
                    path.to_owned()
                }
            })
            .collect::<Vec<_>>();
        if !paths.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(paths.join("\n")));
            let kind = if absolute {
                "绝对路径"
            } else {
                "相对路径"
            };
            self.toasts
                .show(Notice::Success, &format!("已复制 {} 项{kind}", paths.len()));
        }
    }

    pub(super) fn reset_files(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.conflict = None;
        self.tabs = files::Tabs::default();
        self.commit_comparison = None;
        self.directory = Tree::default();
        self.dir_filter.update(cx, |input, cx| {
            input.set_placeholder("搜索文件名", w, cx);
            input.set_value("", w, cx);
        });
    }

    pub(super) fn reload_directory(&mut self, cx: &mut Context<Self>) {
        self.directory.status.clear();
        if let Some(repo) = &self.repo {
            for f in &repo.files {
                let status = if f.conflicted {
                    "U"
                } else if f.untracked {
                    "?"
                } else if f.staged && !f.unstaged {
                    &f.index_status
                } else {
                    &f.worktree_status
                };
                self.directory
                    .status
                    .insert(f.path.clone(), status.to_owned());
            }
        }
        let tree = &mut self.directory;
        tree.viewport.remember(&tree.rows);
        tree.children.clear();
        tree.selection = None;
        tree.refreshing = !tree.rows.is_empty() || tree.results.is_some();
        self.update_tree(false, cx);
    }

    pub(super) fn search_files(&mut self, debounce: bool, cx: &mut Context<Self>) {
        let query = self.dir_filter.read(cx).value().to_string();
        let tree = &mut self.directory;
        if !query.is_empty() {
            if tree.query.is_empty() {
                tree.viewport.remember(&tree.rows);
                tree.before_search = Some(std::mem::take(&mut tree.viewport));
            } else {
                tree.viewport = Viewport::default();
            }
        } else if let Some(saved) = tree.before_search.take() {
            tree.viewport = saved;
        }
        tree.query = query;
        tree.folded.clear();
        tree.refreshing = false;
        tree.results = None;
        self.update_tree(debounce, cx);
    }

    fn toggle_directory(&mut self, path: String, cx: &mut Context<Self>) {
        let tree = &mut self.directory;
        tree.viewport.pending = None;
        let set = if tree.query.is_empty() {
            &mut self.layout.expanded_directories
        } else {
            &mut tree.folded
        };
        if !set.remove(&path) {
            set.insert(path);
        }
        if tree.query.is_empty() {
            self.persist(cx);
        }
        self.update_tree(false, cx);
    }

    pub(super) fn update_tree(&mut self, debounce: bool, cx: &mut Context<Self>) {
        let tree = &mut self.directory;
        tree.job = None;
        tree.error = None;
        cx.notify();
        let Some(repo) = &self.repo else { return };
        if !tree.visible || self.layout.hide_left {
            return;
        }
        // Expanded directories arrive one at a time. Keep the last complete
        // view until the replacement includes all expanded descendants.
        let previous = tree.refreshing.then(|| std::mem::take(&mut tree.rows));
        let Some(request) = tree.rebuild(&self.layout.expanded_directories) else {
            tree.refreshing = false;
            return;
        };
        if let Some(rows) = previous {
            tree.rows = rows;
        }
        let loading_directory = match &request {
            Request::Children(parent) if !tree.refreshing => Some(parent.clone()),
            _ => None,
        };
        let backend = self.backend.clone();
        let path = repo.path.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        let task = cx.spawn(async move |this, cx| {
            if debounce && matches!(request, Request::Search(_)) {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
            }
            let worker_flag = flag.clone();
            let response = cx
                .background_executor()
                .spawn(async move {
                    actions::with_open_repository(&backend, &path, |root| {
                        let cancelled = || worker_flag.load(Ordering::Relaxed);
                        match request {
                            Request::Children(parent) => {
                                let items =
                                    git::directory_children_cancellable(root, &parent, cancelled)?;
                                Ok(Response::Children(parent, items))
                            }
                            Request::Search(query) => {
                                git::search_directory_cancellable(root, &query, cancelled)
                                    .map(Response::Search)
                            }
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if flag.load(Ordering::Relaxed) {
                    return;
                }
                s.directory.job = None;
                match response {
                    Ok(result) => {
                        s.directory.accept(result);
                        s.update_tree(false, cx);
                    }
                    Err(error) => {
                        s.directory.error = Some(error.message);
                        cx.notify();
                    }
                }
            });
        });
        tree.job = Some(Job {
            _task: task,
            cancelled,
            loading_directory,
        });
    }

    pub(super) fn show_directory(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.directory.visible = visible;
        self.update_tree(false, cx);
    }

    pub(super) fn compare_file(&mut self, path: String, w: &mut Window, cx: &mut Context<Self>) {
        self.diff(path, review::Source::Head, w, cx);
    }
}
