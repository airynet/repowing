use super::*;
use gpui_kit::component::{Selectable, checkbox::Checkbox};

impl Page {
    fn navigation(self) -> (&'static str, &'static str, IconName) {
        match self {
            Self::Appearance => ("settings-appearance", "外观", IconName::Palette),
            Self::Shortcuts => ("settings-shortcuts", "快捷键", IconName::Keyboard),
            Self::Git => ("settings-git-page", "Git", IconName::GitBranch),
            Self::Editor => ("settings-editor-page", "编辑器", IconName::SquarePen),
            Self::Defaults => ("settings-defaults", "默认打开方式", IconName::FileCog),
            Self::About => ("settings-about", "关于", IconName::Info),
        }
    }
}

pub(super) fn heading(title: &'static str) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(title)
}

pub(super) fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

pub(super) fn divider(cx: &App) -> Div {
    div()
        .w_full()
        .h(px(1.))
        .flex_none()
        .my(ui::SPACE)
        .bg(cx.theme().border)
}

impl Settings {
    fn nav_item(&self, page: Page, cx: &mut Context<Self>) -> Button {
        let (id, title, icon) = page.navigation();
        let selected = self.page == page;
        ui::button(id)
            .ghost()
            .h(px(38.))
            .w_full()
            .accessibility_label(title)
            .aria_selected(selected)
            .selected(selected)
            .disabled(self.saving || self.choosing)
            .when(selected, |b| {
                b.bg(cx.theme().list_active).text_color(cx.theme().link)
            })
            .child(
                h_flex()
                    .flex_1()
                    .gap(ui::INSET)
                    .child(Icon::new(icon).small())
                    .child(
                        div()
                            .text_size(cx.theme().mono_font_size)
                            .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .child(title),
                    ),
            )
            .on_click(cx.listener(move |s, _, w, cx| s.select_page(page, w, cx)))
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let caption = |text| {
            div()
                .px_2()
                .py_1()
                .text_size(px(12.))
                .text_color(muted)
                .child(text)
        };
        v_flex()
            .w(px(184.))
            .flex_none()
            .h_full()
            .p(ui::SPACE)
            .gap(ui::GAP)
            .border_r_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().sidebar)
            .child(caption("个性化"))
            .child(self.nav_item(Page::Appearance, cx))
            .child(self.nav_item(Page::Shortcuts, cx))
            .child(caption("工作环境").mt(ui::INSET))
            .child(self.nav_item(Page::Git, cx))
            .child(self.nav_item(Page::Editor, cx))
            .child(self.nav_item(Page::Defaults, cx))
            .child(div().flex_1())
            .child(divider(cx))
            .child(self.nav_item(Page::About, cx))
    }

    fn path_field(
        &self,
        label: &'static str,
        id: &'static str,
        browse: &'static str,
        field: &Entity<InputState>,
        cx: &mut Context<Self>,
    ) -> Div {
        let target = field.clone();
        v_flex().gap(ui::SPACE).child(heading(label)).child(
            h_flex()
                .w_full()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(field).id(id).aria_label(label)),
                )
                .child(
                    tool(browse, IconName::FolderOpen, format!("选择{label}"))
                        .disabled(self.choosing)
                        .on_click(
                            cx.listener(move |s, _, w, cx| s.choose(target.clone(), label, w, cx)),
                        ),
                ),
        )
    }

    fn git_page(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .w_full()
            .gap(ui::INSET)
            .child(self.path_field(
                "Git 可执行文件",
                "settings-git",
                "browse-git",
                &self.git,
                cx,
            ))
            .child(note(
                if cfg!(target_os = "macos") {
                    "留空时自动检测 PATH、Homebrew 和系统 Git。未安装时可运行 xcode-select --install。"
                } else {
                    "留空时，repowing 使用系统 PATH 中的 Git。"
                },
                cx,
            ))
            .child(divider(cx))
            .child(heading("默认提交者"))
            .child(note(
                "优先使用 Git 已配置的姓名和邮箱。缺少其中一项时，使用下方的对应值。",
                cx,
            ))
            .child(
                h_flex().w_full().gap(ui::INSET).children(
                    [
                        ("姓名", "settings-name", &self.name),
                        ("邮箱", "settings-email", &self.email),
                    ]
                    .map(|(label, id, input)| {
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(ui::SPACE)
                            .child(label)
                            .child(
                                Input::new(input)
                                    .id(id)
                                    .aria_label(format!("默认提交者{label}")),
                            )
                    }),
                ),
            )
    }

    fn editor_page(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .w_full()
            .gap(ui::INSET)
            .child(self.path_field(
                "外部编辑器",
                "settings-editor",
                "browse-editor",
                &self.editor,
                cx,
            ))
            .when_some(self.repo.as_ref(), |d, repo| {
                d.child(self.path_field(
                    "当前仓库编辑器",
                    "settings-project",
                    "browse-project",
                    &self.project,
                    cx,
                ))
                .child(note(format!("仅用于 {repo}，留空跟随全局设置。"), cx).text_ellipsis())
            })
            .when(self.repo.is_none(), |d| {
                d.child(note("打开仓库后，还可以为该仓库单独指定编辑器。", cx))
            })
            .child(divider(cx))
            .child(heading("文件重新加载"))
            .child(
                Checkbox::new("confirm-clean-reload")
                    .label("检测到外部更改时，未编辑的文件也在加载前询问")
                    .checked(self.confirm_clean_reload)
                    .on_change(cx.listener(|s, checked: &bool, _, cx| {
                        s.confirm_clean_reload = *checked;
                        cx.notify();
                    })),
            )
    }

    fn about_page(&self, cx: &mut Context<Self>) -> Div {
        let version = option_env!("REPOWING_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
        let git = self
            .owner
            .upgrade()
            .map(|owner| owner.read(cx).version.clone())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "未检测到 Git".into());
        let os = match std::env::consts::OS {
            "windows" => "Windows",
            "macos" => "macOS",
            "linux" => "Linux",
            other => other,
        };
        let system = format!("{os} · {}", std::env::consts::ARCH);
        let info = format!("repowing {version}\n{git}\n{system}");
        let row = |name, value: String| {
            h_flex()
                .w_full()
                .gap_4()
                .child(note(name, cx).w(px(110.)).flex_none())
                .child(div().flex_1().min_w_0().text_ellipsis().child(value))
        };
        v_flex()
            .w_full()
            .gap_4()
            .child(
                h_flex()
                    .gap_4()
                    .py_2()
                    .child(img(LOGO.clone()).size(px(56.)).flex_none())
                    .child(
                        v_flex()
                            .gap_1()
                            .child(heading("repowing").text_size(px(23.)))
                            .child(note(
                                "中文桌面 Git 客户端，使用 Rust 和 GPUI Kit 构建。",
                                cx,
                            )),
                    ),
            )
            .child(divider(cx))
            .child(row("应用版本", version.to_owned()))
            .child(row(
                "Git 版本",
                git.trim_start_matches("git version ").into(),
            ))
            .child(row("运行平台", system))
            .child(
                h_flex().pt_2().child(
                    ui::button("copy-version")
                        .small()
                        .icon(if self.copied_version {
                            IconName::Check
                        } else {
                            IconName::Copy
                        })
                        .label(if self.copied_version {
                            "已复制"
                        } else {
                            "复制版本信息"
                        })
                        .on_click(cx.listener(move |s, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(info.clone()));
                            s.copied_version = true;
                            cx.notify();
                        })),
                ),
            )
    }

    fn content(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.saving {
            return note("正在保存设置…", cx).into_any_element();
        }
        match self.page {
            Page::Appearance => self.appearance_page(cx),
            Page::Shortcuts => self.shortcuts_page(w, cx),
            Page::Git => self.git_page(cx),
            Page::Editor => self.editor_page(cx),
            Page::Defaults => v_flex()
                .size_full()
                .gap(ui::INSET)
                .child(note("对本机所有仓库生效，不修改系统文件关联。", cx))
                .child(div().flex_1().min_h_0().children(self.defaults.clone())),
            Page::About => self.about_page(cx),
        }
        .into_any_element()
    }
}

impl Render for Settings {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let height = (w.viewport_size().height - px(180.)).clamp(px(380.), px(534.));
        let (_, title, _) = self.page.navigation();
        h_flex()
            .w_full()
            .h(height)
            .flex_none()
            .overflow_hidden()
            .rounded(ui::RADIUS)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .text_size(cx.theme().mono_font_size)
            .child(self.sidebar(cx))
            .child(
                v_flex()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .p(ui::PADDING)
                    .gap(ui::INSET)
                    .child(heading(title).text_size(px(18.)).flex_none())
                    .child(div().flex_1().min_h_0().w_full().child(self.content(w, cx)))
                    .when_some(self.error.as_ref(), |d, message| {
                        d.child(
                            div()
                                .id("settings-error")
                                .test_support()
                                .flex_none()
                                .text_color(cx.theme().danger)
                                .text_ellipsis()
                                .child(message.clone()),
                        )
                    }),
            )
    }
}
