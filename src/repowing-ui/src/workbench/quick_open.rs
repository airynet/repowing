use super::*;
use gpui_kit::component::WindowExt;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

struct Choice {
    label: String,
    key: String,
}

impl Choice {
    fn new(label: String) -> Self {
        Self {
            key: label.to_lowercase(),
            label,
        }
    }
}

// Prefer a contiguous substring, then match characters in order. Keep equal
// scores in their original order so the selection doesn't jump while typing.
fn score(text: &str, query: &str) -> Option<(bool, usize)> {
    if let Some(at) = text.find(query) {
        return Some((false, at));
    }
    let mut offset = 0;
    for ch in query.chars() {
        offset += text[offset..].find(ch)? + ch.len_utf8();
    }
    Some((true, offset))
}

fn rank(choices: &[Choice], query: &str) -> Vec<usize> {
    if query.is_empty() {
        return (0..choices.len().min(100)).collect();
    }
    let mut hits: Vec<_> = choices
        .iter()
        .enumerate()
        .filter_map(|(i, c)| score(&c.key, query).map(|value| (value, i)))
        .collect();
    if hits.len() > 100 {
        hits.select_nth_unstable(100);
        hits.truncate(100);
    }
    hits.sort_unstable();
    hits.into_iter().map(|(_, i)| i).collect()
}

struct Picker {
    owner: WeakEntity<Workbench>,
    repo: String,
    input: Entity<InputState>,
    choices: Arc<Vec<Choice>>,
    results: Vec<usize>,
    cursor: usize,
    scroll: ScrollHandle,
    pending: Option<Task<()>>,
    cancel: Arc<AtomicBool>,
    notice: Option<String>,
}

impl Drop for Picker {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Workbench {
    fn can_pick(&self, w: &mut Window, cx: &mut App) -> bool {
        self.busy.is_none()
            && !self.conflict.as_ref().is_some_and(|m| m.composing(cx))
            && !self.refresh_required
            && !w.has_active_dialog(cx)
            && !w.has_active_prompt()
    }

    pub(super) fn quick_open(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_pick(w, cx) {
            return;
        }
        let Some(repo) = self.repo.as_ref().map(|r| r.path.clone()) else {
            return;
        };
        self.interrupt_focus_refresh(cx);
        self.view_load = None;
        let owner = cx.weak_entity();
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("文件名或路径"));
        let panel = cx.new(|cx| {
            cx.subscribe(&input, |s: &mut Picker, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    s.filter(cx);
                }
            })
            .detach();
            let mut panel = Picker {
                owner,
                repo,
                input: input.clone(),
                choices: Arc::new(vec![]),
                results: vec![],
                cursor: 0,
                scroll: ScrollHandle::new(),
                pending: None,
                cancel: Arc::new(AtomicBool::new(false)),
                notice: None,
            };
            panel.scan(self.backend.clone(), cx);
            panel
        });
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let picker = panel.clone();
            dialog
                .title("快速打开文件")
                .width(px(620.))
                .child(panel.clone())
                .on_ok(move |_, w, cx| {
                    picker.update(cx, |s, cx| s.select(s.cursor, w, cx));
                    false
                })
        });
        w.defer(cx, move |w, cx| input.update(cx, |i, cx| i.focus(w, cx)));
    }
}

