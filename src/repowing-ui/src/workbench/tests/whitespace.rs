use super::super::review::Source;
use super::*;
use gpui_kit::component::diff::DiffSide;

const ORIGINAL: &str = "a b\nkeep\nold\nstay\nc delta\nanchor\nlast\n";
const EDITED: &str = "ab\nkeep\nnew\nstay\nc\tdelta\nanchor\nchanged\n";

fn setup(tmp: &Path, cx: &mut TestAppContext) -> (Session, std::path::PathBuf) {
    let dir = tmp.join("repo");
    fixture(&dir);
    git(&dir, &["config", "core.autocrlf", "false"]);
    fs::write(dir.join("base.txt"), ORIGINAL).unwrap();
    git(&dir, &["commit", "-am", "original"]);
    fs::write(dir.join("base.txt"), EDITED).unwrap();
    let app = Session::new(cx, &tmp.join("config"), Some(&dir));
    (app, dir)
}

fn open(app: &Session, cx: &mut TestAppContext, staged: bool) {
    app.act(cx, |s, w, cx| {
        s.diff("base.txt".into(), Source::Changes(staged, None), w, cx)
    });
    if !cx.update(|cx| app.view.read(cx).prefs.unified) {
        app.frame(cx, |w, _| assert!(w.try_find("diff-whitespace").is_none()));
        app.click(cx, "mode");
    }
    app.click(cx, "diff-whitespace");
    app.check(cx, |s, _| {
        let r = s.tabs.review().unwrap();
        assert_eq!(r.shown_hunks(), [(3, Some(1)), (7, Some(3))]);
        assert_eq!(r.current_hunk(), 0);
    });
}

fn hover_block(app: &Session, cx: &mut TestAppContext, last: bool) {
    app.frame(cx, |w, cx| {
        let mut points = w
            .find_all("block-line")
            .into_iter()
            .filter(|e| e.visible())
            .map(|e| e.bounds().center())
            .collect::<Vec<_>>();
        points.sort_by(|a, b| a.y.partial_cmp(&b.y).unwrap());
        let lines = if last {
            &points[points.len() - 2..]
        } else {
            &points[..2]
        };
        hover_at(w, cx, lines[0]);
        let actions = w.find("block-actions").bounds();
        assert!(actions.left() > w.find("review-content").bounds().center().x);
        hover_at(w, cx, lines[1]);
        assert_eq!(w.find("block-actions").bounds(), actions);
        w.hover("hunk", cx);
        assert_eq!(w.find("block-actions").bounds(), actions);
    });
}

#[gpui_kit::test]
fn whitespace_stages_and_unstages_by_original_patch_index(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let (app, dir) = setup(tmp.path(), cx);
    open(&app, cx, false);
    app.frame(cx, |w, cx| w.press("f8", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().current_hunk(), 1)
    });
    hover_block(&app, cx, true);
    app.click(cx, "hunk");
    assert_eq!(
        git(&dir, &["show", ":base.txt"]),
        ORIGINAL.replace("last", "changed")
    );
    assert_eq!(fs::read_to_string(dir.join("base.txt")).unwrap(), EDITED);
    git(&dir, &["add", "base.txt"]);
    open(&app, cx, true);
    hover_block(&app, cx, false);
    app.frame(cx, |w, _| assert!(w.try_find("discard-hunk").is_none()));
    app.click(cx, "hunk");
    assert_eq!(
        git(&dir, &["show", ":base.txt"]),
        EDITED.replace("new", "old")
    );
    assert_eq!(fs::read_to_string(dir.join("base.txt")).unwrap(), EDITED);
}

#[gpui_kit::test]
fn whitespace_discard_keeps_hidden_edits_and_checks_the_full_snapshot(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let (app, dir) = setup(tmp.path(), cx);
    let path = dir.join("base.txt");
    open(&app, cx, false);
    hover_block(&app, cx, false);
    app.click(cx, "discard-hunk");
    app.answer(cx, "确定");
    let remaining = EDITED.replace("new", "old");
    assert_eq!(fs::read_to_string(&path).unwrap(), remaining);
    assert_eq!(git(&dir, &["show", ":base.txt"]), ORIGINAL);
    fs::write(&path, EDITED).unwrap();
    open(&app, cx, false);
    hover_block(&app, cx, false);
    app.click(cx, "discard-hunk");
    let external = EDITED.replace("ab", "a   b");
    fs::write(&path, &external).unwrap();
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(fs::read_to_string(path).unwrap(), external);
    assert_eq!(git(&dir, &["show", ":base.txt"]), ORIGINAL);
}

