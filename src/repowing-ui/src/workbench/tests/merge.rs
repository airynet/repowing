use super::*;

#[gpui_kit::test]
fn merge_tab_keeps_side_panels_and_draft_while_browsing(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    three_blocks(&dir, 7);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    cx.simulate_window_resize(app.handle.into(), size(px(1050.), px(680.)));
    settle(&app, cx);
    let bounds = |w: &Window| {
        ["branch-search", "middle-panel", "commit", "logs"].map(|id| w.find(id).bounds())
    };
    let mut original = None;
    app.frame(cx, |w, _| original = Some(bounds(w)));
    app.click(cx, ("file", 0usize));
    settle(&app, cx);
    app.frame(cx, |w, _| {
        assert_eq!(bounds(w), original.unwrap());
        let center = w.find("middle-panel").bounds();
        let panel = w.find("merge-panel").bounds();
        assert_eq!(panel.left(), center.left());
        assert_eq!(panel.right(), center.right());
        assert!(panel.bottom() <= w.find("logs").bounds().top());
        for id in [
            "merge-options",
            "accept-merge",
            "all-ours",
            "all-theirs",
            "source-scope",
        ] {
            let button = w.find(id).bounds();
            assert!(
                button.left() >= center.left() && button.right() <= center.right(),
                "{id}: {button:?}"
            );
        }
    });
    app.click(cx, "source-scope");
    settle(&app, cx);
    app.frame(cx, |w, _| {
        for index in 0usize..3 {
            let left = w.find(("take-theirs", index)).bounds();
            let right = w.find(("take-ours", index)).bounds();
            assert_eq!(left.top(), right.top());
            assert!(w.find("merge-theirs").bounds().contains(&left.center()));
        }
    });
    toggle(&app, cx, "take-theirs", 2);
    let draft = version(["祖先", "祖先", "传入"], 7);
    check(&app, cx, Some(&draft), true, (2, 2, 0));
    app.click(cx, "return-workbench");
    app.frame(cx, |w, _| assert!(w.try_find("merge-panel").is_none()));
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    app.frame(cx, |w, _| assert!(w.find("file-editor").visible()));
    app.click(cx, "merge-tab");
    app.frame(cx, |w, cx| w.press("secondary-z", cx));
    check(&app, cx, Some(&version(["祖先"; 3], 7)), false, (0, 3, 0));
    app.frame(cx, |w, cx| {
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-shift-z"
            } else {
                "ctrl-y"
            },
            cx,
        )
    });
    app.click(cx, ("file", 0usize));
    check(&app, cx, Some(&draft), true, (2, 2, 0));
    app.frame(cx, |w, _| assert_eq!(bounds(w), original.unwrap()));
    app.click(cx, "merge-back");
    app.answer(cx, "取消");
    app.click(cx, "merge-undo");
    check(&app, cx, Some(&version(["祖先"; 3], 7)), false, (0, 3, 0));
    app.click(cx, "merge-back");
    app.frame(cx, |w, _| assert_eq!(bounds(w), original.unwrap()));
}

#[gpui_kit::test]
fn merge_refresh_keeps_the_draft_and_abort_prevents_stale_writes(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    conflict_fixture(&dir, "merge", false);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    toggle(&app, cx, "take-theirs", 0);
    app.refresh(cx);
    app.check(cx, |s, _| assert!(s.active_merge().unwrap().dirty()));
    app.click(cx, "abort-operation");
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.repo.as_ref().unwrap().operation.is_none())
    });
    app.click(cx, "merge-tab");
    app.check(cx, |s, _| {
        assert_eq!(
            s.active_merge().unwrap().content().unwrap().trim(),
            "incoming"
        )
    });
    app.click(cx, "accept-merge");
    assert!(app.decision(cx).is_none());
    app.click(cx, "merge-back");
    app.answer(cx, "确定");
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap().trim(),
        "current"
    );
    assert!(git(&dir, &["ls-files", "-u"]).is_empty());
}

#[gpui_kit::test]
fn merge_switch_protects_dirty_file_and_repository(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    git(&dir, &["switch", "-c", "incoming"]);
    for (branch, text) in [("incoming", "remote"), ("main", "local")] {
        git(&dir, &["switch", branch]);
        for path in ["a.txt", "b.txt"] {
            fs::write(dir.join(path), format!("{text}\n")).unwrap();
        }
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-m", text]);
    }
    let status = Command::new("git")
        .current_dir(&dir)
        .args(["merge", "incoming"])
        .output()
        .unwrap();
    assert!(!status.status.success());
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    toggle(&app, cx, "take-ours", 0);
    app.click(cx, ("file", 1usize));
    app.answer(cx, "取消");
    app.check(cx, |s, _| {
        assert_eq!(s.active_merge().unwrap().path, "a.txt")
    });
    app.click(cx, "return-workbench");
    app.act(cx, |s, w, cx| s.switch(None, w, cx));
    assert!(app.decision(cx).unwrap().1.contains("a.txt"));
    app.answer(cx, "取消");
    app.click(cx, ("file", 1usize));
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert_eq!(s.active_merge().unwrap().path, "b.txt")
    });
    app.act(cx, |s, w, cx| s.switch(None, w, cx));
    app.check(cx, |s, _| assert!(s.conflict.is_none() && s.repo.is_none()));
}

