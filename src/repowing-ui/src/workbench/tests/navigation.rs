use super::*;

#[gpui_kit::test]
fn refresh_and_view_loads_keep_toolbar_and_drafts_stable(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    git(&dir, &["remote", "add", "origin", "../origin.git"]);
    git(&dir, &["remote", "add", "other", "../other.git"]);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.input(cx, "message", "草稿");
    let buttons = ["fetch", "pull", "push", "push-target", "find", "filters"];
    let check = |w: &mut Window, cx: &mut App| {
        w.render_frame(cx);
        let s = app.view.read(cx);
        assert!(s.busy_message.is_none(), "a read replaced the draft editor");
        buttons.map(|id| {
            let button = w.find(id);
            assert!(button.visible());
            assert_ne!(button.disabled(), Some(true), "{id} flashed disabled");
            button.bounds()
        })
    };
    app.frame(cx, |w, cx| {
        let before = check(w, cx);
        w.press("secondary-r", cx);
        assert!(app.view.read(cx).view_load.is_some());
        assert_eq!(check(w, cx), before);
    });
    app.frame(cx, |w, cx| {
        let before = check(w, cx);
        w.click("find", cx);
        assert_eq!(check(w, cx), before);
    });
    app.frame(cx, |w, cx| {
        let before = check(w, cx);
        w.click(("commit", 0usize), cx);
        assert_eq!(check(w, cx), before);
    });
    app.check(cx, |s, cx| {
        assert!(s.active_detail().is_some());
        assert_eq!(
            s.editor(s.repo.as_ref().unwrap()).read(cx).value().as_str(),
            "草稿"
        );
    });
    app.refresh(cx);
    app.check(cx, |s, _| assert!(s.active_detail().is_some()));
}

#[gpui_kit::test]
fn newer_navigation_and_exclusive_actions_supersede_pending_reads(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    git(&dir, &["remote", "add", "origin", "../origin.git"]);
    git(&dir, &["commit", "--allow-empty", "-m", "second"]);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.frame(cx, |w, cx| {
        w.click(("commit", 0usize), cx);
        w.render_frame(cx);
        w.click(("commit", 1usize), cx);
    });
    app.check(cx, |s, _| {
        assert_eq!(s.active_detail().unwrap().commit.subject, "start");
        assert!(s.view_load.is_none());
    });
    app.frame(cx, |w, cx| {
        w.click(("commit", 0usize), cx);
        w.render_frame(cx);
        w.click("close-detail", cx);
    });
    app.check(cx, |s, _| assert!(s.selected.is_none()));
    app.frame(cx, |w, cx| {
        w.click(("commit", 0usize), cx);
        w.render_frame(cx);
        w.click("push", cx);
        w.render_frame(cx);
        for id in ["fetch", "pull", "push"] {
            assert_eq!(w.find(id).disabled(), Some(true));
        }
    });
    app.check(cx, |s, _| {
        assert!(s.busy.is_some() && s.view_load.is_none());
        assert!(s.selected.is_none());
    });
    app.answer(cx, "取消");
    app.frame(cx, |w, _| assert_ne!(w.find("push").disabled(), Some(true)));
}

#[gpui_kit::test]
fn commit_detail_stays_visible_until_the_next_selection_is_ready(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    git(&dir, &["commit", "--allow-empty", "-m", "second"]);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    app.frame(cx, |w, cx| {
        let bounds = w.find("detail-tab").bounds();
        w.click(("commit", 1usize), cx);
        w.render_frame(cx);
        assert_eq!(w.find("detail-tab").bounds(), bounds);
        assert!(w.try_find("message").is_none());
    });
    app.check(cx, |s, _| {
        assert_eq!(s.active_detail().unwrap().commit.subject, "start");
    });
}

#[test]
fn window_restore_limits_logical_size_to_the_new_monitor() {
    let tmp = tempfile::tempdir().unwrap();
    let load = || Preferences::load(Some(tmp.path().to_owned()));
    let mut prefs = load();
    assert_eq!(prefs.restored_size([1920, 1080]), [1280, 800]);
    prefs.window_size = Some([1720, 980]);
    prefs.maximized = true;
    prefs.save().unwrap();
    let restored = load();
    assert!(restored.maximized);
    assert_eq!(restored.restored_size([1220, 760]), [1220, 760]);
    assert_eq!(restored.restored_size([960, 600]), [1050, 680]);
}

