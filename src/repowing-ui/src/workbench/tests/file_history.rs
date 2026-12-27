use super::*;
use gpui_kit::{ScrollDelta, point};
use std::{io::Write, process::Stdio};

pub(super) const OLD: &str = "旧 [1].txt";
pub(super) const NEW: &str = "new name.txt";

pub(super) fn revisions(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-b", "main"]);
    identity(dir);
    let mut child = Command::new("git")
        .current_dir(dir)
        .args(["fast-import", "--quiet"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let prefix = (0..160)
        .map(|i| format!("tracked row {i}\n"))
        .collect::<String>();
    for i in 0..23 {
        let message = format!("change {i}");
        let body = match i {
            0 => "before\nremoved\nafter".to_owned(),
            1 => "before\nafter".to_owned(),
            _ => format!("tracked value {i}"),
        };
        let text = format!("{prefix}{body}\nend\n");
        let file = if i < 2 { OLD } else { NEW };
        writeln!(input, "commit refs/heads/main\ncommitter Local <local@example.invalid> {} +0000\ndata {}\n{message}", 1700000000 + i, message.len()).unwrap();
        if i == 2 {
            writeln!(input, "D {OLD}").unwrap();
        }
        writeln!(
            input,
            "M 100644 inline {file}\ndata {}\n{text}\n",
            text.len()
        )
        .unwrap();
    }
    drop(input);
    assert!(child.wait().unwrap().success());
    git(dir, &["checkout", "HEAD", "--", NEW]);
}

fn scroll_down(app: &Session, cx: &mut TestAppContext, id: (&'static str, usize)) {
    app.frame(cx, |w, cx| {
        w.scroll(id, ScrollDelta::Pixels(point(px(0.), px(-20000.))), cx)
    });
}

#[gpui_kit::test]
fn blame_keeps_filter_and_scroll_without_line_history(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    revisions(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.show_blame(NEW.into(), w, cx));
    app.input(cx, "blame-filter", "tracked");
    scroll_down(&app, cx, ("blame-commit", 0));
    app.frame(cx, |w, _| {
        assert!(w.find(("blame-commit", 160usize)).visible());
        assert!(w.try_find(("line-history", 160usize)).is_none());
    });
    app.click(cx, "open-blame-file");
    app.click(cx, ("file-tab", 0usize));
    app.frame(cx, |w, _| {
        assert!(w.find(("blame-commit", 160usize)).visible());
        assert_eq!(w.find("blame-filter").value(), Some("tracked"));
    });
}

#[gpui_kit::test]
fn file_history_compares_renamed_file_or_only_files_touched_by_selected_commits(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "first\nstart\nlast line\n").unwrap();
    git(&dir, &["commit", "--amend", "-am", "start"]);
    git(&dir, &["mv", "base.txt", NEW]);
    fs::write(dir.join("unrelated.txt"), "only in the middle\n").unwrap();
    git(&dir, &["add", "unrelated.txt"]);
    git(&dir, &["commit", "-m", "rename"]);
    fs::write(dir.join(NEW), "first\nchanged\nlast line\n").unwrap();
    fs::write(dir.join("other.txt"), "other file\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "edit two files"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.click(cx, "show-files");
    app.change_menu(cx, ("directory-item", 0usize), "查看历史记录");
    app.click(cx, ("commit", 0usize));
    app.check(cx, |s, _| {
        assert_eq!(s.history.commits.len(), 3);
        assert!(s.selected.is_none());
        assert!(s.selection.rows.contains(&0));
    });
    app.frame(cx, |w, cx| w.right_click(("commit", 0usize), cx));
    app.frame(cx, |w, cx| {
        let menu = w.within("popup-menu");
        assert_eq!(menu.find_by_label("比较").disabled(), Some(true));
        assert_eq!(menu.find_by_label("比较提交").disabled(), Some(true));
        w.press("escape", cx);
    });
    app.frame(cx, |w, cx| {
        w.click_with_modifiers(
            ("commit", 2usize),
            gpui_kit::Modifiers {
                control: true,
                ..Default::default()
            },
            cx,
        );
    });
    app.frame(cx, |w, cx| {
        assert!(w.try_find("compare").is_none());
        w.right_click(("commit", 0usize), cx);
    });
    app.frame(cx, |w, cx| {
        let mut menu = w.within("popup-menu");
        for item in menu.elements() {
            if let Some(label) = item.label() {
                assert!(!matches!(label, "转到父提交" | "转到子提交"));
                assert_eq!(
                    item.disabled() == Some(true),
                    !matches!(label, "比较" | "比较提交"),
                    "{label}"
                );
            }
        }
        let action = menu.find_by_label("比较");
        menu.click(action.path().last().unwrap().clone(), cx);
    });
    app.frame(cx, |w, _| {
        assert!(w.find("compare-from").visible());
        assert!(w.find("compare-to").visible());
    });
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        let diff = &s.tabs.review().unwrap().data;
        assert!(diff.path.starts_with(NEW));
        assert!(diff.content.contains("-start") && diff.content.contains("+changed"));
        assert!(!diff.content.contains("other file"));
        assert!(s.commit_comparison.is_none());
    });
    app.click(cx, "return-workbench");
    app.change_menu(cx, ("commit", 2usize), "比较提交");
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        let pair = s.active_comparison().unwrap();
        assert_eq!(pair.commits.base.message, "start");
        assert_eq!(pair.commits.target.message, "edit two files");
        assert_eq!(pair.commits.files.len(), 2);
        assert_eq!(pair.commits.files[pair.selected.unwrap()].path, NEW);
        let diff = &s.tabs.review().unwrap().data;
        assert!(diff.path.starts_with(NEW));
        assert!(diff.content.contains("-start") && diff.content.contains("+changed"));
        assert!(!diff.content.contains("other file") && !diff.content.contains("unrelated"));
    });
    app.frame(cx, |w, _| {
        assert!(w.find("comparison-count").visible());
        assert!(w.find("snapshot-original").visible());
        assert!(w.find("snapshot-modified").visible());
        assert!(w.find(("compared", 1usize)).visible());
        assert!(w.try_find(("compared", 2usize)).is_none());
        assert!(w.try_find("message").is_none());
    });
    app.click(cx, ("compared", 1usize));
    app.check(cx, |s, _| {
        let diff = &s.tabs.review().unwrap().data;
        assert!(diff.path.starts_with("other.txt"));
        assert!(diff.content.contains("+other file") && !diff.content.contains("+changed"));
    });
    app.click(cx, "git-changes-tab");
    app.frame(cx, |w, _| assert!(w.find("message").visible()));
    app.click(cx, "comparison-tab");
    app.click(cx, "swap-comparison");
    app.check(cx, |s, _| {
        let pair = s.active_comparison().unwrap();
        assert_eq!(pair.commits.base.message, "edit two files");
        let diff = &s.tabs.review().unwrap().data;
        assert!(diff.path.starts_with("other.txt"));
        assert!(diff.content.contains("-other file"));
    });
    app.click(cx, "return-workbench");
    app.frame(cx, |w, cx| w.right_click(("commit", 1usize), cx));
    app.frame(cx, |w, cx| {
        let mut menu = w.within("popup-menu");
        assert_eq!(menu.find_by_label("比较").disabled(), Some(true));
        let details = menu.find_by_label("查看提交详情");
        menu.click(details.path().last().unwrap().clone(), cx);
    });
    app.check(cx, |s, _| {
        assert_eq!(s.active_detail().unwrap().commit.subject, "rename");
        assert!(s.active_comparison().is_none());
    });
    for width in [360., 260.] {
        app.act(cx, |s, _, cx| {
            s.layout.right_width = Some(width);
            s.layout_id += 1;
            cx.notify();
        });
        app.click(cx, "git-changes-tab");
        app.frame(cx, |w, _| {
            let mut end = w.find("comparison-tab").bounds().right();
            for id in [
                "close-comparison",
                "detail-tab",
                "close-detail",
                "git-changes-tab",
                "compact-changes",
                "stash-create",
            ] {
                let bounds = w.find(id).bounds();
                assert!(
                    end <= bounds.left() && bounds.right() <= w.viewport_size().width,
                    "{id} at {width}: {bounds:?}"
                );
                end = bounds.right();
            }
        });
        app.click(cx, "detail-tab");
    }
    app.click(cx, "comparison-tab");
    app.frame(cx, |w, _| assert!(w.find("comparison-count").visible()));
    app.click(cx, "close-comparison");
    app.frame(cx, |w, _| {
        assert!(w.try_find("comparison-tab").is_none());
        assert!(w.find("commit-query").visible());
    });
}

