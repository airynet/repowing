use super::*;
use crate::{ui, workbench::Notice};
use gpui_kit::{
    Corners, Edges, Focusable,
    base::{ReduceMotionPreference, set_reduce_motion_preference},
    component::{ActiveTheme, ThemeMode, WindowExt},
};
use std::time::Duration;

fn tick(cx: &mut TestAppContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn file_and_history_tabs_paint_only_square_frames_and_the_hovered_close_button(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    let file = ("file-tab", 0usize);
    let frame = ("tab-frame", 0usize);
    let close = ("close-tab", 0usize);
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        app.act(cx, |_, w, cx| crate::theme::apply(mode, 13, w, cx));
        app.click(cx, file);
        for history in [false, true] {
            if history {
                app.click(cx, "return-workbench");
            }
            app.frame(cx, |w, cx| w.hover(file, cx));
            app.frame(cx, |w, cx| {
                let scale = w.scale_factor();
                let row = w.find(frame).bounds();
                let home = w.find("history-tab-frame").bounds();
                let title = w.find(file).bounds();
                assert_eq!(row.size.height, home.size.height);
                assert_eq!(row.top(), home.top());
                assert_eq!(
                    title.size.height,
                    w.find("return-workbench").bounds().size.height
                );
                let paint = w.painted_quads();
                let expected = if history {
                    cx.theme().list_hover
                } else {
                    cx.theme().tab_active
                };
                assert!(paint.iter().any(|q| q.bounds == row.scale(scale)
                    && q.background == expected.into()
                    && q.corner_radii == Corners::all(px(0.)).scale(scale)));
                assert!(!paint.iter().any(|q| q.bounds == title.scale(scale)
                    && q.background != cx.theme().transparent.into()));
                if history {
                    assert!(paint.iter().any(|q| q.bounds == home.scale(scale)
                        && q.background == cx.theme().tab_active.into()
                        && q.corner_radii == Corners::all(px(0.)).scale(scale)));
                }
            });
        }
        app.frame(cx, |w, cx| w.hover(close, cx));
        app.frame(cx, |w, cx| {
            let bounds = w.find(close).bounds().scale(w.scale_factor());
            assert!(
                w.painted_quads()
                    .iter()
                    .any(|q| q.bounds == bounds && q.background != cx.theme().transparent.into())
            );
        });
        app.click(cx, ("commit", 0usize));
        app.frame(cx, |w, cx| {
            let scale = w.scale_factor();
            let row = w.find(("commit", 0usize)).bounds().scale(scale);
            assert!(w.painted_quads().iter().any(|q| q.bounds == row
                && q.background == cx.theme().list_active.into()
                && q.corner_radii == Corners::all(px(0.)).scale(scale)));
        });
    }
}

fn check_panel_bars(w: &Window, cx: &App, center: &'static str) {
    let theme = cx.theme();
    let scale = w.scale_factor();
    let paint = w.painted_quads();
    let sidebar = w.find("sidebar-tab-bar").bounds();
    let middle = w.find("middle-panel").bounds();
    let header = w.find(center).bounds();
    let right = w.find("right-tab-bar").bounds();
    let output = w.find("output-tab-bar").bounds();
    assert_eq!(header.left(), middle.left());
    assert_eq!(header.right(), middle.right());
    assert_eq!(header.top(), middle.top());
    assert_eq!(header.size.height, px(36.));
    for side in [sidebar, right] {
        assert_eq!(side.top(), header.top());
        assert_eq!(side.bottom(), header.bottom());
    }
    assert_eq!(w.find("logs").bounds().top(), output.bottom());
    assert_ne!(theme.tab_bar, theme.sidebar);
    assert_ne!(theme.tab_bar, theme.background);
    for bar in [sidebar, header, right, output] {
        assert!(
            paint
                .iter()
                .any(|q| q.bounds == bar.scale(scale) && q.background == theme.tab_bar.into())
        );
        // GPUI paints a square border as a solid quad clipped to its edge.
        let mut line = bar;
        line.origin.y = bar.bottom() - px(1.);
        line.size.height = px(1.);
        assert!(
            paint
                .iter()
                .any(|q| q.content_mask.bounds == line.scale(scale)
                    && q.background == theme.border.into())
        );
    }
}

