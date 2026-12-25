use super::*;

pub(in crate::workbench) fn counts(added: usize, removed: usize, cx: &App) -> Div {
    h_flex()
        .flex_none()
        .gap_1()
        .text_size(px(12.))
        .whitespace_nowrap()
        .child(
            div()
                .text_color(cx.theme().success)
                .child(format!("+{added}")),
        )
        .child(
            div()
                .text_color(cx.theme().danger)
                .child(format!("-{removed}")),
        )
}

impl Workbench {
    fn toggle_diff_mode(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.prefs.unified = !self.prefs.unified;
        for r in self.tabs.reviews_mut() {
            if !self.prefs.unified {
                r.restore_full(cx);
                r.prepare_split(w, cx);
            }
            if let Some(display) = &r.display {
                display
                    .state
                    .update(cx, |view, cx| view.set_mode(mode(self.prefs.unified), cx));
                if display.snapshot.is_some()
                    && let Some(change) = r.changes.get(r.current)
                {
                    display.reveal(change.first_line(), cx);
                }
            }
        }
        if let Some(find) = self.tabs.review().and_then(|r| r.find.as_ref()) {
            find.update(cx, |find, cx| find.reveal(cx));
        }
        self.sync_compare_layout(w, cx);
        self.persist(cx);
    }

    pub(super) fn review_header(
        &self,
        review: &Review,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let live = self.tabs.live(cx);
        let files = review
            .display
            .as_ref()
            .map(|v| v.state.read(cx).files())
            .unwrap_or_default();
        let multiple = files.len() > 1;
        let (added, removed, current, total) = if let Some(pair) = &live {
            pair.read(cx).summary()
        } else {
            (
                files.iter().map(DiffFile::additions).sum(),
                files.iter().map(DiffFile::deletions).sum(),
                review.current,
                review.changes.len(),
            )
        };
        let unified = self.prefs.unified;
        let path = review.data.path.clone();
        let title = if multiple {
            format!("{} 个文件", files.len())
        } else {
            path.clone()
        };
        h_flex()
            .w_full()
            .flex_none()
            .px_2()
            .h(px(36.))
            .gap_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .id("diff-title")
                    .test_support()
                    .min_w_0()
                    .gap_1()
                    .cursor_pointer()
                    .child(
                        Icon::new(if review.collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .small(),
                    )
                    .child(div().min_w_0().text_ellipsis().child(title))
                    .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx))
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(r) = s.tabs.review_mut() {
                            r.collapsed = !r.collapsed;
                        }
                        cx.notify();
                    })),
            )
            .when(!files.is_empty() || live.is_some(), |row| {
                row.child(counts(added, removed, cx))
            })
            .child(div().flex_1())
            .when(review.data.truncated, |d| d.child("仅显示部分差异"))
            .when(review.source.mutable(), |d| {
                d.children(self.external_editor_button(&review.data.path, self.busy.is_some(), cx))
            })
            .when(
                unified && (review.display.is_some() || live.is_some()),
                |d| {
                    let wrap = !self.prefs.disable_unified_wrap;
                    let ignoring = self.ignoring_whitespace(review, cx);
                    d.child(
                        tool(
                            "diff-whitespace",
                            IconName::Pilcrow,
                            if ignoring {
                                "显示所有空白改动"
                            } else {
                                "忽略空白差异"
                            },
                        )
                        .when(ignoring, |b| b.bg(cx.theme().accent))
                        .on_click(cx.listener(|s, _, w, cx| s.toggle_whitespace(w, cx))),
                    )
                    .child(
                        tool(
                            "diff-wrap",
                            IconName::TextWrap,
                            if wrap {
                                "关闭自动换行"
                            } else {
                                "开启自动换行"
                            },
                        )
                        .when(wrap, |b| b.bg(cx.theme().accent))
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.prefs.disable_unified_wrap = !s.prefs.disable_unified_wrap;
                            s.sync_compare_layout(w, cx);
                            s.persist(cx);
                        })),
                    )
                },
            )
            .when(total > 0, |row| {
                row.child(div().flex_none().whitespace_nowrap().child(format!(
                    "{} / {}",
                    current + 1,
                    total
                )))
                .child(
                    tool(
                        "prev",
                        IconName::ArrowUp,
                        self.prefs
                            .shortcuts
                            .hint(Shortcut::PreviousDiff, "上一处差异"),
                    )
                    .on_click(cx.listener(|s, _, _, cx| s.jump(false, cx))),
                )
                .child(
                    tool(
                        "next",
                        IconName::ArrowDown,
                        self.prefs.shortcuts.hint(Shortcut::NextDiff, "下一处差异"),
                    )
                    .on_click(cx.listener(|s, _, _, cx| s.jump(true, cx))),
                )
            })
            .child(
                ui::button("mode")
                    .ghost()
                    .small()
                    .label(if unified { "并排" } else { "统一" })
                    .on_click(cx.listener(|s, _, w, cx| s.toggle_diff_mode(w, cx))),
            )
    }
}