#[gpui_kit::test]
fn comparison_shows_an_empty_tree_when_the_selected_changes_cancel_out(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    let from = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    fs::write(dir.join("base.txt"), "temporary\n").unwrap();
    fs::write(dir.join("unrelated.txt"), "not selected\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "middle"]);
    fs::write(dir.join("base.txt"), "start\n").unwrap();
    git(&dir, &["commit", "-am", "restore"]);
    let to = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    let app = Session::new(cx, &temp.path().join("prefs"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.compare_changes(from, to, "base.txt".into(), w, cx)
    });
    app.check(cx, |s, _| {
        assert!(s.active_comparison().unwrap().commits.files.is_empty());
        assert!(s.tabs.current().is_none());
    });
    app.frame(cx, |w, _| {
        assert!(w.find("comparison-count").visible());
        assert!(w.try_find("compared/.").is_none());
        assert!(w.try_find(("compared", 0usize)).is_none());
    });
    app.click(cx, "close-comparison");
    app.frame(cx, |w, _| assert!(w.find("message").visible()));
}

#[gpui_kit::test]
fn comparison_tree_survives_switching_panels_and_clears_on_repository_change(
    cx: &mut TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("one");
    let other = temp.path().join("two");
    fixture(&dir);
    fixture(&other);
    let from = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    fs::create_dir_all(dir.join("src/ui")).unwrap();
    fs::write(dir.join("src/ui/one.txt"), "first\n").unwrap();
    fs::write(dir.join("src/ui/two.txt"), "second\n").unwrap();
    git(&dir, &["add", "src"]);
    git(&dir, &["commit", "-m", "two files"]);
    let to = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    fs::write(dir.join("base.txt"), "pending\n").unwrap();
    let app = Session::new(cx, &temp.path().join("prefs"), Some(&dir));
    app.input(cx, "message", "pending draft");
    app.act(cx, |s, w, cx| {
        s.compare_changes(from, to, "src/ui/two.txt".into(), w, cx)
    });
    app.frame(cx, |w, cx| {
        assert!(!app.view.read(cx).can_commit_shortcut(w, cx))
    });
    app.check(cx, |s, _| {
        assert!(s.tabs.review().unwrap().data.content.contains("+second"))
    });
    app.click(cx, "compared/.");
    app.frame(cx, |w, _| assert!(w.try_find("compared/src/ui").is_none()));
    app.click(cx, "compared/.");
    app.click(cx, "compared/src/ui");
    app.click(cx, "git-changes-tab");
    app.check(cx, |s, cx| {
        assert_eq!(
            s.editor(s.repo.as_ref().unwrap()).read(cx).value(),
            "pending draft"
        )
    });
    app.click(cx, "comparison-tab");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("compared", 0usize)).is_none())
    });
    app.click(cx, "compared/src/ui");
    app.click(cx, ("compared", 0usize));
    app.check(cx, |s, _| {
        assert!(s.tabs.review().unwrap().data.content.contains("+first"))
    });
    app.click(cx, "git-changes-tab");
    app.frame(cx, |w, cx| {
        w.click("message", cx);
        w.press("secondary-a", cx);
        w.press("backspace", cx);
    });
    app.act(cx, |s, w, cx| {
        s.switch(Some(other.to_string_lossy().into_owned()), w, cx)
    });
    app.check(cx, |s, _| assert!(s.commit_comparison.is_none()));
}
