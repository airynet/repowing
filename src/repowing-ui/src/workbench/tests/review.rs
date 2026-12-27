use super::super::review::Source;
use super::*;
use gpui_kit::component::diff::DiffSide;

fn check_match(
    app: &Session,
    cx: &mut TestAppContext,
    index: usize,
    count: usize,
    side: DiffSide,
    line: usize,
) {
    app.check(cx, |s, cx| {
        let search = s.tabs.review().unwrap().find.as_ref().unwrap().read(cx);
        let (current, total, hit) = search.result();
        assert_eq!((current, total), (index, count));
        let hit = hit.unwrap();
        assert_eq!((hit.side(), hit.line()), (side, line));
    });
}

#[gpui_kit::test]
fn review_search_shortcuts_folded_context_and_layout(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    let context = (1..=120).map(|n| format!("行 {n}\n")).collect::<String>();
    fs::write(&file, format!("旧 [A]+\n{context}末行\n")).unwrap();
    git(&dir, &["commit", "-am", "test"]);
    fs::write(&file, format!("中文😀 [a]+ [A]+\n{context}更改\n")).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.diff("base.txt".into(), Source::Changes(false, None), w, cx)
    });
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    app.frame(cx, |w, cx| {
        assert!(w.find("diff-query").visible());
        w.input("[a]+", cx);
    });
    check_match(&app, cx, 0, 3, DiffSide::Original, 1);
    app.frame(cx, |w, cx| w.press("enter", cx));
    check_match(&app, cx, 1, 3, DiffSide::Modified, 1);
    app.frame(cx, |w, cx| w.press("shift-enter", cx));
    check_match(&app, cx, 0, 3, DiffSide::Original, 1);
    app.click(cx, "diff-find-prev");
    check_match(&app, cx, 2, 3, DiffSide::Modified, 1);
    app.click(cx, "mode");
    check_match(&app, cx, 2, 3, DiffSide::Modified, 1);
    app.click(cx, "diff-find-next");
    check_match(&app, cx, 0, 3, DiffSide::Original, 1);
    app.input(cx, "diff-query", "行 80");
    check_match(&app, cx, 0, 1, DiffSide::Modified, 81);
    // Escape belongs to the topmost surface. Keep the query and its match.
    #[cfg(not(target_os = "macos"))]
    {
        app.click(cx, "view-menu");
        app.frame(cx, |w, cx| {
            assert!(w.find("popup-menu").visible());
            w.press("escape", cx);
        });
    }
    app.frame(cx, |w, _| {
        assert!(w.try_find("popup-menu").is_none());
        assert!(w.find("diff-query").visible());
    });
    check_match(&app, cx, 0, 1, DiffSide::Modified, 81);
    app.frame(cx, |w, cx| w.press("escape", cx));
    app.frame(cx, |w, _| assert!(w.try_find("diff-query").is_none()));
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    check_match(&app, cx, 0, 1, DiffSide::Modified, 81);
    app.click(cx, "diff-find-close");
    app.frame(cx, |w, _| assert!(w.try_find("diff-query").is_none()));
}

