use super::*;

impl Workbench {
    pub(super) fn tag_list(
        &self,
        tags: &[GitTag],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let repo = self.repo.as_ref().unwrap();
        let query = self.tag_filter.read(cx).value().to_lowercase();
        let indices: Vec<_> = tags
            .iter()
            .enumerate()
            .filter(|(_, tag)| tag.name.to_lowercase().contains(&query))
            .map(|(i, _)| i)
            .collect();
        let count = indices.len();
        let head = repo.head.clone();
        let scroll = w.use_state(cx, |_, _| UniformListScrollHandle::new());
        let list = uniform_list(
            "tags",
            count,
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                let Some(Page::Tags(tags)) = &s.management else {
                    return Vec::new();
                };
                range
                    .filter_map(|i| {
                        let index = *indices.get(i)?;
                        let tag = tags.get(index)?;
                        Some(s.tag_row(index, tag, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(scroll.read(cx))
        .flex_1()
        .min_h_0()
        .w_full();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .p_3()
                    .gap_2()
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(ui::search(&self.tag_filter).id("tag-filter").small()),
                    )
                    .child(format!("{count} / {}", tags.len()))
                    .child(
                        ui::button("new-tag")
                            .small()
                            .label("在 HEAD 新建")
                            .disabled(!repo.has_head || self.busy.is_some())
                            .on_click(
                                cx.listener(move |s, _, w, cx| s.new_tag(head.clone(), w, cx)),
                            ),
                    ),
            )
            .when(count == 0, |d| {
                d.child(ui::hint(
                    if tags.is_empty() {
                        "暂无本地标签"
                    } else {
                        "没有匹配的标签"
                    },
                    cx,
                ))
            })
            .child(list)
            .child(ui::scrollbar(scroll.read(cx)))
            .into_any_element()
    }

    fn tag_row(&self, index: usize, tag: &GitTag, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.busy.is_some();
        let remotes = self
            .repo
            .as_ref()
            .unwrap()
            .remotes
            .iter()
            .filter(|r| r.push_urls.len() == 1)
            .cloned()
            .collect::<Vec<_>>();
        let owner = menus::Menu(cx.weak_entity(), self.layout_id);
        let publish = tag.clone();
        let delete = tag.clone();
        let reference = format!("refs/tags/{}", tag.name);
        let note = tag.annotation.as_deref().unwrap_or("轻量标签");
        h_flex()
            .h(px(55.))
            .w_full()
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(Icon::new(IconName::Tag).small())
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_ellipsis()
                            .child(format!("{}   ·   {}", tag.name, tag.hash)),
                    )
                    .child(
                        div()
                            .text_ellipsis()
                            .text_size(px(12.))
                            .text_color(cx.theme().muted_foreground)
                            .child(note.lines().next().unwrap_or_default().to_owned()),
                    ),
            )
            .when_some(tag.annotation.clone(), |row, note| {
                row.child(
                    ui::button(("tag-note", index))
                        .xsmall()
                        .ghost()
                        .label("附注")
                        .on_click(cx.listener(move |_, _, w, cx| {
                            let note = note.clone();
                            ui::dialog::open(w, cx, move |dialog, _, _| {
                                dialog
                                    .title("标签附注")
                                    .child(
                                        div()
                                            .id("annotation")
                                            .max_h(px(300.))
                                            .overflow_y_scroll()
                                            .child(note.clone()),
                                    )
                                    .ok_text("关闭")
                            });
                        })),
                )
            })
            .child(
                ui::button(("tag-history", index))
                    .xsmall()
                    .label("历史")
                    .disabled(!tag.commit || busy)
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.branch(Some(reference.clone()), w, cx)),
                    ),
            )
            .child(
                ui::button(("push-tag", index))
                    .xsmall()
                    .label("发布")
                    .disabled(busy || remotes.is_empty())
                    .dropdown_menu(&self.popup, cx, move |mut menu, _, _| {
                        for remote in &remotes {
                            let target = remote.clone();
                            let tag = publish.clone();
                            menu = menu.item(owner.action(remote.name.clone(), move |s, w, cx| {
                                s.publish_tag(&tag, &target, w, cx)
                            }));
                        }
                        menu
                    }),
            )
            .child(
                ui::button(("delete-tag", index))
                    .xsmall()
                    .ghost()
                    .label("删除")
                    .disabled(busy)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        let op = GitOperation::DeleteTag {
                            name: delete.name.clone(),
                            expected: delete.oid.clone(),
                        };
                        s.confirm_as(
                            ButtonVariant::Danger,
                            "删除本地标签？",
                            &format!("{} · {}\n远程标签保留。", delete.name, delete.hash),
                            w,
                            cx,
                            move |s, w, cx| s.run_management(op, w, cx),
                        );
                    })),
            )
            .into_any_element()
    }

    pub(in crate::workbench) fn new_tag(
        &mut self,
        commit: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.view_load = None;
        let name = cx.new(|cx| InputState::new(w, cx).placeholder("标签名称"));
        let note = cx.new(|cx| {
            TextareaState::new(w, cx)
                .rows(3)
                .placeholder("附注（轻量标签留空）")
        });
        let owner = cx.weak_entity();
        ui::dialog::open(w, cx, move |dialog, _, _| {
            let owner = owner.clone();
            let name = name.clone();
            let note = note.clone();
            let commit = commit.clone();
            dialog
                .title("新建本地标签")
                .description(format!("目标提交 {commit}"))
                .child(
                    ui::dialog::fields()
                        .child(Input::new(&name).id("tag-name"))
                        .child(
                            div()
                                .id("tag-annotation")
                                .test_support()
                                .child(Textarea::new(&note).aria_label("附注")),
                        ),
                )
                .confirm()
                .ok_text("新建")
                .on_ok(move |_, w, cx| {
                    let value = name.read(cx).value().trim().to_owned();
                    if value.is_empty() {
                        return Self::invalid_field(&owner, &name, "请输入标签名称", w, cx);
                    }
                    let text = note.read(cx).value().to_string();
                    let op = GitOperation::CreateTag {
                        commit: commit.clone(),
                        name: value,
                        annotation: (!text.trim().is_empty()).then_some(text),
                    };
                    let _ = owner.update(cx, |s, cx| s.run_management(op, w, cx));
                    true
                })
        });
    }

    pub(in crate::workbench) fn publish_tag(
        &mut self,
        tag: &GitTag,
        remote: &Remote,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = remote.clone();
        let op = GitOperation::PushTag {
            name: tag.name.clone(),
            expected: tag.oid.clone(),
            remote: remote.name.clone(),
        };
        self.confirm(
            "发布单个标签？",
            &format!(
                "{} · {}\n{} · {}",
                tag.name, tag.hash, remote.name, remote.push_url
            ),
            w,
            cx,
            move |s, w, cx| {
                s.mutate(
                    "正在发布标签…",
                    w,
                    cx,
                    move |root, task| {
                        if !git::remotes(root)?.iter().any(|r| {
                            r.name == target.name
                                && r.push_urls.len() == 1
                                && r.push_urls == target.push_urls
                        }) {
                            return Err(AppError::new(
                                "推送地址已变化，请刷新后重新选择",
                                target.name,
                            ));
                        }
                        git::execute_operation_task(root, op, task)
                    },
                    Mutation::Cancellable,
                )
            },
        )
    }
}