#[gpui_kit::test]
fn whitespace_search_and_navigation_use_only_the_visible_snapshot(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let (app, dir) = setup(tmp.path(), cx);
    open(&app, cx, false);
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    app.input(cx, "diff-query", "a b");
    let count = |cx: &mut TestAppContext, n| {
        app.check(cx, |s, cx| {
            let r = s.tabs.review().unwrap();
            assert_eq!(r.find.as_ref().unwrap().read(cx).result().1, n);
            assert!(r.data.content.contains("-a b\n+ab\n"));
        })
    };
    count(cx, 0);
    app.click(cx, "diff-whitespace");
    count(cx, 1);
    app.click(cx, "next");
    app.click(cx, "next");
    app.click(cx, "diff-whitespace");
    count(cx, 0);
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().current_hunk(), 1)
    });
    app.frame(cx, |w, cx| w.press("shift-f8", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().current_hunk(), 0)
    });
    // The single-line GPUI input removes pasted tabs. Find the text
    // after the tab, which now occurs once on the neutral context row.
    app.input(cx, "diff-query", "delta");
    app.check(cx, |s, cx| {
        let r = s.tabs.review().unwrap();
        let (_, n, hit) = r.find.as_ref().unwrap().read(cx).result();
        assert_eq!(n, 1);
        let p = hit.unwrap();
        assert_eq!((p.side(), p.line()), (DiffSide::Modified, 5));
    });
    app.click(cx, "mode");
    count(cx, 2);
    app.check(cx, |s, _| {
        let r = s.tabs.review().unwrap();
        assert_eq!(r.shown_hunks().len(), 4);
        assert_eq!(r.current_hunk(), 1);
    });
    assert_eq!(fs::read_to_string(dir.join("base.txt")).unwrap(), EDITED);
    assert_eq!(git(&dir, &["show", ":base.txt"]), ORIGINAL);
}

#[gpui_kit::test]
fn whitespace_commit_search_excludes_neutral_lines_and_restores_their_hits(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "key 1\nkeep\nkey old\n").unwrap();
    git(&dir, &["commit", "-am", "original"]);
    fs::write(dir.join("base.txt"), "key1\nkeep\nkey new\n").unwrap();
    git(&dir, &["commit", "-am", "changes"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    app.input(cx, "commit-query", "key");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(220));
    cx.run_until_parked();
    app.click(cx, ("committed", 0usize));
    app.click(cx, "mode");
    let locations = |cx: &mut TestAppContext, lines: &[usize]| {
        app.check(cx, |s, cx| {
            let r = s.tabs.review().unwrap();
            let hits = s.commit_highlights(r, cx);
            assert_eq!(
                hits.iter()
                    .map(|span| span.position().line())
                    .collect::<Vec<_>>(),
                lines
            );
        })
    };
    locations(cx, &[1, 1, 3, 3]);
    app.click(cx, "diff-whitespace");
    locations(cx, &[3, 3]);
    app.click(cx, "mode");
    locations(cx, &[1, 1, 3, 3]);
}

#[gpui_kit::test]
fn whitespace_all_hidden_cannot_be_written_and_requests_are_tab_local(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let (app, dir) = setup(tmp.path(), cx);
    let file = dir.join("base.txt");
    let spaced = ORIGINAL.replace("a b", "ab").replace("old\n", "old\n\n");
    fs::write(&file, &spaced).unwrap();
    app.click(cx, ("file", 2usize));
    app.click(cx, "mode");
    app.frame(cx, |w, cx| {
        w.click("diff-whitespace", cx);
        w.click("diff-whitespace", cx);
    });
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().shown_hunks().len(), 2)
    });
    app.click(cx, "diff-whitespace");
    app.check(cx, |s, _| {
        assert!(s.tabs.review().unwrap().shown_hunks().is_empty())
    });
    app.frame(cx, |w, _| {
        for id in ["hunk", "discard-hunk", "prev", "next"] {
            assert!(w.try_find(id).is_none(), "{id}");
        }
    });
    app.act(cx, |s, w, cx| s.compare_file("base.txt".into(), w, cx));
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().shown_hunks().len(), 2)
    });
    app.click(cx, ("file-tab", 0usize));
    app.check(cx, |s, _| {
        assert!(s.tabs.review().unwrap().shown_hunks().is_empty())
    });
    app.click(cx, "mode");
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().shown_hunks().len(), 2)
    });
    assert_eq!(fs::read_to_string(&file).unwrap(), spaced);
    assert_eq!(git(&dir, &["show", ":base.txt"]), ORIGINAL);
}

