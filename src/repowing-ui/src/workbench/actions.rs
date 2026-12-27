use super::*;
use std::path::Path;

// Dropping the load cancels both UI continuations. A Git read already running
// on the worker can finish under the repository lock without publishing stale data.
pub(super) struct ViewLoad {
    _apply: Task<()>,
    _progress: Task<()>,
    pub(super) status: Option<&'static str>,
}

impl Workbench {
    // Hold one foreground operation at a time. The repository lock also covers
    // other worktrees sharing the same Git directory.
    pub(super) fn run<T: Send + 'static>(
        &mut self,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce() -> AppResult<T> + Send + 'static,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.interrupt_focus_refresh(cx);
        self.busy = Some(label);
        self.view_load = None;
        self.failed = false;
        cx.notify();
        let task = cx.background_executor().spawn(async move { work() });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.busy = None;
                s.task_id = None;
                s.status = "就绪".into();
                match result {
                    Ok(value) => apply(s, value, w, cx),
                    Err(error) => s.error(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn read<T: Send + 'static>(
        &mut self,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Path) -> AppResult<T> + Send + 'static,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(repo) = &self.repo else { return };
        let path = repo.path.clone();
        let backend = self.backend.clone();
        self.run(
            label,
            window,
            cx,
            move || with_open_repository(&backend, &path, work),
            apply,
        );
    }

