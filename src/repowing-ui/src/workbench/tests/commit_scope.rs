use super::*;

#[gpui_kit::test]
fn commit_prompt_defaults_to_cancel_and_has_explicit_keyboard_roles(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "changed").unwrap();
    git(&dir, &["add", "base.txt"]);
    let app = Session::new(cx, &temp.path().join("prefs"), Some(&dir));
    app.input(cx, "message", "暂存改动");
    submit(&app, cx);
    app.frame(cx, |w, cx| {
        for (i, label) in ["取消", "确定"].iter().enumerate() {
            assert_eq!(w.find(("decision-action", i)).label(), Some(*label));
        }
        w.press("enter", cx);
    });
    assert!(app.decision(cx).is_none());
    assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]).trim(), "1");
}

#[gpui_kit::test]
fn checkout_prompt_exposes_cancel_before_all_other_choices(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    git(&dir, &["branch", "side"]);
    fs::write(dir.join("base.txt"), "changed").unwrap();
    let app = Session::new(cx, &temp.path().join("prefs"), Some(&dir));
    let (_, branch) = app.branch(cx, "side");
    app.act(cx, |s, w, cx| s.checkout_target(&branch, w, cx));
    app.frame(cx, |w, cx| {
        for (i, label) in ["取消", "携带更改", "储藏更改", "放弃更改"]
            .iter()
            .enumerate()
        {
            assert_eq!(w.find(("decision-action", i)).label(), Some(*label));
        }
        w.press("escape", cx);
    });
    assert!(app.decision(cx).is_none());
    assert_eq!(git(&dir, &["branch", "--show-current"]).trim(), "main");
}

fn submit(app: &Session, cx: &mut TestAppContext) {
    app.frame(cx, |w, cx| {
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-enter"
            } else {
                "secondary-enter"
            },
            cx,
        );
    });
}

#[gpui_kit::test]
fn commit_scope_partial_rename_keeps_unstaged_edits_and_cancel_keeps_draft(
    cx: &mut TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    git(&dir, &["config", "status.renames", "true"]);
    let renamed = "新 名.txt";
    git(&dir, &["mv", "base.txt", renamed]);
    fs::write(dir.join(renamed), "worktree\n").unwrap();
    let head = git(&dir, &["rev-parse", "HEAD"]);
    let index = git(&dir, &["write-tree"]);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.frame(cx, |w, _| assert!(w.find("partial-commit").visible()));
    app.input(cx, "message", "只提交改名");
    submit(&app, cx);
    let (title, details) = app.decision(cx).unwrap();
    assert!(title.contains("暂存"));
    assert!(details.contains("base.txt → 新 名.txt"), "{details}");
    assert!(details.contains("未暂存") && details.ends_with("只提交改名"));
    app.answer(cx, "取消");
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&dir, &["write-tree"]), index);
    app.click(cx, "commit");
    assert_eq!(app.decision(cx).unwrap(), (title, details));
    fs::write(dir.join(renamed), "again\n").unwrap();
    app.answer(cx, "确定");
    assert_eq!(git(&dir, &["show", "HEAD:新 名.txt"]), "start\n");
    assert_eq!(git(&dir, &["show", ":新 名.txt"]), "start\n");
    assert_eq!(git(&dir, &["rev-parse", "HEAD^{tree}"]), index);
    assert_eq!(fs::read_to_string(dir.join(renamed)).unwrap(), "again\n");
    assert_eq!(
        git(&dir, &["log", "-1", "--format=%s"]).trim(),
        "只提交改名"
    );
    app.frame(cx, |w, _| assert!(w.try_find("partial-commit").is_none()));
}

