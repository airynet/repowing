use super::super::review::Source;
use super::*;
use gpui_kit::component::diff::DiffSide;
use std::time::Duration;

fn finish(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_millis(210));
    cx.run_until_parked();
}

fn filter(app: &Session, cx: &mut TestAppContext, text: &str, paths: &[&str]) {
    app.input(cx, "commit-query", text);
    app.check(cx, |s, _| {
        let detail = s.selected.as_ref().unwrap();
        assert!(detail.progress().0);
        assert!(detail.visible_indices().is_empty());
        assert!(s.busy.is_none());
    });
    finish(cx);
    app.check(cx, |s, _| {
        let detail = s.selected.as_ref().unwrap();
        assert!(!detail.progress().0);
        let mut actual = detail
            .visible_indices()
            .into_iter()
            .map(|i| detail.files[i].path.as_str())
            .collect::<Vec<_>>();
        actual.sort_unstable();
        assert_eq!(actual, paths);
    });
}

#[gpui_kit::test]
fn detail_tabs_preserve_draft_and_query_and_switch_to_stash(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "stored tracked\n").unwrap();
    fs::write(dir.join("extra.txt"), "stored extra\n").unwrap();
    git(&dir, &["stash", "push", "-u", "-m", "both"]);
    fs::write(dir.join("extra.txt"), "external change\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.input(cx, "message", "保留草稿");
    app.click(cx, ("commit", 0usize));
    let tabs = |cx: &mut TestAppContext, name: &str| {
        app.frame(cx, |w, _| {
            assert!(w.try_find("back").is_none());
            let detail = w.find("detail-tab");
            assert_eq!(detail.label(), Some(name));
            let close = w.find("close-detail").bounds();
            assert!(detail.bounds().right() <= close.left());
            assert!(close.right() < w.find("git-changes-tab").bounds().left());
        });
    };
    tabs(cx, "提交详情");
    filter(&app, cx, "start", &["base.txt"]);
    app.click(cx, "git-changes-tab");
    app.frame(cx, |w, cx| {
        assert!(w.try_find("commit-query").is_none());
        let s = app.view.read(cx);
        assert!(s.can_commit_shortcut(w, cx));
        assert_eq!(
            s.editor(s.repo.as_ref().unwrap()).read(cx).value().as_str(),
            "保留草稿"
        );
    });
    app.click(cx, "detail-tab");
    app.check(cx, |s, cx| {
        assert_eq!(
            s.active_detail().unwrap().input.read(cx).value().as_str(),
            "start"
        )
    });
    app.click(cx, "git-changes-tab");
    app.click(cx, ("stash", 0usize));
    tabs(cx, "储藏详情");
    filter(&app, cx, "stored extra", &["extra.txt"]);
    app.click(cx, ("committed", 0usize));
    app.check(cx, |s, cx| {
        let review = s.tabs.review().unwrap();
        assert_eq!(review.data.path, "extra.txt");
        assert!(!review.data.content.contains("external change"));
        let [before, after] = review.snapshot(cx).editors(cx);
        assert!(before.value().is_empty());
        assert_eq!(after.value().as_str(), "stored extra\n");
        assert!(!review.can_edit());
        assert_eq!(s.commit_highlights(review, cx).len(), 1);
    });
    app.click(cx, "close-detail");
    app.frame(cx, |w, _| {
        assert!(w.try_find("detail-tab").is_none());
        assert!(w.find("git-changes-tab").visible());
        assert!(w.find("message").visible());
    });
    app.check(cx, |s, _| {
        assert!(s.selected.is_none() && s.tabs.review().is_some())
    });
}

#[gpui_kit::test]
fn selecting_a_change_keeps_both_tabs_and_the_file_list_in_place(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "modified\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    app.click(cx, "git-changes-tab");
    for width in [360., 320., 260.] {
        app.act(cx, |s, _, cx| {
            s.layout.right_width = Some(width);
            s.layout_id += 1;
            s.reset_changes();
            cx.notify();
        });
        let file = ("file", 2usize);
        let mut before = None;
        app.frame(cx, |w, _| before = Some(w.find(file).bounds()));
        app.select_file(cx, file.1, false);
        app.frame(cx, |w, _| {
            assert_eq!(w.find(file).bounds(), before.unwrap());
            for id in [
                "selection-count",
                "stash-selected",
                "discard-selected",
                "stage-selected",
            ] {
                assert!(w.try_find(id).is_none());
            }
            let mut right = w.find("detail-tab").bounds().right();
            for id in [
                "close-detail",
                "git-changes-tab",
                "compact-changes",
                "stash-create",
            ] {
                let bounds = w.find(id).bounds();
                assert!(
                    right <= bounds.left() && bounds.right() <= w.viewport_size().width,
                    "{id} {bounds:?} after {right:?}"
                );
                right = bounds.right();
            }
        });
    }
}

