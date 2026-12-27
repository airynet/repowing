mod actions;
mod branch_sync;
mod branches;
mod changes;
mod commit_comparison;
mod commit_search;
mod conflict;
mod drafts;
mod explorer;
mod files;
mod focus_refresh;
mod history;
mod history_actions;
mod ime;
mod keyboard;
mod line_history;
mod long_lines;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
mod management;
mod menus;
mod panels;
mod push;
mod quick_open;
mod rebase;
mod recovery;
mod repositories;
mod review;
mod search_field;
mod settings;
mod stash;
mod terminal;
#[cfg(test)]
mod tests;

use crate::{
    graph,
    preferences::{Layout, Preferences},
    shortcuts::{Shortcut, Shortcuts},
    ui,
    ui::toast::{Kind as Notice, Toasts},
};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariant, ButtonVariants},
        diff::{Diff, DiffFile, DiffMode, DiffState},
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        resizable::{ResizableState, h_resizable, resizable_panel, v_resizable},
        tooltip::Tooltip,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use repowing_core::{BackendState, git, model::*};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

#[cfg(not(target_os = "macos"))]
use gpui_kit::component::TitleBar;

static LOGO: LazyLock<Arc<Image>> = LazyLock::new(|| {
    #[cfg(target_os = "macos")]
    let (format, data) = (
        ImageFormat::Png,
        include_bytes!("../macos/repowing.png").as_slice(),
    );
    #[cfg(not(target_os = "macos"))]
    let (format, data) = (
        ImageFormat::Ico,
        include_bytes!("../windows/repowing.ico").as_slice(),
    );
    Arc::new(Image::from_bytes(format, data.to_vec()))
});

#[derive(PartialEq, Eq)]
enum Mutation {
    Local,
    Cancellable,
    BranchSync,
    BrowseRemote(String),
    Commit,
}

pub struct Workbench {
    _keyboard: Subscription,
    backend: BackendState,
    prefs: Preferences,
    layout: Layout,
    layout_id: usize,
    next_task: u64,
    repo: Option<Repository>,
    focus_pending: Option<String>,
    focus_task: Option<Task<()>>,
    document_focus: FocusHandle,
    document_pending: Option<EntityId>,
    recent_focus: FocusHandle,
    recent_cursor: usize,
    recent_scroll: ScrollHandle,
    view_load: Option<actions::ViewLoad>,
    branch_focus: FocusHandle,
    branch_scroll: UniformListScrollHandle,
    history: history::Loaded,
    history_focus: FocusHandle,
    history_scroll: UniformListScrollHandle,
    lanes: Vec<graph::Row>,
    selected: Option<commit_search::Detail>,
    commit_comparison: Option<commit_comparison::Comparison>,
    management: Option<management::Page>,
    tag_filter: Entity<InputState>,
    local_filter: Entity<InputState>,
    reflog_filter: Entity<InputState>,
    reflog_scroll: ScrollHandle,
    conflict: Option<conflict::Merge>,
    refresh_required: bool,
    filter: Entity<InputState>,
    dir_filter: Entity<InputState>,
    directory_focus: FocusHandle,
    directory: explorer::Tree,
    tabs: files::Tabs,
    line_history: line_history::History,
    code_font: SharedString,
    cjk_font: std::cell::OnceCell<Option<&'static str>>,
    search: Entity<InputState>,
    query: history::Query,
    selection: history::Selection,
    file_selection: Option<(changes::Group, history::Selection)>,
    change_focus: FocusHandle,
    change_scroll: UniformListScrollHandle,
    change_cursor: Option<usize>,
    change_sections: std::cell::OnceCell<Vec<changes::Section>>,
    drafts: HashMap<String, Entity<TextareaState>>,
    amendments: HashMap<(String, String), drafts::Amendment>,
    busy_message: Option<(EntityId, Entity<TextareaState>)>,
    amend: bool,
    busy: Option<&'static str>,
    task_id: Option<String>,
    output: String,
    output_scroll: ScrollHandle,
    output_focus: FocusHandle,
    terminals: terminal::Panels,
    toasts: Toasts,
    popup: Entity<ui::menu::Layer>,
    status: String,
    failed: bool,
    version: String,
}

