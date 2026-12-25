use super::*;
use gpui_kit::{
    base::ElementExt as _,
    component::{input::GutterStyle, scroll::ScrollableElement},
};
use std::{cell::Cell, rc::Rc};

pub(in crate::workbench) fn gutter() -> GutterStyle {
    // Suppress just the active number. Keep the editor's own digit metrics,
    // folding column, selection and line backgrounds.
    GutterStyle::default().with_active_line_number_color(transparent_black())
}

pub(in crate::workbench) fn editor_marker(
    owner: WeakEntity<Workbench>,
    editor: &Entity<EditorState>,
    split: bool,
) -> impl IntoElement {
    let editor = editor.clone();
    canvas(
        move |_, w, cx| {
            let state = editor.read(cx);
            if split && !state.has_selection_focus(w, cx) {
                return None;
            }
            let row = state.text().offset_to_point(state.cursor()).row;
            if !state.is_editable() && state.text().line_start_offset(row) == state.text().len() {
                return None;
            }
            // Read the current frame's layout, after the editor has applied
            // folds, comparison spacers, scroll adjustments and font changes.
            let bounds = state.row_bounds(row)?;
            let height = state.line_height()?;
            let width = (state.line_number_width() - px(6.)).min(height * 1.4);
            if width <= px(0.) {
                return None;
            }
            let mut icon = marker(owner, Target::Editor(editor, row + 1), cx)
                .w(width)
                .h(height)
                .into_any_element();
            icon.prepaint_as_root(bounds.origin, size(width, height).into(), w, cx);
            Some(icon)
        },
        |_, icon, w, cx| {
            if let Some(mut icon) = icon {
                icon.paint(w, cx);
            }
        },
    )
    .absolute()
    .inset_0()
}

pub(in crate::workbench) fn marker(
    owner: WeakEntity<Workbench>,
    target: Target,
    cx: &App,
) -> impl IntoElement + Styled + use<> {
    let anchor = Rc::new(Cell::new(Bounds::default()));
    let measured = anchor.clone();
    let hover_anchor = anchor.clone();
    let hover_owner = owner.clone();
    let hover_target = target.clone();
    let link = cx.theme().link;
    let line = target.line();
    let expanded = owner.upgrade().is_some_and(|s| {
        s.read(cx)
            .line_history
            .popup
            .as_ref()
            .is_some_and(|p| p.target == target && p.mode != Mode::Waiting)
    });
    h_flex()
        .id(("line-history", line))
        .test_support()
        .role(Role::Button)
        .aria_label(format!("第 {line} 行提交历史"))
        .justify_center()
        .cursor_pointer()
        .occlude()
        .text_color(if expanded {
            link
        } else {
            cx.theme().muted_foreground.opacity(0.75)
        })
        .hover(move |d| d.text_color(link))
        .on_prepaint(move |b, _, _| measured.set(b))
        .on_mouse_down(MouseButton::Left, |_, w, cx| {
            w.prevent_default();
            cx.stop_propagation();
        })
        .on_hover(move |over, w, cx| {
            let _ = hover_owner.update(cx, |s, cx| {
                if *over {
                    s.enter_line_history(hover_target.clone(), hover_anchor.get(), false, cx);
                } else {
                    s.leave_line_history(w, cx);
                }
            });
        })
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            let _ = owner.update(cx, |s, cx| {
                s.enter_line_history(target.clone(), anchor.get(), true, cx)
            });
        })
        .child(Icon::new(IconName::Info).size(px(16.)))
}

fn snippet(index: usize, patch: &str, cx: &App) -> impl IntoElement + use<> {
    let mut lines = v_flex()
        .flex_none()
        .p_2()
        .rounded(ui::RADIUS)
        .w_full()
        .min_w_0()
        .max_h(px(150.))
        .whitespace_nowrap()
        .bg(cx.theme().background)
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(cx.theme().mono_font_size);
    // Only inspect the patch body. A real removed source line may itself
    // start with "--" (similarly "++" for additions).
    for line in patch
        .lines()
        .skip_while(|l| !l.starts_with("@@ "))
        .filter(|l| l.starts_with(['+', '-']))
        .take(8)
    {
        let color = if line.starts_with('+') {
            cx.theme().success
        } else {
            cx.theme().danger
        };
        lines = lines.child(div().flex_none().text_color(color).child(line.to_owned()));
    }
    lines
        .id(("line-patch", index))
        .test_support()
        .overflow_scroll()
}

fn entry(index: usize, item: &LineHistoryEntry, full: bool, cx: &mut Context<Workbench>) -> Div {
    let commit = &item.commit;
    let date = commit
        .date
        .get(..16)
        .unwrap_or(&commit.date)
        .replace('T', " ");
    let hash = commit.hash.chars().take(8).collect::<String>();
    v_flex()
        .flex_none()
        .min_w_0()
        .whitespace_normal()
        .gap_1()
        .py_2()
        .border_t_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_ellipsis()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(commit.author.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(cx.theme().muted_foreground)
                        .child(date),
                )
                .child(
                    ui::button(("line-hash", index))
                        .ghost()
                        .xsmall()
                        .label(hash)
                        .tooltip("打开提交详情与该行差异")
                        .on_click(cx.listener(move |s, _, w, cx| s.open_line_change(index, w, cx))),
                ),
        )
        .child(
            div()
                .text_color(cx.theme().muted_foreground)
                .child(commit.email.clone()),
        )
        .child(div().py_1().child(item.message.clone()))
        .when(full, |d| d.child(snippet(index, &item.patch, cx)))
        .child(
            h_flex().child(
                ui::button(("line-change", index))
                    .ghost()
                    .small()
                    .label("查看此次变更")
                    .on_click(cx.listener(move |s, _, w, cx| s.open_line_change(index, w, cx))),
            ),
        )
}