#[gpui_kit::test]
fn commit_scope_bulk_renames_round_trip_both_paths_and_keep_later_edits(cx: &mut TestAppContext) {
    const COUNT: usize = 512;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    git(&dir, &["config", "status.renames", "true"]);
    git(&dir, &["config", "status.renameLimit", "2048"]);
    fs::create_dir(dir.join("原目录")).unwrap();
    fs::create_dir(dir.join("新目录")).unwrap();
    // Both ends together exceed the Windows command line limit. Spaces and
    // brackets must survive the NUL-delimited literal pathspec round trip.
    let name = |i| format!("document [编号 {i:04}] with spaces.txt");
    for i in 0..COUNT {
        fs::write(dir.join("原目录").join(name(i)), format!("version {i}\n")).unwrap();
    }
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "before"]);
    let before = git(&dir, &["rev-parse", "HEAD^{tree}"]);
    for i in 0..COUNT {
        fs::rename(
            dir.join("原目录").join(name(i)),
            dir.join("新目录").join(name(i)),
        )
        .unwrap();
    }
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.change_menu(cx, "changes/2/.", "暂存");
    let renamed = git(&dir, &["write-tree"]);
    app.check(cx, |s, _| {
        let files = &s.repo.as_ref().unwrap().files;
        assert_eq!(files.len(), COUNT);
        for file in files {
            assert_eq!(file.index_status, "R");
            assert_eq!(
                file.original_path.as_deref().unwrap(),
                file.path.replace("新目录/", "原目录/")
            );
        }
    });
    app.change_menu(cx, "changes/1/.", "取消暂存");
    assert_eq!(git(&dir, &["write-tree"]), before);
    app.change_menu(cx, "changes/2/.", "暂存");
    assert_eq!(git(&dir, &["write-tree"]), renamed);
    for i in 0..COUNT {
        fs::write(dir.join("新目录").join(name(i)), format!("draft {i}\n")).unwrap();
    }
    app.refresh(cx);
    app.check(cx, |s, _| {
        assert_eq!(s.commit_state(s.repo.as_ref().unwrap()).partial, COUNT)
    });
    app.input(cx, "message", "批量改名");
    submit(&app, cx);
    let (_, detail) = app.decision(cx).unwrap();
    assert_eq!(detail.matches(" → ").count(), 3);
    assert!(detail.contains("另有 509 个文件"));
    assert!(detail.contains(&format!("原目录/{} → 新目录/{}", name(0), name(0))));
    app.answer(cx, "确定");
    assert_eq!(git(&dir, &["rev-parse", "HEAD^{tree}"]), renamed);
    assert_eq!(git(&dir, &["write-tree"]), renamed);
    app.check(cx, |s, _| {
        let files = &s.repo.as_ref().unwrap().files;
        assert_eq!(files.len(), COUNT);
        assert!(files.iter().all(|f| f.unstaged && !f.staged));
    });
    for i in 0..COUNT {
        assert_eq!(
            fs::read_to_string(dir.join("新目录").join(name(i))).unwrap(),
            format!("draft {i}\n")
        );
    }
}

#[gpui_kit::test]
fn commit_scope_shortcut_ignores_composition_and_preserves_amend_draft(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.click(cx, "amend");
    app.input(cx, "message", "修订");
    let input = cx.update(|cx| {
        let s = app.view.read(cx);
        s.editor(s.repo.as_ref().unwrap()).clone()
    });
    app.frame(cx, |w, cx| {
        input.update(cx, |v, cx| {
            v.replace_and_mark_text_in_range(None, "ci", Some(2..2), w, cx);
            assert!(v.is_composing());
        });
    });
    submit(&app, cx);
    assert!(app.decision(cx).is_none());
    app.frame(cx, |w, cx| {
        input.update(cx, |v, cx| v.replace_text_in_range(None, "词", w, cx));
    });
    submit(&app, cx);
    let (title, detail) = app.decision(cx).unwrap();
    assert!(title.contains("重写") && detail.contains("只修改提交信息"));
    assert!(detail.ends_with("修订词"));
    app.answer(cx, "取消");
    app.check(cx, |s, cx| {
        assert!(s.amend);
        assert_eq!(input.read(cx).value().as_str(), "修订词");
    });
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), head);
}