impl Workbench {
    pub fn new(
        path: Option<String>,
        prefs: Preferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let backend = BackendState::default();
        let tasks = backend.git_tasks.clone();
        cx.on_release(move |_, _| {
            tasks.shutdown();
        })
        .detach();
        crate::theme::apply(prefs.mode(), prefs.font_px(), window, cx);
        cx.observe_window_activation(window, |s, window, cx| {
            if window.is_window_active() {
                #[cfg(any(target_os = "windows", target_os = "macos"))]
                gpui_kit::base::apply_system_reduce_motion(cx);
                s.request_focus_refresh(cx);
            }
        })
        .detach();
        let document_focus = cx.focus_handle();
        cx.on_focus_in(&document_focus, window, |s, _, cx| {
            s.check_active_document(cx);
        })
        .detach();
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("筛选分支"));
        let dir_filter = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("搜索文件名")
                .clean_on_escape()
        });
        cx.subscribe(&dir_filter, |s, _, event: &InputEvent, cx| match event {
            InputEvent::Change => s.search_files(true, cx),
            InputEvent::PressEnter { .. } => s.search_files(false, cx),
            _ => {}
        })
        .detach();
        let tag_filter = cx.new(|cx| InputState::new(window, cx).placeholder("筛选标签"));
        let local_filter = cx.new(|cx| InputState::new(window, cx).placeholder("筛选分支"));
        let reflog_filter = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("搜索提交 ID、分支名、操作或提交说明")
                .clean_on_escape()
        });
        cx.subscribe(&reflog_filter, |s, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                s.search_reflog(input.read(cx).value().to_string(), cx);
            }
        })
        .detach();
        cx.subscribe(&local_filter, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        cx.subscribe(&tag_filter, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("搜索提交、作者或哈希"));
        cx.subscribe(&filter, |s, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                s.branch_scroll
                    .scroll_to_item_strict(0, ScrollStrategy::Top);
            }
            cx.notify();
        })
        .detach();
        cx.subscribe_in(
            &search,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.search_history(false, window, cx);
                }
            },
        )
        .detach();
        let handle = cx.weak_entity();
        window.on_window_should_close(cx, move |w, cx| {
            handle
                .update(cx, |s, cx| s.can_close(w, cx))
                .unwrap_or(true)
        });
        let path = path.or_else(|| prefs.startup.clone());
        #[cfg(target_os = "macos")]
        let path = macos::attach(window, cx, path);
        let mut view = Self {
            _keyboard: Self::bind_shortcuts(window, cx),
            layout: prefs.defaults.clone(),
            layout_id: 0,
            next_task: 0,
            backend,
            prefs,
            repo: None,
            focus_pending: None,
            focus_task: None,
            document_focus,
            document_pending: None,
            recent_focus: cx.focus_handle().tab_stop(true),
            recent_cursor: 0,
            recent_scroll: ScrollHandle::new(),
            view_load: None,
            branch_focus: cx.focus_handle().tab_stop(true),
            branch_scroll: UniformListScrollHandle::default(),
            history: history::Loaded::default(),
            history_focus: cx.focus_handle().tab_stop(true),
            history_scroll: UniformListScrollHandle::default(),
            lanes: vec![],
            selected: None,
            commit_comparison: None,
            management: None,
            tag_filter,
            local_filter,
            reflog_filter,
            reflog_scroll: ScrollHandle::new(),
            conflict: None,
            refresh_required: false,
            filter,
            dir_filter,
            directory_focus: cx.focus_handle().tab_stop(true),
            directory: explorer::Tree::default(),
            tabs: files::Tabs::default(),
            line_history: Default::default(),
            code_font: cx.theme().mono_font_family.clone(),
            cjk_font: Default::default(),
            search,
            query: history::Query::default(),
            selection: history::Selection::default(),
            file_selection: None,
            change_focus: cx.focus_handle().tab_stop(true),
            change_scroll: UniformListScrollHandle::default(),
            change_cursor: None,
            change_sections: Default::default(),
            drafts: HashMap::new(),
            amendments: HashMap::new(),
            busy_message: None,
            amend: false,
            busy: None,
            task_id: None,
            output: String::new(),
            output_scroll: ScrollHandle::new(),
            output_focus: cx.focus_handle(),
            terminals: terminal::Panels::default(),
            toasts: Toasts::new(cx),
            popup: cx.new(|cx| ui::menu::Layer::new(window, cx)),
            failed: false,
            status: "就绪".into(),
            version: String::new(),
        };
        let initial_git = repowing_core::settings::current().git_path;
        let version = cx.background_executor().spawn(async { git::detect_git() });
        cx.spawn(async move |this, cx| {
            let result = version.await;
            let _ = this.update(cx, |view, cx| {
                if initial_git != repowing_core::settings::current().git_path {
                    return;
                }
                match result {
                    Ok(v) => view.version = v,
                    Err(error) => view.error(error),
                }
                cx.notify();
            });
        })
        .detach();
        // Give welcome-page shortcuts a focus target, even when opening
        // the configured startup repository fails.
        window.focus(&view.recent_focus, cx);
        if let Some(path) = path {
            view.open(path, window, cx);
        }
        view
    }

    fn persist(&mut self, cx: &mut Context<Self>) {
        if let Some(repo) = &self.repo {
            self.prefs
                .layouts
                .insert(repo.path.clone(), self.layout.clone());
        }
        if let Err(error) = self.prefs.save() {
            self.error(AppError::new("无法保存界面偏好", error.to_string()));
        }
        cx.notify();
    }

    fn notice(&mut self, kind: Notice, text: impl Into<String>) {
        self.failed = kind == Notice::Error;
        self.status = text.into();
        self.toasts.show(kind, &self.status);
    }

    fn error(&mut self, error: AppError) {
        self.notice(Notice::Error, error.message);
        self.log(&format!("{}\n{}", self.status, error.details));
    }

    // Keep the form and its draft open when validation fails.
    fn invalid_field(
        owner: &WeakEntity<Self>,
        field: &impl Focusable,
        message: &str,
        w: &mut Window,
        cx: &mut App,
    ) -> bool {
        w.focus(&field.focus_handle(cx), cx);
        if let Some(owner) = owner.upgrade() {
            owner.read(cx).toasts.show(Notice::Warning, message);
        }
        false
    }

    fn log(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.output.push_str(text);
        self.output.push('\n');
        const LIMIT: usize = 32 * 1024;
        if self.output.len() > LIMIT {
            let split = self.output.ceil_char_boundary(self.output.len() - LIMIT);
            self.output.drain(..split);
        }
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let locked = self.busy.is_some();
        let repository = self.repo.as_ref();
        let mut row = h_flex()
            .flex_none()
            .h(px(44.))
            .px_3()
            .gap_1()
            .bg(cx.theme().sidebar)
            .border_b_1()
            .border_color(cx.theme().border);
        if let Some(repo) = repository {
            for (action, label, icon) in [
                ("fetch", "获取", IconName::Download),
                ("pull", "拉取", IconName::ArrowDownToLine),
                ("push", "推送", IconName::ArrowUpFromLine),
            ] {
                row = row.child(
                    tool(action, icon, label)
                        .label(label)
                        .disabled(
                            locked
                                || repo.remotes.is_empty()
                                || (action != "fetch" && repo.detached)
                                || (action == "push" && !repo.has_head),
                        )
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.sync(action, window, cx)),
                        ),
                );
            }
        }
        row = row.child(div().flex_1());
        if let Some(repo) = repository
            && repo.remotes.len() > 1
            && let Some(remote) = self.push_remote(repo)
        {
            row = row.child(self.remote_menu(repo, remote, cx));
        }
        row.child(
            tool("left", IconName::PanelLeft, "切换分支面板")
                .on_click(cx.listener(|s, _, _, cx| s.toggle(menus::Panel::Left, cx))),
        )
        .child(
            tool("bottom", IconName::PanelBottom, "切换输出与命令行面板")
                .on_click(cx.listener(|s, _, _, cx| s.toggle(menus::Panel::Output, cx))),
        )
        .child(
            tool("right", IconName::PanelRight, "切换变更面板")
                .on_click(cx.listener(|s, _, _, cx| s.toggle(menus::Panel::Right, cx))),
        )
    }

    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_6()
            .child(
                div()
                    .id("welcome-logo")
                    .test_support()
                    .role(Role::Image)
                    .aria_label("repowing")
                    .size(px(96.))
                    .flex_none()
                    .child(img(LOGO.clone()).size_full()),
            )
            .child(
                h_flex()
                    .w_full()
                    .max_w(px(800.))
                    .min_h_0()
                    .items_stretch()
                    .gap_8()
                    .child(self.welcome_actions(cx))
                    .child(self.recent_list(cx)),
            )
    }

    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::base::ElementExt as _;
        use std::{cell::Cell, rc::Rc};
        // Preserve the kit's handle drag and hover behavior. The horizontal
        // group shares one renderer for both dividers, even with a side hidden.
        let middle_x = Rc::new(Cell::new(px(0.)));
        let appearance = gpui_kit::component::resizable::resize_handle_appearance();
        let owner = cx.weak_entity();
        let divider: gpui_kit::base::ResizeHandleRenderer = Rc::new({
            let middle_x = middle_x.clone();
            move |handle, w, cx| {
                let horizontal = handle.axis() == Axis::Horizontal;
                let owner = owner.clone();
                let middle_x = middle_x.clone();
                let line = appearance(handle, w, cx)?;
                Some(
                    div()
                        .flex_none()
                        .relative()
                        .when(horizontal, |d| d.w(px(1.)).h_full())
                        .when(!horizontal, |d| d.h(px(1.)).w_full())
                        .child(line)
                        .child(
                            div()
                                .absolute()
                                .when(horizontal, |d| d.left(px(-4.)).top_0().w(px(9.)).h_full())
                                .when(!horizontal, |d| d.top(px(-4.)).left_0().h(px(9.)).w_full())
                                .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                                    if event.click_count != 2 {
                                        return;
                                    }
                                    let _ = owner.update(cx, |s, cx| {
                                        if !horizontal {
                                            s.layout.output_height = Some(240.);
                                        } else if event.position.x < middle_x.get() {
                                            s.layout.left_width = Some(232.);
                                        } else {
                                            s.layout.right_width = Some(360.);
                                        }
                                        s.layout_id += 1;
                                        s.persist(cx);
                                    });
                                }),
                        )
                        .into_any_element(),
                )
            }
        });
        let center = if self.repo.is_none() {
            self.welcome(cx).into_any_element()
        } else if let Some(merge) = self.active_merge() {
            self.merge_panel(merge, cx).into_any_element()
        } else if let Some(tab) = self.tabs.current() {
            self.file_panel(tab, cx)
        } else if let Some(page) = &self.management {
            self.management_panel(page, window, cx)
        } else {
            self.history_panel(cx).into_any_element()
        };
        let center = self.with_file_tabs(center, cx);
        let middle = v_resizable(("middle", self.layout_id))
            .with_handle_appearance(divider.clone())
            .on_resize(cx.listener(|s, group: &Entity<ResizableState>, _, cx| {
                if !s.layout.hide_output
                    && let Some(h) = group.read(cx).sizes().get(1)
                {
                    s.layout.output_height = Some(f32::from(*h));
                    s.persist(cx);
                }
            }))
            .child(
                resizable_panel()
                    .size_range(px(250.)..Pixels::MAX)
                    .child(center),
            )
            .child(
                resizable_panel()
                    .size(px(self
                        .layout
                        .output_height
                        .unwrap_or(164.)
                        .clamp(self.output_min_height(), 500.)))
                    .fixed()
                    .size_range(px(self.output_min_height())..px(500.))
                    .visible(
                        !self.layout.hide_output
                            && (self.repo.is_some() || !self.output.is_empty()),
                    )
                    .child(self.output_panel(cx)),
            );
        let Some(repo) = self.repo.as_ref() else {
            return middle.into_any_element();
        };
        h_resizable(("workbench", self.layout_id))
            .with_handle_appearance(divider)
            .on_resize(cx.listener(|s, group: &Entity<ResizableState>, _, cx| {
                if let [left, _, right] = group.read(cx).sizes().as_slice() {
                    if !s.layout.hide_left {
                        s.layout.left_width = Some(f32::from(*left));
                    }
                    if !s.layout.hide_right {
                        s.layout.right_width = Some(f32::from(*right));
                    }
                    s.persist(cx);
                }
            }))
            .child(
                resizable_panel()
                    .size(px(self.layout.left_width.unwrap_or(232.).clamp(180., 360.)))
                    .fixed()
                    .size_range(px(180.)..px(360.))
                    .visible(!self.layout.hide_left)
                    .child(self.sidebar(repo, cx)),
            )
            .child(
                resizable_panel().size_range(px(390.)..Pixels::MAX).child(
                    div()
                        .id("middle-panel")
                        .test_support()
                        .size_full()
                        .on_prepaint(move |bounds, _, _| middle_x.set(bounds.center().x))
                        .child(middle),
                ),
            )
            .child(
                resizable_panel()
                    .size(px(self
                        .layout
                        .right_width
                        .unwrap_or(360.)
                        .clamp(260., 560.)))
                    .fixed()
                    .size_range(px(260.)..px(560.))
                    .visible(!self.layout.hide_right)
                    .child(self.changes(repo, cx)),
            )
            .into_any_element()
    }
}