#[gpui_kit::test]
fn review_body_reuses_unchanged_rows_and_invalidates_on_selection_and_query(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::diff::DiffLineRange;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    let text = format!("😀{}\n", "中 ".repeat(8194));
    fs::write(&file, &text).unwrap();
    let index = git(&dir, &["write-tree"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.compare_file("base.txt".into(), w, cx));
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    app.input(cx, "diff-query", "中");
    // TestWindowExt::render_frame forces a full refresh, bypassing GPUI's
    // view cache. Draw normally, as when the status bar or a draft changes.
    let draw = |cx: &mut TestAppContext| {
        cx.update_window(app.handle.into(), |_, w, cx| {
            w.draw(cx).clear(cx);
            app.view.read(cx).tabs.review().unwrap().body_status(cx)
        })
        .unwrap()
    };
    let (id, draws, spans) = draw(cx);
    assert_eq!(spans.len(), 4096);
    for (i, span) in spans.iter().enumerate() {
        assert_eq!(span, &(4 + 4 * i..7 + 4 * i));
    }
    cx.update(|cx| {
        app.view.update(cx, |s, cx| {
            s.log("更新输出");
            cx.notify();
        })
    });
    cx.run_until_parked();
    let unchanged = draw(cx);
    assert_eq!((unchanged.0, unchanged.1), (id, draws));
    let state = cx.update(|cx| app.view.read(cx).tabs.review().unwrap().diff_state());
    cx.update(|cx| {
        state.update(cx, |v, cx| {
            v.set_selected_lines(
                Some(DiffLineRange::new("base.txt", DiffSide::Modified, 1, 1)),
                cx,
            );
        })
    });
    cx.run_until_parked();
    let selected = draw(cx);
    assert_eq!(selected.0, id);
    assert!(selected.1 > draws);
    assert_eq!(selected.2, spans);
    app.click(cx, "diff-find-prev");
    check_match(&app, cx, 8193, 8194, DiffSide::Modified, 1);
    let (last, _, spans) = draw(cx);
    assert_ne!(last, id);
    assert_eq!(spans.last(), Some(&(4 + 8193 * 4..7 + 8193 * 4)));
    app.click(cx, "mode");
    let unified = draw(cx);
    assert_ne!(unified.0, last);
    assert_eq!(unified.2, spans);
    app.click(cx, "diff-wrap");
    let unwrapped = draw(cx);
    assert_ne!(unwrapped.0, unified.0);
    assert_eq!(unwrapped.2, spans);
    app.input(cx, "diff-query", "😀");
    assert_eq!(draw(cx).2, vec![0..4]);
    app.input(cx, "diff-query", "不存在");
    assert!(draw(cx).2.is_empty());
    app.input(cx, "diff-query", "中");
    assert_eq!(draw(cx).2.len(), 4096);
    app.click(cx, "diff-find-close");
    app.frame(cx, |w, _| {
        assert!(w.try_find("diff-query").is_none() && w.find("file-editor").visible())
    });
    assert_eq!(fs::read_to_string(file).unwrap(), text);
    assert_eq!(git(&dir, &["write-tree"]), index);
}

#[gpui_kit::test]
fn review_pasted_tabs_are_literal_and_enter_navigates_without_editing(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::write(
        dir.join("base.txt"),
        "中文😀\tkey\n中文😀key\n中文😀 key\n中文😀\tKEY\n中文😀\\tkey\n",
    )
    .unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.diff("base.txt".into(), Source::Changes(false, None), w, cx)
    });
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    let paste = |cx: &mut TestAppContext, text: &str| {
        app.frame(cx, |w, cx| {
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.to_owned()));
            w.press("secondary-a", cx);
            w.press("secondary-v", cx);
        });
    };
    paste(cx, "中文😀\tkey");
    check_match(&app, cx, 0, 2, DiffSide::Modified, 1);
    app.frame(cx, |w, cx| w.press("shift-enter", cx));
    check_match(&app, cx, 1, 2, DiffSide::Modified, 4);
    app.frame(cx, |w, cx| w.press("enter", cx));
    check_match(&app, cx, 0, 2, DiffSide::Modified, 1);
    paste(cx, "中文😀\r\nkey");
    check_match(&app, cx, 0, 1, DiffSide::Modified, 3);
    app.frame(cx, |w, cx| w.press("secondary-z", cx));
    check_match(&app, cx, 0, 2, DiffSide::Modified, 1);
    paste(cx, "\t");
    check_match(&app, cx, 0, 2, DiffSide::Modified, 1);
    paste(cx, "\\t");
    check_match(&app, cx, 0, 1, DiffSide::Modified, 5);
    app.frame(cx, |w, cx| w.press("tab", cx));
    check_match(&app, cx, 0, 1, DiffSide::Modified, 5);
}

#[gpui_kit::test]
fn review_search_state_survives_tab_switch_and_rescans_refreshed_content(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    fs::write(&file, "staged\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(&file, "work work\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    for staged in [false, true] {
        app.act(cx, |s, w, cx| {
            s.diff("base.txt".into(), Source::Changes(staged, None), w, cx)
        });
        app.frame(cx, |w, _| assert!(w.try_find("diff-query").is_none()));
        app.frame(cx, |w, cx| w.press("secondary-f", cx));
        app.input(cx, "diff-query", if staged { "start" } else { "work" });
        if !staged {
            app.click(cx, "diff-find-next");
        }
    }
    check_match(&app, cx, 0, 1, DiffSide::Original, 1);
    app.click(cx, ("file-tab", 0usize));
    check_match(&app, cx, 1, 2, DiffSide::Modified, 1);
    fs::write(&file, "new\nwork\n").unwrap();
    app.refresh(cx);
    check_match(&app, cx, 0, 1, DiffSide::Modified, 2);
    app.click(cx, ("file-tab", 1usize));
    check_match(&app, cx, 0, 1, DiffSide::Original, 1);
    app.input(cx, "diff-query", "base.txt");
    app.check(cx, |s, cx| {
        assert_eq!(
            s.tabs
                .review()
                .unwrap()
                .find
                .as_ref()
                .unwrap()
                .read(cx)
                .result()
                .1,
            0
        )
    });
}

fn align(app: &Session, cx: &mut TestAppContext) {
    app.frame(cx, |_, _| {});
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(150));
    cx.run_until_parked();
    app.frame(cx, |_, _| {});
}