pub(super) fn reactivate(app: &Session, cx: &mut TestAppContext) {
    cx.add_empty_window().update(|w, _| w.activate_window());
    cx.run_until_parked();
    app.frame(cx, |w, _| w.activate_window());
    app.frame(cx, |_, _| {});
}

#[gpui_kit::test]
fn focus_refresh_follows_external_commits_and_preserves_drafts(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    git(&dir, &["commit", "--allow-empty", "-m", "outside"]);
    reactivate(&app, cx);
    app.check(cx, |s, _| {
        assert_eq!(s.history.commits[0].subject, "outside");
        assert!(s.selection.rows.contains(&1));
        assert_eq!(s.selected.as_ref().unwrap().commit.subject, "start");
    });
    app.act(cx, |s, w, cx| {
        s.editor(s.repo.as_ref().unwrap())
            .update(cx, |input, cx| input.set_value("未提交", w, cx));
        s.open_file("base.txt".into(), w, cx);
    });
    app.input(cx, "file-editor", "草稿");
    fs::write(dir.join("base.txt"), "outside").unwrap();
    reactivate(&app, cx);
    app.check(cx, |s, cx| {
        let repo = s.repo.as_ref().unwrap();
        assert_eq!(repo.files.len(), 1);
        assert_eq!(s.editor(repo).read(cx).value().as_str(), "未提交");
        assert_eq!(s.tabs.unsaved(), ["base.txt"]);
        assert_eq!(s.tabs.current().unwrap().path, "base.txt");
    });
    assert_eq!(
        app.decision(cx).unwrap().0,
        "检测到文件内容已变更，是否加载?"
    );
    app.answer(cx, "取消");
    reactivate(&app, cx);
    assert!(app.decision(cx).is_none());
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx), "草稿")
    });
    assert_eq!(fs::read_to_string(dir.join("base.txt")).unwrap(), "outside");
}

#[gpui_kit::test]
fn focus_refresh_defers_while_busy_and_updates_same_status_diff(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "first\n").unwrap();
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 2usize));
    app.act(cx, |s, _, _| s.busy = Some("等待确认"));
    fs::write(dir.join("base.txt"), "second\n").unwrap();
    reactivate(&app, cx);
    app.check(cx, |s, _| {
        assert!(s.focus_pending.is_some());
        assert!(s.tabs.review().unwrap().data.content.contains("+first"));
    });
    app.act(cx, |s, _, cx| {
        s.busy = None;
        cx.notify();
    });
    app.frame(cx, |_, _| {});
    app.check(cx, |s, _| {
        assert!(s.focus_pending.is_none());
        assert!(s.tabs.review().unwrap().data.content.contains("+second"));
    });
    assert!(app.decision(cx).is_none());
}

#[gpui_kit::test]
fn focus_refresh_only_checks_the_active_document_and_never_prompts_for_unopened_files(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let base = dir.join("base.txt");
    let other = dir.join("other.txt");
    fs::write(&other, "before").unwrap();
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    app.input(cx, "file-editor", "draft");
    app.act(cx, |s, w, cx| s.open_file("other.txt".into(), w, cx));
    fs::write(dir.join("not-open.txt"), "unopened").unwrap();
    fs::write(&base, "background").unwrap();
    fs::write(&other, "after!").unwrap();
    reactivate(&app, cx);
    assert!(app.decision(cx).is_none());
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx), "after!");
        assert_eq!(s.tabs.unsaved(), ["base.txt"]);
    });
    app.click(cx, "return-workbench");
    reactivate(&app, cx);
    assert!(app.decision(cx).is_none());
    app.click(cx, ("file-tab", 0usize));
    app.frame(cx, |_, _| {});
    assert!(app.decision(cx).unwrap().1.contains("base.txt"));
    app.answer(cx, "取消");
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx), "draft")
    });
    app.click(cx, "branch-search");
    fs::write(&base, "new change").unwrap();
    app.click(cx, "file-editor");
    app.frame(cx, |_, _| {});
    assert_eq!(
        app.decision(cx).unwrap().0,
        "检测到文件内容已变更，是否加载?"
    );
    app.answer(cx, "确定");
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx), "new change");
        assert!(s.tabs.unsaved().is_empty());
    });
}