#[gpui_kit::test]
fn stash_detail_switches_snapshots_and_uses_the_stored_rename(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    git(&dir, &["mv", "base.txt", "改名.txt"]);
    git(&dir, &["stash", "push", "-m", "rename"]);
    fs::write(dir.join("extra.txt"), "untracked only\n").unwrap();
    git(&dir, &["stash", "push", "-u", "-m", "new"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    app.click(cx, "committed/.");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("committed", 0usize)).is_none())
    });
    app.click(cx, "git-changes-tab");
    app.click(cx, ("stash", 0usize));
    app.frame(cx, |w, _| assert!(w.find(("committed", 0usize)).visible()));
    filter(&app, cx, "untracked", &["extra.txt"]);
    app.click(cx, "stashed/.");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("committed", 0usize)).is_none())
    });
    app.click(cx, "clear-commit-query");
    app.frame(cx, |w, _| assert!(w.find(("committed", 0usize)).visible()));
    app.click(cx, "git-changes-tab");
    app.click(cx, ("stash", 1usize));
    app.check(cx, |s, cx| {
        let detail = s.active_detail().unwrap();
        assert!(detail.input.read(cx).value().is_empty());
        assert_eq!(detail.files.len(), 1);
        assert_eq!(detail.files[0].original_path.as_deref(), Some("base.txt"));
        assert_eq!(detail.files[0].path, "改名.txt");
    });
    app.click(cx, ("committed", 0usize));
    app.check(cx, |s, _| {
        let review = s.tabs.review().unwrap();
        assert!(review.data.content.contains("rename from base.txt"));
        assert!(!review.can_edit());
    });
    app.click(cx, "git-changes-tab");
    app.click(cx, "close-detail");
    app.frame(cx, |w, _| {
        assert!(w.find(("stash", 1usize)).visible());
        assert!(w.try_find("detail-tab").is_none());
    });
    assert!(git(&dir, &["status", "--porcelain"]).is_empty());
}

#[gpui_kit::test]
fn commit_search_body_keeps_the_other_query_when_one_is_cleared(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "key 中 key\n").unwrap();
    git(&dir, &["commit", "-am", "two queries"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    filter(&app, cx, "key", &["base.txt"]);
    app.click(cx, ("committed", 0usize));
    let spans = |cx: &mut TestAppContext| {
        cx.update_window(app.handle.into(), |_, w, cx| {
            w.draw(cx).clear(cx);
            app.view.read(cx).tabs.review().unwrap().body_status(cx).2
        })
        .unwrap()
    };
    assert_eq!(spans(cx), [0..3, 8..11]);
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    app.input(cx, "diff-query", "中");
    assert_eq!(spans(cx), [0..3, 8..11, 4..7]);
    filter(&app, cx, "ey", &["base.txt"]);
    assert_eq!(spans(cx), [1..3, 9..11, 4..7]);
    app.click(cx, "commit-query");
    app.frame(cx, |w, cx| w.press("escape", cx));
    assert_eq!(spans(cx), vec![4..7]);
    filter(&app, cx, "key", &["base.txt"]);
    app.click(cx, "diff-find-close");
    assert_eq!(spans(cx), [0..3, 8..11]);
}

#[gpui_kit::test]
fn commit_search_preserves_pasted_leading_and_internal_tabs(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let text = "\t中文😀\tkey";
    fs::write(dir.join("base.txt"), format!("{text}\n")).unwrap();
    fs::write(dir.join("other.txt"), "中文😀\tkey\n中文😀key\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "tabs"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    app.click(cx, "commit-query");
    app.frame(cx, |w, cx| {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.into()));
        w.press("secondary-v", cx);
        w.press("shift-enter", cx);
    });
    finish(cx);
    app.check(cx, |s, cx| {
        let detail = s.selected.as_ref().unwrap();
        assert_eq!(detail.input.read(cx).value().as_str(), text);
        assert_eq!(detail.visible_indices(), [0]);
    });
    app.click(cx, ("committed", 0usize));
    app.check(cx, |s, cx| {
        let spans = s.commit_highlights(s.tabs.review().unwrap(), cx);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].span(), 0..text.len());
    });
    app.click(cx, "commit-query");
    app.frame(cx, |w, cx| w.press("escape", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.selected.as_ref().unwrap().visible_indices(), [0, 1]);
    });
}