#[gpui_kit::test]
fn review_hover_stages_only_the_chosen_draft_block_and_searches_edits(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    git(&dir, &["config", "core.autocrlf", "false"]);
    fs::write(&file, "a\nb\nkeep\nc\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(&file, "first\nb\nkeep\nc\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 2usize));
    let draft = "draft\nsecond\nkeep\nother\n";
    app.input(cx, "file-editor", draft);
    align(&app, cx);
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    app.frame(cx, |w, cx| w.input("draft", cx));
    app.check(cx, |s, cx| {
        let e = s.tabs.current().unwrap().editor(cx);
        assert!(e.search_session().open);
        assert_eq!(e.search_session().query, "draft");
    });
    app.frame(cx, |w, cx| w.press("escape", cx));
    app.frame(cx, |w, cx| {
        hover_editor_line(&app.view, w, cx, 2);
        assert!(w.try_find("hunk").is_none() && w.try_find("discard-hunk").is_none());
        hover_editor_line(&app.view, w, cx, 1);
        assert!(w.find("hunk").visible() && w.find("discard-hunk").visible());
    });
    app.click(cx, "hunk");
    app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));
    assert_eq!(fs::read_to_string(&file).unwrap(), draft);
    assert_eq!(
        git(&dir, &["show", ":base.txt"]),
        "draft\nsecond\nkeep\nc\n"
    );
}

#[gpui_kit::test]
fn review_navigation_reveals_distant_changes_and_preserves_header_order(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    let text = (0..240).map(|i| format!("line {i}\n")).collect::<String>();
    fs::write(&file, &text).unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(
        &file,
        text.replace("line 90\n", "new\n")
            .replace("line 201\n", "second\n"),
    )
    .unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 2usize));
    align(&app, cx);
    let visible = |cx: &mut TestAppContext, line| {
        app.frame(cx, |w, cx| {
            let editor = app.view.read(cx).tabs.current().unwrap().editor(cx);
            let bounds = editor.row_bounds(line).unwrap_or_else(|| {
                panic!("line {line} not visible at {:?}", editor.scroll_offset())
            });
            assert!(editor.input_bounds().contains(&bounds.center()));
            let ids = ["diff-title", "prev", "next", "mode"];
            let points = ids.map(|id| w.find(id).bounds().center());
            assert!(
                points
                    .windows(2)
                    .all(|p| p[0].x < p[1].x && (p[0].y - p[1].y).abs() < px(2.))
            );
        })
    };
    visible(cx, 90);
    app.click(cx, "next");
    align(&app, cx);
    visible(cx, 201);
    app.click(cx, "mode");
    app.click(cx, "prev");
    align(&app, cx);
    visible(cx, 90);
}

#[gpui_kit::test]
fn review_unified_wrap_keeps_deleted_rows_out_of_the_draft(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    fs::write(&file, format!("{}\nend\n", "你好😀abcdef ".repeat(60))).unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(&file, "end\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 2usize));
    app.click(cx, "mode");
    align(&app, cx);
    let row = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let state = app.view.read(cx).tabs.current().unwrap().editor(cx);
            assert_eq!(state.value().as_str(), "end\n");
            state.display_map().buffer_line_to_display_row(0)
        })
    };
    let wrapped = row(cx);
    assert!(wrapped > 1);
    app.click(cx, "diff-wrap");
    align(&app, cx);
    assert_eq!(row(cx), 1);
    app.click(cx, "diff-wrap");
    align(&app, cx);
    assert_eq!(row(cx), wrapped);
}

#[gpui_kit::test]
fn review_stale_index_cannot_stage_or_save_a_draft(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    fs::write(&file, "disk\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 2usize));
    app.input(cx, "file-editor", "draft\n");
    align(&app, cx);
    app.frame(cx, |w, cx| hover_editor_line(&app.view, w, cx, 0));
    git(&dir, &["add", "base.txt"]);
    app.click(cx, "hunk");
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed);
        assert_eq!(s.tabs.unsaved(), ["base.txt"]);
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "draft\n");
    });
    assert_eq!(fs::read_to_string(&file).unwrap(), "disk\n");
    assert_eq!(git(&dir, &["show", ":base.txt"]), "disk\n");
}

#[gpui_kit::test]
fn review_unified_deletion_is_read_only_and_draft_discard_is_local(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    fs::write(&file, "start\nremove\nkeep\nend\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(&file, "start\nkeep\nend\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 2usize));
    app.click(cx, "mode");
    app.input(cx, "file-editor", "start\nkeep\nnew\n");
    align(&app, cx);
    app.frame(cx, |w, cx| {
        let position = w.find(("deleted-line", 1usize)).bounds().center();
        hover_at(w, cx, position);
        assert!(w.find("discard-hunk").visible());
    });
    app.click(cx, "discard-hunk");
    app.answer(cx, "确定");
    align(&app, cx);
    app.check(cx, |s, cx| {
        assert_eq!(
            s.tabs.current().unwrap().text(cx).as_str(),
            "start\nremove\nkeep\nnew\n"
        );
        assert_eq!(s.tabs.unsaved(), ["base.txt"]);
    });
    assert_eq!(fs::read_to_string(&file).unwrap(), "start\nkeep\nend\n");
    assert_eq!(
        git(&dir, &["show", ":base.txt"]),
        "start\nremove\nkeep\nend\n"
    );
}

