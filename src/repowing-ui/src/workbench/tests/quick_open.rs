use super::*;

fn press(app: &Session, cx: &mut TestAppContext, key: &str) {
    app.frame(cx, |w, cx| w.press(key, cx));
}

#[gpui_kit::test]
fn welcome_keeps_open_repository_shortcut_without_a_picker(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let app = Session::new(cx, tmp.path(), None);
    press(&app, cx, "secondary-shift-p");
    app.frame(cx, |w, _| assert!(w.try_find("picker-input").is_none()));
    press(&app, cx, "secondary-p");
    app.frame(cx, |w, _| assert!(w.try_find("picker-input").is_none()));
    press(&app, cx, "secondary-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    app.act(cx, |s, w, cx| {
        s.open(dir.to_string_lossy().into_owned(), w, cx)
    });
    app.act(cx, |s, w, cx| s.switch(None, w, cx));
    press(&app, cx, "secondary-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
}

#[gpui_kit::test]
fn quick_open_filters_paths_preserves_drafts_and_skips_ignored(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::create_dir(dir.join("src")).unwrap();
    fs::write(dir.join(".gitignore"), "ignored.txt\n").unwrap();
    fs::write(dir.join("ignored.txt"), "ignored").unwrap();
    fs::write(dir.join("src/中文工具.rs"), "fn main(){}").unwrap();
    let app = Session::new(cx, &tmp.path().join("cfg"), Some(&dir));
    press(&app, cx, "secondary-shift-p");
    app.frame(cx, |w, _| assert!(w.try_find("picker-input").is_none()));
    press(&app, cx, "secondary-p");
    app.input(cx, "picker-input", "ignored");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("picker-row", 0usize)).is_none())
    });
    app.input(cx, "picker-input", r"SRC\中具");
    press(&app, cx, "enter");
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "src/中文工具.rs")
    });
    app.input(cx, "file-editor", "草稿");
    press(&app, cx, "secondary-p");
    app.input(cx, "picker-input", "base.txt");
    press(&app, cx, "enter");
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "base.txt")
    });
    app.click(cx, "file-editor");
    press(&app, cx, "secondary-p");
    app.input(cx, "picker-input", "工具");
    press(&app, cx, "enter");
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "src/中文工具.rs");
        assert_eq!(s.tabs.unsaved(), ["src/中文工具.rs"]);
    });
    app.click(cx, "file-editor");
    press(&app, cx, "secondary-p");
    press(&app, cx, "escape");
    app.frame(cx, |w, _| assert!(w.try_find("picker-input").is_none()));
}

#[gpui_kit::test]
fn large_directory_replaces_search_and_ignores_early_enter(cx: &mut TestAppContext) {
    use std::time::Duration;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("large");
    fixture(&dir);
    for i in 0..1100 {
        fs::write(dir.join(format!("条目-{i:04}.txt")), "sample").unwrap();
    }
    let app = Session::new(cx, &tmp.path().join("cfg"), Some(&dir));
    press(&app, cx, "secondary-p");
    app.input(cx, "picker-input", "条目-0100");
    app.input(cx, "picker-input", "条目-1099");
    press(&app, cx, "enter");
    app.frame(cx, |w, _| assert!(w.try_find("picker-input").is_some()));
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    press(&app, cx, "enter");
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "条目-1099.txt")
    });
}

#[gpui_kit::test]
fn quick_open_guards_composition_and_branch_switch_keeps_drafts(cx: &mut TestAppContext) {
    use gpui_kit::EntityInputHandler;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("cfg"), Some(&dir));
    git(&dir, &["commit", "--allow-empty", "-m", "new"]);
    press(&app, cx, "secondary-r");
    app.check(cx, |s, _| assert_eq!(s.history.commits.len(), 2));
    app.click(cx, "message");
    let input = cx.update(|cx| {
        let s = app.view.read(cx);
        s.editor(s.repo.as_ref().unwrap()).clone()
    });
    app.frame(cx, |w, cx| {
        input.update(cx, |i, cx| {
            i.replace_and_mark_text_in_range(None, "ci", Some(2..2), w, cx)
        })
    });
    press(&app, cx, "secondary-p");
    app.frame(cx, |w, cx| {
        assert!(w.try_find("picker-input").is_none());
        input.update(cx, |i, cx| i.replace_text_in_range(None, "词", w, cx));
    });
    app.change_menu(cx, "section/local", "新建并切换分支");
    app.input(cx, "branch-name", "topic/quick");
    app.click(cx, "ok");
    app.check(cx, |s, cx| {
        let repo = s.repo.as_ref().unwrap();
        assert_eq!(repo.branch, "topic/quick");
        assert_eq!(s.prefs.recent_branches[&repo.path][0], "topic/quick");
        assert_eq!(s.editor(repo).read(cx).value().as_str(), "词");
    });
}
