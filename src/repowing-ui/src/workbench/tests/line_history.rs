use super::file_history::{NEW, OLD, revisions};
use super::*;
use crate::workbench::git as repo;
use crate::workbench::review::Source;
use gpui_kit::{ScrollDelta, point};
use std::time::Duration;

fn advance(cx: &mut TestAppContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

fn open_document(dir: &Path, cx: &mut TestAppContext, path: &str) -> Session {
    let app = Session::new(cx, &dir.parent().unwrap().join("prefs"), Some(dir));
    app.act(cx, |s, w, cx| s.open_file(path.into(), w, cx));
    app.frame(cx, |w, cx| {
        w.click("file-editor", cx);
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-up"
            } else {
                "ctrl-home"
            },
            cx,
        );
    });
    app
}

#[gpui_kit::test]
fn line_history_hover_preview_click_escape_and_independent_scroll(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "updated\nsecond\n").unwrap();
    git(&dir, &["commit", "-am", "second version\n\ndetails"]);
    let hash = git(&dir, &["rev-parse", "--short=8", "HEAD"]);
    let app = open_document(&dir, cx, "base.txt");
    app.frame(cx, |w, cx| {
        let rect = w.find(("line-history", 1usize)).bounds();
        let editor = app.view.read(cx).tabs.current().unwrap().editor(cx);
        assert!(rect.center().x < editor.input_bounds().left() + editor.line_number_width());
        assert!(editor.row_bounds(0).unwrap().contains(&rect.center()));
        hover_at(w, cx, rect.center());
    });
    advance(cx, 249);
    app.frame(cx, |w, _| {
        assert!(w.try_find("line-history-popup").is_none())
    });
    advance(cx, 1);
    app.frame(cx, |w, cx| {
        assert!(w.find("line-history-popup").visible());
        assert_eq!(w.find(("line-hash", 0usize)).label(), Some(hash.trim()));
        assert!(w.try_find(("line-hash", 1usize)).is_none());
        let center = w.find("line-expand").bounds().center();
        hover_at(w, cx, center);
    });
    advance(cx, 300);
    app.click(cx, "line-expand");
    app.frame(cx, |w, cx| {
        assert!(w.find(("line-hash", 1usize)).visible());
        hover_at(w, cx, point(px(1.), px(1.)));
    });
    advance(cx, 300);
    app.frame(cx, |w, cx| {
        assert!(w.find("line-history-popup").visible());
        w.press("escape", cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.try_find("line-history-popup").is_none());
        w.press("down", cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.try_find(("line-history", 1usize)).is_none());
        let center = w.find(("line-history", 2usize)).bounds().center();
        hover_at(w, cx, center);
    });
    advance(cx, 250);
    app.frame(cx, |w, cx| {
        assert!(w.find("line-expand").visible());
        hover_at(w, cx, point(px(1.), px(1.)));
    });
    advance(cx, 201);
    app.frame(cx, |w, _| {
        assert!(w.try_find("line-history-popup").is_none())
    });
    app.click(cx, ("line-history", 2usize));
    app.frame(cx, |w, cx| {
        assert!(w.find("line-history-popup").visible());
        w.click_at("file-editor", point(px(120.), px(6.)), cx);
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find("line-history-popup").is_none())
    });
}