#[cfg(windows)]
#[gpui_kit::test]
fn long_lines_follow_diff_reference_editor_undo_and_tab_switches(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    let mixed = format!("{}\n", "长行😀".repeat(512));
    fs::write(&file, &mixed).unwrap();
    git(&dir, &["add", "base.txt"]);
    let index = git(&dir, &["write-tree"]);
    fs::write(&file, "short\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    // The GPUI test text system has no installed Windows fonts.
    let normal = cx.update(|cx| cx.theme().mono_font_family.clone());
    app.check(cx, |s, _| s.cjk_font.set(Some("SimHei")).unwrap());
    let font = |cx: &mut TestAppContext, expected: &str| {
        app.frame(cx, |_, cx| {
            assert_eq!(cx.theme().mono_font_family.as_str(), expected)
        });
    };
    app.act(cx, |s, w, cx| {
        s.diff("base.txt".into(), Source::Changes(false, None), w, cx)
    });
    font(cx, "SimHei");
    align(&app, cx);
    font(cx, "SimHei");
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().compare_info(cx).0, mixed);
    });
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    font(cx, &normal);
    app.frame(cx, |w, cx| {
        w.click("file-editor", cx);
        w.press("secondary-a", cx);
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(mixed.clone()));
        w.press("secondary-v", cx);
    });
    font(cx, "SimHei");
    app.frame(cx, |w, cx| w.press("secondary-z", cx));
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).len(), "short\n".len());
    });
    font(cx, &normal);
    app.click(cx, ("file-tab", 0usize));
    font(cx, "SimHei");
    app.click(cx, ("file-tab", 1usize));
    font(cx, &normal);
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "short\n");
        assert!(s.tabs.unsaved().is_empty());
    });
    assert_eq!(git(&dir, &["write-tree"]), index);
    assert_eq!(fs::read_to_string(file).unwrap(), "short\n");
}

#[gpui_kit::test]
fn review_edit_staged_and_worktree_text_only_saves_disk(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let path = "base.txt";
    let file = dir.join(path);
    fs::write(&file, "\u{feff}暂存版本\r\n不变\r\n").unwrap();
    git(&dir, &["add", path]);
    let index = git(&dir, &["write-tree"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.diff(path.into(), Source::Changes(true, None), w, cx)
    });
    align(&app, cx);
    app.check(cx, |s, cx| {
        let tab = s.tabs.current().unwrap();
        assert_eq!(tab.compare_info(cx).0, "start\n");
        assert_eq!(tab.text(cx).as_str(), "暂存版本\n不变\n");
    });
    app.input(cx, "reference-editor", "不可修改");
    app.input(cx, "file-editor", "修改后的工作区\n不变\n");
    align(&app, cx);
    app.check(cx, |s, cx| {
        let tab = s.tabs.current().unwrap();
        assert_eq!(tab.compare_info(cx).0, "start\n");
        assert_eq!(tab.compare_info(cx).1, (1, 2));
        assert_eq!(s.tabs.unsaved(), [path]);
    });
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "\u{feff}修改后的工作区\r\n不变\r\n"
    );
    assert_eq!(index, git(&dir, &["write-tree"]));
    app.check(cx, |s, _| {
        let diff = &s.tabs.review().unwrap().data.content;
        assert!(diff.contains("暂存版本") && !diff.contains("修改后的工作区"));
    });
    app.frame(cx, |w, cx| {
        let sources = w.find_all("source");
        let right = sources
            .iter()
            .find(|e| e.visible() && e.value().is_some_and(|v| v.contains("暂存版本")))
            .unwrap();
        w.click_at(
            "review-content",
            right.bounds().center() - w.find("review-content").bounds().origin,
            cx,
        );
    });
    align(&app, cx);
    app.check(cx, |s, cx| {
        let tab = s.tabs.current().unwrap();
        assert_eq!(tab.compare_info(cx).0, "暂存版本\n不变\n");
        assert_eq!(tab.compare_info(cx).1, (1, 1));
        assert_eq!(tab.text(cx).as_str(), "修改后的工作区\n不变\n");
    });
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    app.frame(cx, |w, _| assert!(w.try_find("reference-editor").is_none()));
    app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));
    assert_eq!(index, git(&dir, &["write-tree"]));
}

