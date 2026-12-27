use super::*;

pub(in crate::workbench) struct Blame {
    pub(in crate::workbench) lines: Vec<LineAttribution>,
    pub(in crate::workbench) filter: Entity<InputState>,
    matches: Vec<usize>,
    // Document loads cross the worker boundary. Keep the scroll handle on the UI thread.
    scroll: Entity<UniformListScrollHandle>,
}

impl Blame {
    pub(in crate::workbench) fn new(
        lines: Vec<LineAttribution>,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) -> Self {
        let filter = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("搜索内容、作者、提交")
                .clean_on_escape()
        });
        cx.subscribe(&filter, |s, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                s.tabs.filter_blame(input, cx);
                cx.notify();
            }
        })
        .detach();
        Self {
            matches: (0..lines.len()).collect(),
            scroll: cx.new(|_| UniformListScrollHandle::new()),
            lines,
            filter,
        }
    }

    pub(in crate::workbench) fn filter_lines(&mut self, cx: &App) {
        let query = self.filter.read(cx).value().trim().to_lowercase();
        self.matches = self
            .lines
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                (query.is_empty()
                    || [
                        &entry.content,
                        &entry.author,
                        &entry.email,
                        &entry.summary,
                        &entry.hash,
                    ]
                    .iter()
                    .any(|text| text.to_lowercase().contains(&query)))
                .then_some(index)
            })
            .collect();
    }

    pub(in crate::workbench) fn search(&mut self, cx: &App) {
        self.scroll
            .read(cx)
            .scroll_to_item_strict(0, ScrollStrategy::Top);
        self.filter_lines(cx);
    }
}

impl Workbench {
    pub(in crate::workbench) fn show_blame(
        &mut self,
        file: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.unsaved().contains(&file) {
            self.tabs.activate(&file);
            self.error(AppError::new("请先保存文件，再查看磁盘版本的批注", file));
            cx.notify();
            return;
        }
        let path = file.clone();
        self.load(
            "正在读取文件批注…",
            w,
            cx,
            move |root| {
                let data = git::read_worktree_file(root, &file)?;
                if data.binary || data.truncated {
                    return Err(AppError::new("批注仅支持 1 MiB 以内的 UTF-8 文本", file));
                }
                git::line_annotations(root, &file, &data.content)
            },
            move |s, lines, w, cx| {
                s.management = None;
                s.selected = None;
                s.selection = history::Selection::default();
                s.tabs.show_annotations(path, lines, w, cx);
            },
        );
    }

    pub(in crate::workbench) fn blame_panel(
        &self,
        path: &str,
        blame: &Blame,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let file = path.to_owned();
        let count = blame.matches.len();
        let list = uniform_list(
            ("blame", blame.filter.entity_id()),
            count,
            cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                let Some(blame) = s.tabs.blame() else {
                    return Vec::new();
                };
                range
                    .filter_map(|i| {
                        let index = *blame.matches.get(i)?;
                        Some(s.blame_row(index, &blame.lines[index], cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(blame.scroll.read(cx))
        .w_full()
        .flex_1()
        .min_h_0();
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(path.to_owned()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(ui::search(&blame.filter).id("blame-filter").small()),
                    )
                    .child(format!("{count} / {} 行", blame.lines.len()))
                    .child(
                        ui::button("open-blame-file")
                            .small()
                            .label("打开文件")
                            .disabled(self.busy.is_some())
                            .on_click(
                                cx.listener(move |s, _, w, cx| s.open_file(file.clone(), w, cx)),
                            ),
                    ),
            )
            .when(count == 0, |d| {
                d.child(div().p_3().child(if blame.lines.is_empty() {
                    "文件为空或还没有提交记录。"
                } else {
                    "没有匹配的行。"
                }))
            })
            .child(list)
            .child(ui::scrollbar(blame.scroll.read(cx)))
            .into_any_element()
    }

    fn blame_row(
        &self,
        index: usize,
        line: &LineAttribution,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let local = line.hash.bytes().all(|byte| byte == b'0');
        let hash = line.hash.clone();
        let busy = self.busy.is_some();
        let active = self
            .selected
            .as_ref()
            .is_some_and(|detail| detail.commit.hash == hash);
        let tip = if local {
            "本地修改，尚未提交".to_owned()
        } else {
            format!("{} · {}", line.author, line.summary)
        };
        ui::row(h_flex().id(("blame-row", index)), active, cx)
            .w_full()
            .h(px(30.))
            .pl_2()
            .pr(ui::PADDING)
            .gap_2()
            .child(
                ui::button(("blame-commit", index))
                    .xsmall()
                    .ghost()
                    .w(px(74.))
                    .label(if local {
                        "未提交".to_owned()
                    } else {
                        hash.chars().take(8).collect::<String>()
                    })
                    .tooltip(tip)
                    .disabled(busy || local)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        let hash = hash.clone();
                        s.load(
                            "正在读取提交详情…",
                            w,
                            cx,
                            move |root| {
                                Ok((
                                    git::read_commit(root, &hash)?,
                                    git::commit_files(root, &hash)?,
                                ))
                            },
                            |s, (commit, files), w, cx| s.show_commit(commit, files, w, cx),
                        );
                    })),
            )
            .child(
                div()
                    .w(px(90.))
                    .text_ellipsis()
                    .text_color(cx.theme().muted_foreground)
                    .child(if local {
                        "本地".into()
                    } else {
                        line.author.clone()
                    }),
            )
            .child(
                div()
                    .w(px(38.))
                    .font_family(crate::theme::MONO_FONT)
                    .text_color(cx.theme().muted_foreground)
                    .child(line.line.to_string()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_ellipsis()
                    .font_family(crate::theme::MONO_FONT)
                    .child(line.content.clone()),
            )
            .into_any_element()
    }
}
