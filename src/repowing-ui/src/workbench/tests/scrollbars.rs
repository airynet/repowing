use super::*;
use gpui_kit::{
    Pixels, Point,
    component::{ActiveTheme, ThemeMode, scroll::ScrollbarHandle},
    point,
};

fn thumb_at(w: &Window, cx: &App, position: Point<Pixels>) -> bool {
    let p = position.scale(w.scale_factor());
    w.painted_quads().iter().any(|q| {
        q.bounds.contains(&p)
            && (q.background == cx.theme().tokens.scrollbar_thumb.background
                || q.background == cx.theme().tokens.scrollbar_thumb_hover.background)
    })
}

fn drag_from_top(w: &mut Window, cx: &mut App, right: Pixels, top: Pixels, to: Pixels) {
    let start = point(right - px(8.), top + px(12.));
    assert!(thumb_at(w, cx, start), "missing scrollbar at {start:?}");
    w.drag(start, point(start.x, to), cx);
}

#[gpui_kit::test]
fn tree_scrollbars_move_independently_without_activating_rows(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let base = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    for i in 0..64 {
        fs::write(dir.join(format!("row-{i:02}")), "original\n").unwrap();
    }
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "many files"]);
    let head = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    for i in 0..64 {
        fs::write(dir.join(format!("row-{i:02}")), "changed\n").unwrap();
    }
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.act(cx, |s, _, cx| {
        let branches = &mut s.repo.as_mut().unwrap().branches;
        let first = branches[0].clone();
        branches.extend((0..64).map(|i| crate::workbench::Branch {
            name: format!("topic-{i:02}"),
            current: false,
            ..first.clone()
        }));
        cx.notify();
    });
    let drag = |cx: &mut TestAppContext, scroll: gpui_kit::UniformListScrollHandle| {
        app.frame(cx, |w, cx| {
            let area = scroll.viewport_bounds();
            drag_from_top(w, cx, area.right(), area.top(), area.bottom());
        });
        assert!(scroll.offset().y < -px(100.));
    };
    let (branches, changes) = cx.update(|cx| {
        let s = app.view.read(cx);
        (s.branch_scroll.clone(), s.change_scroll.clone())
    });
    drag(cx, branches.clone());
    let position = branches.offset();
    assert_eq!(changes.offset().y, px(0.));
    drag(cx, changes.clone());
    assert_eq!(branches.offset(), position);
    app.click(cx, "show-files");
    app.frame(cx, |w, cx| {
        let first = w.find(("directory-item", 0usize)).bounds();
        drag_from_top(w, cx, first.right(), first.top(), first.top() + px(220.));
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find(("directory-item", 0usize)).is_none())
    });
    app.check(cx, |s, _| {
        assert!(s.file_selection.is_none() && s.tabs.current().is_none());
        assert!(s.history.revision.is_none());
    });

    app.click(cx, ("commit", 0usize));
    let detail = cx.update(|cx| app.view.read(cx).active_detail().unwrap().scroll.clone());
    drag(cx, detail);
    app.check(cx, |s, _| assert!(s.tabs.current().is_none()));
    app.act(cx, |s, w, cx| {
        s.compare_changes(base, head, "row-00".into(), w, cx)
    });
    let comparison = cx.update(|cx| {
        app.view
            .read(cx)
            .active_comparison()
            .unwrap()
            .scroll
            .clone()
    });
    drag(cx, comparison);
    app.check(cx, |s, _| {
        assert_eq!(s.active_comparison().unwrap().selected, Some(0))
    });
}