#[gpui_kit::test]
fn panel_headers_align_with_and_without_file_tabs(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    for (mode, size) in [(ThemeMode::Light, 11), (ThemeMode::Dark, 16)] {
        app.act(cx, |_, w, cx| crate::theme::apply(mode, size, w, cx));
        for (tab, search) in [
            ("show-branches", "branch-search"),
            ("show-files", "directory-search"),
        ] {
            app.click(cx, tab);
            app.frame(cx, |w, cx| {
                check_panel_bars(w, cx, "history-header");
                let sidebar = w.find("sidebar-tab-bar").bounds();
                assert_eq!(w.find(search).bounds().top() - sidebar.bottom(), ui::GAP);
                let header = w.find("history-header").bounds();
                assert_eq!(header.bottom(), w.find(("commit", 0usize)).bounds().top());
                let field = w.find("search").bounds();
                assert!(field.top() > header.top() && field.bottom() < header.bottom());
            });
        }
        app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
        app.frame(cx, |w, cx| check_panel_bars(w, cx, "file-tab-bar"));
        app.click(cx, "return-workbench");
        app.frame(cx, |w, cx| {
            check_panel_bars(w, cx, "file-tab-bar");
            let toolbar = w.find("history-header").bounds();
            assert_eq!(toolbar.top(), w.find("file-tab-bar").bounds().bottom());
            assert!(
                !w.painted_quads()
                    .iter()
                    .any(|q| q.bounds == toolbar.scale(w.scale_factor())
                        && q.background == cx.theme().tab_bar.into())
            );
        });
        app.click(cx, ("close-tab", 0usize));
        app.frame(cx, |w, cx| check_panel_bars(w, cx, "history-header"));
    }
    app.act(cx, |s, w, cx| {
        s.manage(crate::workbench::management::Request::Tags, w, cx)
    });
    app.frame(cx, |w, cx| check_panel_bars(w, cx, "management-header"));
}