#[gpui_kit::test]
fn focus_refresh_preserves_keyboard_input_after_clean_reload(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    app.click(cx, "file-editor");
    fs::write(dir.join("base.txt"), "update\n").unwrap();
    reactivate(&app, cx);
    assert!(app.decision(cx).is_none());
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx), "update\n")
    });
    app.frame(cx, |w, cx| {
        assert!(app.view.read(cx).document_focus.contains_focused(w, cx));
        w.press("secondary-a", cx);
        w.input("still focused", cx);
    });
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx), "still focused")
    });
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap(),
        "still focused"
    );
}

#[gpui_kit::test]
fn focus_refresh_dirty_diff_is_replaced_only_on_confirmation(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    fs::write(&file, "first\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.click(cx, ("file", 2usize));
    app.input(cx, "file-editor", "my edits");
    reactivate(&app, cx);
    assert!(app.decision(cx).is_none());
    fs::write(&file, "second\n").unwrap();
    reactivate(&app, cx);
    assert!(app.decision(cx).unwrap().1.contains("未保存"));
    app.answer(cx, "取消");
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx), "my edits");
        assert!(s.tabs.review().unwrap().data.content.contains("+first"));
    });
    fs::write(&file, "third\n").unwrap();
    reactivate(&app, cx);
    app.answer(cx, "确定");
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx), "third\n");
        assert!(s.tabs.review().unwrap().data.content.contains("+third"));
        assert!(s.tabs.unsaved().is_empty());
    });
    assert_eq!(git(&dir, &["show", ":base.txt"]), "start\n");
}

#[gpui_kit::test]
fn branch_keys_filter_and_scroll_over_2500_refs_without_checkout(cx: &mut TestAppContext) {
    use std::fmt::Write;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("branches");
    fixture(&dir);
    let hash = git(&dir, &["rev-parse", "HEAD"]);
    let mut refs = String::from("# pack-refs with: sorted\n");
    for n in 0..2500 {
        writeln!(&mut refs, "{} refs/heads/topic/{n:04}", hash.trim()).unwrap();
    }
    fs::write(dir.join(".git/packed-refs"), refs).unwrap();
    let app = Session::new(cx, &temp.path().join("prefs"), Some(&dir));
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().branches.len(), 2501)
    });
    let (index, _) = app.branch(cx, "topic/2499");
    app.frame(cx, |w, _| assert!(w.try_find(("branch", index)).is_none()));
    app.input(cx, "branch-search", "TOPIC/");
    app.frame(cx, |w, cx| w.press("enter", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.history.revision.as_deref(), Some("refs/heads/topic/0000"))
    });
    app.frame(cx, |w, cx| w.press("end", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.history.revision.as_deref(), Some("refs/heads/topic/2499"))
    });
    app.frame(cx, |w, _| assert!(w.find(("branch", index)).visible()));
    app.frame(cx, |w, cx| w.press("up", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.history.revision.as_deref(), Some("refs/heads/topic/2498"))
    });
    app.frame(cx, |w, cx| w.press("home", cx));
    app.frame(cx, |w, cx| w.press("down", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.history.revision.as_deref(), Some("refs/heads/topic/0001"))
    });
    assert_eq!(git(&dir, &["branch", "--show-current"]).trim(), "main");
}