#[gpui_kit::test]
fn commit_search_rename_context_deletion_and_independent_find(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::create_dir_all(dir.join("src/ui")).unwrap();
    let before = "src/ui/旧.txt";
    let after = "src/ui/新.txt";
    let context = (1..=100)
        .map(|n| format!("unchanged {n}\n"))
        .collect::<String>();
    fs::write(dir.join(before), format!("first\n{context}😀旧[ABC]+\n")).unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "before"]);
    git(&dir, &["mv", before, after]);
    fs::write(
        dir.join(after),
        format!("second\n{context}😀新[abc]+[Abc]+\n"),
    )
    .unwrap();
    fs::write(dir.join("unchanged.txt"), "different\n").unwrap();
    fs::write(dir.join("binary"), b"\0[abc]+").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "rename"]);
    let hash = git(&dir, &["rev-parse", "HEAD"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    app.click(cx, "copy-commit");
    app.check(cx, |s, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            hash.trim()
        );
        assert_eq!(s.selected.as_ref().unwrap().progress(), (false, 0, None));
    });
    filter(&app, cx, "unchanged", &[]);
    app.frame(cx, |w, _| {
        assert!(w.find("commit-hint").visible());
        assert!(w.try_find("committed/.").is_none());
    });
    filter(&app, cx, "[abc]+", &[after]);
    app.click(cx, ("committed", 0usize));
    app.frame(cx, |w, _| {
        let tab = w.find(("file-tab", 0usize));
        assert_eq!(tab.label(), Some("新.txt"));
        assert_eq!(
            tab.description(),
            Some(format!("{} · {after}", &hash[..8]).as_str())
        );
    });
    app.check(cx, |s, cx| {
        let review = s.tabs.review().unwrap();
        assert!(
            matches!(&review.source, Source::Commit(h, Some(p)) if h == hash.trim() && p == before)
        );
        let spans = s.commit_highlights(review, cx);
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].position().side(), DiffSide::Original);
        assert_eq!(spans[0].position().line(), 102);
        assert_eq!(spans[0].span(), 7..13);
        assert_eq!(spans[1].position().side(), DiffSide::Modified);
        assert_eq!(spans[1].span(), 7..19);
        assert_eq!(review.current_hunk(), 1);
    });
    app.frame(cx, |w, cx| w.press("shift-f8", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().current_hunk(), 0)
    });
    app.frame(cx, |w, cx| w.press("f8", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().current_hunk(), 1)
    });
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    app.input(cx, "diff-query", "unchanged");
    app.click(cx, "diff-find-next");
    filter(&app, cx, "新[abc]", &[after]);
    app.click(cx, ("committed", 0usize));
    app.click(cx, "mode");
    app.check(cx, |s, cx| {
        let review = s.tabs.review().unwrap();
        let spans = s.commit_highlights(review, cx);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].position().side(), DiffSide::Modified);
        let (index, count, _) = review.find.as_ref().unwrap().read(cx).result();
        assert_eq!((index, count), (1, 100));
    });
    app.click(cx, "commit-query");
    app.frame(cx, |w, cx| w.press("escape", cx));
    app.frame(cx, |w, _| assert!(w.find("diff-query").visible()));
    app.check(cx, |s, cx| {
        let d = s.selected.as_ref().unwrap();
        assert!(!d.filtering());
        assert_eq!(d.visible_indices().len(), 3);
        assert!(s.commit_highlights(s.tabs.review().unwrap(), cx).is_empty());
    });
}