    // Only for replaceable, read-only views. Writes, confirmations and reads
    // that may discard edits must still take the exclusive foreground lock.
    pub(super) fn load<T: Send + 'static>(
        &mut self,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: impl FnOnce(&Path) -> AppResult<T> + Send + 'static,
        apply: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        if self.refresh_required {
            self.read(label, window, cx, work, apply);
            return;
        }
        let Some(repo) = &self.repo else { return };
        let path = repo.path.clone();
        let backend = self.backend.clone();
        self.interrupt_focus_refresh(cx);
        let worker = cx
            .background_executor()
            .spawn(async move { with_open_repository(&backend, &path, work) });
        let progress = cx.spawn(async move |this, cx| {
            // Most local reads finish in a few frames. Avoid flashing the status bar.
            cx.background_executor()
                .timer(std::time::Duration::from_millis(200))
                .await;
            let _ = this.update(cx, |s, cx| {
                if let Some(load) = &mut s.view_load {
                    load.status = Some(label);
                    cx.notify();
                }
            });
        });
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = worker.await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.view_load = None;
                s.failed = false;
                s.status = "就绪".into();
                match result {
                    Ok(value) => apply(s, value, w, cx),
                    Err(error) => s.error(error),
                }
                cx.notify();
            });
        });
        self.view_load = Some(ViewLoad {
            _apply: task,
            _progress: progress,
            status: None,
        });
    }

    pub(super) fn open(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        self.run(
            "正在打开仓库…",
            window,
            cx,
            move || backend.with_repository(&path, snapshot),
            |s, (repo, page), w, cx| {
                if s.repo.as_ref().is_none_or(|old| old.path != repo.path) {
                    s.reset_files(w, cx);
                    s.branch_scroll = UniformListScrollHandle::default();
                    s.layout = s.prefs.layout(&repo.path);
                    s.layout_id += 1;
                }
                s.prefs.remember(&repo.path);
                s.recent_cursor = 0;
                s.recent_scroll.scroll_to_item(0);
                s.drafts
                    .entry(repo.path.clone())
                    .or_insert_with(|| drafts::message_editor("", w, cx));
                s.filter.update(cx, |input, cx| input.set_value("", w, cx));
                s.tag_filter
                    .update(cx, |input, cx| input.set_value("", w, cx));
                s.search.update(cx, |input, cx| input.set_value("", w, cx));
                s.log(&format!("已打开 {}   ·   {}", repo.path, repo.branch));
                w.set_window_title(&format!("{} · repowing", repo.name));
                s.amend = false;
                s.refresh_required = false;
                s.replace_repo(repo, cx);
                s.persist(cx);
                s.set_history(page, history::Query::default(), false);
                w.focus(&s.history_focus, cx);
            },
        );
    }

    pub(super) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let revision = self.history.revision.clone();
        let query = self.query.clone();
        let management = self.management.as_ref().and_then(management::Page::request);
        self.load(
            "正在刷新…",
            window,
            cx,
            move |root| {
                let (repo, page) = scoped_snapshot(root, revision, &query)?;
                Ok((repo, page, management.map(|request| request.load(root))))
            },
            |s, (repo, page, management), w, cx| {
                let tab = s.tabs.current_id();
                let merging = s.active_merge().is_some();
                if s.history.revision != page.revision {
                    s.notice(Notice::Warning, "原引用已不存在，已返回 HEAD");
                }
                s.replace_repo(repo, cx);
                s.refresh_required = false;
                // Keep the current panel mounted while its refreshed data loads.
                s.refresh_history_rows(page);
                s.management = None;
                s.install_management(management);
                if let Some(id) = tab {
                    s.open_tab(id, w, cx);
                } else if merging {
                    s.show_merge(w, cx);
                }
            },
        );
    }

    pub(super) fn set_history(
        &mut self,
        page: history::Loaded,
        query: history::Query,
        append: bool,
    ) {
        if append {
            self.history.commits.extend(page.commits);
            self.history.has_more = page.has_more;
        } else {
            self.install_history(page);
            self.history_scroll = UniformListScrollHandle::default();
            self.show_history_tab();
            self.management = None;
            self.selected = None;
            self.selection = history::Selection::default();
        }
        self.query = query;
        self.lanes = if self.query.is_empty() {
            graph::rows(&self.history.commits)
        } else {
            vec![]
        };
    }

    pub(super) fn search_history(
        &mut self,
        append: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.filtered_history(append, self.query.filters.clone(), window, cx);
    }

    pub(super) fn filtered_history(
        &mut self,
        append: bool,
        filters: HistoryFilters,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = if append {
            self.query.clone()
        } else {
            history::Query {
                text: self.search.read(cx).value().trim().to_string(),
                filters,
                file: self.query.file.clone(),
            }
        };
        let revision = self.history.revision.clone();
        let skip = if append {
            self.history.commits.len()
        } else {
            0
        };
        self.load(
            "读取历史…",
            window,
            cx,
            move |root| Ok((load_history(root, revision, &query, skip)?, query)),
            move |s, (page, query), _, _| s.set_history(page, query, append),
        );
    }

    pub(super) fn file_history(
        &mut self,
        path: String,
        directory: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = history::Query {
            file: Some(HistoryPath { path, directory }),
            ..Default::default()
        };
        self.load(
            "正在读取路径历史…",
            w,
            cx,
            move |root| Ok((load_history(root, None, &query, 0)?, query)),
            |s, (page, query), w, cx| {
                s.search.update(cx, |input, cx| input.set_value("", w, cx));
                s.set_history(page, query, false);
            },
        );
    }

    pub(super) fn branch(
        &mut self,
        revision: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.load(
            "读取历史…",
            window,
            cx,
            move |root| load_history(root, revision, &history::Query::default(), 0),
            |s, page, w, cx| {
                s.search.update(cx, |input, cx| input.set_value("", w, cx));
                s.set_history(page, history::Query::default(), false);
            },
        );
    }

    pub(super) fn checkout(
        &mut self,
        request: BranchCheckout,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = request.name.clone();
        let upstream = request.upstream.clone();
        self.read(
            "正在签出分支…",
            w,
            cx,
            move |root| {
                // A clean checkout can finish immediately. A dirty checkout always
                // returns a fingerprint for the user to confirm against.
                let result = git::checkout_branch(root, &request);
                let snapshot = (!matches!(result, Ok(CheckoutOutcome::Confirm { .. })))
                    .then(|| snapshot(root));
                Ok((result, snapshot))
            },
            move |s, (result, snapshot), w, cx| {
                if let Some(snapshot) = snapshot {
                    s.install_snapshot(snapshot, w, cx);
                }
                match result {
                    Ok(CheckoutOutcome::Complete { result, .. }) => {
                        if !s.refresh_required
                            && let Some(repo) = &s.repo
                            && !repo.detached
                        {
                            s.prefs.remember_branch(&repo.path, &repo.branch);
                            s.persist(cx);
                        }
                        s.log(&result.message);
                        s.log(&result.stdout);
                        s.log(&result.stderr);
                        if !s.failed {
                            s.notice(Notice::Success, result.message);
                        }
                    }
                    Ok(CheckoutOutcome::Confirm {
                        fingerprint,
                        files,
                        overlaps,
                    }) => {
                        let detail = format!(
                            "共 {} 个文件，可能冲突 {} 个。\n{}",
                            files.len(),
                            overlaps.len(),
                            overlaps
                                .iter()
                                .take(8)
                                .cloned()
                                .collect::<Vec<_>>()
                                .join("\n")
                        );
                        let answer = ui::dialog::choose(
                            &format!("签出 {name} 时如何处理未提交更改？"),
                            &detail,
                            &[
                                ("携带更改", ButtonVariant::Default),
                                ("储藏更改", ButtonVariant::Default),
                                ("放弃更改", ButtonVariant::Danger),
                            ],
                            w,
                            cx,
                        );
                        s.busy = Some("等待确认");
                        cx.spawn_in(w, async move |this, cx| {
                            let choice = answer.recv().await;
                            let _ = this.update_in(cx, |s, w, cx| {
                                s.busy = None;
                                cx.notify();
                                let strategy = match choice {
                                    Ok(1) => CheckoutStrategy::Carry,
                                    Ok(2) => CheckoutStrategy::Stash,
                                    Ok(3) => CheckoutStrategy::Discard,
                                    _ => return,
                                };
                                let discard = matches!(strategy, CheckoutStrategy::Discard);
                                let request = BranchCheckout {
                                    name,
                                    upstream,
                                    strategy: Some(strategy),
                                    fingerprint: Some(fingerprint),
                                };
                                if discard {
                                    s.confirm_as(
                                        ButtonVariant::Danger,
                                        "永久放弃更改并签出？",
                                        &format!(
                                            "未提交和未跟踪的文件更改将被删除，无法撤销。\n{}",
                                            files.join("\n")
                                        ),
                                        w,
                                        cx,
                                        move |s, w, cx| s.checkout(request, w, cx),
                                    );
                                } else {
                                    s.checkout(request, w, cx);
                                }
                            });
                        })
                        .detach();
                    }
                    Err(error) => s.error(error),
                }
            },
        );
    }

    pub(super) fn install_snapshot(
        &mut self,
        snapshot: AppResult<(Repository, history::Loaded)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search
            .update(cx, |input, cx| input.set_value("", w, cx));
        match snapshot {
            Ok((repo, page)) => {
                self.refresh_required = false;
                self.replace_repo(repo, cx);
                self.set_history(page, history::Query::default(), false);
            }
            Err(error) => {
                self.refresh_required = true;
                self.set_history(history::Loaded::default(), history::Query::default(), false);
                self.error(error);
            }
        }
    }

    pub(super) fn inspect(&mut self, commit: Commit, window: &mut Window, cx: &mut Context<Self>) {
        let hash = commit.hash.clone();
        self.load(
            "读取提交文件…",
            window,
            cx,
            move |root| git::commit_files(root, &hash),
            move |s, files, w, cx| s.show_commit(commit, files, w, cx),
        );
    }

    pub(super) fn mutate(
        &mut self,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        operation: impl FnOnce(&Path, Option<&git::GitTask>) -> AppResult<ActionResult> + Send + 'static,
        kind: Mutation,
    ) {
        self.mutate_then(label, window, cx, operation, kind, |_, _| {});
    }

    pub(super) fn mutate_then(
        &mut self,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        operation: impl FnOnce(&Path, Option<&git::GitTask>) -> AppResult<ActionResult> + Send + 'static,
        kind: Mutation,
        success: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        if self.busy.is_some()
            || self.repo.is_none()
            || self.refresh_required
            || self.conflict.as_ref().is_some_and(|m| m.composing(cx))
        {
            return;
        }
        // Synchronous Git commands run off the UI thread but cannot be interrupted.
        let task = if kind == Mutation::Local {
            None
        } else {
            let Some(task) = self.begin_task(cx) else {
                return;
            };
            Some(task)
        };
        let management = self.management.as_ref().and_then(management::Page::request);
        let committing = kind == Mutation::Commit;
        let scope = match &kind {
            Mutation::BranchSync => self.history.revision.clone(),
            Mutation::BrowseRemote(reference) => Some(reference.clone()),
            _ => None,
        };
        self.read(
            label,
            window,
            cx,
            move |root| {
                let result = operation(root, task.as_ref());
                let (scope, management) = match (kind, result.is_ok()) {
                    (Mutation::BrowseRemote(_), true) => (scope, None),
                    (Mutation::BrowseRemote(_), false) => (None, management),
                    _ => (scope, management),
                };
                // Even a cancelled multi-file operation may have updated the index.
                let snapshot = scoped_snapshot(root, scope, &history::Query::default());
                let management = management.map(|request| request.load(root));
                Ok((result, snapshot, management))
            },
            move |s, (result, snapshot, management), w, cx| {
                match result {
                    Ok(action) => {
                        s.log(&action.message);
                        s.log(&action.stdout);
                        s.log(&action.stderr);
                        s.notice(Notice::Success, action.message);
                        if committing {
                            s.clear_committed_draft(w, cx);
                        }
                        success(s, cx);
                    }
                    Err(error) => s.error(error),
                }
                s.install_snapshot(snapshot, w, cx);
                if !s.refresh_required {
                    s.install_management(management);
                }
            },
        );
    }

    pub(super) fn begin_task(&mut self, cx: &mut Context<Self>) -> Option<git::GitTask> {
        if self.busy.is_some() {
            return None;
        }
        self.next_task += 1;
        let id = format!("workbench-{}", self.next_task);
        let (sender, receiver) = async_channel::bounded(128);
        let task = self.backend.git_tasks.begin(
            Some(id.clone()),
            Some(Box::new(move |event| {
                let _ = sender.try_send(event);
            })),
        );
        let task = match task {
            Ok(task) => task,
            Err(error) => {
                self.error(error);
                cx.notify();
                return None;
            }
        };
        self.task_id = Some(id.clone());
        cx.spawn(async move |this, cx| {
            while let Ok(event) = receiver.recv().await {
                if this
                    .update(cx, |s, cx| {
                        if s.task_id.as_ref() != Some(&id) {
                            return;
                        }
                        if let Some(status) = event.status {
                            s.busy = Some(status);
                        }
                        s.log(&event.text);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Some(task)
    }

    pub(super) fn stage(
        &mut self,
        paths: Vec<String>,
        unstage: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.mutate(
            if unstage {
                "取消暂存…"
            } else {
                "暂存文件…"
            },
            w,
            cx,
            move |root, task| git::stage_task(root, &paths, unstage, task),
            if unstage {
                Mutation::Local
            } else {
                Mutation::Cancellable
            },
        );
    }

    pub(super) fn confirm(
        &mut self,
        message: &str,
        detail: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.confirm_as(ButtonVariant::Primary, message, detail, w, cx, action);
    }

    pub(super) fn confirm_as(
        &mut self,
        variant: ButtonVariant,
        message: &str,
        detail: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some("等待确认");
        self.view_load = None;
        let choice = ui::dialog::choose(message, detail, &[("确定", variant)], w, cx);
        cx.spawn_in(w, async move |this, cx| {
            let accepted = matches!(choice.recv().await, Ok(1));
            let _ = this.update_in(cx, |s, w, cx| {
                s.busy = None;
                if accepted {
                    action(s, w, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn confirm_changes(
        &mut self,
        title: &'static str,
        detail: String,
        worktree: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>, String) + 'static,
    ) {
        self.read(
            "正在核对更改…",
            w,
            cx,
            move |root| git::change_fingerprint(root, worktree),
            move |s, expected, w, cx| {
                s.confirm(title, &detail, w, cx, move |s, w, cx| {
                    action(s, w, cx, expected)
                })
            },
        );
    }

    pub(super) fn commit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.as_ref() else {
            return;
        };
        let amend = self.amend;
        let input = self.editor(repo).read(cx);
        if input.is_composing() {
            return;
        }
        let message = input.value().trim().to_string();
        if message.is_empty() {
            self.error(AppError::new("请输入提交信息", ""));
            cx.notify();
            return;
        }
        let scope = if amend && (self.staged_only() || repo.files.is_empty()) {
            None
        } else {
            commit_paths(&repo.files)
        };
        if self.staged_only() && scope.is_some() {
            self.error(AppError::new("请先暂存需要提交的更改", ""));
            cx.notify();
            return;
        }
        let blocked = self
            .tabs
            .unsaved()
            .into_iter()
            .filter(|path| {
                repo.files.iter().any(|file| {
                    (scope.is_some() || file.staged)
                        && (&file.path == path || file.original_path.as_ref() == Some(path))
                })
            })
            .collect::<Vec<_>>();
        if let Some(path) = blocked.first() {
            self.tabs.activate(path);
            self.error(AppError::new(
                "提交范围内有未保存的编辑，请先保存并复核暂存区",
                blocked.join("\n"),
            ));
            cx.notify();
            return;
        }
        let title = if amend {
            "重写最近一次提交？"
        } else if scope.is_some() {
            "提交全部更改（含未跟踪文件）？"
        } else {
            "提交暂存的更改？"
        };
        let warning = if !amend {
            ""
        } else if scope.is_some() {
            "将提交全部更改，包含未跟踪文件。请确认原提交尚未共享。\n"
        } else if repo.files.iter().any(|file| file.staged) {
            "将合入已暂存的更改。请确认原提交尚未共享。\n"
        } else {
            "只修改提交信息。请确认原提交尚未共享。\n"
        };
        let mut detail = format!("{} · {}\n{warning}", repo.name, repo.branch);
        let expected = (repo.head.clone(), repo.branch.clone());
        let staged = staged_paths(&repo.files);
        let worktree = scope.is_some();
        self.read(
            "正在核对提交范围…",
            w,
            cx,
            move |root| {
                let fingerprint = git::change_fingerprint(root, worktree)?;
                // A worktree edit after the last refresh does not affect the
                // index fingerprint. Report it without expanding commit scope.
                if !staged.is_empty() {
                    let files = git::changed_files(root)?;
                    if staged_paths(&files) != staged {
                        return Err(AppError::new("暂存区已变化，请刷新后确认提交范围", ""));
                    }
                    detail.push_str(&partial_commit_notice(&files));
                }
                Ok((fingerprint, staged, detail))
            },
            move |s, (fingerprint, staged, mut detail), w, cx| {
                detail.push_str(&message);
                let variant = if amend {
                    ButtonVariant::Danger
                } else {
                    ButtonVariant::Primary
                };
                s.confirm_as(variant, title, &detail, w, cx, move |s, w, cx| {
                    s.mutate(
                        "正在提交…",
                        w,
                        cx,
                        move |root, task| {
                            let actual = git::repository(root)?;
                            if (actual.head, actual.branch) != expected
                                || actual.operation.is_some()
                                || staged_paths(&actual.files) != staged
                                || git::change_fingerprint(root, scope.is_some())? != fingerprint
                            {
                                return Err(AppError::new(
                                    "仓库状态已变化，请重新确认提交范围",
                                    "",
                                ));
                            }
                            git::commit_task(root, &message, amend, scope.as_deref(), task)
                        },
                        Mutation::Commit,
                    );
                });
            },
        );
    }

    pub(super) fn remote(repo: &Repository) -> Option<&str> {
        let current = repo.branches.iter().find(|b| b.current);
        repo.remotes
            .iter()
            .find(|r| current.is_some_and(|b| b.upstream_remote == r.name))
            .or_else(|| repo.remotes.first())
            .map(|r| r.name.as_str())
    }

    pub(super) fn push_remote<'a>(&self, repo: &'a Repository) -> Option<&'a str> {
        self.prefs
            .push_remotes
            .get(&repo.path)
            .and_then(|name| repo.remotes.iter().find(|r| r.name == *name))
            .map(|r| r.name.as_str())
            .or_else(|| Self::remote(repo))
    }

    pub(super) fn sync(&mut self, action: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else { return };
        let target = if action == "push" {
            self.push_remote(repo)
        } else {
            Self::remote(repo)
        };
        let Some(remote) = target.map(str::to_owned) else {
            return;
        };
        let destination = repo
            .branches
            .iter()
            .find(|b| b.current && b.upstream_remote == remote)
            .filter(|b| !b.upstream.is_empty())
            .map(|b| b.upstream.clone())
            .unwrap_or_else(|| format!("{remote}/{}", repo.branch));
        let detail = format!("{} · {} · {}", repo.name, repo.branch, destination);
        let expected = sync_target(repo, &remote);
        let run = move |s: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
            s.mutate(
                "正在同步…",
                w,
                cx,
                move |root, task| {
                    if action != "fetch"
                        && sync_target(&git::repository(root)?, &remote) != expected
                    {
                        return Err(AppError::new("分支或远程目标已变化", "请重新确认同步目标"));
                    }
                    git::sync_to(root, action, Some(&remote), task)
                },
                Mutation::Cancellable,
            );
        };
        match action {
            "push" => self.confirm("推送当前分支？", &detail, w, cx, run),
            "pull" => self.confirm("从上游拉取（仅快进）？", &detail, w, cx, run),
            _ => run(self, w, cx),
        }
    }
}

pub(super) fn with_open_repository<T>(
    backend: &BackendState,
    path: &str,
    work: impl FnOnce(&Path) -> AppResult<T>,
) -> AppResult<T> {
    // A missing nested repository can make rev-parse resolve to its parent.
    backend.with_repository(path, |root| {
        if git::display_path(root) != path {
            return Err(AppError::new("仓库根目录已变化，请重新打开仓库", path));
        }
        work(root)
    })
}

pub(super) fn snapshot(root: &Path) -> AppResult<(Repository, history::Loaded)> {
    scoped_snapshot(root, None, &history::Query::default())
}

fn scoped_snapshot(
    root: &Path,
    scope: Option<String>,
    query: &history::Query,
) -> AppResult<(Repository, history::Loaded)> {
    let repo = git::repository(root)?;
    let history = history_for_repo(root, &repo, scope, query)?;
    Ok((repo, history))
}

pub(super) fn history_for_repo(
    root: &Path,
    repo: &Repository,
    scope: Option<String>,
    query: &history::Query,
) -> AppResult<history::Loaded> {
    let scope = scope.filter(|name| {
        repo.branches
            .iter()
            .any(|b| branches::reference(b) == *name)
            || ((name.starts_with("refs/tags/") || history::commit_scope(name))
                && git::resolve_commit(root, name).is_ok())
    });
    load_history(root, scope, query, 0)
}

fn sync_target(
    repo: &Repository,
    name: &str,
) -> (String, String, String, Vec<String>, Vec<String>) {
    let remote = repo.remotes.iter().find(|r| r.name == name);
    (
        repo.head.clone(),
        repo.branch.clone(),
        repo.upstream.clone(),
        remote.map(|r| r.fetch_urls.clone()).unwrap_or_default(),
        remote.map(|r| r.push_urls.clone()).unwrap_or_default(),
    )
}

fn partial_commit_notice(files: &[FileStatus]) -> String {
    let mut partial = files.iter().filter(|f| f.staged && f.unstaged).peekable();
    if partial.peek().is_none() {
        return String::new();
    }
    let mut notice = String::from("以下文件只提交暂存版本，未暂存的更改将保留在工作区。\n");
    for file in partial.by_ref().take(3) {
        let path = match &file.original_path {
            Some(old) => format!("{old} → {}", file.path),
            None => file.path.clone(),
        };
        let mut escaped = path.escape_debug();
        notice.push_str("• ");
        notice.extend(escaped.by_ref().take(120));
        if escaped.next().is_some() {
            notice.push('…');
        }
        notice.push('\n');
    }
    let more = partial.count();
    if more > 0 {
        notice.push_str(&format!("另有 {more} 个文件\n"));
    }
    notice.push('\n');
    notice
}

fn staged_paths(files: &[FileStatus]) -> Vec<String> {
    files
        .iter()
        .filter(|f| f.staged)
        .map(|f| f.path.clone())
        .collect()
}

pub(super) fn load_history(
    root: &Path,
    revision: Option<String>,
    query: &history::Query,
    skip: usize,
) -> AppResult<history::Loaded> {
    let page = if let Some(file) = &query.file
        && query.text.is_empty()
        && !query.filtered()
    {
        git::file_history(root, &file.path, file.directory, skip)?
    } else if query.is_empty() {
        git::scoped_history(root, skip, revision.as_deref(), false)?
    } else {
        git::search_history(
            root,
            &HistorySearch {
                query: query.text.clone(),
                skip,
                revision: revision.clone(),
                divergence: false,
                file: query.file.clone(),
                filters: Some(query.filters.clone()),
            },
        )?
    };
    let mut loaded = history::Loaded {
        commits: page.commits,
        has_more: page.has_more,
        revision,
        ..Default::default()
    };
    // The comparison covers both tips, so reuse it for subsequent pages.
    if skip == 0 && !loaded.commits.is_empty() && query.file.is_none() {
        match git::commit_sync(root, loaded.revision.as_deref()) {
            Ok(sync) => {
                use history::Direction::*;
                loaded.sync = Some(BranchSync {
                    ahead: sync.outgoing.len() as u32,
                    behind: sync.incoming.len() as u32,
                });
                loaded
                    .markers
                    .extend(sync.incoming.into_iter().map(|hash| (hash, Incoming)));
                loaded
                    .markers
                    .extend(sync.outgoing.into_iter().map(|hash| (hash, Outgoing)));
            }
            Err(error) => loaded.warning = Some(error),
        }
    }
    Ok(loaded)
}

fn commit_paths(files: &[FileStatus]) -> Option<Vec<String>> {
    if files.iter().any(|f| f.staged) {
        return None;
    }
    Some(
        files
            .iter()
            .flat_map(|f| std::iter::once(f.path.clone()).chain(f.original_path.clone()))
            .collect(),
    )
}