#[gpui_kit::test]
fn history_keys_follow_relations_across_branches_without_checkout(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("history");
    fixture(&dir);
    let root = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&dir, &["switch", "-c", "feature"]);
    git(&dir, &["commit", "--allow-empty", "-m", "feature"]);
    let feature = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&dir, &["switch", "main"]);
    git(&dir, &["commit", "--allow-empty", "-m", "main"]);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    app.frame(cx, |w, cx| w.press("shift-down", cx));
    app.check(cx, |s, _| assert_eq!(s.selection.rows.len(), 2));
    app.frame(cx, |w, cx| w.press("home", cx));
    app.frame(cx, |w, cx| w.press("alt-pagedown", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.selected.as_ref().unwrap().commit.hash, root)
    });
    app.frame(cx, |w, cx| w.press("alt-pageup", cx));
    let options = git(
        &dir,
        &[
            "rev-list",
            "--exclude=refs/stash",
            "--all",
            "HEAD",
            "--children",
        ],
    );
    let index = options
        .lines()
        .find(|l| l.starts_with(&root))
        .unwrap()
        .split_whitespace()
        .skip(1)
        .position(|id| id == feature)
        .unwrap();
    app.click(cx, ("related", index));
    app.check(cx, |s, _| {
        assert_eq!(s.history.revision.as_ref().unwrap(), &feature);
        assert_eq!(s.selected.as_ref().unwrap().commit.hash, feature);
    });
    app.refresh(cx);
    app.check(cx, |s, _| {
        assert_eq!(s.history.revision.as_ref().unwrap(), &feature)
    });
    app.click(cx, "leave-file-history");
    app.click(cx, ("commit", 0usize));
    app.frame(cx, |w, cx| w.press("alt-pageup", cx));
    app.check(cx, |s, _| assert!(s.status.contains("没有可见")));
    app.click(cx, "search");
    app.frame(cx, |w, cx| w.press("down", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.selected.as_ref().unwrap().commit.subject, "main")
    });
    assert_eq!(head, git(&dir, &["rev-parse", "HEAD"]));
    assert!(git(&dir, &["status", "--porcelain"]).is_empty());
}

#[gpui_kit::test]
fn history_scrollbar_drag_scrolls_without_selecting_a_commit(cx: &mut TestAppContext) {
    use gpui_kit::{component::scroll::ScrollbarHandle, point};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.act(cx, |s, _, cx| {
        s.history.commits.resize(160, s.history.commits[0].clone());
        cx.notify();
    });
    app.frame(cx, |w, cx| {
        let scroll = app.view.read(cx).history_scroll.clone();
        let bounds = scroll.viewport_bounds();
        assert_eq!(scroll.offset().y, px(0.));
        let x = bounds.right() - px(8.);
        w.drag(
            point(x, bounds.top() + px(12.)),
            point(x, bounds.center().y),
            cx,
        );
    });
    app.frame(cx, |w, cx| {
        let s = app.view.read(cx);
        assert!(s.history_scroll.offset().y < -px(34.));
        assert!(w.try_find(("commit", 0usize)).is_none());
        assert!(s.selected.is_none() && s.selection.rows.is_empty());
    });
}

#[gpui_kit::test]
fn history_columns_hide_resize_reset_and_keep_selection(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("config");
    let dir = temp.path().join("repo");
    fixture(&dir);
    let app = Session::new(cx, &config, Some(&dir));
    app.click(cx, ("commit", 0usize));
    app.click(cx, "filters");
    for (id, value) in [
        ("column-hash", "0"),
        ("column-author", "165"),
        ("column-date", "12"),
    ] {
        app.click(cx, id);
        app.frame(cx, |w, cx| {
            w.press("secondary-a", cx);
            w.input(value, cx);
        });
    }
    app.click(cx, "ok");
    app.click(cx, "column-date");
    app.frame(cx, |w, cx| {
        w.press("secondary-a", cx);
        w.input("95", cx);
    });
    app.click(cx, "ok");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("hash-column", 0usize)).is_none());
        assert_eq!(
            w.find(("author-column", 0usize)).bounds().size.width,
            px(165.)
        );
    });
    assert_eq!(
        Preferences::load(Some(config.clone()))
            .history_columns
            .widths(),
        [165, 95, 0]
    );
    app.check(cx, |s, _| assert!(s.selected.is_some()));
    app.click(cx, "filters");
    app.click(cx, "columns-default");
    app.click(cx, "ok");
    assert_eq!(
        Preferences::load(Some(config)).history_columns.widths(),
        [80, 105, 70]
    );
    app.frame(cx, |w, _| {
        assert!(w.find(("hash-column", 0usize)).visible())
    });
}

