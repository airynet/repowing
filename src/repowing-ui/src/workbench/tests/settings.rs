use super::*;
use gpui_kit::component::ActiveTheme;
use repowing_core::settings;

#[gpui_kit::test]
fn settings_section_folds_survive_search_and_reload(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "changes").unwrap();
    git(&dir, &["stash"]);
    let config = tmp.path().join("prefs");
    let app = Session::new(cx, &config, Some(&dir));
    let (index, _) = app.branch(cx, "main");
    for key in ["section/local", "section/remote", "section/stashes"] {
        app.click(cx, key);
    }
    app.frame(cx, |w, _| assert!(w.try_find(("branch", index)).is_none()));
    app.input(cx, "branch-search", "main");
    app.frame(cx, |w, _| assert!(w.find(("branch", index)).visible()));
    app.click(cx, "section/local");
    app.act(cx, |s, w, cx| {
        s.filter.update(cx, |i, cx| i.set_value("", w, cx))
    });
    app.frame(cx, |w, _| assert!(w.try_find(("branch", index)).is_none()));
    app.check(cx, |s, _| {
        let prefs = Preferences::load(Some(config));
        let layout = prefs.layout(&s.repo.as_ref().unwrap().path);
        for key in ["section/local", "section/remote", "section/stashes"] {
            assert!(layout.collapsed.contains(key));
        }
    });
    app.click(cx, "section/local");
    app.frame(cx, |w, _| assert!(w.find(("branch", index)).visible()));
}

#[gpui_kit::test]
fn settings_font_changes_persist_across_themes_and_rollback_on_error(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let config = tmp.path().join("prefs");
    let app = Session::new(cx, &config, Some(&dir));
    app.act(cx, |s, w, cx| s.set_font_px(16, w, cx));
    app.frame(cx, |w, _| {
        assert!(w.find(("hash-column", 0usize)).bounds().size.height <= px(34.));
    });
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    app.input(cx, "file-editor", "保留草稿");
    for size in [11, 16, 13] {
        let light = cx.update(|cx| app.view.read(cx).prefs.light);
        app.act(cx, Workbench::open_settings);
        app.click(cx, ("font-size", usize::from(size)));
        app.click(cx, if light { "theme-dark" } else { "theme-light" });
        app.click(cx, "ok");
        app.check(cx, |s, cx| {
            assert_ne!(s.prefs.light, light);
            assert_eq!(s.prefs.font_px(), size);
            assert_eq!(cx.theme().mono_font_size, px(f32::from(size)));
            assert_eq!(s.tabs.unsaved(), ["base.txt"]);
        });
        assert_eq!(Preferences::load(Some(config.clone())).font_px(), size);
    }
    let blocked = tmp.path().join("blocked");
    fs::write(&blocked, "file").unwrap();
    app.act(cx, |s, w, cx| {
        s.prefs = Preferences::load(Some(blocked));
        s.set_font_px(15, w, cx);
        assert!(s.failed);
        assert_eq!(s.prefs.font_px(), 13);
        assert_eq!(cx.theme().mono_font_size, px(13.));
    });
}