#[gpui_kit::test]
fn line_history_retry_scroll_and_cancel_pending_preview(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let from = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    let text = format!("{}\n{}", "very long ".repeat(200), "context\n".repeat(150));
    fs::write(dir.join("base.txt"), text).unwrap();
    git(&dir, &["commit", "-am", "wide change"]);
    let to = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    let mut diff = repo::compare_file_commits(&dir, &from, &to, "base.txt").unwrap();
    // Simulate a temporarily unavailable revision without changing the
    // displayed contents or the snapshot's editor.
    diff.history_source.as_mut().unwrap().revision = "refs/heads/restored".into();
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.show_revision_diff(diff, from, to.clone(), w, cx)
    });
    app.frame(cx, |w, cx| {
        w.click("snapshot-modified", cx);
        w.press("home", cx);
    });
    app.frame(cx, |w, cx| {
        w.hover(("line-history", 1usize), cx);
        w.press("down", cx);
    });
    advance(cx, 300);
    app.frame(cx, |w, cx| {
        assert!(w.try_find("line-history-popup").is_none());
        w.press("up", cx);
    });
    app.click(cx, ("line-history", 1usize));
    app.frame(cx, |w, _| assert!(w.find("line-retry").visible()));
    git(&dir, &["branch", "restored"]);
    app.click(cx, "line-retry");
    app.frame(cx, |w, cx| {
        assert_eq!(w.find(("line-hash", 0usize)).label(), Some(&to[..8]));
        let panel = w.find("line-history-popup").bounds();
        let patch = w.find(("line-patch", 0usize)).bounds();
        assert!(patch.size.width < panel.size.width && panel.size.width <= px(440.));
        w.scroll(
            "snapshot-original",
            ScrollDelta::Pixels(point(px(0.), px(-200.))),
            cx,
        );
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find("line-history-popup").is_none())
    });
}

#[gpui_kit::test]
fn line_history_unsaved_insert_replace_and_historical_jump_keep_draft(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "keep\nstart\n").unwrap();
    git(&dir, &["commit", "--amend", "-am", "start"]);
    let first = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    git(&dir, &["mv", "base.txt", NEW]);
    git(&dir, &["commit", "-m", "rename"]);
    let app = open_document(&dir, cx, NEW);
    let draft = "inserted\nkeep\nstart\n";
    app.input(cx, "file-editor", draft);
    app.frame(cx, |w, cx| {
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-up"
            } else {
                "ctrl-home"
            },
            cx,
        )
    });
    app.click(cx, ("line-history", 1usize));
    app.frame(cx, |w, cx| {
        assert!(w.find("line-new").visible());
        w.press("down", cx);
        w.press("down", cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.try_find("line-history-popup").is_none());
        w.input("edited ", cx);
    });
    app.click(cx, ("line-history", 3usize));
    app.frame(cx, |w, _| {
        assert!(w.find("line-modified").visible());
        assert_eq!(w.find(("line-hash", 0usize)).label(), Some(&first[..8]));
        let patch = w.find(("line-patch", 0usize)).bounds();
        let list = w.find("line-history-list").bounds();
        let change = w.find(("line-change", 0usize));
        assert!(
            change.visible() && patch.size.height > px(0.) && patch.size.height <= px(150.),
            "list {list:?} patch {patch:?} link {:?}",
            change.bounds()
        );
    });
    app.click(cx, ("line-change", 0usize));
    app.check(cx, |s, cx| {
        assert_eq!(s.selected.as_ref().unwrap().commit.hash, first);
        assert_eq!(s.tabs.review().unwrap().data.path, "base.txt");
        assert_eq!(
            s.tabs.review().unwrap().snapshot(cx).target_rows(cx),
            [None, Some(1)]
        );
        assert_eq!(s.tabs.unsaved(), [NEW]);
    });
    app.click(cx, ("file-tab", 0usize));
    app.check(cx, |s, cx| {
        assert_eq!(
            s.tabs.current().unwrap().text(cx),
            "inserted\nkeep\nedited start\n"
        )
    });
    assert_eq!(fs::read_to_string(dir.join(NEW)).unwrap(), "keep\nstart\n");
}