#[gpui_kit::test]
fn divider_reset_changes_only_the_clicked_pane_and_persists(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("config");
    let dir = temp.path().join("repo");
    fixture(&dir);
    let app = Session::new(cx, &config, Some(&dir));
    app.act(cx, |s, _, cx| {
        s.layout.left_width = Some(310.);
        s.layout.right_width = Some(300.);
        s.layout.output_height = Some(150.);
        s.layout_id += 1;
        s.persist(cx);
    });
    app.frame(cx, |w, cx| w.double_click(("resizable-handle", 1usize), cx));
    app.check(cx, |s, _| {
        assert_eq!(s.layout.right_width, Some(360.));
        assert_eq!(s.layout.left_width, Some(310.));
        assert_eq!(s.layout.output_height, Some(150.));
    });
    app.frame(cx, |w, cx| {
        w.within("middle-panel")
            .double_click(("resizable-handle", 0usize), cx)
    });
    app.click(cx, "bottom");
    app.frame(cx, |w, cx| w.double_click(("resizable-handle", 0usize), cx));
    app.check(cx, |s, _| {
        let saved = Preferences::load(Some(config)).layout(&s.repo.as_ref().unwrap().path);
        assert!(saved.hide_output);
        assert_eq!(saved.left_width, Some(232.));
        assert_eq!(saved.output_height, Some(240.));
        assert_eq!(saved.right_width, Some(360.));
    });
    app.frame(cx, |w, _| {
        assert_eq!(w.find("middle-panel").bounds().left(), px(232.))
    });
}

#[gpui_kit::test]
fn unavailable_startup_path_keeps_welcome_and_allows_recovery(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("prefs");
    let dir = temp.path().join("available");
    let missing = temp.path().join("已移动");
    fixture(&dir);
    let mut prefs = Preferences::load(Some(config.clone()));
    prefs.remember(&dir.to_string_lossy());
    prefs.remember(&missing.to_string_lossy());
    prefs.startup = Some(missing.to_string_lossy().into_owned());
    prefs.defaults.hide_output = true;
    prefs.save().unwrap();
    let app = Session::new(cx, &config, None);
    app.frame(cx, |w, cx| {
        let state = app.view.read(cx);
        assert!(state.failed && state.repo.is_none() && state.busy.is_none());
        assert!(!state.output.is_empty() && state.layout.hide_output);
        assert!(w.try_find("logs").is_none());
        assert_eq!(
            w.find(("toast", 1usize)).label(),
            Some(state.status.as_str())
        );
        assert!(w.find("recent").visible());
        assert!(state.recent_focus.is_focused(w));
    });
    app.click(cx, ("forget", 0usize));
    let saved = Preferences::load(Some(config));
    assert!(saved.startup.is_none());
    assert_eq!(saved.recent, [dir.to_string_lossy()]);
    app.click(cx, ("recent", 0usize));
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().name, "available")
    });
    assert!(!missing.exists());
}

#[gpui_kit::test]
fn welcome_logo_is_centered_above_the_repository_actions(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let app = Session::new(cx, temp.path(), None);
    for width in [1050., 1440.] {
        cx.simulate_window_resize(app.handle.into(), size(px(width), px(680.)));
        app.frame(cx, |w, _| {
            let logo = w.find("welcome-logo");
            assert!(logo.visible());
            assert_eq!(logo.role(), Some(gpui_kit::Role::Image));
            assert_eq!(logo.label(), Some("repowing"));
            let bounds = logo.bounds();
            assert_eq!(bounds.size.width, bounds.size.height);
            assert_eq!(bounds.center().x, w.viewport_size().width / 2.);
            assert!(bounds.bottom() < w.find("choose").bounds().top());
            assert!(w.find("no-recent").visible());
        });
    }
}

