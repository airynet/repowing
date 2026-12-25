use super::*;
use std::{cell::OnceCell, collections::BTreeSet, sync::Arc};

pub(super) struct Comparison {
    pub active: bool,
    pub commits: Arc<git::CommitComparison>,
    pub selected: Option<usize>,
    pub folded: BTreeSet<String>,
    pub rows: OnceCell<changes::CommitRows>,
    pub scroll: UniformListScrollHandle,
}

impl Workbench {
    pub(super) fn active_comparison(&self) -> Option<&Comparison> {
        self.commit_comparison.as_ref().filter(|pair| pair.active)
    }

    pub(super) fn compare_changes(
        &mut self,
        from: String,
        to: String,
        preferred_path: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.load(
            "正在比较提交文件…",
            w,
            cx,
            move |root| {
                let commits = git::compare_commit_changes(root, &from, &to)?;
                let selected = commits
                    .files
                    .iter()
                    .position(|file| {
                        file.path == preferred_path
                            || file.original_path.as_ref() == Some(&preferred_path)
                    })
                    .or_else(|| (!commits.files.is_empty()).then_some(0));
                let diff = selected.map(|i| commits.diff(root, i)).transpose()?;
                Ok((commits, selected, diff))
            },
            |s, (commits, selected, diff), w, cx| {
                s.commit_comparison = Some(Comparison {
                    active: true,
                    commits: Arc::new(commits),
                    selected,
                    folded: Default::default(),
                    rows: Default::default(),
                    scroll: Default::default(),
                });
                s.layout.hide_right = false;
                if let Some(diff) = diff {
                    s.show_compared_file(diff, w, cx);
                }
            },
        );
    }

    pub(super) fn open_compared_file(
        &mut self,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pair) = self.active_comparison() else {
            return;
        };
        let commits = pair.commits.clone();
        self.load(
            "读取文件差异…",
            w,
            cx,
            move |root| commits.diff(root, index),
            move |s, diff, w, cx| {
                if let Some(pair) = &mut s.commit_comparison {
                    pair.selected = Some(index);
                    s.show_compared_file(diff, w, cx);
                }
            },
        );
    }

    fn show_compared_file(&mut self, diff: FileDiff, w: &mut Window, cx: &mut Context<Self>) {
        let Some(pair) = &self.commit_comparison else {
            return;
        };
        let from = pair.commits.base.hash.clone();
        let to = pair.commits.target.hash.clone();
        self.show_revision_diff(diff, from, to, w, cx);
    }

    fn swap_comparison(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(pair) = self.active_comparison() else {
            return;
        };
        let path = pair
            .selected
            .and_then(|index| pair.commits.files.get(index))
            .map(|file| file.original_path.as_ref().unwrap_or(&file.path).clone())
            .unwrap_or_default();
        self.compare_changes(
            pair.commits.target.hash.clone(),
            pair.commits.base.hash.clone(),
            path,
            w,
            cx,
        );
    }

    pub(super) fn comparison_panel(&self, pair: &Comparison, cx: &mut Context<Self>) -> Div {
        let count = pair.commits.files.len();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(self.comparison_summary(&pair.commits.base, true, cx))
            .child(self.comparison_summary(&pair.commits.target, false, cx))
            .child(
                h_flex()
                    .id("comparison-count")
                    .test_support()
                    .flex_none()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .px_3()
                    .h(px(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("更改 ({count})")),
            )
            .child(if count == 0 {
                ui::hint("这两次提交涉及的文件在两个版本中没有差异。", cx).into_any_element()
            } else {
                self.comparison_rows(pair, cx)
            })
            .when(count > 0, |d| d.child(ui::scrollbar(&pair.scroll)))
    }

    fn comparison_summary(
        &self,
        commit: &git::ComparisonCommit,
        base: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let hash = commit.hash.clone();
        let message = commit.message.clone();
        let id = usize::from(!base);
        let person = |name: &str, role: &str, date: &str| {
            h_flex()
                .gap_1()
                .text_size(px(12.))
                .text_color(cx.theme().muted_foreground)
                .child(Icon::new(IconName::User).xsmall())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .child(format!("{name}（{role}）")),
                )
                .child(date.chars().take(10).collect::<String>())
        };
        v_flex()
            .flex_none()
            .gap_1()
            .px_3()
            .py_2()
            .child(
                h_flex()
                    .h(px(24.))
                    .gap_1()
                    .child(if base { "基项" } else { "比较" })
                    .child(
                        ui::button(("comparison-hash", id))
                            .link()
                            .xsmall()
                            .label(hash[..8].to_owned())
                            .tooltip(format!("复制完整提交编号 · {hash}"))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(hash.clone()));
                                s.notice(Notice::Success, "已复制完整提交编号");
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .when(base, |row| {
                        row.child(
                            ui::button("swap-comparison")
                                .link()
                                .xsmall()
                                .label("切换提交")
                                .tooltip("互换基项与比较提交")
                                .disabled(self.busy.is_some())
                                .on_click(cx.listener(|s, _, w, cx| s.swap_comparison(w, cx))),
                        )
                    }),
            )
            .child(
                div()
                    .id(("comparison-message", id))
                    .test_support()
                    .text_size(px(13.))
                    .line_clamp(2)
                    .child(message.clone())
                    .tooltip(move |w, cx| Tooltip::new(message.clone()).build(w, cx)),
            )
            .child(person(&commit.author, "作者", &commit.authored))
            .child(person(&commit.committer, "提交者", &commit.committed))
    }
}
