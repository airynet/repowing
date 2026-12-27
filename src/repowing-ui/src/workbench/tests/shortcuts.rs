use super::*;
use crate::shortcuts::Shortcut;

fn press(app: &Session, cx: &mut TestAppContext, key: &str) {
    app.frame(cx, |w, cx| w.press(key, cx));
}
pub(super) fn record(app: &Session, cx: &mut TestAppContext, action: Shortcut, key: &str) {
    app.click(cx, ("shortcut", action as usize));
    press(app, cx, key);
}

#[gpui_kit::test]
fn shortcuts_dialog_records_conflicts_discard_reset_and_reload(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("配置");
    let app = Session::new(cx, &config, None);
    app.act(cx, Workbench::open_settings);
    app.click(cx, "settings-shortcuts");
    record(&app, cx, Shortcut::Refresh, "secondary-o");
    app.frame(cx, |w, _| assert!(w.find("shortcut-error").visible()));
    assert!(!cx.did_prompt_for_paths());
    press(&app, cx, "escape");
    record(&app, cx, Shortcut::Refresh, "a");
    app.frame(cx, |w, _| assert!(w.find("shortcut-error").visible()));
    press(&app, cx, "f5");
    app.click(cx, "cancel");
    app.frame(cx, |w, _| assert!(w.try_find("shortcut-reset").is_none()));
    app.click(cx, "cancel");
    app.click(cx, "ok");
    let reload = || {
        Preferences::load(Some(config.clone()))
            .shortcuts
            .display(Shortcut::Refresh)
    };
    assert_eq!(reload(), "F5");
    app.act(cx, Workbench::open_settings);
    app.click(cx, "settings-shortcuts");
    app.click(cx, "shortcut-reset");
    app.click(cx, "cancel");
    app.click(cx, "ok");
    assert_eq!(reload(), "F5");
    app.act(cx, Workbench::open_settings);
    app.click(cx, "settings-shortcuts");
    app.click(cx, "shortcut-reset");
    app.click(cx, "ok");
    assert_eq!(
        reload(),
        crate::shortcuts::Shortcuts::default().display(Shortcut::Refresh)
    );
}

#[gpui_kit::test]
fn shortcuts_dialog_save_error_retains_draft(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("blocked");
    fs::write(&config, "file").unwrap();
    let app = Session::new(cx, &config, None);
    app.act(cx, Workbench::open_settings);
    app.click(cx, "settings-shortcuts");
    record(&app, cx, Shortcut::QuickOpen, "f4");
    app.click(cx, "ok");
    app.frame(cx, |w, _| assert!(w.find("settings-error").visible()));
    app.check(cx, |s, _| {
        assert_eq!(
            s.prefs.shortcuts.display(Shortcut::QuickOpen),
            crate::shortcuts::Shortcuts::default().display(Shortcut::QuickOpen)
        )
    });
    fs::remove_file(&config).unwrap();
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        assert_eq!(s.prefs.shortcuts.display(Shortcut::QuickOpen), "F4")
    });
}

#[gpui_kit::test]
fn shortcuts_remap_editor_actions_and_keep_commit_scoped(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let path = dir.join("base.txt");
    fs::write(&path, "before").unwrap();
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.input(cx, "message", "提交草稿");
    app.act(cx, Workbench::open_settings);
    app.click(cx, "settings-shortcuts");
    for (action, key) in [
        (Shortcut::Find, "f2"),
        (Shortcut::Replace, "f4"),
        (Shortcut::SaveFile, "f6"),
        (Shortcut::Submit, "f7"),
        (Shortcut::QuickOpen, "f9"),
    ] {
        record(&app, cx, action, key);
    }
    app.click(cx, "ok");
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    app.input(cx, "file-editor", "after");
    for key in [
        "secondary-f",
        if cfg!(target_os = "macos") {
            "cmd-alt-f"
        } else {
            "ctrl-h"
        },
        "secondary-s",
        "f7",
        "secondary-p",
    ] {
        press(&app, cx, key);
    }
    assert!(app.decision(cx).is_none());
    app.frame(cx, |w, _| assert!(w.try_find("picker-input").is_none()));
    assert_eq!(fs::read_to_string(&path).unwrap(), "before");
    let check_search = |cx: &mut TestAppContext, open, replace| {
        app.check(cx, |s, cx| {
            let session = s.tabs.current().unwrap().editor(cx).search_session();
            assert_eq!((session.open, session.replace_mode), (open, replace));
        });
    };
    check_search(cx, false, false);
    press(&app, cx, "f6");
    assert_eq!(fs::read_to_string(&path).unwrap(), "after");
    press(&app, cx, "f2");
    check_search(cx, true, false);
    press(&app, cx, "escape");
    app.click(cx, "file-editor");
    press(&app, cx, "f4");
    check_search(cx, true, true);
    app.click(cx, "message");
    press(&app, cx, "secondary-enter");
    assert!(app.decision(cx).is_none());
    press(&app, cx, "f7");
    assert!(app.decision(cx).unwrap().1.contains("提交草稿"));
    app.answer(cx, "取消");
    press(&app, cx, "f9");
    app.frame(cx, |w, _| assert!(w.find("picker-input").visible()));
    assert_eq!(git(&dir, &["show", ":base.txt"]), "start\n");
}