#[gpui_kit::test]
fn welcome_recent_paths_align_left_and_leave_room_for_actions(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    let temp = tempfile::tempdir().unwrap();
    let mut prefs = Preferences::load(Some(temp.path().to_owned()));
    prefs.remember("D:/repo");
    prefs.remember(&format!("D:/{}repo", "projects/".repeat(16)));
    prefs.save().unwrap();
    let app = Session::new(cx, temp.path(), None);
    app.frame(cx, |w, cx| {
        assert!(w.try_find("open").is_none());
        assert!(w.try_find("recent-filter").is_none());
        let choose = w.find("choose").bounds();
        let init = w.find("initialize").bounds();
        let clone = w.find("clone").bounds();
        assert!(choose.bottom() < init.top() && init.bottom() < clone.top());
        assert!(choose.right() < w.find("recent").bounds().left());
        let long = w.find(("recent-path", 0usize)).bounds();
        let short = w.find(("recent-path", 1usize)).bounds();
        assert_eq!(short.left(), long.left());
        assert!(short.left() <= w.find(("recent", 1usize)).bounds().left() + crate::ui::PADDING);
        assert!(long.right() < w.find(("pin", 0usize)).bounds().left());
        assert!(w.find(("forget", 0usize)).visible());
        w.hover(("recent", 1usize), cx);
    });
    app.frame(cx, |w, cx| {
        for i in 0..2usize {
            let row = w.find(("recent-row", i)).bounds().scale(w.scale_factor());
            assert!(w.painted_quads().iter().any(|quad| {
                quad.bounds == row && quad.background == cx.theme().list_active.into()
            }));
        }
    });
}

#[gpui_kit::test]
fn welcome_keeps_keyboard_selection_visible_in_a_long_list(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let mut prefs = Preferences::load(Some(temp.path().to_owned()));
    for i in 0..20 {
        prefs.remember(&format!("D:/project-{i}"));
    }
    prefs.save().unwrap();
    let app = Session::new(cx, temp.path(), None);
    for (key, index) in [("end", 19usize), ("down", 0), ("up", 19), ("home", 0)] {
        app.frame(cx, |w, cx| w.press(key, cx));
        app.frame(cx, |w, cx| {
            assert_eq!(app.view.read(cx).recent_cursor, index);
            let list = w.find("recent").bounds();
            let row = w.find(("recent-row", index)).bounds();
            assert!(row.top() >= list.top() && row.bottom() <= list.bottom());
        });
    }
}

#[gpui_kit::test]
fn welcome_opens_by_keyboard_and_recent_menu_guards_drafts(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let config = temp.path().join("config");
    let first = temp.path().join("工作/Alpha");
    let second = temp.path().join("工作/Beta");
    fixture(&first);
    fixture(&second);
    let mut prefs = Preferences::load(Some(config.clone()));
    prefs.remember(&first.to_string_lossy());
    prefs.remember(&second.to_string_lossy());
    prefs.save().unwrap();
    let app = Session::new(cx, &config, None);
    app.frame(cx, |w, cx| w.press("down", cx));
    app.frame(cx, |w, cx| w.press("enter", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().name, "Alpha")
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find("welcome-logo").is_none());
        assert!(w.try_find("open").is_none());
        assert!(w.try_find("recent-picker").is_none());
        assert!(w.find("fetch").visible());
        assert!(w.find("pull").visible());
        assert!(w.find("push").visible());
    });
    app.change_menu(cx, "repository-path", "复制仓库路径");
    app.frame(cx, |_, cx| {
        let path = cx.read_from_clipboard().unwrap().text().unwrap();
        assert_eq!(path, app.view.read(cx).repo.as_ref().unwrap().path);
    });
    app.act(cx, |s, w, cx| {
        s.editor(s.repo.as_ref().unwrap())
            .update(cx, |v, cx| v.set_value("草稿", w, cx))
    });
    let choose_beta = |cx: &mut TestAppContext| {
        #[cfg(not(target_os = "macos"))]
        {
            app.click(cx, "file-menu");
            app.frame(cx, |w, cx| {
                let mut menu = w.within("popup-menu");
                let recent = menu.find_by_label("最近打开");
                menu.hover(recent.path().last().unwrap().clone(), cx);
            });
            app.frame(cx, |w, cx| {
                let mut menu = w.within(("popup-submenu", 1usize));
                let beta = menu.find_by_label(&second.to_string_lossy());
                menu.click(beta.path().last().unwrap().clone(), cx);
            });
        }
        #[cfg(target_os = "macos")]
        app.act(cx, |s, w, cx| {
            s.menu_command(
                crate::workbench::macos::Command::Recent(repowing_core::git::display_path(&second)),
                w,
                cx,
            )
        });
    };
    choose_beta(cx);
    app.answer(cx, "取消");
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().name, "Alpha")
    });
    choose_beta(cx);
    app.answer(cx, "确定");
    app.check(cx, |s, _| assert_eq!(s.repo.as_ref().unwrap().name, "Beta"));
}