#[gpui_kit::test]
fn review_edit_reuses_unsaved_draft_and_refuses_external_overwrite(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let path = "base.txt";
    let file = dir.join(path);
    fs::write(&file, "disk\n").unwrap();
    let index = git(&dir, &["write-tree"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file(path.into(), w, cx));
    app.input(cx, "file-editor", "草稿");
    app.act(cx, |s, w, cx| {
        s.diff(path.into(), Source::Changes(false, None), w, cx)
    });
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.active, Some(0));
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "草稿");
        assert_eq!(s.tabs.unsaved(), [path]);
    });
    app.input(cx, "file-editor", "草稿 2");
    app.click(cx, ("close-tab", 0usize));
    app.answer(cx, "取消");
    app.refresh(cx);
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "草稿 2")
    });
    fs::write(&file, "external").unwrap();
    app.frame(cx, |w, cx| {
        w.click("file-editor", cx);
        w.press("secondary-s", cx);
    });
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed && s.status.contains("磁盘内容"));
        assert_eq!(s.tabs.unsaved(), [path]);
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "草稿 2");
    });
    assert_eq!(fs::read_to_string(&file).unwrap(), "external");
    assert_eq!(index, git(&dir, &["write-tree"]));
}

#[gpui_kit::test]
fn review_edit_tracks_head_and_allows_undo_but_snapshots_are_read_only(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let path = "base.txt";
    let file = dir.join(path);
    fs::write(&file, "next\nno final newline").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.compare_file(path.into(), w, cx));
    app.input(cx, "file-editor", "changed");
    align(&app, cx);
    // TestWindowExt types one character at a time. Replacing a selection
    // and then continuing to type are separate editor undo transactions.
    app.frame(cx, |w, cx| w.press("secondary-z", cx));
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "c")
    });
    app.frame(cx, |w, cx| w.press("secondary-z", cx));
    align(&app, cx);
    app.check(cx, |s, cx| {
        let tab = s.tabs.current().unwrap();
        assert_eq!(tab.text(cx).as_str(), "next\nno final newline");
        assert_eq!(tab.compare_info(cx).0, "start\n");
        assert!(s.tabs.unsaved().is_empty());
    });
    let head = git(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    app.act(cx, |s, w, cx| {
        s.diff(path.into(), Source::Commit(head, None), w, cx)
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find("edit-worktree").is_none());
        assert!(w.try_find("find-diff").is_none());
        assert!(w.try_find("file-editor").is_none());
    });
    fs::write(&file, b"a\0b").unwrap();
    app.act(cx, |s, w, cx| {
        s.diff(path.into(), Source::Changes(false, None), w, cx)
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find("edit-worktree").is_none());
        assert!(w.try_find("find-diff").is_none());
    });
    fs::remove_file(file).unwrap();
    app.act(cx, |s, w, cx| {
        s.diff(path.into(), Source::Changes(false, None), w, cx)
    });
    app.frame(cx, |w, _| assert!(w.try_find("edit-worktree").is_none()));
}

#[gpui_kit::test]
fn split_diff_drags_both_horizontal_scrollbars_without_moving_the_rows(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, point};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    let text = |n| {
        format!(
            "{}{}\n{}",
            "before\n".repeat(20),
            "x".repeat(n),
            "after\n".repeat(60)
        )
    };
    fs::write(&file, text(220)).unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(&file, text(480)).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 2usize));
    align(&app, cx);
    let y = cx.update(|cx| app.view.read(cx).tabs.current().unwrap().compare_info(cx).2);
    assert!(y[0] < 0.);
    for id in ["reference-editor", "file-editor"] {
        app.frame(cx, |w, cx| {
            let pane = w.find(id).bounds();
            let tab = app.view.read(cx).tabs.current().unwrap();
            assert_eq!(tab.compare_x(cx), [px(0.); 2]);
            let start = point(
                pane.left() + tab.editor(cx).line_number_width() + px(14.),
                pane.bottom() - px(7.),
            );
            w.drag(start, start + point(px(30.), px(0.)), cx);
        });
        app.frame(cx, |w, cx| {
            let tab = app.view.read(cx).tabs.current().unwrap();
            let [left, right] = tab.compare_x(cx);
            assert!(left < px(-30.) && left == right, "{id}: {left:?}/{right:?}");
            assert_eq!(tab.compare_info(cx).2, y);
            w.scroll(id, ScrollDelta::Pixels(point(px(10000.), px(0.))), cx);
        });
    }
    // Reaching the shorter pane's limit must not pull the long line back.
    app.frame(cx, |w, cx| {
        w.scroll(
            "file-editor",
            ScrollDelta::Pixels(point(px(-10000.), px(0.))),
            cx,
        );
    });
    for _ in 0..3 {
        app.frame(cx, |_, cx| {
            let tab = app.view.read(cx).tabs.current().unwrap();
            let [left, right] = tab.compare_x(cx);
            assert!(right < left && left < px(0.), "{left:?}/{right:?}");
            assert_eq!(tab.compare_info(cx).2, y);
        });
    }
    app.frame(cx, |w, cx| {
        w.scroll(
            "reference-editor",
            ScrollDelta::Pixels(point(px(100.), px(-30.))),
            cx,
        );
    });
    app.frame(cx, |_, cx| {
        let tab = app.view.read(cx).tabs.current().unwrap();
        let [left, right] = tab.compare_x(cx);
        assert_eq!(left, right);
        assert_eq!(tab.compare_info(cx).2, [y[0] - 30.; 2]);
    });
    app.click(cx, "mode");
    align(&app, cx);
    app.click(cx, "mode");
    align(&app, cx);
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().compare_x(cx), [px(0.); 2]);
    });
}

