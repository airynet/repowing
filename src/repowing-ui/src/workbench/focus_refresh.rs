use super::*;
use gpui_kit::component::WindowExt;

impl Workbench {
    pub(super) fn check_active_document(&mut self, cx: &mut Context<Self>) {
        self.document_pending = self.tabs.current_id();
        if self.document_pending.is_some() {
            cx.notify();
        }
    }

    pub(super) fn request_focus_refresh(&mut self, cx: &mut Context<Self>) {
        self.focus_pending = self.repo.as_ref().map(|repo| repo.path.clone());
        if self.focus_pending.is_some() {
            cx.notify();
        }
    }

    // Never install an older snapshot over a Git operation or branch change.
    // Coalesce activations and retry after the operation completes.
    pub(super) fn interrupt_focus_refresh(&mut self, cx: &mut Context<Self>) {
        if self.focus_task.take().is_some() {
            self.request_focus_refresh(cx);
        }
    }

    fn can_refresh_in_background(&self, w: &mut Window, cx: &mut App) -> bool {
        self.busy.is_none()
            && self.view_load.is_none()
            && !self.conflict.as_ref().is_some_and(|m| m.composing(cx))
            && !self.refresh_required
            && !self.file_composing(cx)
            && !self.popup.read(cx).is_open()
            && !w.has_active_dialog(cx)
    }

    pub(super) fn resume_focus_refresh(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if (self.focus_pending.is_none() && self.document_pending.is_none())
            || self.focus_task.is_some()
            || !self.can_refresh_in_background(w, cx)
        {
            return;
        }
        let pending = self.focus_pending.take();
        let document = self.document_pending.take();
        let Some(repo) = &self.repo else { return };
        let path = repo.path.clone();
        let full = pending.as_ref() == Some(&path);
        let check = if full || document == self.tabs.current_id() {
            self.tabs.active_check()
        } else {
            None
        };
        if !full && check.is_none() {
            return;
        }
        let mut scope = self.history.revision.clone();
        let follows = scope
            .as_ref()
            .is_some_and(|r| r.strip_prefix("refs/heads/") == Some(&repo.branch));
        let branch = repo.branch.clone();
        let query = self.query.clone();
        let backend = self.backend.clone();
        let target = path.clone();
        let load = cx.background_executor().spawn(async move {
            actions::with_open_repository(&backend, &target, |root| {
                let snapshot = full.then(|| {
                    let repo = git::repository(root)?;
                    if follows && repo.branch != branch {
                        scope = None;
                    }
                    let page = actions::history_for_repo(root, &repo, scope, &query)?;
                    Ok::<_, AppError>((repo, page))
                });
                let change = check.map(|check| check.read(root));
                Ok((snapshot, change))
            })
        });
        self.focus_task = Some(cx.spawn_in(w, async move |this, cx| {
            let result = load.await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.focus_task = None;
                if s.repo.as_ref().is_none_or(|repo| repo.path != path) {
                    return;
                }
                if !s.can_refresh_in_background(w, cx) {
                    s.request_focus_refresh(cx);
                    return;
                }
                match result {
                    Ok((snapshot, change)) => {
                        match snapshot {
                            Some(Ok((repo, page))) => {
                                s.install_repo(repo, true, cx);
                                s.refresh_history_rows(page);
                            }
                            Some(Err(error)) => {
                                s.log(&format!("自动刷新仓库失败 · {}", error.message))
                            }
                            None => {}
                        }
                        match change {
                            Some(Ok(document)) if w.is_window_active() => {
                                s.apply_document_check(document, w, cx);
                            }
                            Some(Err(error)) => {
                                s.log(&format!("检查文件变更失败 · {}", error.message))
                            }
                            _ => {}
                        }
                    }
                    Err(error) => s.log(&format!("自动刷新仓库失败 · {}", error.message)),
                }
                cx.notify();
            });
        }));
    }
}