#[cfg(windows)]
#[gpui_kit::test]
fn commit_scope_ime_blur_and_escape_preserve_selected_text_and_undo(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "changed").unwrap();
    git(&dir, &["add", "base.txt"]);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    let index = git(&dir, &["write-tree"]);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.frame(cx, |w, _| w.activate_window());
    for amend in [false, true] {
        if amend {
            app.click(cx, "amend");
        }
        let input = cx.update(|cx| {
            let s = app.view.read(cx);
            s.editor(s.repo.as_ref().unwrap()).clone()
        });
        let before = "修复😀原文尾";
        let start = "修复😀".len();
        let range = start..start + "原文".len();
        app.frame(cx, |w, cx| {
            input.update(cx, |v, cx| {
                v.focus(w, cx);
                v.replace_all(before, w, cx);
            });
        });
        for action in ["blur", "empty_mark", "empty_commit", "confirm"] {
            app.frame(cx, |w, cx| {
                input.update(cx, |v, cx| {
                    v.focus(w, cx);
                    v.set_selected_range(range.clone(), cx);
                    v.replace_and_mark_text_in_range(None, "zhong", None, w, cx);
                });
            });
            app.act(cx, |s, w, cx| s.commit(w, cx));
            assert!(app.decision(cx).is_none());
            app.frame(cx, |w, cx| match action {
                "blur" => w.blur(cx),
                "empty_mark" => input.update(cx, |v, cx| {
                    v.replace_and_mark_text_in_range(None, "", None, w, cx)
                }),
                "empty_commit" => {
                    input.update(cx, |v, cx| v.replace_text_in_range(None, "", w, cx))
                }
                _ => {
                    input.update(cx, |v, cx| v.replace_text_in_range(None, "中文", w, cx));
                    w.blur(cx);
                }
            });
            app.frame(cx, |_, _| {});
            app.frame(cx, |w, cx| {
                let v = input.read(cx);
                assert!(!v.is_composing(), "{action}");
                if action == "confirm" {
                    assert_eq!(v.value().as_str(), "修复😀中文尾");
                } else {
                    assert_eq!(v.value().as_str(), before, "{action}");
                    assert_eq!(v.selected_range(), range, "{action}");
                }
                if matches!(action, "blur" | "confirm") {
                    assert!(w.focused(cx).is_none());
                }
                input.update(cx, |v, cx| v.focus(w, cx));
            });
        }
        app.frame(cx, |w, cx| w.press("secondary-z", cx));
        cx.update(|cx| assert_eq!(input.read(cx).value().as_str(), before));
        app.frame(cx, |w, cx| w.press("secondary-z", cx));
        cx.update(|cx| {
            assert_eq!(
                input.read(cx).value().as_str(),
                if amend { "start" } else { "" }
            )
        });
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
        submit(&app, cx);
        let (_, detail) = app.decision(cx).unwrap();
        assert!(detail.ends_with("修复😀中文尾"));
        app.answer(cx, "取消");
        cx.update(|cx| assert_eq!(input.read(cx).value().as_str(), "修复😀中文尾"));
    }
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&dir, &["write-tree"]), index);
}

#[cfg(windows)]
#[gpui_kit::test]
fn commit_scope_busy_during_preedit_restores_the_locked_draft(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.frame(cx, |w, _| w.activate_window());
    app.input(cx, "message", "草稿");
    let input = cx.update(|cx| app.view.read(cx).drafts.values().next().unwrap().clone());
    app.frame(cx, |w, cx| {
        input.update(cx, |v, cx| {
            v.replace_and_mark_text_in_range(None, "ci", None, w, cx);
        })
    });
    app.act(cx, |s, _, cx| {
        s.busy = Some("刷新");
        cx.notify();
    });
    app.frame(cx, |w, cx| {
        assert!(!input.read(cx).is_editable());
        w.blur(cx);
    });
    app.frame(cx, |_, _| {});
    app.check(cx, |_, cx| {
        assert!(!input.read(cx).is_composing());
        assert_eq!(input.read(cx).value().as_str(), "草稿");
    });
}