#[gpui_kit::test]
fn split_diff_commit_and_stash_use_linked_readonly_panes(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, point};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    let text = |version: &str| {
        format!(
            "{}{version} {}\n{}中😀 target\n{}{version} end",
            "before\n".repeat(20),
            "x".repeat(320),
            "middle\n".repeat(40),
            "after\n".repeat(60),
        )
    };
    let [base, commit, stash] = ["base", "commit", "stash"].map(text);
    for value in [&base, &commit] {
        fs::write(&file, value).unwrap();
        git(&dir, &["commit", "-am", "revision"]);
    }
    fs::write(&file, &stash).unwrap();
    git(&dir, &["stash", "push", "-m", "stored"]);
    fs::write(&file, "disk").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    for (kind, old, new) in [("commit", &base, &commit), ("stash", &commit, &stash)] {
        app.click(cx, (kind, 0usize));
        app.click(cx, ("committed", 0usize));
        if kind == "stash" {
            // The first split layout can also be requested by an already
            // open unified review with an active query.
            app.frame(cx, |w, cx| w.press("secondary-f", cx));
            app.input(cx, "diff-query", "stash");
            app.click(cx, "mode");
            app.click(cx, "diff-find-close");
        }
        align(&app, cx);
        let snapshot = cx.update(|cx| app.view.read(cx).tabs.review().unwrap().snapshot(cx));
        let y = cx.update(|cx| {
            let editors = snapshot.editors(cx);
            assert!(editors.iter().all(|e| !e.is_editable()));
            assert_eq!(
                editors.map(|e| e.value().to_string()),
                [old.clone(), new.clone()]
            );
            let [left, right] = editors.map(|e| e.scroll_y_f64());
            assert!(left < 0. && left == right, "{kind}: {left}/{right}");
            left
        });
        for (side, id) in ["snapshot-original", "snapshot-modified"]
            .into_iter()
            .enumerate()
        {
            app.frame(cx, |w, cx| {
                assert!(w.try_find("file-editor").is_none());
                assert!(w.try_find("block-actions").is_none());
                let pane = w.find(id).bounds();
                let start = point(
                    pane.left() + snapshot.editors(cx)[side].line_number_width() + px(14.),
                    pane.bottom() - px(7.),
                );
                w.drag(start, start + point(px(30.), px(0.)), cx);
            });
            app.frame(cx, |w, cx| {
                let [a, b] = snapshot.editors(cx).map(|e| e.scroll_offset().x);
                assert!(a < px(-30.) && a == b, "{kind}/{id}: {a:?}/{b:?}");
                assert_eq!(snapshot.editors(cx).map(|e| e.scroll_y_f64()), [y; 2]);
                w.scroll(id, ScrollDelta::Pixels(point(px(10000.), px(0.))), cx);
            });
        }
        app.frame(cx, |w, cx| {
            w.scroll(
                "snapshot-original",
                ScrollDelta::Pixels(point(px(0.), px(-40.))),
                cx,
            );
        });
        app.frame(cx, |w, cx| {
            assert_eq!(snapshot.editors(cx).map(|e| e.scroll_y_f64()), [y - 40.; 2]);
            w.click("snapshot-modified", cx);
            w.press("f8", cx);
        });
        align(&app, cx);
        let end = cx.update(|cx| {
            assert_eq!(app.view.read(cx).tabs.review().unwrap().current_hunk(), 1);
            snapshot.editors(cx)[0].scroll_y_f64()
        });
        assert!(end < y - 40.);
        app.frame(cx, |w, cx| w.press("secondary-f", cx));
        app.input(cx, "diff-query", "target");
        align(&app, cx);
        app.check(cx, |s, cx| {
            let snapshot = s.tabs.review().unwrap().snapshot(cx);
            let [left, right] = snapshot.find_ranges(cx);
            assert!(left.is_empty());
            assert_eq!(right.len(), 1);
            assert_eq!(&new[right[0].clone()], "target");
            let [a, b] = snapshot.editors(cx).map(|e| e.scroll_y_f64());
            assert!(a == b && end < a && a < y, "{kind}: {a}/{b}");
        });
        app.click(cx, "mode");
        app.frame(cx, |w, _| {
            assert!(w.try_find("snapshot-modified").is_none())
        });
        app.click(cx, "diff-wrap");
        app.click(cx, "mode");
        app.frame(cx, |w, _| {
            assert!(w.find("snapshot-original").visible());
            assert!(w.find("snapshot-modified").visible());
        });
        app.click(cx, "diff-find-close");
        if kind == "commit" {
            app.click(cx, "mode");
        }
        app.click(cx, "git-changes-tab");
    }
    assert_eq!(fs::read_to_string(file).unwrap(), "disk");
}

