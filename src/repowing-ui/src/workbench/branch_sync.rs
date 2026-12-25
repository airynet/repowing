use super::*;
use crate::ui::menu::PopupMenu;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Fetch,
    Pull,
    Push,
}

impl Action {
    fn command(self) -> &'static str {
        match self {
            Self::Fetch => "fetch",
            Self::Pull => "pull",
            Self::Push => "push",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Fetch => "仅获取此分支的上游",
            Self::Pull => "拉取此分支（仅快进）",
            Self::Push => "推送此分支",
        }
    }
}

impl menus::Menu {
    pub(super) fn sync_items(
        &self,
        menu: PopupMenu,
        branch: &Branch,
        busy: bool,
        cx: &App,
    ) -> PopupMenu {
        let Some(view) = self.0.upgrade() else {
            return menu;
        };
        let state = view.read(cx);
        let Some(repo) = &state.repo else { return menu };
        if busy || repo.operation.is_some() || state.refresh_required {
            return menu;
        }
        let remote = state.push_remote(repo);
        let owner = self.clone();
        let items = [Action::Fetch, Action::Pull, Action::Push].map(|action| {
            (
                action,
                Target::for_branch(repo, branch, action, remote).is_some(),
            )
        });
        if !items.iter().any(|(_, enabled)| *enabled) {
            return menu;
        }
        let branch = branch.clone();
        menu.submenu("同步此分支", move |mut menu| {
            for (action, enabled) in items {
                let branch = branch.clone();
                menu = menu.item(
                    owner
                        .action(action.label(), move |s, w, cx| {
                            s.sync_branch(&branch, action, w, cx);
                        })
                        .disabled(!enabled),
                );
            }
            menu
        })
    }
}

#[derive(PartialEq, Eq)]
struct Target {
    tip: String,
    current: bool,
    upstream: String,
    upstream_remote: String,
    source: String,
    remote: Option<Remote>,
}

impl Target {
    fn for_branch(
        repo: &Repository,
        branch: &Branch,
        action: Action,
        push_remote: Option<&str>,
    ) -> Option<Self> {
        if branch.remote
            || repo.operation.is_some()
            || (action == Action::Pull && !branch.current && branch.checked_out)
        {
            return None;
        }
        let remote = if action == Action::Push {
            let name = push_remote?;
            Some(
                repo.remotes
                    .iter()
                    .find(|r| r.name == name && r.push_urls.len() == 1)?
                    .clone(),
            )
        } else if branch.upstream_remote == "."
            && action == Action::Pull
            && branch.upstream_ref.starts_with("refs/heads/")
        {
            None
        } else {
            if !branch.upstream_ref.starts_with("refs/remotes/")
                || !branch.upstream_source.starts_with("refs/heads/")
            {
                return None;
            }
            Some(
                repo.remotes
                    .iter()
                    .find(|r| r.name == branch.upstream_remote && r.fetch_urls.len() == 1)?
                    .clone(),
            )
        };
        Some(Self {
            tip: branch.tip.clone(),
            current: branch.current,
            upstream: branch.upstream_ref.clone(),
            upstream_remote: branch.upstream_remote.clone(),
            source: branch.upstream_source.clone(),
            remote,
        })
    }

    fn detail(&self, name: &str, action: Action) -> String {
        let local = format!("{name} · {}", &self.tip[..10]);
        if let Some(remote) = &self.remote {
            if action == Action::Push {
                let branch = self
                    .source
                    .strip_prefix("refs/heads/")
                    .filter(|_| remote.name == self.upstream_remote)
                    .unwrap_or(name);
                format!("{local} → {}/{branch}\n{}", remote.name, remote.push_url)
            } else {
                let branch = self.source.trim_start_matches("refs/heads/");
                format!("{}/{branch} → {local}\n{}", remote.name, remote.url)
            }
        } else {
            format!(
                "{} → {local}",
                self.upstream.trim_start_matches("refs/heads/")
            )
        }
    }
}

impl Workbench {
    pub(super) fn sync_branch(
        &mut self,
        branch: &Branch,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = &self.repo else { return };
        let Some(expected) = Target::for_branch(repo, branch, action, self.push_remote(repo))
        else {
            return;
        };
        let name = branch.name.clone();
        let detail = expected.detail(&name, action);
        let run = move |s: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
            s.mutate(
                "正在同步所选分支…",
                w,
                cx,
                move |root, task| {
                    let repo = git::repository(root)?;
                    let remote = expected.remote.as_ref().map(|r| r.name.as_str());
                    let current = repo
                        .branches
                        .iter()
                        .find(|b| !b.remote && b.name == name)
                        .and_then(|b| Target::for_branch(&repo, b, action, remote));
                    if current.as_ref() != Some(&expected) {
                        return Err(AppError::new("所选分支或同步目标已变化，请重新确认", name));
                    }
                    git::sync_branch(root, action.command(), remote, &name, task)
                },
                Mutation::BranchSync,
            );
        };
        match action {
            Action::Fetch => run(self, w, cx),
            Action::Pull => self.confirm("仅快进拉取所选分支？", &detail, w, cx, run),
            Action::Push => self.confirm("推送所选分支？", &detail, w, cx, run),
        }
    }
}