#[gpui_kit::test]
fn recent_scrollbar_tracks_overflow_and_leaves_remove_accessible(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let app = Session::new(cx, tmp.path(), None);
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        app.act(cx, |s, w, cx| {
            crate::theme::apply(mode, 13, w, cx);
            s.prefs.recent = vec!["D:/first".into()];
            cx.notify();
        });
        app.frame(cx, |w, cx| {
            let area = w.find("recent").bounds();
            assert!(!thumb_at(
                w,
                cx,
                point(area.right() - px(8.), area.top() + px(12.))
            ));
        });
        app.act(cx, |s, _, cx| {
            s.prefs
                .recent
                .extend((1..20).map(|i| format!("D:/repo-{i}")));
            cx.notify();
        });
        app.frame(cx, |w, cx| {
            let area = w.find("recent").bounds();
            assert!(w.find(("forget", 0usize)).bounds().right() <= area.right() - px(16.));
            drag_from_top(w, cx, area.right(), area.top(), area.center().y);
        });
        app.check(cx, |s, _| {
            assert!(s.recent_scroll.offset().y < -px(30.));
            assert_eq!(s.prefs.recent.len(), 20);
        });
        app.frame(cx, |w, cx| w.press("home", cx));
        app.click(cx, ("forget", 0usize));
        app.check(cx, |s, _| assert_eq!(s.prefs.recent.len(), 19));
    }
}

#[gpui_kit::test]
fn management_scrollbars_keep_position_on_redraw_and_reset_between_pages(cx: &mut TestAppContext) {
    use crate::workbench::management::Page;
    use repowing_core::model::{GitTag, Remote};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    let show = |cx: &mut TestAppContext, page| {
        app.act(cx, |s, _, cx| {
            s.management = Some(page);
            cx.notify();
        });
    };
    let tags = (0..40).map(|i| GitTag {
        name: format!("v{i}"),
        oid: "a".repeat(40),
        hash: "a".repeat(8),
        annotation: None,
        commit: true,
    });
    show(cx, Page::Tags(tags.collect()));
    app.frame(cx, |w, cx| {
        let area = w.find("middle-panel").bounds();
        let first = w.find(("tag-history", 0usize)).bounds();
        drag_from_top(w, cx, area.right(), first.top(), area.bottom());
    });
    app.act(cx, |_, _, cx| cx.notify());
    app.frame(cx, |w, _| {
        assert!(w.try_find(("tag-history", 0usize)).is_none());
        assert!(w.find(("tag-history", 39usize)).visible());
    });
    app.input(cx, "tag-filter", "v39");
    app.frame(cx, |w, cx| {
        let area = w.find("middle-panel").bounds();
        let first = w.find(("tag-history", 39usize)).bounds();
        assert!(!thumb_at(
            w,
            cx,
            point(area.right() - px(8.), first.center().y)
        ));
    });

    let remotes = (0..20).map(|i| Remote {
        name: format!("remote-{i}"),
        url: String::new(),
        push_url: String::new(),
        fetch_urls: vec![],
        push_urls: vec![],
    });
    show(cx, Page::Remotes(remotes.collect()));
    app.frame(cx, |w, cx| {
        let area = w.find("middle-panel").bounds();
        let first = w.find("add-remote").bounds();
        drag_from_top(w, cx, area.right(), first.top(), area.bottom());
    });
    app.frame(cx, |w, _| {
        assert!(!w.find(("remote-card", 0usize)).visible());
        assert!(w.find(("remote-card", 19usize)).visible());
    });
}

#[gpui_kit::test]
fn quick_open_scrollbar_moves_only_results_and_disappears_after_filtering(cx: &mut TestAppContext) {
    use gpui_kit::base::{ReduceMotionPreference, set_reduce_motion_preference};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    for i in 0..40 {
        fs::write(dir.join(format!("sample-{i:02}")), "file").unwrap();
    }
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    // Check the final thumb color and position, independent of the dialog's fade and slide.
    cx.update(|cx| set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx));
    app.frame(cx, |w, cx| w.press("secondary-p", cx));
    app.frame(cx, |w, cx| {
        let input = w.find("picker-input").bounds();
        let first = w.find(("picker-row", 0usize)).bounds();
        drag_from_top(w, cx, first.right(), first.top(), first.top() + px(180.));
        w.render_frame(cx);
        assert_eq!(w.find("picker-input").bounds(), input);
        assert!(!w.find(("picker-row", 0usize)).visible());
    });
    app.input(cx, "picker-input", "sample-39");
    app.frame(cx, |w, cx| {
        let row = w.find(("picker-row", 0usize));
        assert!(row.visible());
        assert!(!thumb_at(
            w,
            cx,
            point(row.bounds().right() - px(8.), row.bounds().center().y)
        ));
        w.press("enter", cx);
    });
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "sample-39")
    });
}