#[gpui_kit::test]
fn split_diff_actions_stay_at_the_right_block_corner_and_reach_deletions(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, point};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    let long = "text".repeat(80);
    fs::write(&file, format!("keep\nold\nmore\n{long}\nremove\nend\n")).unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(&file, format!("keep\nnew\nnext\n{long}\nend\n")).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 2usize));
    align(&app, cx);
    app.frame(cx, |w, cx| {
        let right = w.find("file-editor").bounds();
        let left = w.find("reference-editor").bounds();
        let editor = app.view.read(cx).tabs.current().unwrap().editor(cx);
        let first = editor.row_bounds(1).unwrap();
        let second = editor.row_bounds(2).unwrap();
        let deleted = editor.row_bounds(3).unwrap().bottom();
        hover_at(w, cx, point(left.center().x, second.center().y));
        let actions = w.find("block-actions").bounds();
        assert!(
            (actions.top() - first.top()).abs() < px(2.),
            "{actions:?}/{first:?}"
        );
        assert!(actions.left() > right.center().x && actions.right() <= right.right());
        assert!(w.find("hunk").bounds().right() < w.find("discard-hunk").bounds().left());
        hover_at(w, cx, first.center());
        w.hover("hunk", cx);
        w.hover("discard-hunk", cx);
        assert_eq!(w.find("block-actions").bounds(), actions);
        w.scroll(
            "file-editor",
            ScrollDelta::Pixels(point(px(-100.), px(0.))),
            cx,
        );
        hover_at(w, cx, second.center());
        assert_eq!(w.find("block-actions").bounds(), actions);
        hover_editor_line(&app.view, w, cx, 3);
        assert!(w.try_find("block-actions").is_none());

        let y = deleted + first.size.height / 2.;
        for x in [left.center().x, right.center().x] {
            hover_at(w, cx, point(x, y));
            assert!((w.find("block-actions").bounds().top() - deleted).abs() < px(2.));
        }
        w.hover("diff-title", cx);
        assert!(w.try_find("block-actions").is_none());
        hover_at(w, cx, point(left.center().x, y));
    });
    app.click(cx, "discard-hunk");
    app.answer(cx, "确定");
    assert_eq!(
        fs::read_to_string(file).unwrap().replace("\r\n", "\n"),
        format!("keep\nnew\nnext\n{long}\nremove\nend\n")
    );
}

#[gpui_kit::test]
fn split_diff_search_anchors_actions_to_the_block_and_stages_its_deletion(cx: &mut TestAppContext) {
    use gpui_kit::point;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    fs::write(&file, "before\nremove one\nremove two\nkeep\noriginal\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(&file, "before\nkeep\nedited\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 2usize));
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    app.frame(cx, |w, cx| {
        let pane = w.find("review-content").bounds();
        let line = |text: &str| {
            w.find_all("source")
                .into_iter()
                .find(|e| e.value() == Some(text) && e.visible())
                .unwrap()
                .bounds()
        };
        let first = line("remove one");
        let second = line("remove two");
        hover_at(w, cx, second.center());
        let actions = w.find("block-actions").bounds();
        assert!(
            (actions.top() - first.top()).abs() < px(2.),
            "{actions:?}/{first:?}"
        );
        assert!(actions.left() > pane.center().x && actions.right() <= pane.right());
        hover_at(w, cx, point(pane.center().x + px(30.), second.center().y));
        w.hover("hunk", cx);
        assert_eq!(w.find("block-actions").bounds(), actions);
    });
    app.click(cx, "hunk");
    assert_eq!(
        git(&dir, &["show", ":base.txt"]),
        "before\nkeep\noriginal\n"
    );
}