#[gpui_kit::test]
fn theme_controls_and_menu_geometry_follow_both_modes(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    for (mode, size) in [(ThemeMode::Light, 11), (ThemeMode::Dark, 16)] {
        app.act(cx, |_, w, cx| crate::theme::apply(mode, size, w, cx));
        app.click(cx, "branch-search");
        app.frame(cx, |w, cx| {
            let t = cx.theme();
            assert!(!t.focus_ring && !t.shadow);
            assert_eq!((t.radius, t.radius_lg), (px(4.), px(4.)));
            assert_eq!(t.button_primary, t.primary);
            assert_eq!(t.button_primary_hover, t.primary_hover);
            assert_eq!(t.button_primary_active, t.primary_active);
            assert_eq!(t.tokens.button_primary.color, t.button_primary);
            assert_eq!(t.tokens.button_danger.color, t.button_danger);
            assert_eq!(t.tokens.button_hover.color, t.secondary_hover);
            assert_ne!(t.button_primary, t.button_danger);
            assert_ne!(t.list_active, t.list_hover);
            let scale = w.scale_factor();
            let input = w.find("branch-search").bounds().scale(scale);
            assert!(
                w.painted_quads().iter().any(|q| q.bounds == input
                    && q.border_color == t.ring
                    && q.corner_radii == Corners::all(px(4.)).scale(scale)),
                "the focused field should only change border color"
            );
            #[cfg(not(target_os = "macos"))]
            {
                let logo = w.find("title-logo").bounds();
                let file = w.find("file-menu").bounds();
                let repo = w.find("repo-menu").bounds();
                let view = w.find("view-menu").bounds();
                assert!(
                    crate::workbench::LOGO
                        .clone()
                        .get_render_image(w, cx)
                        .is_some()
                );
                assert_eq!(file.left() - logo.right(), ui::SPACE);
                assert_eq!(repo.left() - file.right(), px(4.));
                assert_eq!(view.left() - repo.right(), px(4.));
            }
            #[cfg(target_os = "macos")]
            {
                for id in ["title-logo", "file-menu", "repo-menu", "view-menu"] {
                    assert!(w.try_find(id).is_none());
                }
                // The headless GPUI text system substitutes its virtual font.
                assert_eq!(crate::theme::MONO_FONT, "Menlo");
                assert_eq!(t.font_family.as_ref(), ".SystemUIFont");
                assert!(matches!(
                    t.mono_font_family.as_ref(),
                    "Menlo" | ".SystemUIFont"
                ));
            }
            assert!(w.find("new-branch").visible());
            assert!(w.try_find("head").is_none());
            assert!(app.view.read(cx).filter.focus_handle(cx).is_focused(w));
        });
        let (i, _) = app.branch(cx, "main");
        app.frame(cx, |w, cx| w.right_click(("branch", i), cx));
        app.frame(cx, |w, cx| {
            let mut menu = w.within("popup-menu");
            let first = menu.find_by_label("从此分支新建");
            menu.hover(first.path().last().unwrap().clone(), cx);
        });
        app.frame(cx, |w, cx| {
            let menu = w.find("popup-menu").bounds();
            let row = w
                .within("popup-menu")
                .elements()
                .into_iter()
                .find(|item| item.selected() == Some(true))
                .expect("hover must select a row")
                .bounds();
            assert_eq!(row.left(), menu.left() + px(1.));
            assert_eq!(row.right(), menu.right() - px(1.));
            let scale = w.scale_factor();
            let highlight = w
                .painted_quads()
                .into_iter()
                .find(|q| q.bounds == row.scale(scale))
                .expect("whole row highlight");
            assert_eq!(highlight.corner_radii, Corners::all(px(0.)).scale(scale));
            assert_eq!(highlight.border_widths, Edges::all(px(0.)).scale(scale));
            w.press("escape", cx);
        });
        app.frame(cx, |w, cx| {
            assert!(w.try_find("popup-menu").is_none());
            assert!(app.view.read(cx).filter.focus_handle(cx).is_focused(w));
        });
    }
}

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn title_bar_menu_clicks_stay_in_the_app_and_switch_lists(cx: &mut TestAppContext) {
    use gpui_kit::{InputEvent, MouseButton, MouseDownEvent, MouseUpEvent};

    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    for (id, label) in [
        ("file-menu", "打开仓库"),
        ("repo-menu", "固定当前仓库"),
        ("view-menu", "重置面板布局"),
    ] {
        app.frame(cx, |w, cx| {
            w.hover(id, cx);
            let button = w.find(id).bounds();
            let position = button.center();
            let press = w.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            // Windows can take over the drag and swallow the release on a caption press.
            assert!(!press.propagate, "{id} passed the press to the title bar");
            w.draw(cx).clear(cx);
            w.dispatch_event(
                MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            w.draw(cx).clear(cx);
            assert_eq!(w.find(id).expanded(), Some(true));
            let panel = w.find("popup-menu").bounds();
            assert_eq!(panel.left(), button.left().round());
            assert_eq!(panel.top(), (button.bottom() + ui::GAP).round());
            assert!(w.within("popup-menu").find_by_label(label).visible());
            let items = w.within("popup-menu").elements();
            let labels: Vec<_> = items.iter().filter_map(|item| item.label()).collect();
            for label in &labels {
                assert!(
                    !label.ends_with('…') && !label.ends_with("..."),
                    "unexpected trailing ellipsis in {id} item {label:?}"
                );
            }
            if id == "file-menu" {
                assert!(labels.ends_with(&["设置", "关闭仓库", "退出"]));
                assert!(!labels.contains(&"默认打开方式"));
            } else if id == "repo-menu" {
                for removed in ["本地分支管理", "仅提交已暂存的更改", "编辑提交模板"]
                {
                    assert!(!labels.contains(&removed));
                }
            } else if id == "view-menu" {
                for removed in [
                    "命令面板",
                    "分支面板",
                    "变更面板",
                    "输出面板",
                    "浅色主题",
                    "自定义快捷键",
                ] {
                    assert!(!labels.contains(&removed));
                }
                assert!(labels.contains(&"重置面板布局"));
                assert!(labels.contains(&"打开命令行") && labels.contains(&"新建命令行"));
            }
        });
    }
    app.click(cx, "file-menu");
    app.frame(cx, |w, cx| {
        let mut menu = w.within("popup-menu");
        let item = menu.find_by_label("设置");
        menu.click(item.path().last().unwrap().clone(), cx);
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find("popup-menu").is_none());
        assert!(w.find("theme-light").visible());
    });
}

#[gpui_kit::test]
fn form_validation_keeps_the_draft_and_does_not_open_a_second_modal(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    cx.update(|cx| set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx));
    app.click(cx, "filters");
    app.input(cx, "author", "repowing");
    app.input(cx, "since", "2026-02-30");
    app.click(cx, "ok");
    app.frame(cx, |w, cx| {
        assert!(w.has_active_dialog(cx));
        assert_eq!(
            w.find("since").bounds().top() - w.find("author").bounds().bottom(),
            ui::SPACE
        );
        assert!(
            w.find(("toast", 1usize))
                .label()
                .unwrap()
                .contains("YYYY-MM-DD")
        );
        w.click(("toast-close", 1usize), cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.try_find(("toast", 1usize)).is_none());
        assert!(w.has_active_dialog(cx));
        w.press("secondary-a", cx);
        w.input("2020-01-01", cx);
    });
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        assert_eq!(s.query.filters.author, "repowing");
        assert_eq!(s.query.filters.since, "2020-01-01");
    });
    app.frame(cx, |w, cx| assert!(!w.has_active_dialog(cx)));
}