fn option(app: &Session, cx: &mut TestAppContext, title: &str) {
    app.click(cx, "merge-options");
    app.frame(cx, |w, cx| {
        let mut menu = w.within("popup-menu");
        let item = menu.find_by_label(title);
        menu.click(item.path().last().unwrap().clone(), cx);
    });
}

fn toggle(app: &Session, cx: &mut TestAppContext, side: &'static str, index: usize) {
    settle(app, cx);
    app.click(cx, (side, index));
}

fn version(sides: [&str; 3], gap: usize) -> String {
    let mut text = String::new();
    for (i, side) in sides.into_iter().enumerate() {
        text.push_str(&format!("{side} {}\n", i + 1));
        for n in 0..gap {
            text.push_str(&format!("共同内容 {i} {n}\n"));
        }
    }
    text
}

fn three_blocks(dir: &Path, gap: usize) {
    make_conflicts(dir, 3, |side| version([side; 3], gap));
}

fn make_conflicts(dir: &Path, count: usize, text: impl Fn(&str) -> String) {
    fixture(dir);
    git(dir, &["config", "merge.conflictStyle", "diff3"]);
    git(dir, &["config", "rerere.enabled", "false"]);
    git(dir, &["config", "core.autocrlf", "false"]);
    for (branch, side) in [("main", "祖先"), ("incoming", "传入"), ("main", "当前")] {
        if branch == "incoming" {
            git(dir, &["switch", "-c", branch]);
        } else {
            git(dir, &["switch", branch]);
        }
        fs::write(dir.join("base.txt"), text(side)).unwrap();
        git(dir, &["commit", "-am", side]);
    }
    let result = Command::new("git")
        .current_dir(dir)
        .args(["merge", "incoming"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(
        fs::read_to_string(dir.join("base.txt"))
            .unwrap()
            .matches("<<<<<<<")
            .count(),
        count
    );
}

fn check(
    app: &Session,
    cx: &mut TestAppContext,
    text: Option<&str>,
    dirty: bool,
    progress: (usize, usize, usize),
) {
    app.check(cx, |s, _| {
        let merge = s.conflict.as_ref().unwrap();
        assert_eq!(merge.content().as_deref(), text);
        assert_eq!(merge.dirty(), dirty);
        assert_eq!(merge.progress(), progress);
    });
}

#[gpui_kit::test]
fn merge_undo_redo_restores_choices_pending_count_and_clean_exit(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    conflict_fixture(&dir, "merge", false);
    let disk = fs::read(dir.join("base.txt")).unwrap();
    let eol = if disk.windows(2).any(|s| s == b"\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let start = format!("start{eol}");
    let current = format!("current{eol}");
    let both = format!("{current}incoming{eol}");
    let index = git(&dir, &["ls-files", "-u"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    check(&app, cx, Some(&start), false, (0, 1, 0));
    toggle(&app, cx, "take-ours", 0);
    toggle(&app, cx, "take-theirs", 0);
    check(&app, cx, Some(&both), true, (0, 0, 0));
    app.frame(cx, |w, cx| w.press("secondary-z", cx));
    check(&app, cx, Some(&current), true, (0, 0, 0));
    app.click(cx, "merge-undo");
    check(&app, cx, Some(&start), false, (0, 1, 0));
    app.frame(cx, |w, cx| w.press("secondary-shift-z", cx));
    check(&app, cx, Some(&current), true, (0, 0, 0));
    app.click(cx, "merge-redo");
    check(&app, cx, Some(&both), true, (0, 0, 0));
    toggle(&app, cx, "take-ours", 0);
    check(&app, cx, Some(&format!("incoming{eol}")), true, (0, 0, 0));
    toggle(&app, cx, "take-theirs", 0);
    check(&app, cx, Some(&start), false, (0, 1, 0));
    app.click(cx, "merge-back");
    assert!(app.decision(cx).is_none());
    app.check(cx, |s, _| assert!(s.conflict.is_none()));
    assert_eq!(fs::read(dir.join("base.txt")).unwrap(), disk);
    assert_eq!(git(&dir, &["ls-files", "-u"]), index);
}

#[gpui_kit::test]
fn merge_manual_edit_survives_bulk_undo_and_redo_then_saves_exact_result(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    three_blocks(&dir, 10);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    app.click(cx, "next-conflict");
    toggle(&app, cx, "take-ours", 1);
    app.frame(cx, |w, cx| w.input("手工😀\n", cx));
    let partial = version(["祖先", "祖先", "祖先"], 10).replace("祖先 2\n", "手工😀\n");
    check(&app, cx, Some(&partial), true, (1, 2, 1));
    app.click(cx, "pending-conflict");
    app.click(cx, "all-theirs");
    let incoming = version(["传入"; 3], 10).replace("传入 2\n", "手工😀\n");
    check(&app, cx, Some(&incoming), true, (2, 0, 1));
    app.click(cx, "merge-undo");
    check(&app, cx, Some(&partial), true, (2, 2, 1));
    app.frame(cx, |w, cx| w.press("secondary-z", cx));
    check(
        &app,
        cx,
        Some(&version(["祖先", "当前", "祖先"], 10)),
        true,
        (1, 2, 0),
    );
    app.frame(cx, |w, cx| {
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-shift-z"
            } else {
                "ctrl-y"
            },
            cx,
        )
    });
    check(&app, cx, Some(&partial), true, (2, 2, 1));
    app.click(cx, "merge-redo");
    check(&app, cx, Some(&incoming), true, (2, 0, 1));
    app.click(cx, "merge-undo");
    app.click(cx, "all-ours");
    app.click(cx, "merge-redo");
    let expected = version(["当前"; 3], 10).replace("当前 2\n", "手工😀\n");
    check(&app, cx, Some(&expected), true, (2, 0, 1));
    app.click(cx, "accept-merge");
    app.answer(cx, "确定");
    assert_eq!(git(&dir, &["show", ":base.txt"]), expected);
    assert_eq!(fs::read_to_string(dir.join("base.txt")).unwrap(), expected);
    assert!(git(&dir, &["ls-files", "-u"]).is_empty());
}

#[gpui_kit::test]
fn merge_history_tracks_delete_and_manual_file_overwrite_confirmation(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    conflict_fixture(&dir, "merge", true);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    app.input(cx, "merge-result", "自定义");
    app.click(cx, "take-theirs");
    app.answer(cx, "确定");
    check(&app, cx, None, true, (0, 0, 0));
    app.click(cx, "merge-undo");
    check(&app, cx, Some("自定义"), true, (0, 0, 0));
    app.click(cx, "take-ours");
    assert!(app.decision(cx).unwrap().1.contains("覆盖"));
    app.answer(cx, "取消");
    app.click(cx, "merge-redo");
    check(&app, cx, None, true, (0, 0, 0));
    app.click(cx, "merge-undo");
    app.click(cx, "merge-undo");
    check(&app, cx, Some("current\n"), false, (0, 0, 0));
    assert!(dir.join("base.txt").exists());
    assert!(!git(&dir, &["ls-files", "-u"]).is_empty());
}

fn settle(app: &Session, cx: &mut TestAppContext) {
    for _ in 0..4 {
        app.frame(cx, |w, cx| {
            w.simulate_next_frame(cx);
        });
    }
}

fn scroll(app: &Session, cx: &mut TestAppContext, id: &'static str, amount: f32) {
    app.frame(cx, |w, cx| {
        w.scroll(
            id,
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(amount))),
            cx,
        )
    });
    settle(app, cx);
}

fn fractions(app: &Session, cx: &mut TestAppContext) -> [Option<f64>; 4] {
    cx.update(|cx| {
        app.view
            .read(cx)
            .conflict
            .as_ref()
            .unwrap()
            .scroll_fractions(cx)
    })
}

#[track_caller]
fn aligned(app: &Session, cx: &mut TestAppContext) -> f64 {
    let positions = fractions(app, cx);
    let first = positions[0].unwrap();
    for progress in positions {
        assert!((first - progress.unwrap()).abs() < 0.002, "{positions:?}");
    }
    first
}

#[gpui_kit::test]
fn merge_layouts_preserve_draft_history_and_preference(cx: &mut TestAppContext) {
    use crate::preferences::ConflictLayout;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    let config = tmp.path().join("config");
    three_blocks(&dir, 10);
    let app = Session::new(cx, &config, Some(&dir));
    app.click(cx, ("file", 0usize));
    app.click(cx, "next-conflict");
    toggle(&app, cx, "take-ours", 1);
    for (id, layout) in [
        ("混合视图", ConflictLayout::Mixed),
        ("三列视图", ConflictLayout::Columns),
        ("堆叠视图", ConflictLayout::Stacked),
    ] {
        option(&app, cx, id);
        settle(&app, cx);
        app.frame(cx, |w, _| {
            let [left, right, result] =
                ["merge-theirs", "merge-ours", "merge-result"].map(|name| {
                    let bounds = w.find(name).bounds();
                    assert!(bounds.size.height >= px(82.), "{name}: {bounds:?}");
                    bounds.center()
                });
            match layout {
                ConflictLayout::Mixed => {
                    assert!(left.x < right.x && left.y == right.y && left.y < result.y)
                }
                ConflictLayout::Columns => {
                    assert!(left.x < result.x && result.x < right.x && left.y == result.y)
                }
                ConflictLayout::Stacked => {
                    assert!(left.y < right.y && right.y < result.y && left.x == result.x)
                }
            }
        });
        check(
            &app,
            cx,
            Some(&version(["祖先", "当前", "祖先"], 10)),
            true,
            (1, 2, 0),
        );
        assert_eq!(
            Preferences::load(Some(config.clone())).conflict_layout,
            layout
        );
    }
    option(&app, cx, "显示共同祖先");
    app.frame(cx, |w, _| assert!(w.find("merge-ancestor").visible()));
    app.click(cx, "merge-undo");
    check(&app, cx, Some(&version(["祖先"; 3], 10)), false, (1, 3, 0));
    app.click(cx, "merge-back");
    app.click(cx, ("file", 0usize));
    app.frame(cx, |w, _| assert!(w.try_find("merge-ancestor").is_none()));
    app.click(cx, "merge-redo");
    check(&app, cx, Some(&version(["祖先"; 3], 10)), false, (0, 3, 0));
}

#[gpui_kit::test]
fn merge_scroll_syncs_unequal_panes_in_both_directions_and_can_pause(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    three_blocks(&dir, 60);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    option(&app, cx, "显示共同祖先");
    toggle(&app, cx, "take-ours", 0);
    app.frame(cx, |w, cx| w.input(&"more\n".repeat(30), cx));
    settle(&app, cx);
    scroll(&app, cx, "merge-ours", -510.);
    let first = aligned(&app, cx);
    assert!(first > 0.1);
    scroll(&app, cx, "merge-result", -430.);
    let second = aligned(&app, cx);
    assert!(second > first);
    for layout in ["堆叠视图", "三列视图", "混合视图"] {
        option(&app, cx, layout);
        settle(&app, cx);
        let current = aligned(&app, cx);
        assert!(
            (current - second).abs() < 0.002,
            "{layout} {current} vs {second}"
        );
    }
    scroll(&app, cx, "merge-ancestor", 260.);
    let third = aligned(&app, cx);
    assert!(third < second);
    option(&app, cx, "同步滚动");
    scroll(&app, cx, "merge-theirs", -500.);
    let [ours, _, theirs, result] = fractions(&app, cx);
    assert!(theirs.unwrap() > third + 0.05);
    assert!((ours.unwrap() - third).abs() < 0.002 && (result.unwrap() - third).abs() < 0.002);
    option(&app, cx, "同步滚动");
    settle(&app, cx);
    assert!((aligned(&app, cx) - third).abs() < 0.002);
    scroll(&app, cx, "merge-result", -8000.);
    assert!(aligned(&app, cx) > 0.999);
    scroll(&app, cx, "merge-theirs", 8000.);
    assert!(aligned(&app, cx) < 0.001);
    app.click(cx, "source-scope");
    settle(&app, cx);
    let before = fractions(&app, cx);
    scroll(&app, cx, "merge-result", -500.);
    let [ours, _, theirs, result] = fractions(&app, cx);
    assert_eq!([ours, theirs], [before[0], before[2]]);
    assert!(
        result.unwrap() > before[3].unwrap() + 0.1,
        "{before:?} => {result:?}"
    );
    app.click(cx, "source-scope");
    settle(&app, cx);
    aligned(&app, cx);
}

#[gpui_kit::test]
fn merge_external_index_change_during_confirmation_keeps_disk_and_history(cx: &mut TestAppContext) {
    use std::{io::Write, process::Stdio};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    conflict_fixture(&dir, "merge", false);
    let disk = fs::read(dir.join("base.txt")).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    toggle(&app, cx, "take-theirs", 0);
    app.click(cx, "accept-merge");
    assert!(app.decision(cx).is_some());
    let before = git(&dir, &["ls-files", "-u"]);
    let ancestor = git(&dir, &["rev-parse", ":1:base.txt"]);
    let mut update = Command::new("git")
        .current_dir(&dir)
        .args(["update-index", "--index-info"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        update.stdin.take().unwrap(),
        "100644 {} 3\tbase.txt",
        ancestor.trim()
    )
    .unwrap();
    assert!(update.wait().unwrap().success());
    let changed = git(&dir, &["ls-files", "-u"]);
    assert_ne!(before, changed);
    app.answer(cx, "确定");
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(
            s.failed && s.status.contains("暂存区已变化"),
            "{}",
            s.output
        );
        let merge = s.conflict.as_ref().unwrap();
        assert!(merge.dirty());
        assert!(merge.content().unwrap().contains("incoming"));
    });
    app.click(cx, "merge-undo");
    cx.update(|cx| assert!(!app.view.read(cx).conflict.as_ref().unwrap().dirty()));
    assert_eq!(disk, fs::read(dir.join("base.txt")).unwrap());
    assert_eq!(changed, git(&dir, &["ls-files", "-u"]));
}