#[gpui_kit::test]
fn commit_search_preserves_folds_and_discards_stale_queries_and_commits(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::create_dir_all(dir.join("a/b")).unwrap();
    for i in 0..6 {
        fs::write(dir.join(format!("a/b/file{i}")), format!("text{i}\n")).unwrap();
    }
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "several batches"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    app.click(cx, "committed/a/b");
    app.input(cx, "commit-query", "text1");
    cx.executor().advance_clock(Duration::from_millis(150));
    app.check(cx, |s, _| {
        assert_eq!(s.selected.as_ref().unwrap().progress(), (true, 0, None))
    });
    filter(&app, cx, "text5", &["a/b/file5"]);
    app.frame(cx, |w, _| assert!(w.find(("committed", 0usize)).visible()));
    app.click(cx, "committed/a/b");
    app.check(cx, |s, _| {
        let d = s.selected.as_ref().unwrap();
        assert_eq!(d.progress(), (false, 6, None));
        assert!(d.folded.contains("committed/a/b"));
        assert!(s.layout.collapsed.contains("committed/a/b"));
    });
    app.click(cx, "committed/a/b");
    app.click(cx, "clear-commit-query");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("committed", 0usize)).is_none())
    });
    app.input(cx, "commit-query", "text3");
    app.click(cx, ("commit", 1usize));
    finish(cx);
    app.check(cx, |s, cx| {
        let d = s.selected.as_ref().unwrap();
        assert_eq!(d.commit.subject, "start");
        assert_eq!(d.progress(), (false, 0, None));
        assert!(d.input.read(cx).value().is_empty());
        assert_eq!(d.files[d.visible_indices()[0]].path, "base.txt");
    });
    app.input(cx, "commit-query", "start");
    app.click(cx, "close-detail");
    finish(cx);
    app.check(cx, |s, _| assert!(s.selected.is_none()));
}

#[gpui_kit::test]
fn commit_search_retries_failed_reads_and_keeps_truncated_results(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::write(
        dir.join("huge"),
        format!("+++needle\n{}", "line\n".repeat(61000)),
    )
    .unwrap();
    fs::write(dir.join("small"), "needle\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "truncated"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    app.act(cx, |s, _, _| {
        let files = &mut s.selected.as_mut().unwrap().files;
        std::sync::Arc::make_mut(files)[1].path = "../invalid".to_owned();
    });
    filter(&app, cx, "needle", &["huge"]);
    app.check(cx, |s, _| {
        let (_, cached, warning) = s.selected.as_ref().unwrap().progress();
        assert_eq!(cached, 1);
        let warning = warning.unwrap();
        assert!(warning.contains("1 个文件读取失败") && warning.contains("仅搜索已加载"));
    });
    app.act(cx, |s, _, _| {
        let files = &mut s.selected.as_mut().unwrap().files;
        std::sync::Arc::make_mut(files)[1].path = "small".to_owned();
    });
    filter(&app, cx, "NEEDLE", &["huge", "small"]);
    app.check(cx, |s, _| {
        let (_, cached, warning) = s.selected.as_ref().unwrap().progress();
        assert_eq!(cached, 2);
        assert!(!warning.unwrap().contains("读取失败"));
    });
}

#[gpui_kit::test]
fn commit_search_unified_wrap_keeps_byte_ranges_and_does_not_edit_text(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    let config = tmp.path().join("config");
    fixture(&dir);
    let before = "示例🎯".repeat(512);
    let content = format!("{before}Needle\n");
    fs::write(dir.join("base.txt"), &content).unwrap();
    git(&dir, &["commit", "-am", "long line"]);
    let app = Session::new(cx, &config, Some(&dir));
    app.click(cx, ("commit", 0usize));
    filter(&app, cx, "needle", &["base.txt"]);
    app.click(cx, ("committed", 0usize));
    app.frame(cx, |w, _| assert!(w.try_find("diff-wrap").is_none()));
    app.click(cx, "mode");
    for (step, disabled) in [false, true, false].into_iter().enumerate() {
        if step > 0 {
            app.click(cx, "diff-wrap");
        }
        app.frame(cx, |w, _| assert!(w.find("diff-wrap").visible()));
        app.check(cx, |s, cx| {
            let review = s.tabs.review().unwrap();
            let spans = s.commit_highlights(review, cx);
            assert_eq!(spans[0].span(), before.len()..before.len() + 6);
            assert_eq!(review.current_hunk(), 0);
            assert!(!review.can_edit());
        });
        assert_eq!(
            Preferences::load(Some(config.clone())).disable_unified_wrap,
            disabled
        );
    }
    assert_eq!(fs::read_to_string(dir.join("base.txt")).unwrap(), content);
    assert!(git(&dir, &["status", "--porcelain"]).is_empty());
}