#[gpui_kit::test]
fn commit_scope_cancel_restores_editable_message_with_undo_and_redo(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "changed\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    for amend in [false, true] {
        if amend {
            app.click(cx, "amend");
        }
        let input = cx.update(|cx| {
            let s = app.view.read(cx);
            s.editor(s.repo.as_ref().unwrap()).clone()
        });
        app.input(cx, "message", "保留");
        app.frame(cx, |w, cx| {
            input.update(cx, |v, cx| v.replace_all("保留草稿", w, cx))
        });
        submit(&app, cx);
        assert!(app.decision(cx).is_some());
        app.frame(cx, |w, cx| {
            let copy = &app.view.read(cx).busy_message.as_ref().unwrap().1;
            assert!(!copy.read(cx).is_editable());
            assert_eq!(copy.read(cx).value().as_str(), "保留草稿");
            w.click("message", cx);
            w.input("不能写入", cx);
            assert_eq!(input.read(cx).value().as_str(), "保留草稿");
        });
        app.answer(cx, "取消");
        app.click(cx, "message");
        app.frame(cx, |w, cx| {
            w.press(
                if cfg!(target_os = "macos") {
                    "cmd-z"
                } else {
                    "secondary-z"
                },
                cx,
            )
        });
        cx.update(|cx| assert_eq!(input.read(cx).value().as_str(), "保留"));
        app.frame(cx, |w, cx| {
            w.press(
                if cfg!(target_os = "macos") {
                    "cmd-shift-z"
                } else {
                    if cfg!(target_os = "macos") {
                        "cmd-shift-z"
                    } else {
                        "ctrl-y"
                    }
                },
                cx,
            )
        });
        cx.update(|cx| assert_eq!(input.read(cx).value().as_str(), "保留草稿"));
    }
    assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(git(&dir, &["show", ":base.txt"]), "changed\n");
}

#[gpui_kit::test]
fn commit_scope_rechecks_partial_files_before_prompt_and_rejects_index_drift(
    cx: &mut TestAppContext,
) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    for i in 0..5 {
        fs::write(dir.join(format!("part-{i}")), "index\n").unwrap();
    }
    git(&dir, &["add", "."]);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.input(cx, "message", "preserve");
    app.frame(cx, |w, _| assert!(w.try_find("partial-commit").is_none()));
    for i in 0..5 {
        fs::write(dir.join(format!("part-{i}")), "disk\n").unwrap();
    }
    submit(&app, cx);
    let details = app.decision(cx).unwrap().1;
    assert!(details.contains("part-0") && details.contains("part-2"));
    assert!(!details.contains("part-3") && details.contains("另有 2 个文件"));
    git(&dir, &["add", "part-1"]);
    app.answer(cx, "确定");
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed && s.status.contains("重新确认"), "{}", s.status);
        assert_eq!(
            s.editor(s.repo.as_ref().unwrap()).read(cx).value().as_str(),
            "preserve"
        );
    });
    assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(git(&dir, &["show", ":part-1"]), "disk\n");
    assert_eq!(git(&dir, &["show", ":part-0"]), "index\n");
}

#[gpui_kit::test]
fn commit_scope_shortcut_respects_editor_search_dialog_and_staged_only(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "changed\n").unwrap();
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.input(cx, "message", "new");
    app.click(cx, "staged-only");
    submit(&app, cx);
    assert!(app.decision(cx).is_none());
    app.click(cx, "staged-only");
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    app.click(cx, "file-editor");
    submit(&app, cx);
    assert!(app.decision(cx).is_none());
    app.act(cx, |s, w, cx| s.compare_file("base.txt".into(), w, cx));
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    submit(&app, cx);
    assert!(app.decision(cx).is_none());
    app.click(cx, "edit-template");
    app.click(cx, "template-body");
    submit(&app, cx);
    assert!(app.decision(cx).is_none());
    app.click(cx, "cancel");
    app.click(cx, "message");
    submit(&app, cx);
    assert!(app.decision(cx).unwrap().0.contains("全部更改"));
    app.answer(cx, "取消");
    assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(git(&dir, &["show", ":base.txt"]), "start\n");
}