#[gpui_kit::test]
fn merge_bulk_choice_preserves_two_independent_manual_blocks_across_layouts(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    three_blocks(&dir, 12);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    toggle(&app, cx, "take-ours", 0);
    app.frame(cx, |w, cx| w.input("首段\n增加一行\n", cx));
    option(&app, cx, "三列视图");
    app.click(cx, "prev-conflict");
    toggle(&app, cx, "take-theirs", 2);
    app.frame(cx, |w, cx| w.input("末段🚀\n", cx));
    option(&app, cx, "堆叠视图");
    settle(&app, cx);
    let result = |middle| {
        version(["祖先", middle, "祖先"], 12)
            .replace("祖先 1\n", "首段\n增加一行\n")
            .replace("祖先 3\n", "末段🚀\n")
    };
    check(&app, cx, Some(&result("祖先")), true, (2, 1, 2));
    app.click(cx, "all-ours");
    check(&app, cx, Some(&result("当前")), true, (2, 0, 2));
    app.click(cx, "all-theirs");
    check(&app, cx, Some(&result("传入")), true, (2, 0, 2));
    app.click(cx, "merge-undo");
    option(&app, cx, "混合视图");
    check(&app, cx, Some(&result("当前")), true, (2, 0, 2));
    app.click(cx, "merge-undo");
    check(&app, cx, Some(&result("祖先")), true, (2, 1, 2));
    app.click(cx, "pending-conflict");
    toggle(&app, cx, "take-ours", 1);
    toggle(&app, cx, "take-theirs", 1);
    let combined = result("当前").replace("当前 2\n", "当前 2\n传入 2\n");
    check(&app, cx, Some(&combined), true, (1, 0, 2));
    app.click(cx, "accept-merge");
    app.answer(cx, "确定");
    assert_eq!(git(&dir, &["show", ":base.txt"]), combined);
}