impl Picker {
    fn scan(&mut self, backend: BackendState, cx: &mut Context<Self>) {
        let path = self.repo.clone();
        self.notice = Some("正在读取目录…".into());
        let cancelled = self.cancel.clone();
        let worker = cx.background_executor().spawn(async move {
            actions::with_open_repository(&backend, &path, |root| {
                let result = git::search_directory_cancellable(
                    root,
                    &DirectorySearch {
                        query: String::new(),
                        include_ignored: false,
                        search_content: false,
                        regex: false,
                    },
                    || cancelled.load(Ordering::Relaxed),
                )?;
                let choices = result
                    .entries
                    .into_iter()
                    .filter(|e| !e.directory && e.read_error.is_none())
                    .map(|e| Choice::new(e.path))
                    .collect();
                Ok((choices, result.incomplete))
            })
        });
        cx.spawn(async move |this, cx| {
            let result = worker.await;
            let _ = this.update(cx, |s, cx| match result {
                Ok((choices, incomplete)) => {
                    s.choices = Arc::new(choices);
                    s.notice = incomplete.then(|| "部分目录无法读取".into());
                    s.filter(cx);
                }
                Err(error) => {
                    s.notice = Some(error.message);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        self.pending = None;
        self.cursor = 0;
        self.scroll.scroll_to_item(0);
        let key = self
            .input
            .read(cx)
            .value()
            .trim()
            .to_lowercase()
            .replace('\\', "/");
        if key.is_empty() || self.choices.len() < 1000 {
            self.results = rank(&self.choices, &key);
        } else {
            // Dropping the previous task prevents a slower search from
            // installing stale rows or accepting Enter for a different file.
            self.results.clear();
            let choices = self.choices.clone();
            self.pending = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(65))
                    .await;
                let results = cx
                    .background_executor()
                    .spawn(async move { rank(&choices, &key) })
                    .await;
                let _ = this.update(cx, |s, cx| {
                    s.results = results;
                    s.pending = None;
                    cx.notify();
                });
            }));
        }
        cx.notify();
    }

    fn select(&mut self, row: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(&index) = self.results.get(row) else {
            return;
        };
        if self.input.read(cx).is_composing() {
            return;
        }
        let path = self.choices[index].label.clone();
        let owner = self.owner.clone();
        let repo = self.repo.clone();
        self.cancel.store(true, Ordering::Relaxed);
        w.close_dialog(cx);
        w.defer(cx, move |w, cx| {
            let _ = owner.update(cx, |s, cx| {
                if s.repo.as_ref().is_some_and(|r| r.path == repo) && s.can_pick(w, cx) {
                    s.open_entry(path, w, cx);
                }
            });
        });
    }

    fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if event.prefer_character_input
            || event.keystroke.modifiers != Modifiers::default()
            || self.input.read(cx).is_composing()
        {
            return;
        }
        let count = self.results.len();
        match event.keystroke.key.as_str() {
            "enter" if !event.is_held => self.select(self.cursor, w, cx),
            "down" if count > 0 => self.cursor = (self.cursor + 1) % count,
            "up" if count > 0 => self.cursor = (self.cursor + count - 1) % count,
            _ => return,
        }
        cx.stop_propagation();
        self.scroll.scroll_to_item(self.cursor);
        cx.notify();
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let notice = if self.pending.is_some() {
            Some("正在筛选…")
        } else {
            self.notice
                .as_deref()
                .or_else(|| self.results.is_empty().then_some("没有匹配结果"))
        };
        v_flex()
            .gap_2()
            .w_full()
            .capture_key_down(cx.listener(Self::key))
            .child(
                ui::search(&self.input)
                    .id("picker-input")
                    .aria_label("筛选结果"),
            )
            .child(
                v_flex()
                    .id("picker-results")
                    .w_full()
                    .max_h(px(294.))
                    .track_scroll(&self.scroll)
                    .overflow_y_scroll()
                    .children(self.results.iter().enumerate().map(|(row, &index)| {
                        let choice = &self.choices[index];
                        panels::item(("picker-row", row), row == self.cursor, cx)
                            .test_support()
                            .text_sm()
                            .child(Icon::new(IconName::File).small())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(choice.label.clone()),
                            )
                            .on_click(cx.listener(move |s, _, w, cx| s.select(row, w, cx)))
                    })),
            )
            .child(ui::scrollbar(&self.scroll))
            .when_some(notice, |d, notice| {
                d.child(
                    ui::hint(notice.to_owned(), cx)
                        .id("picker-notice")
                        .test_support(),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Choice, rank};
    #[test]
    fn ranks_substrings_before_subsequences_with_stable_ties() {
        let mut choices = ["子目录/测试.md", "测试.md", "测量/试题", "子目录/测试.rs"]
            .into_iter()
            .map(|s| Choice::new(s.into()))
            .collect::<Vec<_>>();
        assert_eq!(rank(&choices, "测试"), [1, 0, 3, 2]);
        choices.extend((0..5000).map(|i| Choice::new(format!("文档-{i}"))));
        assert_eq!(rank(&choices, "文档"), (4..104).collect::<Vec<_>>());
        assert_eq!(rank(&choices, "").len(), 100);
    }
}