fn tool(id: impl Into<ElementId>, icon: IconName, tip: impl Into<SharedString>) -> Button {
    ui::button(id)
        .ghost()
        .small()
        .icon(Icon::new(icon))
        .tooltip(tip)
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use crate::ui::menu::ContextMenuExt;
        self.resume_focus_refresh(window, cx);
        self.sync_code_font(cx);
        self.sync_diagnostics(cx);
        self.sync_busy_editor(window, cx);
        self.sync_busy_message(window, cx);
        self.sync_line_history(window, cx);
        #[cfg(target_os = "macos")]
        self.sync_menus(window, cx);
        let status = self
            .busy
            .or_else(|| self.view_load.as_ref()?.status)
            .unwrap_or(&self.status)
            .to_owned();
        let root = v_flex()
            .size_full()
            .overflow_hidden()
            .capture_key_down(cx.listener(Self::workbench_shortcut))
            .capture_key_down(cx.listener(Self::review_shortcuts))
            .on_scroll(cx.listener(|s, _, _, cx| s.dismiss_line_history(cx)))
            .text_size(px(f32::from(self.prefs.font_px())))
            .font_family(crate::theme::UI_FONT)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground);
        #[cfg(not(target_os = "macos"))]
        let root = root.child(
            TitleBar::new()
                .on_close_window(cx.listener(|s, _, w, cx| s.exit(w, cx)))
                .child(
                    h_flex()
                        .gap(ui::SPACE)
                        .child(
                            img(LOGO.clone())
                                .id("title-logo")
                                .test_support()
                                .role(Role::Image)
                                .aria_label("repowing")
                                .size(px(24.))
                                .flex_none(),
                        )
                        .when(!self.refresh_required, |d| d.child(self.menus(cx))),
                ),
        );
        root.when(!self.refresh_required, |d| d.child(self.toolbar(cx)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(if self.refresh_required {
                        v_flex()
                            .size_full()
                            .items_center()
                            .justify_center()
                            .gap_3()
                            .child("操作后未能读取最新状态，请重新加载仓库")
                            .child(self.status.clone())
                            .child(
                                ui::button("retry-snapshot")
                                    .primary()
                                    .label("重新加载")
                                    .disabled(self.busy.is_some())
                                    .on_click(cx.listener(|s, _, w, cx| s.refresh(w, cx))),
                            )
                            .child(
                                ui::button("leave-stale")
                                    .label("返回欢迎页")
                                    .disabled(self.busy.is_some())
                                    .on_click(cx.listener(|s, _, w, cx| s.switch(None, w, cx))),
                            )
                            .into_any_element()
                    } else {
                        self.body(window, cx)
                    }),
            )
            .child(
                h_flex()
                    .flex_none()
                    .h(ui::STATUS_HEIGHT)
                    .px_3()
                    .gap_3()
                    .text_size(px(12.))
                    .bg(if self.failed {
                        cx.theme().button_danger
                    } else {
                        cx.theme().status_bar
                    })
                    .text_color(cx.theme().primary_foreground)
                    .when_some(self.repo.as_ref(), |bar, r| {
                        bar.child(Icon::new(IconName::GitBranch).small())
                            .child(
                                div()
                                    .max_w(relative(0.24))
                                    .text_ellipsis()
                                    .child(r.branch.clone()),
                            )
                            .when_some(
                                r.branches.iter().find(|b| self.history.shows_branch(b)),
                                |bar, branch| {
                                    bar.when_some(branch.sync.as_ref(), |bar, sync| {
                                        let tip = branches::sync_label(branch, sync);
                                        bar.when(!branch.current, |bar| {
                                            bar.child(
                                                div()
                                                    .max_w(relative(0.2))
                                                    .text_ellipsis()
                                                    .child(format!("浏览 {}", branch.name)),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id("selected-branch-sync")
                                                .test_support()
                                                .role(Role::Label)
                                                .aria_label(tip.clone())
                                                .flex_none()
                                                .whitespace_nowrap()
                                                .tooltip(move |w, cx| {
                                                    Tooltip::new(tip.clone()).build(w, cx)
                                                })
                                                .child(format!(
                                                    "↓{}  ↑{}",
                                                    sync.behind, sync.ahead
                                                )),
                                        )
                                    })
                                },
                            )
                            .child(format!("{} 个更改", r.files.len()))
                    })
                    .child(
                        div()
                            .id("status-message")
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .when(self.failed, |d| {
                                d.cursor_pointer()
                                    .tooltip(|w, cx| Tooltip::new("查看错误日志").build(w, cx))
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.show_logs();
                                        cx.notify();
                                    }))
                            })
                            .child(status),
                    )
                    .when(self.task_id.is_some(), |bar| {
                        bar.child(
                            ui::button("cancel-task")
                                .xsmall()
                                .danger()
                                .label("取消 Git 任务")
                                .on_click(cx.listener(|s, _, _, cx| {
                                    if let Some(id) = &s.task_id {
                                        if let Err(error) = s.backend.git_tasks.cancel(id) {
                                            s.error(error);
                                        }
                                        cx.notify();
                                    }
                                })),
                        )
                    })
                    .when_some(self.repo.as_ref(), |bar, repo| {
                        let path = repo.path.clone();
                        let owner = menus::Menu(cx.weak_entity(), self.layout_id);
                        bar.child(
                            div()
                                .id("repository-path")
                                .test_support()
                                .role(Role::Label)
                                .aria_label(path.clone())
                                .min_w_0()
                                .max_w(relative(0.36))
                                .text_ellipsis()
                                .child(path.clone())
                                .context_menu(&self.popup, move |menu, _, _| {
                                    menu.item(owner.action("复制仓库路径", |s, _, cx| {
                                        if let Some(repo) = &s.repo {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                repo.path.clone(),
                                            ));
                                            s.notice(Notice::Success, "已复制仓库路径");
                                            cx.notify();
                                        }
                                    }))
                                })
                                .tooltip(move |w, cx| Tooltip::new(path.clone()).build(w, cx)),
                        )
                    })
                    .child(self.version.clone()),
            )
            .children(self.line_history_panel(window, cx))
            .child(self.popup.clone())
            .child(
                self.toasts
                    .layer(ui::STATUS_HEIGHT + self.terminal_input_height()),
            )
    }
}