use gpui_kit::{EntityInputHandler, component::input::EditorState};

fn editor(app: &Session, cx: &mut TestAppContext) -> Entity<EditorState> {
    cx.update(|cx| app.view.read(cx).conflict.as_ref().unwrap().result_editor())
}

fn preedit(app: &Session, cx: &mut TestAppContext, text: &str) {
    let input = editor(app, cx);
    app.frame(cx, |w, cx| {
        input.update(cx, |v, cx| {
            let caret = text.encode_utf16().count();
            v.replace_and_mark_text_in_range(None, text, Some(caret..caret), w, cx);
            assert_eq!(v.is_composing(), !text.is_empty());
        })
    });
}

fn commit_text(app: &Session, cx: &mut TestAppContext, text: &str) {
    let input = editor(app, cx);
    app.frame(cx, |w, cx| {
        input.update(cx, |v, cx| {
            v.replace_text_in_range(None, text, w, cx);
            assert!(!v.is_composing());
        })
    });
}

#[cfg(windows)]
#[gpui_kit::test]
fn long_lines_manual_merge_undo_redo_restores_font_and_selection(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    three_blocks(&dir, 8);
    let disk = fs::read(dir.join("base.txt")).unwrap();
    let index = git(&dir, &["ls-files", "-u"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let normal = cx.update(|cx| cx.theme().mono_font_family.clone());
    app.check(cx, |s, _| s.cjk_font.set(Some("NSimSun")).unwrap());
    app.click(cx, ("file", 0usize));
    toggle(&app, cx, "take-ours", 0);
    let text = format!("{}\n", "长行😀".repeat(512));
    commit_text(&app, cx, &text);
    let edited = version(["当前", "祖先", "祖先"], 8).replace("当前 1\n", &text);
    check(&app, cx, Some(&edited), true, (0, 2, 1));
    app.frame(cx, |_, cx| {
        assert_eq!(cx.theme().mono_font_family.as_str(), "NSimSun")
    });
    app.click(cx, "merge-undo");
    let input = editor(&app, cx);
    app.frame(cx, |_, cx| {
        assert_eq!(cx.theme().mono_font_family, normal);
        assert_eq!(input.read(cx).selected_value().as_str(), "当前 1\n");
    });
    app.click(cx, "merge-redo");
    check(&app, cx, Some(&edited), true, (0, 2, 1));
    app.frame(cx, |_, cx| {
        assert_eq!(cx.theme().mono_font_family.as_str(), "NSimSun")
    });
    assert_eq!(disk, fs::read(dir.join("base.txt")).unwrap());
    assert_eq!(index, git(&dir, &["ls-files", "-u"]));
}

#[gpui_kit::test]
fn merge_ime_commit_only_claims_the_selected_block_and_undo_is_atomic(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    three_blocks(&dir, 10);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    app.click(cx, "next-conflict");
    toggle(&app, cx, "take-ours", 1);
    let before = version(["祖先", "当前", "祖先"], 10);
    for text in ["z", "zhong", "zhongwen"] {
        preedit(&app, cx, text);
        check(&app, cx, Some(&before), true, (1, 2, 0));
    }
    commit_text(&app, cx, "中文");
    let manual = before.replace("当前 2\n", "中文");
    check(&app, cx, Some(&manual), true, (1, 2, 1));
    commit_text(&app, cx, "!");
    app.click(cx, "merge-undo");
    check(&app, cx, Some(&manual), true, (1, 2, 1));
    app.click(cx, "merge-undo");
    check(&app, cx, Some(&before), true, (1, 2, 0));
    let input = editor(&app, cx);
    cx.update(|cx| assert_eq!(input.read(cx).selected_value().as_str(), "当前 2\n"));
    app.click(cx, "merge-redo");
    commit_text(&app, cx, "\n");
    app.click(cx, "all-theirs");
    let result = version(["传入"; 3], 10).replace("传入 2\n", "中文\n");
    check(&app, cx, Some(&result), true, (1, 0, 1));
    app.click(cx, "accept-merge");
    app.answer(cx, "确定");
    assert_eq!(git(&dir, &["show", ":base.txt"]), result);
    assert_eq!(fs::read_to_string(dir.join("base.txt")).unwrap(), result);
}

#[gpui_kit::test]
fn merge_ime_cancel_over_a_selection_keeps_choices_redo_and_the_index(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    three_blocks(&dir, 8);
    let disk = fs::read(dir.join("base.txt")).unwrap();
    let index = git(&dir, &["ls-files", "-u"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    app.click(cx, "next-conflict");
    toggle(&app, cx, "take-ours", 1);
    app.click(cx, "merge-undo");
    let start = version(["祖先"; 3], 8);
    let input = editor(&app, cx);
    for cancel_with_mark in [true, false] {
        preedit(&app, cx, "shuru");
        app.act(cx, |s, w, cx| {
            assert!(!s.can_close(w, cx));
            assert!(s.conflict.as_ref().unwrap().composing(cx));
        });
        for id in [
            "accept-merge",
            "all-theirs",
            "next-conflict",
            "reload-merge",
            "merge-redo",
            "merge-back",
        ] {
            app.click(cx, id);
            assert!(app.decision(cx).is_none(), "{id}");
            check(&app, cx, Some(&start), false, (1, 3, 0));
        }
        if cancel_with_mark {
            preedit(&app, cx, "");
        } else {
            commit_text(&app, cx, "");
        }
        app.check(cx, |s, cx| {
            assert!(!s.conflict.as_ref().unwrap().composing(cx));
            assert_eq!(input.read(cx).value().as_str(), start);
            assert_eq!(input.read(cx).selected_value().as_str(), "祖先 2\n");
        });
        check(&app, cx, Some(&start), false, (1, 3, 0));
    }
    app.click(cx, "merge-redo");
    check(
        &app,
        cx,
        Some(&version(["祖先", "当前", "祖先"], 8)),
        true,
        (1, 2, 0),
    );
    assert_eq!(fs::read(dir.join("base.txt")).unwrap(), disk);
    assert_eq!(git(&dir, &["ls-files", "-u"]), index);
}

#[cfg(windows)]
#[gpui_kit::test]
fn merge_ime_blur_discards_only_unconfirmed_text_without_refocusing(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    three_blocks(&dir, 8);
    let disk = fs::read(dir.join("base.txt")).unwrap();
    let index = git(&dir, &["ls-files", "-u"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    app.click(cx, "next-conflict");
    toggle(&app, cx, "take-ours", 1);
    let input = editor(&app, cx);
    let before = version(["祖先", "当前", "祖先"], 8);
    app.frame(cx, |w, _| w.activate_window());
    preedit(&app, cx, "zhongwen");
    app.frame(cx, |w, cx| w.blur(cx));
    app.frame(cx, |_, _| {});
    app.check(cx, |s, cx| {
        assert!(!s.conflict.as_ref().unwrap().composing(cx));
        assert_eq!(input.read(cx).value().as_str(), before);
        assert_eq!(input.read(cx).selected_value().as_str(), "当前 2\n");
    });
    check(&app, cx, Some(&before), true, (1, 2, 0));
    app.frame(cx, |w, cx| {
        assert!(w.focused(cx).is_none());
        input.update(cx, |v, cx| v.focus(w, cx));
    });
    preedit(&app, cx, "zhongwen");
    app.frame(cx, |w, cx| {
        input.update(cx, |v, cx| v.replace_text_in_range(None, "中文", w, cx));
        w.blur(cx);
    });
    app.frame(cx, |_, _| {});
    let after = before.replace("当前 2\n", "中文");
    check(&app, cx, Some(&after), true, (1, 2, 1));
    app.click(cx, "merge-undo");
    check(&app, cx, Some(&before), true, (1, 2, 0));
    app.click(cx, "merge-undo");
    check(&app, cx, Some(&version(["祖先"; 3], 8)), false, (1, 3, 0));
    assert_eq!(fs::read(dir.join("base.txt")).unwrap(), disk);
    assert_eq!(git(&dir, &["ls-files", "-u"]), index);
}

#[gpui_kit::test]
fn merge_ime_unmark_and_consecutive_candidates_preserve_repeated_unicode(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    three_blocks(&dir, 8);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    app.click(cx, "next-conflict");
    toggle(&app, cx, "take-ours", 1);
    let input = editor(&app, cx);
    commit_text(&app, cx, "😀与你你\n");
    let before = version(["祖先"; 3], 8).replace("祖先 2\n", "😀与你你\n");
    let at = before.find("你你").unwrap() + "你".len();
    app.frame(cx, |_, cx| {
        input.update(cx, |v, cx| v.set_selected_range(at..at, cx))
    });
    preedit(&app, cx, "ni");
    commit_text(&app, cx, "你");
    let once = before.replace("你你", "你你你");
    preedit(&app, cx, "shi");
    preedit(&app, cx, "是");
    app.frame(cx, |w, cx| input.update(cx, |v, cx| v.unmark_text(w, cx)));
    let twice = before.replace("你你", "你你是你");
    check(&app, cx, Some(&twice), true, (1, 2, 1));
    app.click(cx, "merge-undo");
    check(&app, cx, Some(&once), true, (1, 2, 1));
    app.click(cx, "merge-undo");
    check(&app, cx, Some(&before), true, (1, 2, 1));
    cx.update(|cx| assert_eq!(input.read(cx).selected_range(), at..at));
    app.click(cx, "merge-redo");
    app.click(cx, "merge-redo");
    check(&app, cx, Some(&twice), true, (1, 2, 1));
}

#[gpui_kit::test]
fn merge_ime_same_update_in_context_leaves_all_blocks_available(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    three_blocks(&dir, 8);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    let input = editor(&app, cx);
    let old = version(["祖先"; 3], 8);
    let at = old.find("共同内容 1 3").unwrap();
    app.frame(cx, |w, cx| {
        input.update(cx, |v, cx| {
            v.set_selected_range(at..at + "共".len(), cx);
            v.replace_and_mark_text_in_range(None, "bu", None, w, cx);
            v.replace_text_in_range(None, "不", w, cx);
        })
    });
    let result = |side| version([side; 3], 8).replace("共同内容 1 3", "不同内容 1 3");
    check(&app, cx, Some(&result("祖先")), true, (0, 3, 0));
    app.click(cx, "all-theirs");
    check(&app, cx, Some(&result("传入")), true, (0, 0, 0));
    app.click(cx, "merge-undo");
    app.click(cx, "merge-undo");
    check(&app, cx, Some(&old), false, (0, 3, 0));
}

fn large_version(side: &str) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    let fill = "x".repeat(94);
    for i in 0..1024 {
        writeln!(text, "{side} {i:04}").unwrap();
        for n in 0..8 {
            writeln!(text, "共同 {i:04}-{n} {fill}").unwrap();
        }
        if i == 1022 {
            writeln!(text, "{}", "长行😀".repeat(3277)).unwrap();
        }
    }
    text
}

#[gpui_kit::test]
fn merge_large_diff3_wraps_navigation_preserves_manual_tail_and_stages(cx: &mut TestAppContext) {
    use std::time::Instant;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    make_conflicts(&dir, 1024, large_version);
    let disk = fs::read(dir.join("base.txt")).unwrap();
    eprintln!("conflict size = {} bytes", disk.len());
    assert!((1_000_000..=1_048_576).contains(&disk.len()));
    let index = git(&dir, &["ls-files", "-u"]);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let start = Instant::now();
    app.click(cx, ("file", 0usize));
    option(&app, cx, "显示共同祖先");
    settle(&app, cx);
    eprintln!("open plus ancestor {:?}", start.elapsed());
    app.check(cx, |s, _| {
        assert_eq!(s.conflict.as_ref().unwrap().progress(), (0, 1024, 0))
    });
    assert!(aligned(&app, cx) < 0.001);
    let start = Instant::now();
    app.click(cx, "prev-conflict");
    settle(&app, cx);
    eprintln!("last conflict {:?}", start.elapsed());
    app.check(cx, |s, cx| {
        let m = s.conflict.as_ref().unwrap();
        assert_eq!(m.progress(), (1023, 1024, 0));
        assert_eq!(
            m.result_editor().read(cx).selected_value().as_str(),
            "祖先 1023\n"
        );
    });
    assert!(aligned(&app, cx) > 0.998);
    app.click(cx, "next-conflict");
    settle(&app, cx);
    assert!(aligned(&app, cx) < 0.001);
    app.click(cx, "prev-conflict");
    preedit(&app, cx, "mo");
    commit_text(&app, cx, "末段😀\n");
    app.click(cx, "pending-conflict");
    app.check(cx, |s, _| {
        assert_eq!(s.conflict.as_ref().unwrap().progress(), (0, 1023, 1))
    });
    let start = Instant::now();
    app.click(cx, "all-ours");
    app.click(cx, "merge-undo");
    app.check(cx, |s, _| {
        assert_eq!(s.conflict.as_ref().unwrap().progress(), (0, 1023, 1))
    });
    app.click(cx, "merge-redo");
    eprintln!("bulk, undo and redo {:?}", start.elapsed());
    let expected = large_version("当前").replace("当前 1023\n", "末段😀\n");
    app.check(cx, |s, _| {
        let m = s.conflict.as_ref().unwrap();
        assert_eq!(m.progress(), (0, 0, 1));
        assert!(m.content().as_deref() == Some(expected.as_str()));
    });
    assert_eq!(git(&dir, &["ls-files", "-u"]), index);
    assert!(fs::read(dir.join("base.txt")).unwrap() == disk);
    app.click(cx, "accept-merge");
    app.answer(cx, "确定");
    app.check(cx, |s, _| assert!(s.conflict.is_none()));
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), head);
    assert!(git(&dir, &["ls-files", "-u"]).is_empty());
    assert!(fs::read_to_string(dir.join("base.txt")).unwrap() == expected);
    assert!(git(&dir, &["show", ":base.txt"]) == expected);
}

#[gpui_kit::test]
fn merge_crlf_overflow_blocks_the_prompt_until_undo_and_repair(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    three_blocks(&dir, 8);
    let path = dir.join("base.txt");
    let disk = fs::read_to_string(&path).unwrap().replace('\n', "\r\n");
    fs::write(&path, &disk).unwrap();
    let index = git(&dir, &["ls-files", "-u"]);
    let line = format!("{}\n", "a".repeat(1023));
    let too_long = line.repeat(1024);
    let snapshot = repowing_core::git::read_conflict(&dir, "base.txt").unwrap();
    assert!(
        repowing_core::git::save_conflict(
            &dir,
            "base.txt",
            &snapshot.fingerprint,
            Some(too_long.clone())
        )
        .is_err()
    );
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    app.click(cx, "all-ours");
    let input = editor(&app, cx);
    let replace = |cx: &mut TestAppContext, text: &str| {
        app.frame(cx, |_, cx| {
            input.update(cx, |v, cx| v.set_selected_range(0..v.text().len(), cx))
        });
        commit_text(&app, cx, text);
    };
    replace(cx, &too_long);
    app.click(cx, "accept-merge");
    assert!(app.decision(cx).is_none());
    app.check(cx, |s, _| {
        assert!(s.conflict.as_ref().unwrap().content().unwrap() == too_long)
    });
    assert_eq!(fs::read_to_string(&path).unwrap(), disk);
    assert_eq!(git(&dir, &["ls-files", "-u"]), index);
    app.click(cx, "merge-undo");
    let before = version(["当前"; 3], 8).replace('\n', "\r\n");
    check(&app, cx, Some(&before), true, (0, 0, 0));
    let fixed = line.repeat(1023);
    replace(cx, &fixed);
    app.click(cx, "accept-merge");
    app.answer(cx, "确定");
    app.check(cx, |s, _| assert!(s.conflict.is_none()));
    let saved = fs::read_to_string(&path).unwrap();
    assert_eq!(saved.len(), 1024 * 1024 - 1);
    assert!(saved == fixed.replace('\n', "\r\n"));
    assert_eq!(
        git(&dir, &["rev-parse", ":base.txt"]),
        git(&dir, &["hash-object", "--no-filters", "base.txt"])
    );
}