pub(in crate::workbench) fn block_buttons(
    owner: WeakEntity<Workbench>,
    staged: bool,
    block: files::Block,
    top: Pixels,
) -> impl IntoElement {
    let mut row = h_flex()
        .id("block-actions")
        .test_support()
        .absolute()
        .right(ui::PADDING)
        .top(top.max(px(0.)))
        .gap(ui::GAP)
        .on_mouse_move(|_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
    for discard in [false, true] {
        if staged && discard {
            continue;
        }
        let (id, label) = if discard {
            ("discard-hunk", "撤销")
        } else if staged {
            ("hunk", "取消暂存")
        } else {
            ("hunk", "暂存")
        };
        let owner = owner.clone();
        let block = block.clone();
        row = row.child(
            ui::button(id)
                .xsmall()
                .label(label)
                .tooltip(format!("{label}此变更块"))
                .px(ui::SPACE)
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    let _ = owner.update(cx, |s, cx| s.apply_block(block.clone(), discard, w, cx));
                }),
        );
    }
    row
}

impl Workbench {
    fn apply_block(
        &mut self,
        block: files::Block,
        discard: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some()
            || self.tabs.draft_elsewhere()
            || self.file_composing(cx)
            || self.refresh_required
        {
            return;
        }
        let Some(review) = self.tabs.review() else {
            return;
        };
        let Source::Changes(staged, None) = review.source else {
            return;
        };
        let draft = self.tabs.draft_save(cx);
        if review.filtering.is_some() || staged && (discard || draft.is_some()) {
            return;
        }
        let path = review.data.path.clone();
        let expected = review.data.content.clone();
        let action = if discard {
            git::HunkAction::Discard
        } else if staged {
            git::HunkAction::Unstage
        } else {
            git::HunkAction::Stage
        };
        let line = if block[1].is_empty() {
            block[0].start
        } else {
            block[1].start
        } + 1;
        let detail = format!("{path} · 第 {line} 行所在变更块\n保留其他变更块和暂存版本。");
        if discard && draft.is_some() {
            if let Some(pair) = self.tabs.live(cx) {
                self.confirm_as(
                    ButtonVariant::Danger,
                    "撤销草稿中的此变更块？",
                    &detail,
                    w,
                    cx,
                    move |_, w, cx| {
                        pair.update(cx, |p, cx| p.undo_block(&block, w, cx));
                    },
                );
            }
            return;
        }
        let run = move |s: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
            let file = path.clone();
            s.read(
                "正在处理变更块…",
                w,
                cx,
                move |root| {
                    let saved = if let Some((original, text, baseline)) = draft {
                        if git::diff(root, &file, false, None)?.content != expected {
                            return Err(AppError::new("差异已变化，请先刷新", &file));
                        }
                        git::save_worktree_file(root, &file, &original, &text)?;
                        Some((text, baseline))
                    } else {
                        None
                    };
                    // Editing can split/merge blocks. Match both ranges against the
                    // newly saved Git patch, never reuse a display or hover ordinal.
                    let result = (|| {
                        let diff = git::diff(root, &file, staged, None)?;
                        if let Some((text, baseline)) = &saved {
                            if !files::matches_saved_patch(&diff.content, text, baseline) {
                                return Err(AppError::new(
                                    "文件已保存，但差异已变化，未暂存。请刷新后重试",
                                    &file,
                                ));
                            }
                        } else if diff.content != expected {
                            return Err(AppError::new("差异已变化，请重新打开差异", &file));
                        }
                        let index = diff
                            .patch
                            .as_deref()
                            .and_then(|patch| positions(&file, patch))
                            .and_then(|hunks| {
                                hunks.into_iter().find(|h| h.block() == block)?.operation
                            })
                            .ok_or_else(|| AppError::new("变更块已变化，请刷新后重试", &file))?;
                        git::apply_diff_hunk(root, &file, &diff.content, index, action)
                    })();
                    Ok((saved, result, git::changed_files(root)))
                },
                move |s, (saved, result, files), w, cx| {
                    if let Some((saved, _)) = saved {
                        s.tabs.mark_saved(saved, cx);
                    }
                    s.tabs.invalidate();
                    s.reset_changes();
                    match files {
                        Ok(files) => {
                            if let Some(repo) = &mut s.repo {
                                repo.files = files;
                            }
                            s.reload_directory(cx);
                        }
                        Err(err) => {
                            s.refresh_required = true;
                            s.error(err);
                            return;
                        }
                    }
                    match result {
                        Ok(action) => {
                            s.log(&action.message);
                            s.toasts.show(Notice::Success, &action.message);
                            s.diff(path, Source::Changes(staged, None), w, cx);
                        }
                        Err(error) => s.error(error),
                    }
                },
            );
        };
        if discard {
            self.confirm_as(ButtonVariant::Danger, "撤销此变更块？", &detail, w, cx, run);
        } else {
            run(self, w, cx);
        }
    }
}
