use super::*;
use crate::ui::menu::DropdownMenu;
use std::path::Path;

pub(super) mod blame;
mod local;
pub(super) mod reflog;
mod remote_branches;
mod remotes;
mod tags;
mod worktrees;

pub(super) enum Request {
    Remotes,
    Branches,
    Tags,
    Trees,
    Log(reflog::Query),
}

pub(super) enum Page {
    Remotes(Vec<Remote>),
    RemoteBranches(Remote, Vec<RemoteBranch>),
    Branches {
        merged: HashMap<String, String>,
        selected: std::collections::BTreeSet<String>,
    },
    Organize(rebase::Plan),
    Tags(Vec<GitTag>),
    Trees(Vec<WorktreeInfo>),
    Log(Box<reflog::Log>),
}

impl Request {
    pub(super) fn load(self, root: &Path) -> AppResult<Page> {
        Ok(match self {
            Self::Remotes => Page::Remotes(git::remotes(root)?),
            Self::Branches => Page::Branches {
                merged: git::merged_branches(root)?,
                selected: Default::default(),
            },
            Self::Tags => Page::Tags(git::list_tags(root)?),
            Self::Trees => Page::Trees(git::worktrees(root)?),
            Self::Log(query) => Page::Log(Box::new(reflog::Log::load(root, query)?)),
        })
    }
}

impl Page {
    pub(super) fn request(&self) -> Option<Request> {
        Some(match self {
            // Never silently replace an edited plan with one for a different HEAD.
            Self::Organize(_) => return None,
            Self::Remotes(_) | Self::RemoteBranches(..) => Request::Remotes,
            Self::Branches { .. } => Request::Branches,
            Self::Tags(_) => Request::Tags,
            Self::Trees(_) => Request::Trees,
            Self::Log(log) => Request::Log(log.query.clone()),
        })
    }
}

impl Workbench {
    pub(super) fn manage(&mut self, request: Request, w: &mut Window, cx: &mut Context<Self>) {
        self.load(
            "正在读取仓库信息…",
            w,
            cx,
            move |root| request.load(root),
            |s, page, w, cx| {
                if matches!(page, Page::Branches { .. }) {
                    s.local_filter
                        .update(cx, |input, cx| input.set_value("", w, cx));
                }
                if let Page::Log(log) = &page {
                    s.reflog_scroll = ScrollHandle::new();
                    s.reflog_filter.update(cx, |input, cx| {
                        input.set_value(log.query.search.clone(), w, cx)
                    });
                }
                s.show_history_tab();
                s.selected = None;
                s.selection = history::Selection::default();
                s.management = Some(page);
            },
        )
    }

    pub(super) fn install_management(&mut self, page: Option<AppResult<Page>>) {
        match page {
            Some(Ok(page)) => self.management = Some(page),
            Some(Err(error)) => self.error(error),
            None => {}
        }
    }

    fn run_management(&mut self, operation: GitOperation, w: &mut Window, cx: &mut Context<Self>) {
        self.mutate(
            "正在更新仓库…",
            w,
            cx,
            move |root, _| git::execute_operation(root, operation),
            Mutation::Local,
        )
    }

    pub(super) fn management_panel(
        &self,
        page: &Page,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, body) = match page {
            Page::Remotes(remotes) => ("远程库管理", self.remote_list(remotes, w, cx)),
            Page::RemoteBranches(remote, heads) => {
                ("远程分支", self.remote_branch_list(remote, heads, w, cx))
            }
            Page::Organize(plan) => ("整理提交", self.plan_panel(plan, w, cx)),
            Page::Branches { merged, selected } => {
                ("本地分支管理", self.local_branches(merged, selected, w, cx))
            }
            Page::Tags(tags) => ("本地标签", self.tag_list(tags, w, cx)),
            Page::Trees(trees) => ("工作树管理", self.worktree_list(trees, w, cx)),
            Page::Log(log) => ("Reflog 恢复", self.log_list(log, cx)),
        };
        let remote_page = matches!(page, Page::RemoteBranches(..));
        v_flex()
            .size_full()
            .child(
                self.center_header(cx)
                    .id("management-header")
                    .test_support()
                    .child(
                        tool(
                            "leave-management",
                            IconName::ArrowLeft,
                            if remote_page {
                                "返回远程库"
                            } else {
                                "返回提交历史"
                            },
                        )
                        .disabled(self.busy.is_some())
                        .on_click(cx.listener(move |s, _, w, cx| {
                            if remote_page {
                                s.manage(Request::Remotes, w, cx);
                                return;
                            }
                            s.view_load = None;
                            s.management = None;
                            s.selected = None;
                            cx.notify();
                        })),
                    )
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                    .child(div().flex_1())
                    .when_some(
                        match page {
                            Page::Log(log) => Some(log),
                            _ => None,
                        },
                        |row, log| row.child(self.log_pager(log, cx)),
                    )
                    .when(!matches!(page, Page::Organize(_)), |row| {
                        row.child(
                            tool(
                                "reload-management",
                                IconName::RefreshCw,
                                if remote_page {
                                    "重新查询远程分支"
                                } else {
                                    "刷新仓库和列表"
                                },
                            )
                            .disabled(self.busy.is_some())
                            .on_click(cx.listener(|s, _, w, cx| {
                                if let Some(Page::RemoteBranches(remote, _)) = &s.management {
                                    s.query_remote_branches(remote.clone(), w, cx);
                                } else {
                                    s.refresh(w, cx);
                                }
                            })),
                        )
                    }),
            )
            .child(body)
            .into_any_element()
    }
}