#[gpui_kit::test]
fn settings_navigation_keeps_a_single_draft_at_minimum_window_size(cx: &mut TestAppContext) {
    use crate::{preferences::OpenMethod, shortcuts::Shortcut};
    use gpui_kit::component::WindowExt;
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("prefs");
    let app = Session::new(cx, &config, None);
    cx.simulate_window_resize(app.handle.into(), size(px(1050.), px(680.)));
    app.act(cx, |s, w, cx| s.set_font_px(16, w, cx));
    app.act(cx, Workbench::open_settings);
    app.frame(cx, |w, _| {
        assert!(
            w.find("settings-appearance").bounds().right() < w.find("theme-dark").bounds().left()
        );
        assert_eq!(w.find("settings-appearance").selected(), Some(true));
        assert_eq!(w.find("theme-dark").selected(), Some(true));
        assert!(w.find("settings-about").bounds().bottom() < w.find("ok").bounds().top());
    });
    app.click(cx, "theme-light");
    app.click(cx, ("font-size", 12usize));
    app.click(cx, "settings-shortcuts");
    shortcuts::record(&app, cx, Shortcut::Refresh, "f5");
    app.click(cx, ("shortcut", Shortcut::SaveFile as usize));
    app.click(cx, "settings-defaults");
    app.input(cx, "format-search", ".md");
    app.click(cx, "default-hex");
    app.click(cx, "settings-about");
    app.click(cx, "copy-version");
    app.frame(cx, |w, cx| {
        let about = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(about.starts_with(concat!("repowing ", env!("REPOWING_VERSION"))));
        assert!(about.contains("git version "));
        assert!(about.contains(std::env::consts::ARCH));
        assert!(w.try_find("format-search").is_none());
    });
    app.click(cx, "settings-defaults");
    app.frame(cx, |w, _| {
        assert!(w.find("reset-default").visible());
        assert!(w.find("add-format").bounds().bottom() < w.find("ok").bounds().top());
    });
    app.click(cx, "settings-appearance");
    app.frame(cx, |w, _| {
        assert_eq!(w.find("theme-light").selected(), Some(true));
        assert_eq!(w.find(("font-size", 12usize)).selected(), Some(true));
    });
    app.check(cx, |s, cx| {
        assert!(!s.prefs.light);
        assert_eq!(cx.theme().mono_font_size, px(16.));
        assert!(s.prefs.open_defaults.is_empty());
    });
    app.click(cx, "cancel");
    app.click(cx, "cancel");
    app.click(cx, "ok");
    app.frame(cx, |w, cx| assert!(!w.has_active_dialog(cx)));
    let prefs = Preferences::load(Some(config.clone()));
    assert!(prefs.light);
    assert_eq!(prefs.font_px(), 12);
    assert_eq!(prefs.shortcuts.display(Shortcut::Refresh), "F5");
    assert_eq!(prefs.shortcuts.display(Shortcut::SaveFile), "Ctrl+S");
    assert_eq!(prefs.open_defaults.get("md"), Some(&OpenMethod::Hex));
    assert!(!config.join("settings.json").exists());
}

