use super::*;

impl Workbench {
    pub(in crate::workbench) fn commit_panel(
        &self,
        detail: &Detail,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let stash = detail.is_stash();
        let commit = &detail.commit;
        let hash = commit.hash.clone();
        let date = commit
            .date
            .chars()
            .take(16)
            .collect::<String>()
            .replace('T', " ");
        let visible = detail
            .results()
            .map_or(detail.files.len(), |r| r.files.len());
        let count = match detail.results() {
            Some(_) => format!("{visible} / {} 个文件", detail.files.len()),
            None if detail.pending.is_some() => {
                format!("已查 {} / {}", detail.searched, detail.files.len())
            }
            None => format!("{} 个文件", detail.files.len()),
        };
        let mut rows = v_flex().flex_1().min_h_0();
        if let Some(warning) = detail.results().and_then(Results::warning) {
            rows = rows.child(div().px_3().py_1().text_size(px(12.)).child(warning));
        }
        let hint = match &detail.result {
            _ if detail.pending.is_some() => Some("正在搜索变更内容…"),
            Some(Err(error)) => Some(error.as_str()),
            Some(Ok(_)) if visible == 0 => Some("没有匹配的变更内容。"),
            None if visible == 0 && stash => Some("此储藏没有可显示的变更文件。"),
            None if visible == 0 => Some("此提交没有可显示的变更文件。"),
            _ => None,
        };
        if let Some(hint) = hint {
            rows = rows.child(
                div()
                    .id("commit-hint")
                    .test_support()
                    .p_3()
                    .text_color(cx.theme().muted_foreground)
                    .child(hint.to_owned()),
            );
        } else {
            rows = rows
                .child(self.commit_rows(detail, cx))
                .child(ui::scrollbar(&detail.scroll));
        }
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .px_2()
                    .py_1()
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .pl_1()
                            .text_ellipsis()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(hash[..8].to_owned()),
                    )
                    .child(
                        tool(
                            "copy-commit",
                            IconName::Copy,
                            if stash {
                                "复制完整储藏编号"
                            } else {
                                "复制完整提交编号"
                            },
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(hash.clone()));
                            s.notice(
                                Notice::Success,
                                if stash {
                                    "已复制完整储藏编号"
                                } else {
                                    "已复制完整提交编号"
                                },
                            );
                            cx.notify();
                        })),
                    ),
            )
            .child(
                div()
                    .px_3()
                    .pb_1()
                    .text_ellipsis()
                    .child(commit.subject.clone()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .px_3()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(commit.author.clone()),
                    )
                    .child(date)
                    .child(count),
            )
            .child(
                h_flex()
                    .p_2()
                    .flex_none()
                    .gap_1()
                    .child(Icon::new(IconName::Search).small())
                    .child(search_field::field(
                        &detail.input,
                        "commit-query",
                        if stash {
                            "搜索当前储藏变更内容"
                        } else {
                            "搜索当前提交变更内容"
                        },
                        |_, _, _| {},
                    ))
                    .when(detail.filtering(), |d| {
                        d.child(
                            tool("clear-commit-query", IconName::X, "清空变更搜索 (Esc)").on_click(
                                cx.listener(|s, _, w, cx| {
                                    if let Some(detail) = &s.selected {
                                        detail.input.update(cx, |v, cx| v.clean(w, cx));
                                    }
                                }),
                            ),
                        )
                    }),
            )
            .child(rows)
            .into_any_element()
    }
}
