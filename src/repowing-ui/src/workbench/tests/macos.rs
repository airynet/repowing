use super::*;
use crate::workbench::macos::{Command as MenuCommand, register};
use gpui_kit::OwnedMenuItem;
use std::time::{Duration, Instant};

#[gpui_kit::test]
fn github_login_is_scoped_to_the_matching_url_and_can_be_cancelled(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("repo");
    fixture(&root);
    git(
        &root,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com.invalid/a/b.git",
        ],
    );
    git(
        &root,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            "https://github.com/a/b.git",
        ],
    );
    let app = Session::new(cx, &temp.path().join("prefs"), Some(&root));
    app.act(cx, |s, w, cx| s.manage(Request::Remotes, w, cx));
    app.frame(cx, |w, _| {
        assert!(w.try_find(("github-fetch", 0usize)).is_none());
        assert!(w.find(("github-push", 0usize)).visible());
    });
    app.click(cx, ("github-push", 0usize));
    assert!(app.decision(cx).unwrap().0.contains("GitHub"));
    app.answer(cx, "取消");
    app.check(cx, |s, _| assert!(s.busy.is_none() && s.task_id.is_none()));
}

fn menu_action(cx: &mut TestAppContext, name: &str, enabled: bool, selected: bool) -> MenuCommand {
    cx.update(|cx| {
        for menu in cx.get_menus().unwrap() {
            for item in menu.items {
                if let OwnedMenuItem::Action {
                    name: label,
                    disabled,
                    checked,
                    action,
                    ..
                } = item
                    && label == name
                {
                    assert_eq!(!disabled, enabled, "{name}");
                    assert_eq!(checked, selected, "{name}");
                    if enabled {
                        return action
                            .as_any()
                            .downcast_ref::<MenuCommand>()
                            .unwrap()
                            .clone();
                    }
                    return MenuCommand::Show;
                }
            }
        }
        panic!("missing native menu item {name}")
    })
}

#[gpui_kit::test]
fn menu_bar_tracks_repository_state_and_delivers_commands(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("菜单 repo");
    fixture(&root);
    git(&root, &["branch", "other"]);
    cx.update(register);
    let app = Session::new(cx, &temp.path().join("prefs"), None);
    app.frame(cx, |w, cx| {
        assert!(w.try_find("file-menu").is_none());
        let menus = cx.get_menus().unwrap();
        let names: Vec<&str> = menus.iter().map(|m| m.name.as_ref()).collect();
        assert_eq!(
            names,
            ["repowing", "文件", "编辑", "视图", "仓库", "窗口", "帮助"]
        );
    });
    menu_action(cx, "刷新", false, false);
    let open = menu_action(cx, "打开仓库…", true, false);
    cx.update(|cx| cx.dispatch_action(&open));
    cx.run_until_parked();
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![root.clone()]));
    cx.run_until_parked();
    app.frame(cx, |_, _| {});
    menu_action(cx, "刷新", true, false);
    for item in ["固定当前仓库", "启动时打开此仓库"] {
        let command = menu_action(cx, item, true, false);
        cx.update(|cx| cx.dispatch_action(&command));
        cx.run_until_parked();
        app.frame(cx, |_, _| {});
        menu_action(cx, item, true, true);
    }
    menu_action(cx, "受保护推送…", false, false);
    app.frame(cx, |_, cx| {
        let menus = cx.get_menus().unwrap();
        assert!(
            menus[4]
                .items
                .iter()
                .any(|item| matches!(item, OwnedMenuItem::Submenu(sub)
            if sub.name.as_ref()=="变基当前分支到" && sub.items.len()==1))
        );
    });
    app.act(cx, |s, w, cx| s.menu_command(MenuCommand::Font(15), w, cx));
    app.check(cx, |s, _| assert_eq!(s.prefs.font_px(), 15));
    for (action, control) in [
        (MenuCommand::About, "copy-version"),
        (MenuCommand::Shortcuts, "shortcut-reset"),
    ] {
        app.act(cx, |s, w, cx| s.menu_command(action, w, cx));
        app.frame(cx, |w, _| assert!(w.find(control).visible()));
        app.click(cx, "cancel");
    }
    app.act(cx, |s, w, cx| s.open_file("base.txt".to_owned(), w, cx));
    app.input(cx, "file-editor", "未保存");
    app.frame(cx, |_, _| {});
    menu_action(cx, "保存文件", true, false);
    menu_action(cx, "查找", true, false);
    menu_action(cx, "替换", true, false);
    for action in [
        MenuCommand::CloseWindow,
        MenuCommand::Quit,
        MenuCommand::CloseRepo,
    ] {
        app.act(cx, |s, w, cx| s.menu_command(action, w, cx));
        assert!(app.decision(cx).unwrap().1.contains("base.txt"));
        app.answer(cx, "取消");
    }
    app.frame(cx, |w, cx| w.press("cmd-s", cx));
    app.frame(cx, |_, _| {});
    app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));
    assert_eq!(fs::read_to_string(root.join("base.txt")).unwrap(), "未保存");
}

#[gpui_kit::test]
fn mac_terminal_runs_in_selected_repository_and_reopens(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("cli 中文");
    fixture(&root);
    let app = Session::new(cx, &temp.path().join("config"), Some(&root));
    let ready = |cx: &mut TestAppContext, contains: &str| {
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            cx.executor().advance_clock(Duration::from_millis(25));
            app.frame(cx, |_, _| {});
            let v = cx.update(|cx| app.view.read(cx).terminal_snapshot(cx).unwrap());
            assert!(!v.ended && Instant::now() < end, "{v:?}");
            if v.ready && v.screen.contains(contains) {
                assert!(v.input.is_empty() && v.message.is_empty() && v.warning.is_none());
                assert!(v.size.0 > 0 && v.size.1 > 0 && v.scroll == 0);
                assert_eq!(Path::new(&v.cwd), root.canonicalize().unwrap());
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    app.act(cx, |s, w, cx| {
        s.menu_command(MenuCommand::NewTerminal, w, cx)
    });
    ready(cx, "");
    app.input(cx, "terminal-input", "printf %s%s mac -ready");
    app.frame(cx, |w, cx| w.press("enter", cx));
    ready(cx, "mac-ready");
    app.input(
        cx,
        "terminal-input",
        "sh -c 'printf %s%s wait -here; exec sleep 60'",
    );
    app.frame(cx, |w, cx| w.press("enter", cx));
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        cx.executor().advance_clock(Duration::from_millis(25));
        app.frame(cx, |_, _| {});
        let v = cx.update(|cx| app.view.read(cx).terminal_snapshot(cx).unwrap());
        assert!(!v.ended && Instant::now() < deadline, "{v:?}");
        if !v.ready && v.screen.contains("wait-here") {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    app.act(cx, |s, w, cx| s.menu_command(MenuCommand::Quit, w, cx));
    assert!(app.decision(cx).unwrap().1.contains("仍在运行"));
    app.answer(cx, "取消");
    app.frame(cx, |w, cx| {
        w.click("terminal-input", cx);
        w.press("ctrl-c", cx);
    });
    ready(cx, "wait-here");
    app.click(cx, ("terminal-close", 1usize));
    app.click(cx, "new-terminal");
    ready(cx, "");
    app.click(cx, ("terminal-close", 1usize));
    app.check(cx, |s, cx| assert!(s.pending_terminals(cx).is_empty()));
}