#[gpui_kit::test]
fn line_history_page_through_rename_and_reveal_far_line(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    revisions(&dir);
    let deleted = git(&dir, &["rev-parse", "HEAD~21"]);
    let app = open_document(&dir, cx, NEW);
    app.frame(cx, |w, cx| {
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-down"
            } else {
                "ctrl-end"
            },
            cx,
        );
        w.press("up", cx);
        w.press("up", cx);
    });
    app.click(cx, ("line-history", 161usize));
    let scroll = cx.update(|cx| {
        app.view
            .read(cx)
            .tabs
            .current()
            .unwrap()
            .editor(cx)
            .scroll_y_f64()
    });
    let bottom = |cx: &mut TestAppContext| {
        app.frame(cx, |w, cx| {
            assert!(w.find("line-history-popup").bounds().size.height <= px(480.));
            w.scroll(
                "line-history-list",
                ScrollDelta::Pixels(point(px(0.), px(-20000.))),
                cx,
            );
        })
    };
    bottom(cx);
    app.click(cx, "line-more");
    bottom(cx);
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().editor(cx).scroll_y_f64(), scroll)
    });
    app.frame(cx, |w, cx| {
        assert!(w.try_find("line-more").is_none());
        assert!(w.find(("line-hash", 22usize)).visible());
        assert_eq!(w.find(("line-hash", 21usize)).label(), Some(&deleted[..8]));
        w.click(("line-hash", 21usize), cx);
    });
    app.frame(cx, |_, _| {});
    app.frame(cx, |w, cx| {
        let review = app.view.read(cx).tabs.review().unwrap();
        assert_eq!(review.data.path, OLD);
        assert!(w.try_find("line-history-popup").is_none());
        let snap = review.snapshot(cx);
        assert_eq!(snap.target_rows(cx), [Some(161), None]);
        assert!(snap.editors(cx)[0].scroll_y_f64() < -1000.);
        assert!(snap.editors(cx)[0].row_bounds(161).is_some());
    });
}

#[gpui_kit::test]
fn line_history_split_tracks_focus_revision_and_unsaved_rows(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    fs::write(&file, "changed\nsame\n").unwrap();
    git(&dir, &["commit", "-am", "changed"]);
    let hash = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    fs::write(&file, "recent\nsame\n").unwrap();
    git(&dir, &["commit", "-am", "newer"]);
    fs::write(&file, "dirty\nsame\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.diff("base.txt".into(), Source::Commit(hash.clone(), None), w, cx)
    });
    app.click(cx, "snapshot-original");
    app.frame(cx, |w, cx| {
        assert!(w.try_find(("line-history", 1usize)).is_none());
        w.click("snapshot-modified", cx);
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-up"
            } else {
                "ctrl-home"
            },
            cx,
        );
    });
    app.click(cx, ("line-history", 1usize));
    app.frame(cx, |w, cx| {
        assert_eq!(w.find(("line-hash", 0usize)).label(), Some(&hash[..8]));
        w.press("down", cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.find(("line-history", 2usize)).visible());
        assert!(w.try_find("line-history-popup").is_none());
        w.press("home", cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.find(("line-history", 1usize)).visible());
        w.press("end", cx);
        w.press("down", cx);
    });
    app.frame(cx, |w, _| {
        assert!(w.find(("line-history", 2usize)).visible());
    });
    app.act(cx, |s, w, cx| {
        s.diff("base.txt".into(), Source::Changes(false, None), w, cx)
    });
    app.frame(cx, |w, cx| {
        w.click("file-editor", cx);
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-up"
            } else {
                "ctrl-home"
            },
            cx,
        );
        w.input("insert\n", cx);
    });
    advance(cx, 150);
    app.click(cx, ("line-history", 2usize));
    app.frame(cx, |w, cx| {
        assert!(w.find("line-modified").visible());
        w.click("close-line-history", cx);
    });
    app.click(cx, "mode");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("line-history", 2usize)).is_none())
    });
}