#[gpui_kit::test]
fn error_details_are_available_after_the_toast_expires(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let app = Session::new(cx, tmp.path(), None);
    cx.update(|cx| set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx));
    app.act(cx, |s, _, cx| {
        s.layout.hide_output = true;
        s.error(repowing_core::model::AppError::new(
            "读取失败",
            "Git details",
        ));
        cx.notify();
    });
    app.frame(cx, |w, cx| {
        assert_eq!(w.find(("toast", 1usize)).label(), Some("读取失败"));
        assert!(app.view.read(cx).layout.hide_output);
    });
    tick(cx, 3000);
    app.click(cx, "status-message");
    app.frame(cx, |w, cx| {
        assert!(w.try_find(("toast", 1usize)).is_none());
        let state = app.view.read(cx);
        assert!(!state.layout.hide_output);
        assert!(state.output.contains("Git details"));
    });
}

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn submenus_support_pointer_keyboard_and_dismissal(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let app = Session::new(cx, tmp.path(), None);
    app.click(cx, "view-menu");
    app.frame(cx, |w, cx| {
        let mut root = w.within("popup-menu");
        let submenu = root.find_by_label("界面和命令行字号");
        root.hover(submenu.path().last().unwrap().clone(), cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.find(("popup-submenu", 1usize)).visible());
        w.press("right", cx);
        w.press("end", cx);
        w.press("enter", cx);
    });
    app.check(cx, |s, _| assert_eq!(s.prefs.font_px(), 16));
    app.click(cx, "view-menu");
    app.click(cx, "view-menu");
    app.frame(cx, |w, _| assert!(w.try_find("popup-menu").is_none()));
    app.click(cx, "file-menu");
    app.click(cx, "view-menu");
    app.frame(cx, |w, cx| {
        let mut root = w.within("popup-menu");
        let submenu = root.find_by_label("界面和命令行字号");
        root.hover(submenu.path().last().unwrap().clone(), cx);
    });
    app.frame(cx, |w, cx| {
        let mut submenu = w.within(("popup-submenu", 1usize));
        let choice = submenu.find_by_label("13 px");
        submenu.click(choice.path().last().unwrap().clone(), cx);
    });
    app.check(cx, |s, _| assert_eq!(s.prefs.font_px(), 13));
    app.frame(cx, |w, _| assert!(w.try_find("popup-menu").is_none()));
}

#[gpui_kit::test]
fn reminders_stack_close_and_expire_independently_without_stealing_focus(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let app = Session::new(cx, tmp.path(), None);
    cx.update(|cx| set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx));
    app.act(cx, |s, _, _| s.toasts.show(Notice::Info, "first"));
    tick(cx, 1000);
    app.act(cx, |s, _, _| {
        s.toasts.show(Notice::Success, "second");
        s.toasts.show(Notice::Warning, "third");
    });
    app.frame(cx, |w, cx| {
        let first = w.find(("toast", 1usize)).bounds();
        let next = w.find(("toast", 2usize)).bounds();
        let last = w.find(("toast", 3usize)).bounds();
        assert!(first.bottom() < next.top() && next.bottom() < last.top());
        assert_eq!(last.left(), ui::PADDING);
        assert_eq!(
            last.bottom(),
            w.viewport_size().height - ui::STATUS_HEIGHT - ui::INSET
        );
        assert!(app.view.read(cx).recent_focus.is_focused(w));
        w.click(("toast-close", 2usize), cx);
    });
    tick(cx, 1999);
    app.frame(cx, |w, cx| {
        assert_eq!(w.find(("toast", 1usize)).label(), Some("first"));
        assert!(w.try_find(("toast", 2usize)).is_none());
        assert!(app.view.read(cx).recent_focus.is_focused(w));
    });
    tick(cx, 1);
    app.frame(cx, |w, _| {
        assert!(w.try_find(("toast", 1usize)).is_none());
        assert_eq!(w.find(("toast", 3usize)).label(), Some("third"));
    });
    tick(cx, 1000);
    app.frame(cx, |w, _| assert!(w.try_find(("toast", 3usize)).is_none()));
}

#[gpui_kit::test]
fn closing_a_dangerous_dialog_cancels_and_returns_focus(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let app = Session::new(cx, tmp.path(), None);
    app.act(cx, |s, w, cx| {
        s.confirm_as(
            gpui_kit::component::button::ButtonVariant::Danger,
            "删除？",
            &"long detail\n".repeat(200),
            w,
            cx,
            |_, _, _| panic!("closed dialog accepted"),
        );
    });
    app.frame(cx, |w, cx| {
        assert!(w.has_active_dialog(cx));
        assert!(w.find(("decision-action", 1usize)).visible());
        w.within("surface").click("close", cx);
    });
    app.frame(cx, |w, cx| {
        assert!(!w.has_active_dialog(cx));
        assert!(app.view.read(cx).busy.is_none());
        assert!(app.view.read(cx).recent_focus.is_focused(w));
    });
}
