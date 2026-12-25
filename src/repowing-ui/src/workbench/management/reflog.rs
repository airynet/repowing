use super::*;
use regex::{Regex, RegexBuilder};

mod view;

const PAGE_SIZE: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Switch,
    Commit,
    Amend,
    Merge,
    Pull,
    Rebase,
    Reset,
    Pick,
    Revert,
    Branch,
    Other,
}

impl Operation {
    const ALL: [Self; 11] = [
        Self::Switch,
        Self::Commit,
        Self::Amend,
        Self::Merge,
        Self::Pull,
        Self::Rebase,
        Self::Reset,
        Self::Pick,
        Self::Revert,
        Self::Branch,
        Self::Other,
    ];

    fn classify(action: &str) -> Self {
        let prefix = action.split_once(':').map_or(action, |(prefix, _)| prefix);
        match prefix.split_ascii_whitespace().next().unwrap_or_default() {
            "checkout" | "switch" => Self::Switch,
            "commit" if prefix == "commit (amend)" => Self::Amend,
            "commit" => Self::Commit,
            "merge" => Self::Merge,
            "pull" => Self::Pull,
            "rebase" => Self::Rebase,
            "reset" => Self::Reset,
            "cherry-pick" => Self::Pick,
            "revert" => Self::Revert,
            "branch" | "Branch" => Self::Branch,
            _ => Self::Other,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Switch => "切换分支",
            Self::Commit => "提交",
            Self::Amend => "修改提交",
            Self::Merge => "合并",
            Self::Pull => "拉取",
            Self::Rebase => "变基",
            Self::Reset => "重置",
            Self::Pick => "挑拣",
            Self::Revert => "还原",
            Self::Branch => "分支操作",
            Self::Other => "其他",
        }
    }

    fn badge(self) -> &'static str {
        match self {
            Self::Switch => "切换",
            Self::Amend => "修改",
            Self::Branch => "分支",
            _ => self.label(),
        }
    }
}

#[derive(Clone, Default)]
pub(in crate::workbench) struct Query {
    pub(in crate::workbench) branch: Option<String>,
    pub(super) search: String,
    operation: Option<Operation>,
    pub(in crate::workbench) offset: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Before,
    After,
}

pub(in crate::workbench) struct Row {
    pub(in crate::workbench) entry: ReflogEntry,
    kind: Operation,
    selector: String,
    before_subject: Option<String>,
}

impl Row {
    fn matches_before(&self, re: &Regex) -> bool {
        self.entry.before.as_ref().is_some_and(|id| re.is_match(id))
            || self.before_subject.as_ref().is_some_and(|s| re.is_match(s))
    }

    fn matches(&self, re: &Regex) -> bool {
        let entry = &self.entry;
        [&entry.hash, &entry.action, &entry.subject, &self.selector]
            .into_iter()
            .any(|s| re.is_match(s))
            || re.is_match(self.kind.label())
            || self.matches_before(re)
    }

    fn hash(&self, side: Side) -> Option<&str> {
        match side {
            Side::Before => self.entry.before.as_deref(),
            Side::After => Some(&self.entry.hash),
        }
    }
}

pub(in crate::workbench) struct Log {
    pub(in crate::workbench) query: Query,
    rows: Vec<Row>,
    matched: Vec<usize>,
    pattern: Option<Regex>,
    // Always index the unfiltered source. Several records may refer to the same commit.
    pub(in crate::workbench) selected_row: Option<usize>,
    side: Option<Side>,
}

impl Log {
    pub(super) fn load(root: &Path, query: Query) -> AppResult<Self> {
        let entries = git::reflog_history(root, query.branch.as_deref())?;
        let source = query.branch.as_deref().unwrap_or("HEAD");
        // Only keep subjects needed by checkouts, keyed by the verified old ID.
        let mut subjects: HashMap<_, _> = entries
            .iter()
            .filter_map(|e| e.before.as_ref().map(|id| (id.clone(), None)))
            .collect();
        for entry in &entries {
            if let Some(subject) = subjects.get_mut(&entry.hash)
                && subject.is_none()
            {
                *subject = Some(entry.subject.clone());
            }
        }
        let rows = entries
            .into_iter()
            .enumerate()
            .map(|(i, entry)| Row {
                kind: Operation::classify(&entry.action),
                selector: format!("{source}@{{{i}}}"),
                before_subject: entry
                    .before
                    .as_ref()
                    .and_then(|hash| subjects.get(hash)?.clone()),
                entry,
            })
            .collect();
        let mut log = Self {
            query,
            rows,
            matched: Vec::new(),
            pattern: None,
            selected_row: None,
            side: None,
        };
        log.filter();
        Ok(log)
    }