// The shared Git service reads process-wide settings. Keep the other Git tests
// and the developer's actual global/system configuration out of this round trip.
#[gpui_kit::test]
fn settings_windows_save_recover_and_commit(cx: &mut TestAppContext) {
    const TEST: &str = "workbench::tests::settings::settings_windows_save_recover_and_commit";
    const CHILD: &str = "REPOWING_TEST_SETTINGS_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--nocapture"])
            .env(CHILD, "1")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "NUL")
            .env_remove("GIT_CONFIG_COUNT")
            .env_remove("GIT_AUTHOR_NAME")
            .env_remove("GIT_AUTHOR_EMAIL")
            .env_remove("GIT_COMMITTER_NAME")
            .env_remove("GIT_COMMITTER_EMAIL")
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&result.stdout);
        assert!(
            result.status.success() && out.contains("1 passed"),
            "{out}\n{}",
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config");
    let file = config.join("settings.json");
    let dir = tmp.path().join("测试 仓库");
    let exe = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|path| path.join("git.exe"))
        .find(|p| p.is_file())
        .unwrap();
    let app = Session::new(cx, &config, None);
    app.act(cx, Workbench::open_settings);
    app.click(cx, "settings-editor-page");
    app.frame(cx, |w, _| assert!(w.try_find("settings-project").is_none()));
    app.frame(cx, |w, _| {
        assert_eq!(w.find("confirm-clean-reload").checked(), Some(false))
    });
    app.click(cx, "confirm-clean-reload");
    app.click(cx, "settings-git-page");
    app.input(cx, "settings-name", "取消");
    app.click(cx, "browse-git");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    app.click(cx, "cancel");
    app.click(cx, "ok");
    assert!(!file.exists());
    assert!(settings::current().user_name.is_empty());
    assert!(!settings::current().confirm_clean_reload);

    app.act(cx, Workbench::open_settings);
    app.click(cx, "settings-editor-page");
    app.click(cx, "confirm-clean-reload");
    app.click(cx, "settings-git-page");
    app.input(cx, "settings-name", "  默认姓名  ");
    app.input(cx, "settings-email", "default@example.invalid");
    app.input(cx, "settings-git", "missing.exe");
    app.click(cx, "settings-appearance");
    app.click(cx, "theme-light");
    app.click(cx, "ok");
    app.frame(cx, |w, _| {
        assert!(w.find("settings-error").visible());
        assert!(w.find("settings-git").visible());
    });
    assert!(!Preferences::load(Some(config.clone())).light);
    assert!(!file.exists());
    app.click(cx, "browse-git");
    cx.simulate_path_prompt_response(|_| Some(vec![exe.clone()]));
    cx.run_until_parked();
    app.click(cx, "ok");
    app.check(cx, |s, _| assert!(s.version.starts_with("git version ")));
    assert!(Preferences::load(Some(config.clone())).light);
    let saved = settings::current();
    assert_eq!(saved.git_path, exe.to_string_lossy());
    assert!(saved.confirm_clean_reload);
    assert_eq!(saved.user_name, "默认姓名");
    assert_eq!(saved.user_email, "default@example.invalid");

    std::fs::create_dir(&dir).unwrap();
    git(&dir, &["init", "-b", "main"]);
    let create_commit = |text: &str| {
        fs::write(dir.join("sample.txt"), text).unwrap();
        git(&dir, &["add", "sample.txt"]);
        repowing_core::git::commit(&dir, text, false).unwrap();
        git(&dir, &["show", "-s", "--format=%an|%ae|%cn|%ce"])
            .trim()
            .to_owned()
    };
    assert_eq!(
        create_commit("first"),
        "默认姓名|default@example.invalid|默认姓名|default@example.invalid"
    );
    assert!(
        git(&dir, &["config", "--local", "--list"])
            .lines()
            .all(|l| !l.starts_with("user."))
    );
    git(&dir, &["config", "user.name", "仓库姓名"]);
    assert_eq!(
        create_commit("second"),
        "仓库姓名|default@example.invalid|仓库姓名|default@example.invalid"
    );
    git(&dir, &["config", "user.email", "local@example.invalid"]);
    assert_eq!(
        create_commit("third"),
        "仓库姓名|local@example.invalid|仓库姓名|local@example.invalid"
    );

    app.act(cx, |s, w, cx| {
        s.switch(Some(dir.to_string_lossy().into_owned()), w, cx)
    });
    let path = cx.update(|cx| app.view.read(cx).repo.as_ref().unwrap().path.clone());
    app.act(cx, Workbench::open_settings);
    app.click(cx, "settings-git-page");
    app.input(cx, "settings-name", "新的姓名");
    app.click(cx, "settings-editor-page");
    app.frame(cx, |w, _| {
        assert_eq!(w.find("confirm-clean-reload").checked(), Some(true))
    });
    app.input(cx, "settings-project", "bad.exe");
    app.click(cx, "ok");
    app.frame(cx, |w, _| assert!(w.find("settings-error").visible()));
    // Use two recorder executables to verify the real launch, without opening
    // the developer's editor or passing a temporary copy of a draft.
    let project = tmp.path().join("仓库编辑器.exe");
    let global = tmp.path().join("默认 editor.exe");
    let recorder = tmp.path().join("record.rs");
    fs::write(
        &recorder,
        r#"#![windows_subsystem="windows"]
        fn main() {
            let mut args = std::env::args();
            let log = std::path::PathBuf::from(args.next().unwrap()).with_extension("log");
            let path = args.next().unwrap();
            assert!(args.next().is_none());
            let bytes = std::fs::read(&path).unwrap();
            let mut data = path.into_bytes();
            data.push(0);
            data.extend(bytes);
            std::fs::write(log.with_extension("tmp"), data).unwrap();
            std::fs::rename(log.with_extension("tmp"), log).unwrap();
        }
    "#,
    )
    .unwrap();
    assert!(
        Command::new("rustc")
            .arg(&recorder)
            .arg("-o")
            .arg(&project)
            .status()
            .unwrap()
            .success()
    );
    fs::copy(&project, &global).unwrap();
    let verify_launch = |cx: &mut TestAppContext, editor: &Path, path: &Path| {
        let log = editor.with_extension("log");
        let mut expected = path.to_str().unwrap().as_bytes().to_vec();
        expected.push(0);
        expected.extend(fs::read(path).unwrap());
        app.click(cx, "external-editor");
        for _ in 0..250 {
            if log.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(fs::read(&log).unwrap(), expected);
        fs::remove_file(log).unwrap();
    };
    app.click(cx, "browse-project");
    cx.simulate_path_prompt_response(|_| Some(vec![project.clone()]));
    cx.run_until_parked();
    app.input(cx, "settings-editor", global.to_str().unwrap());
    app.click(cx, "settings-appearance");
    app.click(cx, "theme-dark");
    let backup = tmp.path().join("before.json");
    fs::rename(&file, &backup).unwrap();
    fs::create_dir(&file).unwrap();
    app.click(cx, "ok");
    app.frame(cx, |w, _| assert!(w.find("settings-error").visible()));
    assert_eq!(settings::current().user_name, "默认姓名");
    assert!(settings::current().project_editors.is_empty());
    app.check(cx, |s, _| assert!(s.prefs.light));
    assert!(Preferences::load(Some(config.clone())).light);
    fs::remove_dir(&file).unwrap();
    fs::copy(&backup, &file).unwrap();
    app.click(cx, "ok");
    assert!(!Preferences::load(Some(config.clone())).light);
    assert_eq!(settings::current().user_name, "新的姓名");
    assert_eq!(settings::current().editor_path, global.to_string_lossy());
    assert_eq!(
        settings::current().project_editors[&path],
        project.to_string_lossy()
    );
    assert_eq!(
        settings::external_editor(&path).unwrap(),
        project.to_string_lossy()
    );
    app.act(cx, |s, w, cx| s.open_file("sample.txt".into(), w, cx));
    fs::write(dir.join("sample.txt"), "external edit").unwrap();
    super::navigation::reactivate(&app, cx);
    assert_eq!(
        app.decision(cx).unwrap().0,
        "检测到文件内容已变更，是否加载?"
    );
    app.answer(cx, "确定");
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx), "external edit")
    });
    app.input(cx, "file-editor", "未保存的草稿");
    verify_launch(cx, &project, &dir.join("sample.txt"));
    app.check(cx, |s, _| assert_eq!(s.tabs.unsaved(), ["sample.txt"]));
    app.click(cx, ("close-tab", 0usize));
    app.answer(cx, "确定");
    app.act(cx, Workbench::open_settings);
    for (page, id) in [
        ("settings-editor-page", "settings-project"),
        ("settings-git-page", "settings-git"),
    ] {
        app.click(cx, page);
        app.frame(cx, |w, cx| {
            w.click(id, cx);
            w.press("ctrl-a", cx);
            w.press("backspace", cx);
        });
    }
    app.click(cx, "ok");
    assert!(settings::current().project_editors.is_empty());
    assert!(settings::current().git_path.is_empty());
    assert_eq!(
        settings::external_editor(&path).unwrap(),
        global.to_string_lossy()
    );
    fs::write(dir.join("sample.txt"), "changed").unwrap();
    app.refresh(cx);
    app.click(cx, ("file", 2usize));
    verify_launch(cx, &global, &dir.join("sample.txt"));
    let merge = tmp.path().join("merge");
    conflict_fixture(&merge, "merge", false);
    app.act(cx, |s, w, cx| {
        s.switch(Some(merge.to_string_lossy().into_owned()), w, cx)
    });
    app.click(cx, ("file", 0usize));
    verify_launch(cx, &global, &merge.join("base.txt"));
    settings::load(&backup);
    assert_eq!(settings::current().user_name, "默认姓名");
    settings::load(&file);
    assert_eq!(settings::current().user_name, "新的姓名");
    assert_eq!(settings::current().user_email, "default@example.invalid");
    assert_eq!(settings::current().editor_path, global.to_string_lossy());
}
