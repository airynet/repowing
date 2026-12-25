use super::tabs::DragTab;
use super::*;
use crate::ui::menu::{ContextMenuExt, DropdownMenu};
use gpui_kit::component::input::Editor;

impl Workbench {
    pub(in crate::workbench) fn has_file_tabs(&self) -> bool {
        !self.tabs.items.is_empty() || self.conflict.is_some()
    }

    pub(in crate::workbench) fn with_file_tabs(
        &self,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.has_file_tabs() {
            return body;
        }
        let busy = self.busy.is_some();
        let active = self.tabs.active;
        let merging = self.active_merge().is_some();
        let mut strip = h_flex()
            .id("file-tab-strip")
            .track_scroll(&self.tabs.scroll)
            .flex_1()
            .min_w_0()
            .overflow_x_scroll();
        let owner = menus::Menu(cx.weak_entity(), self.layout_id);
        let mut overflow = Vec::new();
        for (index, tab) in self.tabs.items.iter().enumerate() {
            let label = tab.label();
            let caption = tab.caption(&tab.path);
            let id = tab.editor.entity_id();
            let pinned = tab.pinned;
            let actions = owner.clone();
            let drag = DragTab {
                id,
                label: label.clone(),
            };
            overflow.push((caption.clone(), id));
            strip = strip.child(
                ui::tab(("tab-frame", index), active == Some(index), cx)
                    .test_support()
                    .pr_1()
                    .when(!busy, |d| {
                        d.on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                            .drag_over::<DragTab>(|d, _, _, cx| d.bg(cx.theme().drop_target))
                            .on_drop(cx.listener(move |s, drag: &DragTab, _, cx| {
                                if s.busy.is_none() {
                                    s.tabs.reorder(drag.id, id);
                                    cx.notify();
                                }
                            }))
                    })
                    .child(
                        ui::tab_title(("file-tab", index), cx)
                            .accessibility_label(label.clone())
                            .tooltip(caption)
                            .when(pinned, |b| b.icon(Icon::new(IconName::Pin)))
                            .disabled(busy)
                            .child(div().max_w(px(165.)).text_ellipsis().child(label))
                            .on_click(cx.listener(move |s, event: &ClickEvent, w, cx| {
                                if event.click_count() == 2 {
                                    s.toggle_pin(id, cx);
                                }
                                s.open_tab(id, w, cx);
                            })),
                    )
                    .when(!pinned, |row| {
                        row.child(
                            ui::close_button(("close-tab", index), "关闭文件")
                                .disabled(busy)
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    s.close_files(|tab| tab.editor.entity_id() == id, w, cx)
                                })),
                        )
                    })
                    .context_menu(&self.popup, move |menu, _, _| {
                        actions.tab_menu(menu, id, pinned, busy)
                    }),
            );
        }
        let merge_title = self.conflict.as_ref().map(|merge| {
            let name = merge.path.rsplit('/').next().unwrap_or(&merge.path);
            format!("冲突 · {name}{}", if merge.dirty() { " ●" } else { "" })
        });
        if let (Some(merge), Some(title)) = (&self.conflict, merge_title.clone()) {
            let locked = busy || merge.composing(cx);
            strip = strip.child(
                ui::tab("merge-tab-frame", merging, cx)
                    .test_support()
                    .pr_1()
                    .child(
                        ui::tab_title("merge-tab", cx)
                            .accessibility_label(title.clone())
                            .tooltip(merge.path.clone())
                            .disabled(locked)
                            .child(div().max_w(px(180.)).text_ellipsis().child(title))
                            .on_click(cx.listener(|s, _, w, cx| s.show_merge(w, cx))),
                    )
                    .child(
                        ui::close_button("merge-back", "关闭冲突编辑")
                            .disabled(locked)
                            .on_click(cx.listener(|s, _, w, cx| s.leave_merge(false, w, cx))),
                    ),
            );
        }
        let bar = ui::panel_tab_bar(cx)
            .id("file-tab-bar")
            .test_support()
            .child(
                ui::tab("history-tab-frame", active.is_none() && !merging, cx)
                    .test_support()
                    .child(
                        ui::tab_title("return-workbench", cx)
                            .disabled(busy)
                            .label(if self.management.is_some() {
                                "管理"
                            } else {
                                "提交历史"
                            })
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.show_history_tab();
                                cx.notify();
                            })),
                    ),
            )
            .child(strip)
            .child(
                tool("open-files", IconName::ChevronDown, "所有已打开文件")
                    .disabled(busy)
                    .dropdown_menu(&self.popup, cx, move |mut menu, _, _| {
                        for (i, (name, id)) in overflow.iter().enumerate() {
                            let id = *id;
                            menu = menu.item(
                                owner
                                    .action(name.clone(), move |s, w, cx| s.open_tab(id, w, cx))
                                    .checked(active == Some(i)),
                            );
                        }
                        menu.when_some(merge_title.clone(), |menu, title| {
                            menu.item(
                                owner
                                    .action(title, |s, w, cx| s.show_merge(w, cx))
                                    .checked(merging),
                            )
                        })
                    }),
            );
        v_flex()
            .size_full()
            .child(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .when(merging, |d| d.overflow_hidden())
                    .when(active.is_some(), |d| d.track_focus(&self.document_focus))
                    .child(body),
            )
            .into_any_element()
    }

    fn document_toolbar(&self, tab: &Tab, cx: &mut Context<Self>) -> (AnyElement, String) {
        let locked = self.busy.is_some();
        let path = tab.path.clone();
        let mut header = h_flex()
            .px_2()
            .gap_2()
            .h(px(40.))
            .flex_none()
            .child(div().flex_1().min_w_0().text_ellipsis().child(path.clone()))
            .children(self.external_editor_button(&path, locked, cx));
        let info = match tab.mode {
            Mode::Review(_) | Mode::Blame(_) => unreachable!(),
            Mode::Pdf(ref view) => {
                header = view.header(header, tab, locked, cx);
                view.status()
            }
            Mode::Text => {
                if tab.comparison.is_none() && preview::inline(&preview::extension(&path)) {
                    header = header.child(
                        ui::button("toggle-markdown")
                            .small()
                            .label(if tab.inline.is_some() {
                                "源码"
                            } else {
                                "预览"
                            })
                            .disabled(locked)
                            .on_click(cx.listener(|s, _, w, cx| s.toggle_preview(false, w, cx))),
                    );
                }
                let state = if tab.dirty { "未保存" } else { "已加载" };
                let eol = if crlf(&tab.original) {
                    "CRLF"
                } else if tab.original.contains("\r\n") {
                    "混合换行"
                } else {
                    "LF"
                };
                let encoding = if tab.original.starts_with('\u{feff}') {
                    "UTF-8 BOM"
                } else {
                    "UTF-8"
                };
                let hint = match tab.inline.as_ref().map(|doc| doc.read(cx)) {
                    Some(preview::Inline::Markdown(_)) => "Markdown 预览".into(),
                    Some(preview::Inline::Svg(_)) => "SVG 预览".into(),
                    None => format!(
                        "{} 查找    ·    {} 替换",
                        self.prefs.shortcuts.display(Shortcut::Find),
                        self.prefs.shortcuts.display(Shortcut::Replace)
                    ),
                };
                format!("{state}    ·    {encoding}    ·    {eol}    ·    {hint}")
            }
            Mode::Truncated => "只读预览    ·    文件超过 1 MiB，仅显示开头部分".into(),
            Mode::Image {
                ref picture,
                actual,
            } => {
                let file = path.clone();
                header = header
                    .child(
                        ui::button("image-size")
                            .small()
                            .label(if actual {
                                "适应窗口"
                            } else {
                                "原始尺寸"
                            })
                            .disabled(locked)
                            .on_click(cx.listener(|s, _, _, cx| {
                                if let Some(Tab {
                                    mode: Mode::Image { actual, .. },
                                    ..
                                }) = s.tabs.current_mut()
                                {
                                    *actual = !*actual;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        ui::button("image-hex")
                            .small()
                            .label("HEX")
                            .disabled(locked)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.load_file(file.clone(), Some(0), w, cx)
                            })),
                    );
                let mode = if actual {
                    "原始尺寸"
                } else {
                    "适应窗口"
                };
                format!(
                    "{}    ·    {} × {} 像素    ·    {mode}",
                    picture.description(cx.reduce_motion()),
                    picture.width,
                    picture.height
                )
            }
            Mode::Hex {
                offset,
                end,
                size,
                ref notice,
            } => {
                let pdf = preview::extension(&path) == "pdf";
                if preview::raster(&path) || pdf {
                    let file = path.clone();
                    header = header.child(
                        ui::button("hex-image")
                            .small()
                            .label(if pdf { "PDF" } else { "图片" })
                            .disabled(locked)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.load_file(file.clone(), None, w, cx)
                            })),
                    );
                }
                for (id, label, target, disabled) in [
                    (
                        "prev-hex",
                        "上一页",
                        offset.saturating_sub(4096),
                        offset == 0,
                    ),
                    ("next-hex", "下一页", end, end >= size),
                ] {
                    let path = path.clone();
                    header = header.child(
                        ui::button(id)
                            .small()
                            .label(label)
                            .disabled(locked || disabled)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.load_file(path.clone(), Some(target), w, cx)
                            })),
                    );
                }
                let first = if size == 0 { 0 } else { offset + 1 };
                let prefix = notice
                    .as_ref()
                    .map(|message| format!("{message}    ·    "))
                    .unwrap_or_default();
                format!("{prefix}十六进制只读    ·    第 {first}–{end} 字节    ·    共 {size} 字节")
            }
        };

        (header.into_any_element(), info)
    }

    // GPUI clears undo history and leaves replace mode when an editor becomes
    // read-only. Show a temporary read-only copy during repository operations.
    pub(in crate::workbench) fn sync_busy_editor(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.current().filter(|tab| {
            self.busy.is_some()
                && !self.refresh_required
                && (matches!(tab.mode, Mode::Text) || tab.comparison.is_some())
                && tab.inline.is_none()
        }) else {
            self.tabs.busy_editor = None;
            return;
        };
        let id = tab.editor.entity_id();
        if self
            .tabs
            .busy_editor
            .as_ref()
            .is_some_and(|(owner, _)| *owner == id)
        {
            return;
        }
        let source = tab.editor.read(cx);
        let text = source.value();
        let language = source.language_name();
        let selection = source.selected_range();
        let offset = source.scroll_offset();
        let copy = cx.new(|cx| {
            let mut editor = EditorState::new(w, cx)
                .language(language)
                .line_number(true)
                .soft_wrap(false)
                .default_value(text);
            editor.set_selected_range(selection, cx);
            editor.set_scroll_offset(offset, cx);
            editor
        });
        self.tabs.busy_editor = Some((id, copy));
    }

    pub(in crate::workbench) fn file_panel(&self, tab: &Tab, cx: &mut Context<Self>) -> AnyElement {
        match &tab.mode {
            Mode::Review(review) => return self.review_panel(review, cx).into_any_element(),
            Mode::Blame(blame) => return self.blame_panel(&tab.path, blame, cx),
            _ => {}
        }
        let (header, info) = self.document_toolbar(tab, cx);
        let copy = self.tabs.busy_editor.as_ref().map(|(_, editor)| editor);
        let history = copy.is_none() && matches!(tab.mode, Mode::Text) && tab.inline.is_none();
        let path = tab.path.clone();
        let content = match (&tab.mode, &tab.inline, &tab.comparison) {
            (Mode::Pdf(view), _, _) => view.panel(cx),
            (Mode::Image { picture, actual }, _, _) => picture.panel(*actual),
            (_, Some(doc), _) => doc.read(cx).panel(tab, cx),
            _ => Editor::new(copy.unwrap_or(&tab.editor))
                .when(history, |e| e.gutter_style(line_history::gutter()))
                .aria_label(path)
                .readonly(copy.is_some() || !matches!(tab.mode, Mode::Text))
                .small()
                .appearance(false)
                .h(relative(1.))
                .into_any_element(),
        };
        v_flex()
            .size_full()
            .child(header)
            .child(
                div()
                    .id("file-editor")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .key_context("RepowingFile")
                    .relative()
                    .child(content)
                    .when(history, |d| {
                        d.child(line_history::editor_marker(
                            cx.weak_entity(),
                            &tab.editor,
                            false,
                        ))
                    }),
            )
            .when_some(self.tabs.checks.as_ref(), |d, checks| {
                d.child(checks.panel(cx))
            })
            .child(
                div()
                    .flex_none()
                    .px_3()
                    .py_1()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(info),
            )
            .into_any_element()
    }
}