    fn filter(&mut self) {
        let text = self.query.search.trim();
        self.pattern = if text.is_empty() {
            None
        } else {
            RegexBuilder::new(&regex::escape(text))
                .case_insensitive(true)
                .build()
                .ok()
        };
        self.matched = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                self.query.operation.is_none_or(|kind| kind == row.kind)
                    && (text.is_empty() || self.pattern.as_ref().is_some_and(|re| row.matches(re)))
            })
            .map(|(i, _)| i)
            .collect();
        self.query.offset = self
            .query
            .offset
            .min(self.matched.len().saturating_sub(1) / PAGE_SIZE * PAGE_SIZE);
        self.clear_selection();
    }

    fn clear_selection(&mut self) {
        self.selected_row = None;
        self.side = None;
    }

    pub(in crate::workbench) fn page(&self) -> &[usize] {
        let offset = self.query.offset;
        &self.matched[offset..(offset + PAGE_SIZE).min(self.matched.len())]
    }

    pub(in crate::workbench) fn at(&self, index: usize) -> &Row {
        &self.rows[index]
    }

    fn selected(&self) -> Option<&Row> {
        self.selected_row.map(|index| self.at(index))
    }
}

impl Workbench {
    pub(in crate::workbench) fn search_reflog(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(Page::Log(log)) = &mut self.management else {
            return;
        };
        if log.query.search == text {
            return;
        }
        log.query.search = text;
        self.refilter_log(cx);
    }

    fn log_operation(&mut self, op: Option<Operation>, cx: &mut Context<Self>) {
        let Some(Page::Log(log)) = &mut self.management else {
            return;
        };
        if log.query.operation == op {
            return;
        }
        log.query.operation = op;
        self.refilter_log(cx);
    }

    fn refilter_log(&mut self, cx: &mut Context<Self>) {
        let Some(Page::Log(log)) = &mut self.management else {
            return;
        };
        log.query.offset = 0;
        log.filter();
        self.reflog_scroll = ScrollHandle::new();
        self.selected = None;
        cx.notify();
    }

    fn turn_log_page(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(Page::Log(log)) = &mut self.management else {
            return;
        };
        if forward {
            if log.query.offset + PAGE_SIZE >= log.matched.len() {
                return;
            }
            log.query.offset += PAGE_SIZE;
        } else {
            log.query.offset = log.query.offset.saturating_sub(PAGE_SIZE);
        }
        log.clear_selection();
        self.reflog_scroll = ScrollHandle::new();
        self.selected = None;
        cx.notify();
    }

    fn select_log_entry(
        &mut self,
        index: usize,
        choice: Option<Side>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Page::Log(log)) = &mut self.management else {
            return;
        };
        if self.busy.is_some() {
            return;
        }
        let Some(position) = log.page().iter().position(|&row| row == index) else {
            return;
        };
        self.reflog_scroll.scroll_to_item(position);
        let switch = log.at(index).entry.switched_branches().is_some();
        if switch && choice.is_none() && log.selected_row == Some(index) {
            return;
        }
        log.selected_row = Some(index);
        log.side = None;
        self.selected = None;
        cx.notify();
        // Explicitly choose one of the two endpoints of a checkout. The new
        // HEAD printed by Git is usually not the branch being recovered.
        let Some(side) = choice.or((!switch).then_some(Side::After)) else {
            return;
        };
        let Some(hash) = log.at(index).hash(side).map(str::to_owned) else {
            return;
        };
        self.load(
            "读取日志对应的提交…",
            w,
            cx,
            move |root| {
                Ok((
                    git::read_commit(root, &hash)?,
                    git::commit_files(root, &hash)?,
                ))
            },
            move |s, (commit, files), w, cx| {
                let Some(Page::Log(log)) = &mut s.management else {
                    return;
                };
                if log.selected_row != Some(index)
                    || log.at(index).hash(side) != Some(commit.hash.as_str())
                {
                    return;
                }
                log.side = Some(side);
                let hidden = s.layout.hide_right;
                s.show_commit(commit, files, w, cx);
                s.layout.hide_right = hidden;
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::Operation;

    #[test]
    fn reflog_filters_classify_git_actions_without_matching_subject_text() {
        for (action, expected) in [
            ("checkout: moving from topic to main", Operation::Switch),
            ("switch: moving from main to topic", Operation::Switch),
            ("commit (initial): merge changes", Operation::Commit),
            ("commit (amend): reset branch", Operation::Amend),
            ("merge topic: Fast-forward", Operation::Merge),
            ("pull --rebase origin main: Fast-forward", Operation::Pull),
            (
                "rebase (finish): returning to refs/heads/main",
                Operation::Rebase,
            ),
            ("reset: moving to HEAD~2", Operation::Reset),
            ("cherry-pick: move", Operation::Pick),
            ("revert: undo", Operation::Revert),
            ("branch: Created from HEAD", Operation::Branch),
            (
                "Branch: renamed refs/heads/a to refs/heads/b",
                Operation::Branch,
            ),
            ("custom: commit", Operation::Other),
        ] {
            assert_eq!(Operation::classify(action), expected, "{action}");
        }
    }
}