#[gpui_kit::test]
fn split_diff_keeps_both_panes_on_the_latest_scroll_position(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, point};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    let text = (1..=92).map(|n| format!("line {n}\n")).collect::<String>();
    fs::write(&file, &text).unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(
        &file,
        text.replace("line 13\nline 14\n", "first\nsecond\n")
            .replace("line 77\n", "last\n"),
    )
    .unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 2usize));
    align(&app, cx);
    let offsets = |cx: &mut TestAppContext| {
        cx.update(|cx| app.view.read(cx).tabs.current().unwrap().compare_info(cx).2)
    };
    let [left, right] = offsets(cx);
    assert_eq!(left, right);
    let mut target = right;
    for (id, delta) in [
        ("file-editor", -42.),
        ("reference-editor", -55.),
        ("file-editor", 43.),
    ] {
        // Do not wait for a second layout between consecutive wheel ticks.
        for _ in 0..6 {
            app.frame(cx, |w, cx| {
                w.scroll(id, ScrollDelta::Pixels(point(px(0.), px(delta))), cx)
            });
            target += f64::from(delta);
            assert_eq!(offsets(cx), [target; 2], "{id}");
        }
    }
    for (button, expected) in [("next", 76), ("prev", 12)] {
        app.click(cx, button);
        app.frame(cx, |_, _| {});
        let [a, b] = offsets(cx);
        assert_eq!(a, b);
        for _ in 0..5 {
            app.frame(cx, |_, _| {});
            assert_eq!(offsets(cx), [a; 2]);
        }
        app.check(cx, |s, cx| {
            let editor = s.tabs.current().unwrap().editor(cx);
            assert!(
                editor
                    .input_bounds()
                    .contains(&editor.row_bounds(expected).unwrap().center())
            );
        });
    }
    app.click(cx, "mode");
    align(&app, cx);
    app.frame(cx, |w, cx| {
        w.scroll(
            "file-editor",
            ScrollDelta::Pixels(point(px(0.), px(-230.))),
            cx,
        )
    });
    let y = offsets(cx)[1];
    app.click(cx, "mode");
    align(&app, cx);
    assert_eq!(offsets(cx), [y; 2]);
    for (id, delta) in [("reference-editor", -5000.), ("file-editor", 5000.)] {
        app.frame(cx, |w, cx| {
            w.scroll(id, ScrollDelta::Pixels(point(px(0.), px(delta))), cx)
        });
        let [a, b] = offsets(cx);
        assert_eq!(a, b);
        assert!(if delta < 0. { a < y } else { a == 0. });
        app.frame(cx, |_, _| {});
        assert_eq!(offsets(cx), [a; 2]);
    }
}

#[gpui_kit::test]
fn review_edit_aligns_insertions_and_syncs_vertical_scroll(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, point};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    let text = (1..=100).map(|n| format!("line {n}\n")).collect::<String>();
    fs::write(&file, &text).unwrap();
    git(&dir, &["commit", "-am", "long"]);
    fs::write(&file, format!("新增\n{text}")).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.compare_file("base.txt".into(), w, cx));
    align(&app, cx);
    app.check(cx, |s, cx| {
        let tab = s.tabs.current().unwrap();
        assert!(!tab.editor(cx).display_map().is_spacer_row(0));
        assert_eq!(tab.compare_info(cx).1, (0, 1));
    });
    for id in ["file-editor", "reference-editor"] {
        app.frame(cx, |w, cx| {
            w.scroll(id, ScrollDelta::Pixels(point(px(0.), px(-260.))), cx)
        });
        align(&app, cx);
        app.check(cx, |s, cx| {
            let [a, b] = s.tabs.current().unwrap().compare_info(cx).2;
            assert!(a < 0. && (a - b).abs() < 1., "{id}: {a}/{b}");
        });
    }
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    app.frame(cx, |w, _| assert!(w.find("file-editor").visible()));
    assert_eq!(fs::read_to_string(file).unwrap(), format!("新增\n{text}"));
}

#[gpui_kit::test]
fn review_truncated_patch_searches_only_loaded_lines_and_stays_read_only(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| {
        let data = super::super::FileDiff {
            path: "base.txt".into(),
            content: "--- a/base.txt\n+++ b/base.txt\n@@ -1 +1,300 @@\n-start\n+visible\n".into(),
            patch: Some("@@ -1,1 +1,1 @@\n-start\n+visible\n".into()),
            worktree: Some("visible\n".into()),
            history_source: None,
            binary: false,
            truncated: true,
        };
        s.show_diff(data, Source::Changes(false, None), w, cx)
    });
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    app.input(cx, "diff-query", "visible");
    check_match(&app, cx, 0, 1, DiffSide::Modified, 1);
    app.frame(cx, |w, _| {
        for id in ["edit-worktree", "hunk", "discard-hunk"] {
            assert!(w.try_find(id).is_none());
        }
    });
}

#[gpui_kit::test]
fn review_edit_refreshes_external_content_and_respects_the_size_limit(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let file = dir.join("base.txt");
    fs::write(&file, "shown in diff\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.compare_file("base.txt".into(), w, cx));
    fs::write(&file, "external\r\nchange\r\n").unwrap();
    app.refresh(cx);
    app.check(cx, |s, cx| {
        assert_eq!(
            s.tabs.current().unwrap().text(cx).as_str(),
            "external\nchange\n"
        );
        assert!(s.tabs.unsaved().is_empty());
    });
    assert_eq!(fs::read_to_string(&file).unwrap(), "external\r\nchange\r\n");
    // The display limit is higher than the file editor's limit. Exercise this
    // using the small staged patch to avoid rendering a 1 MiB single line.
    fs::write(&file, "index\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(&file, "a".repeat(1024 * 1024 + 1)).unwrap();
    app.act(cx, |s, w, cx| {
        s.diff("base.txt".into(), Source::Changes(true, None), w, cx)
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find("edit-worktree").is_none());
        assert!(w.try_find("find-diff").is_none());
        assert!(w.try_find("file-editor").is_none());
    });
}