#[gpui_kit::test]
fn whitespace_multifile_and_truncated_views_navigate_without_write_actions(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let (app, dir) = setup(tmp.path(), cx);
    for truncated in [false, true] {
        app.act(cx, |s,w,cx| {
            let content = format!("diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1,3 +1,3 @@\n- x\n+x\n keep\n-foo\n+bar\ndiff --git a/g b/g\n--- a/g\n+++ b/g\n@@ -50,1 +55,{} @@\n-original\n+modified\n", if truncated {9} else {1});
            let data = super::super::FileDiff {
                path:"base.txt".into(), content, binary:false, truncated,
                patch:None, worktree:None, history_source:None
            };
            s.show_diff(data,Source::Changes(false,None),w,cx);
        });
        if !truncated {
            app.click(cx, "mode");
        }
        app.click(cx, "diff-whitespace");
        app.check(cx, |s, _| {
            assert_eq!(
                s.tabs.review().unwrap().shown_hunks(),
                [(3, None), (55, None)]
            )
        });
        app.frame(cx, |w, cx| {
            assert!(w.try_find("hunk").is_none() && w.try_find("discard-hunk").is_none());
            w.press("f8", cx);
        });
        app.check(cx, |s, _| {
            assert_eq!(s.tabs.review().unwrap().current_hunk(), 1)
        });
        app.frame(cx, |w, cx| w.press("secondary-f", cx));
        app.input(cx, "diff-query", "original");
        app.check(cx, |s, cx| {
            let (_, count, p) = s
                .tabs
                .review()
                .unwrap()
                .find
                .as_ref()
                .unwrap()
                .read(cx)
                .result();
            let p = p.unwrap();
            assert_eq!(
                (count, p.path().as_str(), p.side(), p.line()),
                (1, "g", DiffSide::Original, 50)
            );
        });
    }
    assert_eq!(git(&dir, &["show", ":base.txt"]), ORIGINAL);
}

#[gpui_kit::test]
fn whitespace_large_truncated_patch_searches_a_long_line_and_keeps_the_partial_tail(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = setup(tmp.path(), cx);
    // Almost the 60,000 line display cap. Neither the number of folded
    // context rows nor the per-frame paint budget should limit navigation.
    let padding = " context\n".repeat(59_980);
    let long = "Q".repeat(16_384);
    let content = format!(
        "--- a/demo\n+++ b/demo\n@@ -1,59982 +1,59990 @@\n-a b\n+ab\n{padding}-old\n+{long}\n"
    );
    app.act(cx, |s, w, cx| {
        let data = super::super::FileDiff {
            path: "demo".into(),
            content,
            binary: false,
            truncated: true,
            patch: None,
            worktree: None,
            history_source: None,
        };
        s.show_diff(data, Source::Changes(false, None), w, cx);
    });
    app.click(cx, "mode");
    let start = std::time::Instant::now();
    app.click(cx, "diff-whitespace");
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().shown_hunks(), [(59_982, None)]);
    });
    let filtered = start.elapsed();
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    app.input(cx, "diff-query", "q");
    app.click(cx, "diff-find-prev");
    app.check(cx, |s, cx| {
        let r = s.tabs.review().unwrap();
        let (current, count, p) = r.find.as_ref().unwrap().read(cx).result();
        assert_eq!(
            (current, count, p.unwrap().line()),
            (16_383, 16_384, 59_982)
        );
        assert!(!r.can_edit());
    });
    eprintln!(
        "filter {filtered:?}, including search & previous {:?}",
        start.elapsed()
    );
    app.frame(cx, |w, _| assert!(w.try_find("hunk").is_none()));
}