impl Workbench {
    pub(in crate::workbench) fn line_history_panel(
        &self,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let popup = self
            .line_history
            .popup
            .as_ref()
            .filter(|p| p.mode != Mode::Waiting)?;
        let anchor = popup.anchor;
        let full = popup.mode == Mode::History;
        let line = popup.target.line();
        let title = format!(
            "第 {line} 行 · {}",
            if full { "改动历史" } else { "最近提交" }
        );
        let mut rows = v_flex()
            .id("line-history-list")
            .test_support()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&popup.scroll)
            .px_3()
            .pb_2()
            .gap_1();
        if popup.origin.as_ref().is_some_and(|o| o.modified) {
            rows = rows.child(
                ui::hint("当前行有未提交修改，以下展示修改前对应行的历史。", cx)
                    .id("line-modified")
                    .test_support(),
            );
        }
        for (index, item) in popup
            .entries()
            .take(if full { usize::MAX } else { 1 })
            .enumerate()
        {
            rows = rows.child(entry(index, item, full, cx));
        }
        if let Some(message) = &popup.error {
            rows = rows.child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_color(cx.theme().danger)
                            .child(message.clone()),
                    )
                    .child(
                        ui::button("line-retry")
                            .small()
                            .label("重试")
                            .on_click(cx.listener(|s, _, _, cx| s.load_line_history(cx))),
                    ),
            );
        } else if popup.pending.is_some() {
            rows = rows.child(ui::hint(
                if popup.origin.is_some() {
                    "正在追溯这一行的改动…"
                } else {
                    "正在读取行来源…"
                },
                cx,
            ));
        } else if popup.origin.is_none() {
            rows = rows.child(
                ui::hint("当前行是新增内容，尚无对应的提交历史。", cx)
                    .id("line-new")
                    .test_support(),
            );
        } else if popup.entries().next().is_none() {
            rows = rows.child(ui::hint("没有可读取的行历史。", cx));
        }
        if !full && popup.origin.is_some() {
            rows = rows.child(
                ui::button("line-expand")
                    .small()
                    .w_full()
                    .label("查看此行全部历史")
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.line_history.timer = None;
                        if let Some(p) = &mut s.line_history.popup {
                            p.mode = Mode::History;
                        }
                        cx.notify();
                    })),
            );
        }
        if full
            && popup
                .pages
                .last()
                .is_some_and(|p| p.has_more && !p.entries.is_empty())
        {
            rows = rows.child(
                ui::button("line-more")
                    .small()
                    .w_full()
                    .label("加载更早的改动")
                    .disabled(popup.pending.is_some())
                    .on_click(cx.listener(|s, _, _, cx| s.load_line_history(cx))),
            );
        }
        if popup.pages.iter().any(|p| p.incomplete) {
            rows = rows.child(ui::hint("历史内容较大，当前仅显示已读取的部分。", cx));
        }
        let viewport = w.viewport_size();
        let bounds = popup.bounds.clone();
        let panel = v_flex()
            .id("line-history-popup")
            .test_support()
            .role(Role::Dialog)
            .aria_label(format!("第 {line} 行提交历史详情"))
            .w(px(440.).min(viewport.width - px(24.)))
            .max_h(px(480.).min(viewport.height - px(24.)))
            .bg(cx.theme().popover)
            .text_color(cx.theme().foreground)
            .border_1()
            .border_color(cx.theme().border)
            .rounded(px(6.))
            .shadow(ui::floating_shadow())
            .occlude()
            .cursor_default()
            .on_prepaint(move |b, _, _| bounds.set(b))
            .on_hover(cx.listener(|s, over, w, cx| {
                if *over {
                    s.line_history.timer = None;
                } else {
                    s.leave_line_history(w, cx);
                }
            }))
            .on_mouse_down_out(cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                if !anchor.contains(&e.position) {
                    s.dismiss_line_history(cx);
                }
            }))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                h_flex()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .child(Icon::new(IconName::GitCommitHorizontal).small())
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        ui::close_button("close-line-history", "关闭行历史")
                            .on_click(cx.listener(|s, _, _, cx| s.dismiss_line_history(cx))),
                    ),
            )
            .child(rows)
            .vertical_scrollbar(&popup.scroll);
        Some(
            deferred(
                anchored()
                    .attach(anchor, Anchor::BottomLeft)
                    .offset(point(px(0.), px(5.)))
                    .snap_to_window_with_margin(px(12.))
                    .child(panel),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}