#[gpui_kit::test]
fn line_history_staged_gutter_reads_index_without_editing_worktree(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let hash = git(&dir, &["rev-parse", "HEAD"]);
    let file = dir.join("base.txt");
    fs::write(&file, "inserted\nstart\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(&file, "disk only\n").unwrap();
    let index = git(&dir, &["write-tree"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.diff("base.txt".into(), Source::Changes(true, None), w, cx)
    });
    app.frame(cx, |w, cx| {
        let right = w.find(("line", 1usize)).bounds();
        w.click_at(
            "review-content",
            right.center() - w.find("review-content").bounds().origin,
            cx,
        );
    });
    app.frame(cx, |w, cx| {
        let icon = w.find(("line-history", 2usize));
        assert!(
            icon.bounds()
                .contains(&w.find(("line", 1usize)).bounds().center())
        );
        w.click(("line-history", 2usize), cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.find("line-history-popup").visible());
        assert_eq!(w.find(("line-hash", 0usize)).label(), Some(&hash[..8]));
        assert!(w.try_find("line-modified").is_none());
        w.click(("line-history", 2usize), cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.try_find("line-history-popup").is_none());
        w.press("up", cx);
    });
    app.click(cx, ("line-history", 1usize));
    app.frame(cx, |w, _| assert!(w.find("line-new").visible()));
    app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));
    assert_eq!(fs::read_to_string(&file).unwrap(), "disk only\n");
    assert_eq!(index, git(&dir, &["write-tree"]));
}

#[gpui_kit::test]
fn line_history_file_comparison_and_multiple_files_use_patch_paths(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let from = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    fs::write(dir.join("base.txt"), "changed\nother\n").unwrap();
    git(&dir, &["commit", "-am", "change base"]);
    let first = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    fs::write(dir.join("extra.txt"), "another file\n").unwrap();
    git(&dir, &["add", "extra.txt"]);
    git(&dir, &["commit", "-m", "add extra"]);
    let last = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    let data = repo::compare_file_commits(&dir, &from, &first, "base.txt").unwrap();
    app.act(cx, |s, w, cx| {
        s.show_revision_diff(data, from.clone(), first.clone(), w, cx)
    });
    app.frame(cx, |w, cx| {
        w.click("snapshot-modified", cx);
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-up"
            } else {
                "ctrl-home"
            },
            cx,
        );
    });
    app.click(cx, ("line-history", 1usize));
    app.frame(cx, |w, _| {
        assert_eq!(w.find(("line-hash", 0usize)).label(), Some(&first[..8]));
    });
    let data = repo::compare_commits(&dir, &from, &last).unwrap();
    app.act(cx, |s, w, cx| {
        s.show_revision_diff(data, from, last.clone(), w, cx)
    });
    for (text, rev) in [
        ("another file", last.as_str()),
        ("changed", &first),
        ("start", ""),
    ] {
        app.frame(cx, |w, cx| {
            let source = w
                .find_all("source")
                .into_iter()
                .find(|e| e.visible() && e.value().is_some_and(|v| v.contains(text)))
                .unwrap()
                .bounds();
            w.click_at(
                "review-content",
                source.center() - w.find("review-content").bounds().origin,
                cx,
            );
        });
        if rev.is_empty() {
            app.frame(cx, |w, _| {
                assert!(w.try_find(("line-history", 1usize)).is_none())
            });
        } else {
            app.frame(cx, |w, cx| {
                let icon = w.find(("line-history", 1usize));
                assert!(icon.visible());
                w.click(("line-history", 1usize), cx);
            });
            app.frame(cx, |w, cx| {
                assert!(w.find("line-history-popup").visible());
                assert_eq!(w.find(("line-hash", 0usize)).label(), Some(&rev[..8]));
                w.press("escape", cx);
            });
        }
    }
}

#[gpui_kit::test]
fn line_history_stash_uses_the_untracked_parent(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("extra.txt"), "only in stash\n").unwrap();
    git(&dir, &["stash", "push", "-u", "-m", "new"]);
    let expected = git(&dir, &["rev-parse", "stash^3"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.click(cx, "git-changes-tab");
    app.click(cx, ("stash", 0usize));
    app.click(cx, ("committed", 0usize));
    app.frame(cx, |w, cx| {
        w.click("snapshot-modified", cx);
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-up"
            } else {
                "ctrl-home"
            },
            cx,
        );
    });
    app.click(cx, ("line-history", 1usize));
    app.frame(cx, |w, _| {
        assert_eq!(w.find(("line-hash", 0usize)).label(), Some(&expected[..8]))
    });
    assert!(!dir.join("extra.txt").exists());
}
