use super::navigation::reactivate;
use super::*;
use std::time::Duration;

fn directory_setting(app: &Session, cx: &mut TestAppContext, position: usize) {
    app.click(cx, "directory-settings");
    app.frame(cx, |w, cx| {
        assert!(w.find("popup-menu").visible());
        for _ in 0..position {
            w.press("down", cx);
        }
        w.press("enter", cx);
    });
}

fn search(app: &Session, cx: &mut TestAppContext, value: &str) {
    app.input(cx, "directory-search", value);
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn only_the_folder_being_read_shows_a_loading_ring_until_loaded_or_collapsed(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::create_dir(dir.join("docs")).unwrap();
    fs::create_dir(dir.join("src")).unwrap();
    fs::write(dir.join("src/main.rs"), "").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "show-files");
    let folder = ("directory-item", 1usize);
    let loading = ("directory-loading", 1usize);
    app.frame(cx, |w, cx| {
        let ring_drawn = std::rc::Rc::new(std::cell::Cell::new(false));
        gpui_kit::component::set_icon_resolver(cx, {
            let ring_drawn = ring_drawn.clone();
            move |path, _| {
                if path == "icons/loader-circle.svg" {
                    ring_drawn.set(true);
                }
                None
            }
        });
        let before = w.find(folder).bounds();
        w.click(folder, cx);
        ring_drawn.set(false);
        w.render_frame(cx);
        assert!(ring_drawn.get());
        assert_eq!(w.find(folder).bounds(), before);
        assert!(before.contains(&w.find(loading).bounds().center()));
        assert!(w.try_find(("directory-loading", 0usize)).is_none());
        w.click(folder, cx);
        ring_drawn.set(false);
        w.render_frame(cx);
        assert!(!ring_drawn.get());
        assert!(w.try_find(loading).is_none());
        w.click(folder, cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.try_find(loading).is_none());
        assert_eq!(app.view.read(cx).directory.displayed()[2].0, "src/main.rs");
        w.click(folder, cx);
        w.render_frame(cx);
        w.click(folder, cx);
        w.render_frame(cx);
        assert!(w.try_find(loading).is_none());
        assert_eq!(app.view.read(cx).directory.displayed()[2].0, "src/main.rs");
    });
}

#[gpui_kit::test]
fn reload_keeps_directory_rows_and_edits_made_during_the_read(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::create_dir(dir.join("docs")).unwrap();
    fs::write(dir.join("docs/old.txt"), "old").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "show-files");
    app.click(cx, ("directory-item", 0usize));
    let nested = ("directory-item", 1usize);
    fs::rename(dir.join("docs/old.txt"), dir.join("docs/new.txt")).unwrap();
    app.frame(cx, |w, cx| {
        let before = w.find(nested).bounds();
        app.view.update(cx, |s, cx| s.reload_directory(cx));
        w.render_frame(cx);
        assert_eq!(w.find(nested).bounds(), before);
        assert_eq!(app.view.read(cx).directory.displayed()[1].0, "docs/old.txt");
    });
    app.check(cx, |s, _| {
        assert_eq!(s.directory.displayed()[1].0, "docs/new.txt")
    });
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    let active = cx.update(|cx| app.view.read(cx).tabs.current_id().unwrap());
    app.refresh(cx);
    app.check(cx, |s, _| assert_eq!(s.tabs.current_id(), Some(active)));
    app.frame(cx, |w, cx| {
        w.click("file-editor", cx);
        app.view.update(cx, |s, cx| {
            s.tabs.invalidate();
            s.open_tab(active, w, cx);
        });
        w.render_frame(cx);
        assert!(app.view.read(cx).view_load.is_some());
        assert!(w.find("file-editor").visible());
        w.press("secondary-a", cx);
        w.input("during reload", cx);
    });
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "during reload");
        assert_eq!(s.tabs.unsaved(), ["base.txt"]);
    });
}

#[gpui_kit::test]
fn explorer_expands_one_level_filters_restores_and_ignores_stale_search(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("项目");
    let next = tmp.path().join("other");
    fixture(&dir);
    fixture(&next);
    git(&dir, &["init", "nested"]);
    fs::create_dir_all(dir.join("src/views")).unwrap();
    fs::create_dir_all(dir.join("target")).unwrap();
    fs::write(dir.join(".gitignore"), "target/\n").unwrap();
    fs::write(dir.join("target/temp.txt"), "search payload").unwrap();
    fs::write(dir.join("nested/hidden.txt"), "search payload").unwrap();
    fs::write(dir.join("src/views/窗口.rs"), "search payload").unwrap();
    fs::write(dir.join("base.txt"), "tracked changes").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "show-files");
    app.check(cx, |s, _| {
        let entries = s.directory.displayed();
        assert_eq!(entries.len(), 5);
        assert!(entries.contains(&("base.txt", "M")));
        assert!(entries.contains(&("target", "")));
    });
    app.click(cx, ("directory-item", 0usize));
    app.check(cx, |s, _| assert_eq!(s.directory.displayed().len(), 5));
    app.click(cx, ("directory-item", 1usize));
    app.check(cx, |s, _| {
        assert_eq!(s.directory.displayed()[2], ("src/views", ""))
    });
    app.click(cx, ("directory-item", 2usize));
    app.check(cx, |s, _| {
        assert_eq!(s.directory.displayed()[3], ("src/views/窗口.rs", "?"))
    });
    directory_setting(&app, cx, 1);
    app.check(cx, |s, _| {
        assert!(!s.directory.displayed().contains(&("target", "")))
    });
    search(&app, cx, "窗口");
    app.check(cx, |s, _| {
        assert_eq!(
            s.directory.displayed(),
            [("src", ""), ("src/views", ""), ("src/views/窗口.rs", "?")]
        )
    });
    search(&app, cx, "payload");
    app.check(cx, |s, _| assert!(s.directory.displayed().is_empty()));
    directory_setting(&app, cx, 3);
    app.check(cx, |s, _| assert_eq!(s.directory.displayed().len(), 3));
    directory_setting(&app, cx, 2);
    app.check(cx, |s, _| {
        let entries = s.directory.displayed();
        assert!(entries.contains(&("target/temp.txt", "")));
        assert!(!entries.iter().any(|(path, _)| path.starts_with("nested")));
    });
    directory_setting(&app, cx, 4);
    search(&app, cx, "[");
    app.check(cx, |s, _| assert!(s.directory.failed()));
    search(&app, cx, "^窗.*rs$");
    app.check(cx, |s, _| assert_eq!(s.directory.displayed().len(), 3));
    app.click(cx, "clear-directory");
    app.check(cx, |s, _| {
        assert_eq!(s.directory.displayed()[3], ("src/views/窗口.rs", "?"))
    });
    app.click(cx, ("directory-item", 3usize));
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "src/views/窗口.rs")
    });
    app.input(cx, "directory-search", "窗口");
    app.act(cx, |s, w, cx| {
        s.switch(Some(next.to_string_lossy().into_owned()), w, cx)
    });
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    app.click(cx, "show-files");
    app.check(cx, |s, cx| {
        assert!(s.dir_filter.read(cx).value().is_empty());
        assert_eq!(s.directory.displayed(), [("base.txt", "")]);
        assert!(s.tabs.current().is_none());
    });
}

#[gpui_kit::test]
fn editor_preserves_bom_crlf_and_rejects_external_overwrite(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let file = dir.join("base.txt");
    fs::write(&file, "\u{feff}旧的\r\n内容\r\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "show-files");
    app.click(cx, ("directory-item", 0usize));
    app.frame(cx, |w, _| {
        for id in [
            "open-with",
            "file-history",
            "file-blame",
            "reload-file",
            "cursor-history",
            "save-file",
        ] {
            assert!(w.try_find(id).is_none(), "unexpected button {id}");
        }
    });
    app.input(cx, "file-editor", "新的\n文件\n");
    app.check(cx, |s, _| assert_eq!(s.tabs.unsaved(), ["base.txt"]));
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "\u{feff}新的\r\n文件\r\n"
    );
    app.input(cx, "file-editor", "other");
    fs::write(&file, "external\n").unwrap();
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed && s.status.contains("磁盘内容"));
        assert_eq!(s.tabs.unsaved(), ["base.txt"]);
    });
    app.refresh(cx);
    app.check(cx, |s, _| assert_eq!(s.tabs.unsaved(), ["base.txt"]));
    reactivate(&app, cx);
    app.answer(cx, "取消");
    app.check(cx, |s, _| assert_eq!(s.tabs.unsaved(), ["base.txt"]));
    fs::write(&file, "second external\n").unwrap();
    reactivate(&app, cx);
    assert!(app.decision(cx).unwrap().1.contains("未保存"));
    fs::write(&file, "external\n").unwrap();
    app.answer(cx, "确定");
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx), "external\n")
    });
    app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));
    assert_eq!(fs::read_to_string(&file).unwrap(), "external\n");
}

#[gpui_kit::test]
fn editor_tabs_guard_commit_scope_close_switch_and_exit(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    let next = tmp.path().join("next");
    fixture(&dir);
    fixture(&next);
    fs::write(dir.join("base.txt"), "changed").unwrap();
    fs::write(dir.join("second.txt"), "second").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "show-files");
    app.click(cx, ("directory-item", 0usize));
    app.input(cx, "file-editor", "my draft");
    app.click(cx, ("directory-item", 1usize));
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "second.txt")
    });
    app.click(cx, "return-workbench");
    app.act(cx, |s, w, cx| {
        s.drafts[&s.repo.as_ref().unwrap().path].update(cx, |v, cx| v.set_value("commit", w, cx));
        s.commit(w, cx);
    });
    assert!(app.decision(cx).is_none());
    cx.update(|cx| {
        let state = app.view.read(cx);
        assert!(state.status.contains("未保存"));
        assert_eq!(state.tabs.current().unwrap().path, "base.txt");
    });
    app.act(cx, |s, w, cx| {
        s.stage(vec!["second.txt".into()], false, w, cx)
    });
    app.act(cx, Workbench::commit);
    app.answer(cx, "确定");
    assert_eq!(git(&dir, &["show", "HEAD:second.txt"]), "second");
    app.check(cx, |s, _| assert_eq!(s.tabs.unsaved(), ["base.txt"]));
    app.click(cx, ("file-tab", 0usize));
    app.click(cx, ("close-tab", 0usize));
    app.answer(cx, "取消");
    app.act(cx, |s, w, cx| assert!(!s.can_close(w, cx)));
    app.answer(cx, "取消");
    app.act(cx, |s, w, cx| {
        s.switch(Some(next.to_string_lossy().into_owned()), w, cx)
    });
    app.answer(cx, "取消");
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap(),
        "my draft"
    );
    app.input(cx, "file-editor", "unsaved");
    app.act(cx, |s, w, cx| {
        s.switch(Some(next.to_string_lossy().into_owned()), w, cx)
    });
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.tabs.unsaved().is_empty());
        assert!(s.tabs.current().is_none());
        assert_eq!(s.repo.as_ref().unwrap().name, "next");
    });
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap(),
        "my draft"
    );
}

#[gpui_kit::test]
fn binary_pages_are_readonly_and_large_search_reports_incomplete(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let binary = vec![0u8; 4100];
    fs::write(dir.join("data.bin"), &binary).unwrap();
    let large = "0123456789abcdef".repeat(8) + "\n";
    fs::write(dir.join("huge.txt"), large.repeat(8300)).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "show-files");
    app.click(cx, ("directory-item", 1usize));
    app.click(cx, "next-hex");
    app.check(cx, |s, cx| {
        assert!(
            s.tabs
                .current()
                .unwrap()
                .text(cx)
                .starts_with("00001000  00 00 00 00")
        )
    });
    app.input(cx, "file-editor", "invalid");
    app.check(cx, |s, cx| {
        assert!(s.tabs.unsaved().is_empty());
        assert!(s.tabs.current().unwrap().text(cx).starts_with("00001000"));
    });
    app.click(cx, "prev-hex");
    app.check(cx, |s, cx| {
        assert!(s.tabs.current().unwrap().text(cx).starts_with("00000000"))
    });
    fs::write(dir.join("data.bin"), [0, 1, 2]).unwrap();
    reactivate(&app, cx);
    app.check(cx, |s, cx| {
        assert!(
            s.tabs
                .current()
                .unwrap()
                .text(cx)
                .starts_with("00000000  00 01 02")
        )
    });
    app.click(cx, ("directory-item", 2usize));
    app.frame(cx, |w, _| assert!(w.try_find("save-file").is_none()));
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).len(), 1024 * 1024)
    });
    app.click(cx, ("close-tab", 1usize));
    directory_setting(&app, cx, 3);
    search(&app, cx, "nomatch");
    app.check(cx, |s, _| {
        assert!(s.directory.incomplete() && s.directory.displayed().is_empty())
    });
}

#[gpui_kit::test]
fn explorer_rejects_symlink_and_can_compare_saved_changes(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let outside = tmp.path().join("external");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("private.txt"), "outside").unwrap();
    let link = dir.join("link");
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_dir(&outside, &link);
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&outside, &link);
    if let Err(error) = linked {
        #[cfg(windows)]
        if error.raw_os_error() == Some(1314) {
            return;
        }
        panic!("{error}");
    }
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "show-files");
    let index = |cx: &mut TestAppContext, name: &str| {
        cx.update(|cx| {
            app.view
                .read(cx)
                .directory
                .displayed()
                .iter()
                .position(|(path, _)| *path == name)
                .unwrap()
        })
    };
    let link_index = index(cx, "link");
    app.click(cx, ("directory-item", link_index));
    app.check(cx, |s, _| {
        assert_eq!(s.directory.displayed().len(), 2);
        assert!(s.tabs.current().is_none());
    });
    app.act(cx, |s, w, cx| s.open_file("link/private.txt".into(), w, cx));
    cx.update(|cx| assert!(app.view.read(cx).failed && app.view.read(cx).tabs.current().is_none()));
    let file_index = index(cx, "base.txt");
    app.click(cx, ("directory-item", file_index));
    app.input(cx, "file-editor", "local");
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    app.check(cx, |s, _| {
        assert!(s.directory.displayed().contains(&("base.txt", "M")))
    });
    app.act(cx, |s, w, cx| s.compare_file("base.txt".into(), w, cx));
    app.check(cx, |s, _| {
        assert!(s.tabs.review().unwrap().data.content.contains("+local"))
    });
    assert_eq!(
        fs::read_to_string(outside.join("private.txt")).unwrap(),
        "outside"
    );
}

#[gpui_kit::test]
fn directory_rename_keeps_child_tabs_and_blocks_dirty_edits_or_collisions(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::create_dir(dir.join("src")).unwrap();
    fs::create_dir(dir.join("taken")).unwrap();
    fs::write(dir.join("src/main.rs"), "first").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "show-files");
    app.click(cx, ("directory-item", 0usize));
    app.click(cx, ("directory-item", 1usize));
    app.input(cx, "file-editor", "unsaved");
    app.act(cx, |s, w, cx| s.rename_entry("src".into(), true, w, cx));
    cx.update(|cx| assert!(app.view.read(cx).status.contains("请先保存")));
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    app.act(cx, |s, w, cx| s.rename_entry("src".into(), true, w, cx));
    app.input(cx, "entry-name", "taken");
    app.click(cx, "ok");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert!(dir.join("src/main.rs").is_file());
    app.act(cx, |s, w, cx| s.rename_entry("src".into(), true, w, cx));
    app.input(cx, "entry-name", "新目录");
    app.click(cx, "ok");
    app.click(cx, ("file-tab", 0usize));
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "新目录/main.rs");
        assert!(s.directory.displayed().contains(&("新目录/main.rs", "?")));
        let prefs = Preferences::load(Some(tmp.path().join("config")));
        let layout = prefs.layout(&s.repo.as_ref().unwrap().path);
        assert!(layout.expanded_directories.contains("新目录"));
        assert!(!layout.expanded_directories.contains("src"));
    });
    app.act(cx, |s, w, cx| s.recycle_entry("新目录".into(), true, w, cx));
    app.answer(cx, "取消");
    app.click(cx, "collapse-directory");
    app.check(cx, |s, _| {
        let prefs = Preferences::load(Some(tmp.path().join("config")));
        assert!(
            prefs
                .layout(&s.repo.as_ref().unwrap().path)
                .expanded_directories
                .is_empty()
        );
    });
    assert_eq!(
        fs::read_to_string(dir.join("新目录/main.rs")).unwrap(),
        "unsaved"
    );
}

#[gpui_kit::test]
fn explorer_recycle_rechecks_disk_type_and_nested_repository_after_prompt(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let head = git(&dir, &["rev-parse", "HEAD"]);
    let tree = git(&dir, &["write-tree"]);
    let file = "临时 [1] & 文件.txt";
    let target = dir.join(file);
    fs::write(&target, "before").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let confirm = |cx: &mut TestAppContext, directory| {
        app.act(cx, |s, w, cx| {
            s.recycle_entry(file.into(), directory, w, cx)
        });
        let (title, detail) = app.decision(cx).unwrap();
        assert!(title.contains(repowing_core::git::TRASH) && detail.contains(file));
    };
    confirm(cx, false);
    fs::write(&target, "external changes").unwrap();
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).status.contains("重新确认")));
    assert_eq!(fs::read_to_string(&target).unwrap(), "external changes");
    confirm(cx, false);
    fs::rename(&target, dir.join("moved.txt")).unwrap();
    fs::create_dir(&target).unwrap();
    fs::write(target.join("keep"), "new").unwrap();
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    confirm(cx, true);
    git(&target, &["init"]);
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(fs::read_to_string(target.join("keep")).unwrap(), "new");
    assert!(target.join(".git").is_dir());
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&dir, &["write-tree"]), tree);
}

#[gpui_kit::test]
fn explorer_recycle_blocks_an_unsaved_child_without_closing_its_tab(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::create_dir(dir.join("src")).unwrap();
    fs::write(dir.join("src/one.txt"), "disk").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("src/one.txt".into(), w, cx));
    app.input(cx, "file-editor", "draft");
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    app.act(cx, |s, w, cx| s.recycle_entry("src".into(), true, w, cx));
    assert!(app.decision(cx).is_none());
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed && s.status.contains("请先保存"));
        let tab = s.tabs.current().unwrap();
        assert_eq!(tab.path, "src/one.txt");
        assert_eq!(tab.text(cx).as_str(), "draft");
    });
    assert_eq!(fs::read_to_string(dir.join("src/one.txt")).unwrap(), "disk");
}

#[gpui_kit::test]
fn ignore_preview_rejects_external_rule_change_and_keeps_disk_file(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "show-files");
    app.act(cx, |s, w, cx| s.ignore_entry("base.txt".into(), w, cx));
    fs::write(dir.join(".gitignore"), "external\r\n").unwrap();
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).status.contains("已变化")));
    assert_eq!(git(&dir, &["ls-files", "base.txt"]), "base.txt\n");
    app.act(cx, |s, w, cx| s.ignore_entry("base.txt".into(), w, cx));
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.directory.displayed().contains(&("base.txt", "D")))
    });
    assert_eq!(git(&dir, &["ls-files", "base.txt"]), "");
    assert!(dir.join("base.txt").is_file());
    assert_eq!(
        fs::read_to_string(dir.join(".gitignore")).unwrap(),
        "external\r\n/base.txt\r\n"
    );
}

#[gpui_kit::test]
fn file_history_follows_rename_and_blame_opens_commit(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let path = "src/历史.txt";
    fs::create_dir(dir.join("src")).unwrap();
    git(&dir, &["mv", "base.txt", path]);
    git(&dir, &["commit", "-m", "rename"]);
    fs::write(dir.join(path), "start\nsecond line\n").unwrap();
    git(&dir, &["commit", "-am", "append a line"]);
    git(&dir, &["commit", "--allow-empty", "-m", "unrelated"]);
    fs::write(dir.join(path), "local replacement\nsecond line\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.file_history("src".into(), true, w, cx));
    app.check(cx, |s, _| assert_eq!(s.history.commits.len(), 2));
    app.act(cx, |s, w, cx| s.open_file(path.into(), w, cx));
    app.click(cx, "show-files");
    app.click(cx, ("directory-item", 0usize));
    app.change_menu(cx, ("directory-item", 1usize), "查看历史记录");
    app.check(cx, |s, _| {
        assert_eq!(
            s.history
                .commits
                .iter()
                .map(|c| c.subject.as_str())
                .collect::<Vec<_>>(),
            ["append a line", "rename", "start"]
        );
    });
    app.input(cx, "search", "start");
    app.click(cx, "find");
    app.check(cx, |s, _| assert_eq!(s.history.commits.len(), 1));
    app.click(cx, "leave-file-history");
    app.check(cx, |s, _| assert_eq!(s.history.commits.len(), 4));
    app.click(cx, ("file-tab", 0usize));
    app.change_menu(cx, ("directory-item", 1usize), "批注（Git Blame）");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("line-history", 0usize)).is_none());
        assert!(w.try_find(("line-history", 1usize)).is_none());
    });
    app.check(cx, |s, _| {
        let lines = &s.tabs.blame().unwrap().lines;
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].previous.as_ref().unwrap().path, "base.txt");
    });
    app.click(cx, ("blame-commit", 1usize));
    app.check(cx, |s, _| {
        assert_eq!(s.selected.as_ref().unwrap().commit.subject, "append a line")
    });
    app.click(cx, "open-blame-file");
    app.check(cx, |s, _| assert_eq!(s.tabs.current().unwrap().path, path));
}

#[gpui_kit::test]
fn markdown_uses_current_draft_and_keeps_source_state(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let file = dir.join("notes.MD");
    fs::write(&file, "# 说明\n").unwrap();
    fs::write(dir.join("example.mdx"), "## 示例\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("notes.MD".into(), w, cx));
    app.frame(cx, |w, _| assert!(w.find("markdown-preview").visible()));
    app.click(cx, "toggle-markdown");
    let draft = "# 草稿\n\n**更新**\n\n![远程](https://example.invalid/p.png)";
    app.input(cx, "file-editor", draft);
    app.click(cx, "toggle-markdown");
    app.frame(cx, |w, _| assert!(w.find("markdown-preview").visible()));
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), draft);
        assert_eq!(s.tabs.unsaved(), ["notes.MD"]);
    });
    assert_eq!(fs::read_to_string(&file).unwrap(), "# 说明\n");
    app.act(cx, |s, w, cx| s.open_file("example.mdx".into(), w, cx));
    app.frame(cx, |w, _| assert!(w.try_find("markdown-preview").is_none()));
    app.click(cx, ("file-tab", 0usize));
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    assert_eq!(fs::read_to_string(&file).unwrap(), draft);
    app.click(cx, "toggle-markdown");
    app.refresh(cx);
    app.frame(cx, |w, _| assert!(w.try_find("markdown-preview").is_none()));
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), draft)
    });
}

#[gpui_kit::test]
fn image_size_hex_and_invalid_preview_fallback(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let file = dir.join("icon.PNG");
    image::RgbImage::from_pixel(10, 5, image::Rgb([10, 20, 30]))
        .save(&file)
        .unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("icon.PNG".into(), w, cx));
    app.frame(cx, |w, _| assert!(w.find("image-preview").visible()));
    app.click(cx, "image-size");
    app.click(cx, "image-hex");
    app.check(cx, |s, cx| {
        assert!(
            s.tabs
                .current()
                .unwrap()
                .text(cx)
                .starts_with("00000000  89 50 4E 47")
        )
    });
    app.click(cx, "hex-image");
    app.frame(cx, |w, _| assert!(w.find("image-preview").visible()));
    fs::write(&file, b"not PNG").unwrap();
    reactivate(&app, cx);
    app.check(cx, |s, cx| {
        assert!(
            s.tabs
                .current()
                .unwrap()
                .text(cx)
                .starts_with("00000000  6E 6F 74")
        );
        assert!(s.tabs.unsaved().is_empty());
    });
    app.frame(cx, |w, _| assert!(w.try_find("save-file").is_none()));
    fs::File::create(&file)
        .unwrap()
        .set_len(20 * 1024 * 1024 + 1)
        .unwrap();
    app.click(cx, "hex-image");
    app.frame(cx, |w, _| assert!(w.find("next-hex").visible()));
}

#[gpui_kit::test]
fn closing_active_tab_reloads_stale_neighbor(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::write(dir.join("other.txt"), "other").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    app.act(cx, |s, w, cx| s.open_file("other.txt".into(), w, cx));
    fs::write(dir.join("base.txt"), "updated").unwrap();
    app.refresh(cx);
    app.click(cx, ("close-tab", 1usize));
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "updated");
    });
}

fn tab_action(app: &Session, cx: &mut TestAppContext, index: usize, position: usize) {
    app.frame(cx, |w, cx| w.right_click(("file-tab", index), cx));
    app.frame(cx, |w, cx| {
        assert!(w.find("popup-menu").visible());
        for _ in 0..position {
            w.press("down", cx);
        }
        w.press("enter", cx);
    });
}

#[gpui_kit::test]
fn dragging_and_pinning_tabs_preserve_drafts_on_bulk_close(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::write(dir.join("a.txt"), "disk a").unwrap();
    fs::write(dir.join("b.txt"), "disk b").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    app.frame(cx, |w, cx| w.double_click(("file-tab", 0usize), cx));
    app.refresh(cx);
    app.frame(cx, |w, _| {
        assert!(w.try_find(("close-tab", 0usize)).is_none())
    });
    for name in ["a.txt", "b.txt"] {
        app.act(cx, |s, w, cx| s.open_file(name.into(), w, cx));
        app.input(cx, "file-editor", &format!("draft {name}"));
    }
    app.frame(cx, |w, cx| {
        w.drag_to(("file-tab", 2usize), ("file-tab", 0usize), cx)
    });
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "b.txt");
        assert_eq!(s.tabs.active, Some(0));
        assert_eq!(s.tabs.unsaved(), ["b.txt", "a.txt"]);
    });
    tab_action(&app, cx, 0, 2);
    app.answer(cx, "取消");
    app.check(cx, |s, _| assert_eq!(s.tabs.unsaved(), ["b.txt", "a.txt"]));
    tab_action(&app, cx, 0, 2);
    app.answer(cx, "确定");
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "draft b.txt");
        assert_eq!(s.tabs.unsaved(), ["b.txt"]);
    });
    tab_action(&app, cx, 1, 3);
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "base.txt")
    });
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "disk a");
    assert_eq!(fs::read_to_string(dir.join("b.txt")).unwrap(), "disk b");
    tab_action(&app, cx, 0, 1);
    app.click(cx, ("close-tab", 0usize));
    app.check(cx, |s, _| assert!(s.tabs.current().is_none()));
}

#[gpui_kit::test]
fn editor_language_matches_extension_and_hex_stays_plain(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    for (file, text, expected) in [
        ("main.RS", "fn main() {}", "rust"),
        ("example.mts", "const answer: number = 42;", "typescript"),
        ("ui.tsx", "const element = <div/>;", "tsx"),
        ("config.yml", "key: value", "yaml"),
        ("Cargo.lock", "version = 4", "toml"),
        ("settings.json", r#"{"key": "value"}"#, "json"),
        ("binary.js", "\0", "text"),
        ("notes.unknown", "plain text", "text"),
    ] {
        fs::write(dir.join(file), text).unwrap();
        app.act(cx, |s, w, cx| s.open_file(file.into(), w, cx));
        app.check(cx, |s, cx| {
            let tab = s.tabs.current().unwrap();
            assert_eq!(tab.syntax(cx).as_str(), expected, "{file}");
            assert!(s.tabs.unsaved().is_empty());
        });
    }
}

#[gpui_kit::test]
fn open_with_remembers_only_successful_choices_and_guards_dirty_tabs(cx: &mut TestAppContext) {
    use crate::preferences::OpenMethod;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    let config = tmp.path().join("config");
    fixture(&dir);
    fs::write(dir.join("note.MD"), "# 本地说明\n").unwrap();
    let app = Session::new(cx, &config, Some(&dir));
    app.act(cx, |s, w, cx| s.open_with("note.MD".into(), w, cx));
    app.click(cx, ("open-choice", 0usize));
    app.click(cx, "remember-open");
    app.frame(cx, |w, _| assert!(w.try_find("markdown-preview").is_none()));
    assert_eq!(
        Preferences::load(Some(config.clone()))
            .open_defaults
            .get("md"),
        Some(&OpenMethod::Editor)
    );
    app.input(cx, "file-editor", "# 草稿");
    app.act(cx, |s, w, cx| {
        s.open_with(s.tabs.current().unwrap().path.clone(), w, cx)
    });
    app.click(cx, ("open-choice", 1usize));
    app.click(cx, "open-once");
    app.frame(cx, |w, _| assert!(w.find("markdown-preview").visible()));
    app.act(cx, |s, w, cx| {
        s.open_with(s.tabs.current().unwrap().path.clone(), w, cx)
    });
    app.click(cx, ("open-choice", 2usize));
    app.click(cx, "remember-open");
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed && s.status.contains("先保存"));
        assert_eq!(s.tabs.unsaved(), ["note.MD"]);
        assert_eq!(s.prefs.open_defaults.get("md"), Some(&OpenMethod::Editor));
    });
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    app.act(cx, |s, w, cx| {
        s.open_with(s.tabs.current().unwrap().path.clone(), w, cx)
    });
    app.click(cx, ("open-choice", 2usize));
    app.click(cx, "remember-open");
    app.click(cx, ("close-tab", 0usize));
    app.click(cx, "show-files");
    app.click(cx, ("directory-item", 1usize));
    app.refresh(cx);
    app.check(cx, |s, cx| {
        assert_eq!(s.prefs.open_defaults.get("md"), Some(&OpenMethod::Hex));
        assert!(
            s.tabs
                .current()
                .unwrap()
                .text(cx)
                .starts_with("00000000  23")
        );
    });
    app.act(cx, |s, w, cx| {
        s.open_with(s.tabs.current().unwrap().path.clone(), w, cx)
    });
    app.click(cx, "reset-open");
    assert!(Preferences::load(Some(config)).open_defaults.is_empty());
    app.frame(cx, |w, cx| {
        assert_eq!(w.find(("open-choice", 1usize)).checked(), Some(true));
        assert!(w.try_find("reset-open").is_none());
        w.press("escape", cx);
    });
    app.click(cx, ("close-tab", 0usize));
    app.click(cx, ("directory-item", 1usize));
    app.frame(cx, |w, _| assert!(w.find("markdown-preview").visible()));
    assert_eq!(fs::read_to_string(dir.join("note.MD")).unwrap(), "# 草稿");
}

#[gpui_kit::test]
fn open_with_lists_builtins_and_only_opens_on_confirmation(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_with("base.txt".into(), w, cx));
    app.frame(cx, |w, cx| {
        assert_eq!(w.find("open-file-path").label(), Some("base.txt"));
        assert_eq!(
            w.find("open-scope").label(),
            Some(".txt 文件 · 仅限 repowing")
        );
        for (i, label) in ["编辑器", "预览", "HEX"].into_iter().enumerate() {
            let option = w.find(("open-choice", i));
            assert_eq!(option.label(), Some(label));
            assert_eq!(option.checked(), Some(i == 0));
        }
        assert_eq!(w.find(("open-choice", 1usize)).disabled(), Some(true));
        assert!(w.find("open-once").bounds().right() < w.find("remember-open").bounds().left());
        w.press("down", cx);
    });
    app.frame(cx, |w, _| {
        assert_eq!(w.find(("open-choice", 2usize)).checked(), Some(true))
    });
    app.check(cx, |s, _| {
        assert!(s.tabs.current().is_none() && s.prefs.open_defaults.is_empty())
    });
    app.click(cx, "open-once");
    app.check(cx, |s, cx| {
        assert!(s.tabs.current().unwrap().text(cx).starts_with("00000000"));
        assert!(s.prefs.open_defaults.is_empty());
    });
}

#[gpui_kit::test]
fn open_with_missing_default_is_disabled_until_replaced_or_reset(cx: &mut TestAppContext) {
    use crate::preferences::OpenMethod;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.prefs.open_defaults.insert(
            "txt".into(),
            OpenMethod::System {
                id: "repowing-test-uninstalled".into(),
                name: "已卸载应用".into(),
            },
        );
        s.open_with("base.txt".into(), w, cx);
    });
    app.frame(cx, |w, _| {
        let missing = w.find(("open-choice", 3usize));
        assert_eq!(missing.label(), Some("已卸载应用"));
        assert_eq!(missing.checked(), Some(true));
        assert_eq!(missing.disabled(), Some(true));
        assert_eq!(w.find("open-once").disabled(), Some(true));
        assert_eq!(w.find("remember-open").disabled(), Some(true));
    });
    app.click(cx, ("open-choice", 2usize));
    app.frame(cx, |w, _| {
        assert_eq!(w.find(("open-choice", 2usize)).checked(), Some(true));
        assert_ne!(w.find("open-once").disabled(), Some(true));
    });
    app.click(cx, "reset-open");
    app.frame(cx, |w, _| {
        assert_eq!(w.find(("open-choice", 0usize)).checked(), Some(true));
        assert!(w.try_find("reset-open").is_none());
        assert_ne!(w.find("remember-open").disabled(), Some(true));
    });
    app.check(cx, |s, _| {
        assert!(s.prefs.open_defaults.is_empty() && s.tabs.current().is_none())
    });
}

#[gpui_kit::test]
fn open_with_folders_and_extensionless_files_are_one_time_only(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::create_dir(dir.join("src.test")).unwrap();
    fs::write(dir.join("LICENSE"), "hello").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    for (name, label, scope) in [
        (
            "src.test",
            if cfg!(target_os = "macos") {
                "Finder"
            } else {
                "文件管理器"
            },
            "文件夹仅本次生效",
        ),
        ("LICENSE", "编辑器", "无后缀文件仅本次生效"),
    ] {
        app.act(cx, |s, w, cx| s.open_with(name.into(), w, cx));
        app.frame(cx, |w, cx| {
            assert_eq!(w.find(("open-choice", 0usize)).label(), Some(label));
            assert_eq!(w.find("open-scope").label(), Some(scope));
            assert!(w.find("open-once").visible() && w.try_find("remember-open").is_none());
            assert!(w.try_find("reset-open").is_none());
            w.press("escape", cx);
        });
        app.frame(cx, |w, _| assert!(w.try_find("open-choices").is_none()));
    }
    app.check(cx, |s, _| {
        assert!(s.prefs.open_defaults.is_empty() && s.tabs.current().is_none())
    });
}

#[gpui_kit::test]
fn custom_application_cancel_and_invalid_program_leave_defaults_intact(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_with("base.txt".into(), w, cx));
    app.click(cx, "choose-application");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    app.check(cx, |s, _| {
        assert!(s.busy.is_none() && s.prefs.open_defaults.is_empty())
    });
    app.frame(cx, |w, _| assert!(w.find("open-choices").visible()));
    app.click(cx, "choose-application");
    cx.simulate_path_prompt_response(|_| Some(vec![dir.join("missing.exe")]));
    cx.run_until_parked();
    #[cfg(not(target_os = "macos"))]
    {
        app.frame(cx, |w, _| {
            let custom = w.find(("open-choice", 3usize));
            assert_eq!(custom.label(), Some("missing.exe"));
            assert_eq!(custom.checked(), Some(true));
            assert!(w.try_find("open-failed").is_none());
        });
        app.click(cx, "remember-open");
    }
    app.frame(cx, |w, _| assert!(w.find("open-failed").visible()));
    app.check(cx, |s, _| assert!(s.prefs.open_defaults.is_empty()));
}

fn sample_pdf(colors: &[&str]) -> Vec<u8> {
    let streams = colors
        .iter()
        .map(|rgb| format!("{rgb} rg 0 0 180 100 re f\n"))
        .collect::<Vec<_>>();
    let pages = streams
        .iter()
        .map(|stream| ("/MediaBox [0 0 180 100] /Resources << >>", stream.as_str()))
        .collect::<Vec<_>>();
    pdf_pages(&pages)
}

fn pdf_pages(pages: &[(&str, &str)]) -> Vec<u8> {
    pdf_with_font(pages, None)
}

fn pdf_with_font(pages: &[(&str, &str)], font: Option<&[u8]>) -> Vec<u8> {
    use std::fmt::Write;
    let mut body = String::from("%PDF-1.7\n");
    let mut positions = Vec::new();
    let kids = (0..pages.len())
        .map(|i| format!("{} 0 R", 3 + 2 * i))
        .collect::<Vec<_>>()
        .join(" ");
    let mut object = |contents: String| {
        positions.push(body.len());
        writeln!(body, "{} 0 obj\n{contents}\nendobj", positions.len()).unwrap();
    };
    object("<< /Type /Catalog /Pages 2 0 R >>".into());
    object(format!(
        "<< /Type /Pages /Kids [{kids}] /Count {} >>",
        pages.len()
    ));
    for (n, (attributes, stream)) in pages.iter().enumerate() {
        object(format!(
            "<< /Type /Page /Parent 2 0 R {attributes} /Contents {} 0 R >>",
            4 + 2 * n
        ));
        object(format!(
            "<< /Length {} >>\nstream\n{stream}endstream",
            stream.len()
        ));
    }
    let mut body = body.into_bytes();
    use std::io::Write as _;
    if let Some(bytes) = font {
        positions.push(body.len());
        writeln!(
            body,
            "{} 0 obj\n<< /Length {} /Length1 {} >>\nstream",
            positions.len(),
            bytes.len(),
            bytes.len()
        )
        .unwrap();
        body.extend_from_slice(bytes);
        body.extend_from_slice(b"\nendstream\nendobj\n");
    }
    let xref = body.len();
    let size = positions.len() + 1;
    writeln!(body, "xref\n0 {size}\n0000000000 65535 f ").unwrap();
    for offset in positions {
        writeln!(body, "{offset:010} 00000 n ").unwrap();
    }
    writeln!(
        body,
        "trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF"
    )
    .unwrap();
    body
}

#[cfg(windows)]
#[gpui_kit::test]
#[ignore = "requires Windows Arial, embedded only in the temporary test PDF"]
fn pdf_embedded_truetype_horizontal_and_vertical(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("render");
    fixture(&dir);
    let font =
        fs::read(Path::new(&std::env::var_os("WINDIR").unwrap()).join("Fonts/arial.ttf")).unwrap();
    // CID 36 and 37 are Arial's A and B. No system font lookup is needed by the renderer.
    let page = |mode| {
        format!(
            "/MediaBox [0 0 60 60] /Resources << /Font << /F1
        << /Type /Font /Subtype /Type0 /BaseFont /EmbeddedSample /Encoding /Identity-{mode}
        /DescendantFonts [ << /Type /Font /Subtype /CIDFontType2 /BaseFont /EmbeddedSample
        /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>
        /CIDToGIDMap /Identity /DW 1000 /DW2 [880 -1000]
        /FontDescriptor << /Type /FontDescriptor /FontName /EmbeddedSample /Flags 4
        /FontBBox [-665 -325 2000 1040] /ItalicAngle 0 /Ascent 905 /Descent -212
        /CapHeight 716 /StemV 80 /FontFile2 7 0 R >> >> ] >> >> >>"
        )
    };
    let data = pdf_with_font(
        &[
            (
                &page("H"),
                "1 0 0 rg BT /F1 20 Tf 10 15 Td <00240025> Tj ET\n",
            ),
            (
                &page("V"),
                "1 0 0 rg BT /F1 20 Tf 30 50 Td <00240025> Tj ET\n",
            ),
        ],
        Some(&font),
    );
    fs::write(dir.join("embedded.pdf"), data).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    for vertical in [false, true] {
        let start = std::time::Instant::now();
        if vertical {
            app.click(cx, "pdf-next");
        } else {
            app.act(cx, |s, w, cx| s.open_file("embedded.pdf".into(), w, cx));
        }
        let (status, image) =
            cx.update(|cx| app.view.read(cx).tabs.current().unwrap().pdf_image(cx));
        eprintln!("{status} in {:?}", start.elapsed());
        let image = image.upgrade().unwrap();
        let pixels = image.as_bytes(0).unwrap();
        let mut masks = [Vec::new(), Vec::new()];
        let mut edges = 0;
        for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % 120, i / 120);
            assert_eq!(pixel[0], pixel[1]);
            assert_eq!(&pixel[2..], &[255, 255]);
            edges += usize::from((1..255).contains(&pixel[0]));
            let axis = if vertical { y } else { x };
            if (20..100).contains(&axis) {
                masks[(axis - 20) / 40].push(pixel[0] < 160);
            }
        }
        assert!(edges > 30, "{status}: {edges} antialiased pixels");
        let ink = masks.each_ref().map(|m| m.iter().filter(|p| **p).count());
        assert!(ink.iter().all(|n| *n > 60), "{status}: {ink:?}");
        assert!(
            masks[0]
                .iter()
                .zip(&masks[1])
                .filter(|(a, b)| a != b)
                .count()
                > 50,
            "{status}: identical glyphs"
        );
    }
}

#[gpui_kit::test]
#[ignore = "requires installed Simplified Chinese, Traditional Chinese, Japanese and Korean fonts"]
fn pdf_unembedded_cjk_uses_distinct_system_glyphs(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let samples = [
        ("UniGB", "GB1", "4E2D6587"),     // 中文
        ("UniCNS", "CNS1", "7E419AD4"),   // 繁體
        ("UniJIS", "Japan1", "30423044"), // あい
        ("UniKS", "Korea1", "D55CAE00"),  // 한글
    ];
    let pages = samples.map(|(encoding, ordering, text)| {
        (
            format!(
                "/MediaBox [0 0 60 40] /Resources << /Font << /F1
             << /Type /Font /Subtype /Type0 /BaseFont /UnembeddedCJK /Encoding /{encoding}-UCS2-H
             /DescendantFonts [ << /Type /Font /Subtype /CIDFontType2 /BaseFont /UnembeddedCJK
             /CIDSystemInfo << /Registry (Adobe) /Ordering ({ordering}) /Supplement 0 >>
             /DW 1000 >> ] >> >> >>"
            ),
            format!("BT /F1 20 Tf 10 10 Td <{text}> Tj ET\n"),
        )
    });
    let data = pdf_pages(
        &pages
            .each_ref()
            .map(|(attrs, stream)| (attrs.as_str(), stream.as_str())),
    );
    fs::write(dir.join("cjk.pdf"), data).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("cjk.pdf".into(), w, cx));
    for (page, (_, ordering, _)) in samples.into_iter().enumerate() {
        if page > 0 {
            app.click(cx, "pdf-next");
        }
        let (status, image) =
            cx.update(|cx| app.view.read(cx).tabs.current().unwrap().pdf_image(cx));
        assert!(status.contains(&format!("第 {} / 4 页", page + 1)));
        assert!(!status.contains("缺少中日韩字体"), "{ordering}: {status}");
        let image = image.upgrade().unwrap();
        let pixels = image.as_bytes(0).unwrap();
        // Check both glyphs have ink and aren't two copies of a missing-glyph box.
        let mut ink = [0; 2];
        let mut different = 0;
        for row in pixels.as_chunks::<{ 120 * 4 }>().0 {
            for x in 20..60 {
                let left = row[x * 4] < 160;
                let right = row[(x + 40) * 4] < 160;
                ink[0] += usize::from(left);
                ink[1] += usize::from(right);
                different += usize::from(left != right);
            }
        }
        assert!(
            ink.into_iter().all(|n| n > 50) && different > 50,
            "{ordering}: ink {ink:?}, different {different}, {status}"
        );
    }
}

#[gpui_kit::test]
fn pdf_fractional_text_keeps_the_vertical_distance_between_baselines(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let data = pdf_pages(&[(
        "/MediaBox [0 0 80 48] /Resources << /Font << /F1
         << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >>",
        "BT /F1 12 Tf 8 15 Td (H) Tj 40 0.25 Td (H) Tj ET\n",
    )]);
    fs::write(dir.join("text.pdf"), data).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("text.pdf".into(), w, cx));
    let (_, image) = cx.update(|cx| app.view.read(cx).tabs.current().unwrap().pdf_image(cx));
    let image = image.upgrade().unwrap();
    let pixels = image.as_bytes(0).unwrap();
    // Estimate each glyph's vertical center of mass without depending on
    // any one platform's exact antialiasing or the shape of the font.
    let center = |left: usize| {
        let mut ink = 0.;
        let mut sum = 0.;
        for (row, bytes) in pixels.as_chunks::<{ 160 * 4 }>().0.iter().enumerate() {
            for offset in left..left + 80 {
                let weight = f64::from(255 - bytes[offset * 4]);
                ink += weight;
                sum += row as f64 * weight;
            }
        }
        assert!(ink > 0.);
        sum / ink
    };
    let delta = center(0) - center(80);
    assert!((delta - 0.5).abs() < 0.08, "baseline offset = {delta} px");
}

#[gpui_kit::test]
fn pdf_gradient_and_difference_blend_keep_channel_order_and_opacity(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let data = pdf_pages(&[(
        "/MediaBox [0 0 100 60] /Resources <<
         /Shading << /Ramp << /ShadingType 2 /ColorSpace /DeviceRGB
         /Coords [0 0 100 0] /Extend [true true]
         /Function << /FunctionType 2 /Domain [0 1] /N 1 /C0 [1 0 0] /C1 [0 0 1] >> >> >>
         /ExtGState << /Mix << /Type /ExtGState /BM /Difference /ca 0.5 >> >> >>",
        "/Ramp sh q /Mix gs 1 1 1 rg 0 0 100 30 re f Q\n",
    )]);
    fs::write(dir.join("shading.pdf"), data).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("shading.pdf".into(), w, cx));
    let (_, image) = cx.update(|cx| app.view.read(cx).tabs.current().unwrap().pdf_image(cx));
    let image = image.upgrade().unwrap();
    let pixels = image.as_bytes(0).unwrap();
    for x in [20, 100, 180] {
        let blue = ((x as f64 + 0.5) * 255. / 200.).round() as u8;
        // Half-strength Difference against white averages each channel
        // with its inverse, so the entire bottom half should be neutral.
        for (y, expected) in [(30, [blue, 0, 255 - blue]), (90, [128; 3])] {
            let i = (y * 200 + x) * 4;
            let pixel = &pixels[i..i + 4];
            assert_eq!(pixel[3], 255);
            assert!(
                pixel.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 2),
                "({x},{y}): {pixel:?}"
            );
        }
    }
}

#[gpui_kit::test]
fn pdf_rotated_crops_preserve_fractional_edges_transparency_and_user_units(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let data = pdf_pages(&[
        (
            "/MediaBox [0 0 100 100] /CropBox [10 20 90.25 70.5] /Rotate 90 /UserUnit 1.5
             /Resources << /ExtGState << /half << /Type /ExtGState /ca 0.5 >> >> >>",
            "1 0 0 rg 0 0 100 100 re f\n/half gs 0 0 1 rg 10 20 40 25 re f\n",
        ),
        (
            "/MediaBox [0 0 3000 1000] /Rotate 270 /UserUnit 10 /Resources << >>",
            "0 1 0 rg 0 0 3000 1000 re f\n",
        ),
    ]);
    let file = dir.join("crop.pdf");
    fs::write(&file, &data).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("crop.pdf".into(), w, cx));
    let rendered = |cx: &mut TestAppContext, width: u32, height: u32| {
        let (_, image) = cx.update(|cx| app.view.read(cx).tabs.current().unwrap().pdf_image(cx));
        let page = image.upgrade().unwrap();
        assert_eq!(page.size(0), size(width.into(), height.into()));
        page
    };
    let page = rendered(cx, 152, 241);
    let first = page.as_bytes(0).unwrap();
    // After clockwise rotation, the lower-left rectangle is at the top left.
    let at = (20 * 152 + 20) * 4;
    assert!(first[at].abs_diff(128) <= 1 && first[at + 2].abs_diff(128) <= 1);
    assert_eq!(first[at + 1], 0);
    assert_eq!(&first[at + 400..at + 404], &[0, 0, 255, 255]);
    app.click(cx, "pdf-next");
    assert_eq!(
        &rendered(cx, 667, 2000).as_bytes(0).unwrap()[..4],
        &[0, 255, 0, 255]
    );
    app.click(cx, "pdf-prev");
    assert!(rendered(cx, 152, 241).as_bytes(0).unwrap() == first);
    assert_eq!(fs::read(file).unwrap(), data);
}

#[gpui_kit::test]
fn pdf_pages_refresh_keep_last_good_view_and_release_images(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let path = dir.join("方案.PDF");
    fs::write(&path, sample_pdf(&["1 0 0", "0 0 1"])).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let page = |cx: &mut TestAppContext| {
        cx.update(|cx| app.view.read(cx).tabs.current().unwrap().pdf_image(cx))
    };
    app.act(cx, |s, w, cx| s.open_file("方案.PDF".into(), w, cx));
    app.frame(cx, |w, _| {
        assert!(w.find("pdf-preview").visible());
        assert!(w.try_find("save-file").is_none());
    });
    let (status, first) = page(cx);
    assert!(status.contains("1 / 2"));
    assert_eq!(
        &first.upgrade().unwrap().as_bytes(0).unwrap()[..4],
        &[0, 0, 255, 255]
    );
    app.click(cx, "pdf-next");
    app.click(cx, "pdf-size");
    let (status, second) = page(cx);
    assert!(status.contains("2 / 2") && status.contains("原始尺寸"));
    assert_eq!(
        &second.upgrade().unwrap().as_bytes(0).unwrap()[..4],
        &[255, 0, 0, 255]
    );
    assert!(first.upgrade().is_none());
    app.refresh(cx);
    assert!(page(cx).0.contains("2 / 2"));
    fs::write(&path, sample_pdf(&["0 1 0"])).unwrap();
    reactivate(&app, cx);
    let (status, third) = page(cx);
    assert!(status.contains("1 / 1"));
    assert_eq!(
        &third.upgrade().unwrap().as_bytes(0).unwrap()[..4],
        &[0, 255, 0, 255]
    );
    fs::write(&path, b"%PDF-1.4\nbroken").unwrap();
    reactivate(&app, cx);
    cx.update(|cx| assert!(app.view.read(cx).status.contains("保留上次预览")));
    assert!(page(cx).1.ptr_eq(&third));
    app.click(cx, "pdf-hex");
    app.frame(cx, |w, _| assert!(w.find("hex-image").visible()));
    assert!(third.upgrade().is_none());
    app.click(cx, "hex-image");
    app.check(cx, |s, cx| {
        assert!(
            s.tabs
                .current()
                .unwrap()
                .text(cx)
                .starts_with("00000000  25 50 44 46")
        )
    });
    fs::write(&path, sample_pdf(&["1 0 0", "0 1 0"])).unwrap();
    app.click(cx, "hex-image");
    let (_, last) = page(cx);
    app.click(cx, ("close-tab", 0usize));
    app.frame(cx, |w, _| assert!(w.try_find("pdf-preview").is_none()));
    assert!(last.upgrade().is_none());
}

#[gpui_kit::test]
fn svg_previews_the_draft_and_only_remembers_success(cx: &mut TestAppContext) {
    use crate::preferences::OpenMethod;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let config = tmp.path().join("config");
    let file = dir.join("icon.SVG");
    fs::write(&file, "incomplete").unwrap();
    let app = Session::new(cx, &config, Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("icon.SVG".into(), w, cx));
    app.frame(cx, |w, _| assert!(w.find("file-editor").visible()));
    app.input(cx, "file-editor", "<svg");
    app.act(cx, |s, w, cx| {
        s.open_with(s.tabs.current().unwrap().path.clone(), w, cx)
    });
    app.click(cx, ("open-choice", 1usize));
    app.click(cx, "remember-open");
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed && s.status.contains("SVG"));
        assert!(s.prefs.open_defaults.is_empty());
        assert_eq!(s.tabs.unsaved(), ["icon.SVG"]);
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "<svg");
    });
    let draft = r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><circle cx="4" cy="4" r="3"/></svg>"#;
    app.input(cx, "file-editor", draft);
    app.act(cx, |s, w, cx| {
        s.open_with(s.tabs.current().unwrap().path.clone(), w, cx)
    });
    app.click(cx, ("open-choice", 1usize));
    app.click(cx, "remember-open");
    app.frame(cx, |w, _| assert!(w.find("image-preview").visible()));
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), draft);
        assert_eq!(s.tabs.unsaved(), ["icon.SVG"]);
    });
    assert_eq!(
        Preferences::load(Some(config)).open_defaults.get("svg"),
        Some(&OpenMethod::Preview)
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "incomplete");
    app.click(cx, "toggle-markdown");
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    app.click(cx, ("close-tab", 0usize));
    app.act(cx, |s, w, cx| s.open_entry("icon.SVG".into(), w, cx));
    app.frame(cx, |w, _| assert!(w.find("image-preview").visible()));
    app.refresh(cx);
    app.frame(cx, |w, _| assert!(w.find("image-preview").visible()));
    app.click(cx, "toggle-markdown");
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), draft);
        assert!(s.tabs.unsaved().is_empty());
    });
}

#[gpui_kit::test]
fn same_path_blame_and_diffs_keep_separate_state_and_reload_after_save(cx: &mut TestAppContext) {
    use super::super::review::Source;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let path = "base.txt";
    let file = dir.join(path);
    fs::write(&file, "start\nstaged\n").unwrap();
    git(&dir, &["add", path]);
    fs::write(&file, "start\nstaged\nlocal\n").unwrap();
    let index = git(&dir, &["write-tree"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file(path.into(), w, cx));
    app.act(cx, |s, w, cx| s.show_blame(path.into(), w, cx));
    app.input(cx, "blame-filter", "LOCAL");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("blame-commit", 0usize)).is_none());
        assert!(w.find(("blame-commit", 2usize)).visible());
    });
    for staged in [false, true, false] {
        app.act(cx, |s, w, cx| {
            s.diff(path.into(), Source::Changes(staged, None), w, cx)
        });
    }
    app.frame(cx, |w, _| {
        assert!(w.try_find(("file-tab", 4usize)).is_none())
    });
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.active, Some(2));
        assert!(s.tabs.review().unwrap().data.content.contains("+local"));
    });
    app.click(cx, ("file-tab", 3usize));
    app.check(cx, |s, _| {
        let diff = &s.tabs.review().unwrap().data.content;
        assert!(diff.contains("+staged") && !diff.contains("local"));
    });
    app.click(cx, "mode");
    app.click(cx, ("file-tab", 1usize));
    app.check(cx, |s, cx| {
        assert_eq!(
            s.tabs.blame().unwrap().filter.read(cx).value().as_str(),
            "LOCAL"
        )
    });
    app.click(cx, "open-blame-file");
    app.input(cx, "file-editor", "start\nstaged\nnew draft\n");
    app.click(cx, ("file-tab", 2usize));
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.unsaved(), [path]);
        assert!(s.tabs.review().unwrap().data.content.contains("+local"));
    });
    app.act(cx, |s, w, cx| s.open_entry(path.into(), w, cx));
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    app.click(cx, ("file-tab", 2usize));
    app.check(cx, |s, _| {
        assert!(s.tabs.review().unwrap().data.content.contains("+new draft"))
    });
    app.click(cx, ("file-tab", 1usize));
    app.check(cx, |s, cx| {
        let blame = s.tabs.blame().unwrap();
        assert_eq!(blame.lines[2].content, "new draft");
        assert_eq!(blame.filter.read(cx).value().as_str(), "LOCAL");
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find(("blame-commit", 2usize)).is_none())
    });
    app.input(cx, "blame-filter", "test@example");
    app.frame(cx, |w, _| {
        assert!(w.find(("blame-commit", 0usize)).visible())
    });
    app.click(cx, ("close-tab", 1usize));
    fs::write(&file, "start\nstaged\nexternal\n").unwrap();
    app.refresh(cx);
    app.check(cx, |s, _| {
        assert!(s.tabs.review().unwrap().data.content.contains("+external"))
    });
    app.click(cx, "return-workbench");
    app.click(cx, ("file-tab", 0usize));
    app.check(cx, |s, cx| {
        assert!(s.tabs.current().unwrap().text(cx).ends_with("external\n"))
    });
    assert_eq!(git(&dir, &["write-tree"]), index);
}

#[gpui_kit::test]
fn large_image_is_released_on_hex_switch_and_close(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let file = "sheet.bmp";
    image::RgbImage::from_pixel(2048, 1536, image::Rgb([35, 96, 157]))
        .save(dir.join(file))
        .unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let handle = |cx: &mut TestAppContext| {
        cx.update(|cx| app.view.read(cx).tabs.current().unwrap().image_handle())
    };
    app.act(cx, |s, w, cx| s.open_file(file.into(), w, cx));
    let first = handle(cx);
    app.click(cx, "image-size");
    app.click(cx, "image-hex");
    app.frame(cx, |w, _| assert!(w.find("hex-image").visible()));
    assert!(first.upgrade().is_none());
    app.click(cx, "hex-image");
    let second = handle(cx);
    app.click(cx, ("close-tab", 0usize));
    app.frame(cx, |w, _| assert!(w.try_find("image-preview").is_none()));
    assert!(second.upgrade().is_none());
}

#[gpui_kit::test]
fn editor_keeps_independent_replace_sessions_across_tabs_and_saves_mixed_endings(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("sessions");
    fixture(&dir);
    let mixed = "\u{feff}中文😀\r\n第二行\n中文😀\r\n末行";
    let long = format!("BEGIN {} 目标\r\n目标\r\n", "z".repeat(16384));
    fs::write(dir.join("mixed.txt"), mixed).unwrap();
    fs::write(dir.join("long.txt"), &long).unwrap();
    git(&dir, &["add", "mixed.txt", "long.txt"]);
    let index = git(&dir, &["ls-files", "--stage"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let open = |cx: &mut TestAppContext, path: &str, query: &str, replacement: &str| {
        app.act(cx, |s, w, cx| s.open_file(path.into(), w, cx));
        app.frame(cx, |w, cx| {
            w.click("file-editor", cx);
            w.press(
                if cfg!(target_os = "macos") {
                    "cmd-alt-f"
                } else {
                    "ctrl-h"
                },
                cx,
            );
        });
        app.frame(cx, |w, cx| w.input(query, cx));
        app.frame(cx, |w, cx| w.press("tab", cx));
        app.frame(cx, |w, cx| w.input(replacement, cx));
    };
    open(cx, "mixed.txt", "中文😀", "改动");
    open(cx, "long.txt", "目标", "完成");
    for (i, query, name, saved) in [
        (
            0usize,
            "中文😀",
            "mixed.txt",
            mixed.replace("中文😀", "改动"),
        ),
        (1usize, "目标", "long.txt", long.replace("目标", "完成")),
    ] {
        app.click(cx, ("file-tab", i));
        app.frame(cx, |w, _| assert!(w.find("replace-all").visible()));
        app.check(cx, |s, cx| {
            let editor = s.tabs.current().unwrap().editor(cx);
            let session = editor.search_session();
            assert_eq!(session.query, query);
            assert!(session.open && session.replace_mode);
            assert!(s.tabs.unsaved().is_empty());
        });
        app.click(cx, "replace-all");
        app.check(cx, |s, _| assert_eq!(s.tabs.unsaved(), [name]));
        app.frame(cx, |w, cx| w.press("secondary-s", cx));
        app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));
        assert_eq!(fs::read(dir.join(name)).unwrap(), saved.as_bytes());
        assert_eq!(git(&dir, &["ls-files", "--stage"]), index);
    }
}

#[gpui_kit::test]
fn editor_inserts_at_the_end_of_a_crlf_line_in_a_mixed_file(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("line-ends");
    fixture(&dir);
    let original = "\u{feff}一😀\r\n二\n三\r\n";
    fs::write(dir.join("base.txt"), original).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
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
        w.press("end", cx);
        w.input("!", cx);
    });
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap(),
        original.replace("😀", "😀!")
    );
    app.frame(cx, |w, cx| w.press("secondary-z", cx));
    app.check(cx, |s, _| assert_eq!(s.tabs.unsaved(), ["base.txt"]));
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    assert_eq!(fs::read_to_string(dir.join("base.txt")).unwrap(), original);
}

#[gpui_kit::test]
fn editor_ignores_input_while_busy_without_losing_comparison_undo(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("compare");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "working\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.compare_file("base.txt".into(), w, cx));
    app.frame(cx, |w, _| assert!(w.find("file-editor").visible()));
    app.frame(cx, |w, cx| {
        w.click("file-editor", cx);
        w.press("secondary-a", cx);
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("draft".into()));
        w.press("secondary-v", cx);
    });
    app.click(cx, ("close-tab", 0usize));
    assert!(app.decision(cx).is_some());
    app.input(cx, "file-editor", "busy");
    app.frame(cx, |w, cx| w.press("secondary-z", cx));
    app.check(cx, |s, cx| {
        assert!(s.busy.is_some());
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "draft");
    });
    app.answer(cx, "取消");
    app.frame(cx, |w, cx| {
        assert!(w.find("reference-editor").visible());
        w.click("file-editor", cx);
        w.press("secondary-z", cx);
    });
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "working\n");
        assert!(s.tabs.unsaved().is_empty());
    });
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap(),
        "working\n"
    );
    assert_eq!(git(&dir, &["show", ":base.txt"]), "start\n");
}

#[gpui_kit::test]
fn editor_replace_is_per_tab_undoable_and_unavailable_in_hex(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let file = dir.join("draft.txt");
    let original = "猫 猫 猫";
    fs::write(&file, original).unwrap();
    fs::write(dir.join("binary.dat"), b"\0ABC").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let shortcut = if cfg!(target_os = "macos") {
        "cmd-alt-f"
    } else {
        "ctrl-h"
    };
    app.act(cx, |s, w, cx| s.open_file("draft.txt".into(), w, cx));
    app.frame(cx, |w, cx| {
        w.click("file-editor", cx);
        w.press(shortcut, cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.find("replace-all").visible());
        w.input("猫", cx);
    });
    app.frame(cx, |w, cx| w.press("tab", cx));
    app.frame(cx, |w, cx| w.input("兔", cx));
    app.click(cx, "replace-one");
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).matches('兔').count(), 1);
        assert_eq!(s.tabs.unsaved(), ["draft.txt"]);
    });
    app.click(cx, "replace-all");
    app.check(cx, |s, cx| {
        assert_eq!(s.tabs.current().unwrap().text(cx).as_str(), "兔 兔 兔")
    });
    app.frame(cx, |w, cx| {
        w.click("file-editor", cx);
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-z"
            } else {
                "secondary-z"
            },
            cx,
        );
    });
    app.check(cx, |s, cx| {
        assert!(s.tabs.current().unwrap().text(cx).contains('猫'))
    });
    app.act(cx, |s, w, cx| s.open_file("binary.dat".into(), w, cx));
    app.frame(cx, |w, cx| {
        assert!(w.try_find("replace-all").is_none());
        w.click("file-editor", cx);
        w.press(shortcut, cx);
    });
    app.frame(cx, |w, _| assert!(w.try_find("replace-all").is_none()));
    app.check(cx, |s, cx| {
        assert!(
            s.tabs
                .current()
                .unwrap()
                .text(cx)
                .starts_with("00000000  00 41 42 43")
        )
    });
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
}

fn wait_for_diagnostics(app: &Session, cx: &mut TestAppContext) {
    app.frame(cx, |_, _| {});
    cx.executor().advance_clock(Duration::from_millis(301));
    cx.run_until_parked();
    app.frame(cx, |_, _| {});
}

#[gpui_kit::test]
fn diagnostics_navigate_unicode_errors_without_moving_the_caret_on_check(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let source = "{\n  \"图标\":\"😀\"\n  \"b\":2 \"名称\":3\n}";
    fs::write(
        dir.join("app.json"),
        format!("\u{feff}{}", source.replace('\n', "\r\n")),
    )
    .unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("app.json".into(), w, cx));
    let selection = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            app.view
                .read(cx)
                .tabs
                .current()
                .unwrap()
                .editor(cx)
                .selected_range()
        })
    };
    let initial = selection(cx);
    wait_for_diagnostics(&app, cx);
    assert_eq!(selection(cx), initial);
    app.check(cx, |s, cx| {
        let editor = s.tabs.current().unwrap().editor(cx);
        let issues = editor.diagnostics().unwrap().iter().collect::<Vec<_>>();
        assert_eq!(issues.len(), 2);
        assert_eq!(&source[issues[0].range.clone()], "\"b\"");
        assert_eq!(&source[issues[1].range.clone()], "\"名称\"");
        assert_eq!(issues[0].message, "第 3 行，第 3 列 · 缺少逗号");
    });
    for (button, token) in [
        ("current-problem", "\"b\""),
        ("prev-problem", "\"名称\""),
        ("next-problem", "\"b\""),
    ] {
        app.click(cx, button);
        assert_eq!(&source[selection(cx)], token);
    }
    app.click(cx, "toggle-problems");
    app.click(cx, ("problem", 1usize));
    assert_eq!(&source[selection(cx)], "\"名称\"");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("problem", 1usize)).is_none())
    });
    app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));

    let pasted = "\u{feff}{\"图标\":\"😀\" \"名\":1}";
    app.input(cx, "file-editor", pasted);
    wait_for_diagnostics(&app, cx);
    app.check(cx, |s, cx| {
        let issue = s
            .tabs
            .current()
            .unwrap()
            .editor(cx)
            .diagnostics()
            .unwrap()
            .iter()
            .next()
            .unwrap();
        assert_eq!(&pasted[issue.range.clone()], "\"名\"");
        assert_eq!(issue.message, "第 1 行，第 12 列 · 缺少逗号");
    });
    app.click(cx, "current-problem");
    assert_eq!(&pasted[selection(cx)], "\"名\"");
}

#[gpui_kit::test]
fn diagnostics_navigate_past_doctype_and_recheck_yaml_tabs_on_save(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let xml = "<?xml version='1.0'?>\n<!DOCTYPE 根 [<!ENTITY x '😀]>值'>]><根>😀</错>";
    let yaml = "? [a, {b: 1}]\n: 😀\n0x10: x\n16: y";
    let on_disk = |source: &str| format!("\u{feff}{}", source.replace('\n', "\r\n"));
    fs::write(dir.join("app.xml"), on_disk(xml)).unwrap();
    fs::write(dir.join("app.yml"), on_disk(yaml)).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let verify = |cx: &mut TestAppContext, source: &str, token: &str, message: &str| {
        wait_for_diagnostics(&app, cx);
        app.click(cx, "current-problem");
        app.check(cx, |s, cx| {
            let editor = s.tabs.current().unwrap().editor(cx);
            let mut issues = editor.diagnostics().unwrap().iter();
            let issue = issues.next().unwrap();
            assert_eq!(issue.message, message);
            assert_eq!(issue.range, editor.selected_range());
            assert_eq!(&source[issue.range.clone()], token);
            assert!(issues.next().is_none());
        });
    };
    app.act(cx, |s, w, cx| s.open_file("app.xml".into(), w, cx));
    let (_, line) = xml.split_once('\n').unwrap();
    let column = line.strip_suffix("</错>").unwrap().encode_utf16().count() + 1;
    let message = format!("第 2 行，第 {column} 列 · 结束标签与开始标签不匹配");
    verify(cx, xml, "</错>", &message);
    app.act(cx, |s, w, cx| s.open_file("app.yml".into(), w, cx));
    verify(cx, yaml, "16", "第 4 行，第 1 列 · 存在重复的键");
    let fixed_yaml = yaml.replace("16:", "\"16\":");
    app.input(cx, "file-editor", &fixed_yaml);
    app.click(cx, ("file-tab", 0usize));
    verify(cx, xml, "</错>", &message);
    let fixed_xml = xml.replace("</错>", "</根>");
    app.input(cx, "file-editor", &fixed_xml);
    for (index, file, fixed) in [(0usize, "app.xml", fixed_xml), (1, "app.yml", fixed_yaml)] {
        if index > 0 {
            app.click(cx, ("file-tab", index));
        }
        wait_for_diagnostics(&app, cx);
        app.check(cx, |s, cx| {
            let tab = s.tabs.current().unwrap();
            assert_eq!(tab.text(cx), fixed);
            assert!(tab.editor(cx).diagnostic_popover().is_none());
        });
        app.frame(cx, |w, _| assert!(w.find("syntax-ok").visible()));
        app.frame(cx, |w, cx| w.press("secondary-s", cx));
        assert_eq!(fs::read_to_string(dir.join(file)).unwrap(), on_disk(&fixed));
    }
    app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));
}

#[gpui_kit::test]
fn diagnostics_debounce_edits_allow_saving_errors_and_recheck_undo(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let path = dir.join("app.json");
    fs::write(&path, "\u{feff}[1,]\r\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("app.json".into(), w, cx));
    wait_for_diagnostics(&app, cx);
    app.frame(cx, |w, _| assert!(w.find("current-problem").visible()));
    app.input(cx, "file-editor", "{}");
    app.frame(cx, |w, _| assert!(w.find("checking-syntax").visible()));
    app.check(cx, |s, cx| {
        assert_eq!(
            s.tabs
                .current()
                .unwrap()
                .editor(cx)
                .diagnostics()
                .unwrap()
                .iter()
                .count(),
            0
        )
    });
    cx.executor().advance_clock(Duration::from_millis(220));
    let draft = "[1,\n2";
    app.input(cx, "file-editor", draft);
    app.frame(cx, |_, _| {});
    cx.executor().advance_clock(Duration::from_millis(150));
    cx.run_until_parked();
    app.frame(cx, |w, _| assert!(w.find("checking-syntax").visible()));
    wait_for_diagnostics(&app, cx);
    app.click(cx, "current-problem");
    app.check(cx, |s, cx| {
        assert_eq!(
            s.tabs.current().unwrap().editor(cx).selected_range(),
            draft.len()..draft.len()
        )
    });
    app.frame(cx, |w, cx| w.press("secondary-s", cx));
    assert_eq!(fs::read_to_string(path).unwrap(), "\u{feff}[1,\r\n2");
    app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));
    app.input(cx, "file-editor", "[1,2]");
    wait_for_diagnostics(&app, cx);
    app.frame(cx, |w, cx| {
        assert!(w.find("syntax-ok").visible());
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-z"
            } else {
                "secondary-z"
            },
            cx,
        );
    });
    wait_for_diagnostics(&app, cx);
    app.frame(cx, |w, _| assert!(w.find("current-problem").visible()));
}

#[gpui_kit::test]
fn diagnostics_follow_only_the_visible_text_draft(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let path = dir.join("app.json");
    fs::write(&path, "[1,]").unwrap();
    fs::write(
        dir.join("logo.svg"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"/>",
    )
    .unwrap();
    fs::write(dir.join("binary.xml"), b"\0\xff").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.open_file("app.json".into(), w, cx));
    app.frame(cx, |w, _| assert!(w.find("checking-syntax").visible()));
    app.act(cx, |s, w, cx| s.open_file("base.txt".into(), w, cx));
    wait_for_diagnostics(&app, cx);
    app.frame(cx, |w, _| {
        assert!(w.try_find("config-diagnostics").is_none())
    });
    app.click(cx, ("file-tab", 0usize));
    wait_for_diagnostics(&app, cx);
    app.frame(cx, |w, _| assert!(w.find("current-problem").visible()));
    fs::write(&path, "{}").unwrap();
    reactivate(&app, cx);
    wait_for_diagnostics(&app, cx);
    app.frame(cx, |w, _| assert!(w.find("syntax-ok").visible()));
    app.click(cx, ("close-tab", 0usize));
    app.frame(cx, |w, _| {
        assert!(w.try_find("config-diagnostics").is_none())
    });
    app.act(cx, |s, w, cx| s.open_file("logo.svg".into(), w, cx));
    wait_for_diagnostics(&app, cx);
    app.frame(cx, |w, _| assert!(w.find("syntax-ok").visible()));
    app.click(cx, "toggle-markdown");
    wait_for_diagnostics(&app, cx);
    app.frame(cx, |w, _| {
        assert!(w.find("image-preview").visible());
        assert!(w.try_find("config-diagnostics").is_none());
    });
    app.act(cx, |s, w, cx| s.open_file("binary.xml".into(), w, cx));
    wait_for_diagnostics(&app, cx);
    app.frame(cx, |w, _| {
        assert!(w.find("next-hex").visible());
        assert!(w.try_find("config-diagnostics").is_none());
    });
}

#[gpui_kit::test]
fn open_defaults_batch_without_repository_and_apply_on_restart(cx: &mut TestAppContext) {
    use crate::preferences::OpenMethod;
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config");
    let app = Session::new(cx, &config, None);
    app.act(cx, Workbench::open_settings);
    app.click(cx, "settings-defaults");
    app.input(cx, "format-search", ".MD");
    app.click(cx, "default-editor");
    app.input(cx, "format-search", "PNG");
    app.click(cx, "custom-default");
    assert!(cx.did_prompt_for_paths());
    #[cfg(not(target_os = "macos"))]
    let application = tmp.path().join("Open Image.exe");
    #[cfg(target_os = "macos")]
    let application = {
        let path = tmp.path().join("Open Image.app");
        fs::create_dir_all(path.join("Contents")).unwrap();
        fs::write(path.join("Contents/Info.plist"), "<plist/>").unwrap();
        path
    };
    cx.simulate_path_prompt_response(|_| Some(vec![application.clone()]));
    cx.run_until_parked();
    app.input(cx, "format-search", "no-such-format");
    app.frame(cx, |w, _| assert!(w.try_find("default-hex").is_none()));
    app.input(cx, "format-suffix", " .SkEtCh ");
    app.click(cx, "add-format");
    app.frame(cx, |w, _| assert!(w.find("remove-format").visible()));
    app.click(cx, "default-hex");
    app.input(cx, "format-suffix", "sample");
    app.frame(cx, |w, cx| w.press("enter", cx));
    app.click(cx, "default-hex");
    app.click(cx, "reset-default");
    app.input(cx, "format-suffix", "SKETCH");
    app.click(cx, "add-format");
    app.frame(cx, |w, _| assert!(w.find("reset-default").visible()));
    app.check(cx, |s, _| assert!(s.prefs.open_defaults.is_empty()));
    app.click(cx, "ok");
    let methods = Preferences::load(Some(config.clone())).open_defaults;
    assert_eq!(methods.len(), 4, "{methods:?}");
    assert_eq!(methods["md"], OpenMethod::Editor);
    assert_eq!(methods["sketch"], OpenMethod::Hex);
    assert_eq!(methods["sample"], OpenMethod::Editor);
    assert_eq!(
        methods["png"],
        OpenMethod::Custom {
            path: repowing_core::git::display_path(&application)
        }
    );
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::write(dir.join("note.MD"), "# note").unwrap();
    fs::write(dir.join("drawing.SKETCH"), "sample").unwrap();
    let next = Session::new(cx, &config, Some(&dir));
    next.act(cx, |s, w, cx| s.open_entry("note.MD".into(), w, cx));
    next.frame(cx, |w, _| assert!(w.try_find("markdown-preview").is_none()));
    next.act(cx, |s, w, cx| s.open_entry("drawing.SKETCH".into(), w, cx));
    next.frame(cx, |w, _| assert!(w.find("next-hex").visible()));
}

#[gpui_kit::test]
fn open_defaults_reset_remove_cancel_and_validate_suffix(cx: &mut TestAppContext) {
    use crate::preferences::OpenMethod;
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config");
    let mut prefs = Preferences::load(Some(config.clone()));
    prefs.open_defaults.insert("nook".into(), OpenMethod::Hex);
    prefs
        .open_defaults
        .insert("markdown".into(), OpenMethod::Editor);
    prefs.open_defaults.insert(
        "unknown".into(),
        OpenMethod::System {
            id: "missing".into(),
            name: "已失效".into(),
        },
    );
    prefs.save().unwrap();
    let app = Session::new(cx, &config, None);
    for button in ["cancel", "ok"] {
        app.act(cx, Workbench::open_settings);
        app.click(cx, "settings-defaults");
        app.input(cx, "format-suffix", "dir/invalid.txt");
        app.frame(cx, |w, _| assert!(w.find("invalid-suffix").visible()));
        app.input(cx, "format-suffix", "MARKDOWN");
        app.click(cx, "add-format");
        app.frame(cx, |w, _| {
            assert!(w.try_find("invalid-suffix").is_none());
            assert!(w.try_find("remove-format").is_none());
        });
        app.click(cx, "reset-default");
        app.input(cx, "format-search", ".NOOK");
        app.click(cx, "reset-default");
        app.click(cx, "remove-format");
        app.frame(cx, |w, _| assert!(w.try_find("remove-format").is_none()));
        app.input(cx, "format-search", "unknown");
        app.frame(cx, |w, _| assert!(w.find("missing-app").visible()));
        app.click(cx, "remove-format");
        app.input(cx, "format-suffix", ".NEW");
        app.click(cx, "add-format");
        app.click(cx, button);
        if button == "cancel" {
            app.click(cx, "ok");
        }
        let methods = Preferences::load(Some(config.clone())).open_defaults;
        if button == "cancel" {
            assert_eq!(methods, prefs.open_defaults);
        } else {
            assert_eq!(methods.len(), 1);
            assert_eq!(methods["new"], OpenMethod::Editor);
        }
    }
}

#[gpui_kit::test]
fn open_defaults_save_failure_rolls_back_without_losing_the_dialog(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config");
    fs::write(&config, "not a directory").unwrap();
    let app = Session::new(cx, &config, None);
    app.act(cx, Workbench::open_settings);
    app.click(cx, "settings-defaults");
    app.click(cx, "default-hex");
    app.click(cx, "ok");
    cx.update(|cx| assert!(app.view.read(cx).prefs.open_defaults.is_empty()));
    app.frame(cx, |w, _| {
        assert!(w.find("settings-error").visible());
        assert!(w.find("reset-default").visible());
    });
    assert_eq!(fs::read_to_string(&config).unwrap(), "not a directory");
}

#[gpui_kit::test]
fn open_defaults_keyboard_menu_search_and_format_navigation(cx: &mut TestAppContext) {
    use crate::preferences::OpenMethod;
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config");
    let app = Session::new(cx, &config, None);
    #[cfg(not(target_os = "macos"))]
    {
        app.click(cx, "file-menu");
        app.frame(cx, |w, cx| {
            for _ in 0..4 {
                w.press("down", cx);
            }
            w.press("enter", cx);
        });
    }
    #[cfg(target_os = "macos")]
    app.act(cx, |s, w, cx| {
        s.menu_command(crate::workbench::macos::Command::Settings, w, cx)
    });
    app.click(cx, "settings-defaults");
    app.input(cx, "format-search", "源码与脚本");
    app.frame(cx, |w, cx| w.press("down", cx));
    app.click(cx, "default-hex");
    app.click(cx, "ok");
    let methods = Preferences::load(Some(config)).open_defaults;
    assert_eq!(methods.get("java"), Some(&OpenMethod::Hex), "{methods:?}");
}

#[gpui_kit::test]
fn open_defaults_missing_program_offers_replacement_without_losing_the_file(
    cx: &mut TestAppContext,
) {
    use crate::preferences::OpenMethod;
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config");
    let dir = tmp.path().join("work");
    fixture(&dir);
    let file = dir.join("base.txt");
    let content = fs::read(&file).unwrap();
    let mut prefs = Preferences::load(Some(config.clone()));
    prefs.open_defaults.insert(
        "txt".into(),
        OpenMethod::Custom {
            path: tmp
                .path()
                .join("missing.exe")
                .to_string_lossy()
                .into_owned(),
        },
    );
    prefs.save().unwrap();
    let app = Session::new(cx, &config, Some(&dir));
    app.act(cx, |s, w, cx| s.open_entry("base.txt".into(), w, cx));
    app.frame(cx, |w, _| assert!(w.find("open-failed").visible()));
    app.click(cx, ("open-choice", 0usize));
    app.click(cx, "remember-open");
    app.frame(cx, |w, _| assert!(w.find("file-editor").visible()));
    app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));
    assert_eq!(fs::read(file).unwrap(), content);
    assert_eq!(
        Preferences::load(Some(config)).open_defaults.get("txt"),
        Some(&OpenMethod::Editor)
    );
}

fn select_directory(
    app: &Session,
    cx: &mut TestAppContext,
    index: usize,
    control: bool,
    shift: bool,
) {
    app.frame(cx, |w, cx| {
        w.click_with_modifiers(
            ("directory-item", index),
            gpui_kit::Modifiers {
                control,
                shift,
                ..Default::default()
            },
            cx,
        )
    });
}

fn check_clipboard(app: &Session, cx: &mut TestAppContext, expected: &str) {
    app.frame(cx, |_, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some(expected)
        )
    });
}

#[gpui_kit::test]
fn explorer_keeps_last_file_visible_through_selection_search_cancel_and_reload(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{ScrollDelta, point};

    const N: usize = 256;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let wide = dir.join("wide");
    fs::create_dir(&wide).unwrap();
    fs::rename(dir.join("base.txt"), wide.join("sample-000.txt")).unwrap();
    for i in 1..N {
        fs::write(wide.join(format!("sample-{i:03}.txt")), format!("{i}\n")).unwrap();
    }
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-m", "wide folder"]);
    let snapshot = || {
        (
            git(&dir, &["rev-parse", "HEAD"]),
            git(&dir, &["ls-files", "--stage"]),
        )
    };
    let before = snapshot();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let first = ("directory-item", 0usize);
    let last = ("directory-item", N);
    app.click(cx, "show-files");
    app.click(cx, first);
    app.frame(cx, |w, cx| {
        assert!(w.try_find(last).is_none());
        w.scroll(first, ScrollDelta::Pixels(point(px(0.), px(-20000.))), cx);
    });
    let mut position = None;
    app.frame(cx, |w, _| position = Some(w.find(last).bounds()));
    let check_end = |cx: &mut TestAppContext, index| {
        app.frame(cx, |w, _| {
            assert!(w.try_find(first).is_none());
            assert_eq!(
                w.find(("directory-item", index)).bounds(),
                position.unwrap()
            );
        });
    };
    select_directory(&app, cx, N, true, false);
    check_end(cx, N);
    app.click(cx, "copy-directory-paths");
    check_clipboard(&app, cx, "wide/sample-255.txt");
    app.click(cx, "clear-directory-selection");
    app.click(cx, last);
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "wide/sample-255.txt")
    });

    search(&app, cx, "sample");
    app.frame(cx, |w, cx| {
        assert!(w.try_find(last).is_none());
        w.scroll(first, ScrollDelta::Pixels(point(px(0.), px(-20000.))), cx);
    });
    check_end(cx, N);
    search(&app, cx, "255");
    app.check(cx, |s, _| assert_eq!(s.directory.displayed().len(), 2));
    app.frame(cx, |w, cx| w.press("escape", cx));
    check_end(cx, N);
    app.input(cx, "directory-search", "sample");
    app.click(cx, "clear-directory");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    check_end(cx, N);
    app.click(cx, "show-branches");
    app.click(cx, "show-files");
    check_end(cx, N);
    app.click(cx, "reload-directory");
    check_end(cx, N);

    // Refresh during search, then return to the same file despite a new earlier row.
    search(&app, cx, "sample");
    app.frame(cx, |w, cx| {
        w.scroll(first, ScrollDelta::Pixels(point(px(0.), px(-20000.))), cx)
    });
    fs::write(wide.join("added.txt"), "added").unwrap();
    app.click(cx, "reload-directory");
    check_end(cx, N);
    app.click(cx, "clear-directory");
    check_end(cx, N + 1);
    assert_eq!(snapshot(), before);
    assert_eq!(
        fs::read_to_string(wide.join("sample-255.txt")).unwrap(),
        "255\n"
    );
}

#[gpui_kit::test]
fn explorer_keys_skip_placeholders_expand_parents_and_select_across_screens(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("keys");
    fixture(&dir);
    fs::create_dir(dir.join("empty")).unwrap();
    fs::create_dir_all(dir.join("src/inner")).unwrap();
    fs::write(dir.join("src/inner/base.txt"), "nested\n").unwrap();
    for i in 0..80 {
        fs::write(dir.join(format!("file-{i:02}.txt")), "file\n").unwrap();
    }
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let keys = |cx: &mut TestAppContext, sequence: &[&str]| {
        for key in sequence {
            app.frame(cx, |w, cx| w.press(key, cx));
        }
    };
    app.click(cx, "show-files");
    app.click(cx, ("directory-item", 0usize));
    // Down skips the empty placeholder. Two more Rights enter and expand inner.
    keys(cx, &["down", "right", "right", "right", "right"]);
    app.check(cx, |s, _| {
        assert_eq!(s.directory.displayed()[3].0, "src/inner/base.txt");
        assert!(s.tabs.current().is_none());
    });
    keys(cx, &["left", "left"]);
    app.check(cx, |s, _| {
        assert_eq!(s.directory.displayed()[3].0, "base.txt")
    });
    keys(cx, &["enter", "right", "enter"]);
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "src/inner/base.txt")
    });
    app.click(cx, ("directory-item", 0usize));
    keys(cx, &["end"]);
    let mut bottom = None;
    app.frame(cx, |w, _| {
        bottom = Some(w.find(("directory-item", 84usize)).bounds())
    });
    keys(cx, &["shift-up"]);
    app.frame(cx, |w, _| {
        assert!(w.try_find(("directory-item", 0usize)).is_none());
        assert!(w.find("copy-directory-paths").visible());
        assert_eq!(
            w.find(("directory-item", 84usize)).bounds(),
            bottom.unwrap()
        );
    });
    app.click(cx, "copy-directory-paths");
    check_clipboard(&app, cx, "file-78.txt\nfile-79.txt");
    app.click(cx, ("directory-item", 84usize));
    keys(cx, &["home", "right", "shift-end"]);
    app.click(cx, "copy-directory-paths");
    app.frame(cx, |_, cx| {
        let paths = cx.read_from_clipboard().unwrap().text().unwrap();
        assert_eq!(paths.lines().count(), 85);
        assert!(paths.starts_with("empty\nsrc\nsrc/inner\nsrc/inner/base.txt\nbase.txt\n"));
        assert!(paths.ends_with("file-79.txt"));
    });
    app.click(cx, ("directory-item", 85usize));
    app.input(cx, "file-editor", "draft");
    keys(cx, &["home", "enter", "end"]);
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "file-79.txt");
        assert_eq!(s.tabs.unsaved(), ["file-79.txt"]);
    });
    assert_eq!(
        fs::read_to_string(dir.join("file-79.txt")).unwrap(),
        "file\n"
    );
}

#[gpui_kit::test]
fn explorer_escape_stays_in_the_focused_search_or_tree_while_diff_find_is_open(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("focus");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "changed\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "show-files");
    app.act(cx, |s, w, cx| s.compare_file("base.txt".into(), w, cx));
    app.frame(cx, |w, cx| w.press("secondary-f", cx));
    app.input(cx, "diff-query", "changed");
    search(&app, cx, "base");
    app.frame(cx, |w, cx| {
        w.press("home", cx);
        w.press("enter", cx);
    });
    app.frame(cx, |w, cx| w.press("escape", cx));
    app.check(cx, |s, cx| {
        assert!(s.dir_filter.read(cx).value().is_empty());
        assert!(s.tabs.review().is_some());
    });
    search(&app, cx, "base");
    select_directory(&app, cx, 0, true, false);
    app.frame(cx, |w, cx| w.press("escape", cx));
    app.frame(cx, |w, cx| {
        assert!(w.try_find("copy-directory-paths").is_none());
        assert!(w.find("clear-directory").visible());
        w.press("escape", cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.try_find("clear-directory").is_none());
        assert!(w.find("diff-query").visible());
        w.click("diff-query", cx);
        w.press("escape", cx);
    });
    app.frame(cx, |w, _| assert!(w.try_find("diff-query").is_none()));
}

#[gpui_kit::test]
fn explorer_multiselect_copies_visible_paths_in_tree_order_without_opening_files(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().join("目录 测试");
    fixture(&dir);
    fs::create_dir(dir.join("empty")).unwrap();
    fs::create_dir(dir.join("src")).unwrap();
    fs::write(dir.join("src/窗口.rs"), "file").unwrap();
    fs::write(dir.join("more.txt"), "more").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "show-files");
    app.click(cx, ("directory-item", 0usize));
    app.click(cx, ("directory-item", 2usize));
    // The empty directory's placeholder is row 1 and cannot be copied.
    select_directory(&app, cx, 4, true, false);
    select_directory(&app, cx, 0, false, true);
    app.click(cx, "copy-directory-paths");
    check_clipboard(&app, cx, "empty\nsrc\nsrc/窗口.rs\nbase.txt");
    select_directory(&app, cx, 2, true, false);
    app.click(cx, "copy-directory-paths");
    check_clipboard(&app, cx, "empty\nsrc/窗口.rs\nbase.txt");
    select_directory(&app, cx, 5, true, true);
    app.click(cx, "copy-directory-paths");
    check_clipboard(&app, cx, "empty\nsrc\nsrc/窗口.rs\nbase.txt\nmore.txt");
    app.frame(cx, |w, cx| w.right_click(("directory-item", 3usize), cx));
    app.frame(cx, |w, cx| {
        assert!(w.find("popup-menu").visible());
        w.press("down", cx);
        w.press("down", cx);
        w.press("enter", cx);
    });
    let expected = ["empty", "src", "src/窗口.rs", "base.txt", "more.txt"]
        .map(|p| repowing_core::git::display_path(&dir.join(p)))
        .join("\n");
    check_clipboard(&app, cx, &expected);
    app.check(cx, |s, _| assert!(s.tabs.current().is_none()));
    app.click(cx, "clear-directory-selection");
    app.frame(cx, |w, _| {
        assert!(w.try_find("copy-directory-paths").is_none())
    });
    app.click(cx, ("directory-item", 3usize));
    select_directory(&app, cx, 5, false, true);
    app.click(cx, "copy-directory-paths");
    check_clipboard(&app, cx, "src/窗口.rs\nbase.txt\nmore.txt");
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "src/窗口.rs")
    });
    app.click(cx, ("directory-item", 4usize));
    app.frame(cx, |w, _| {
        assert!(w.try_find("copy-directory-paths").is_none())
    });
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.current().unwrap().path, "base.txt")
    });
}

#[gpui_kit::test]
fn explorer_clears_selection_on_collapse_search_reload_and_repository_change(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    let other = tmp.path().join("other");
    fixture(&dir);
    fixture(&other);
    fs::create_dir(dir.join("folder")).unwrap();
    fs::write(dir.join("folder/find.txt"), "file").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let cleared = |cx: &mut TestAppContext| {
        app.frame(cx, |w, _| {
            assert!(w.try_find("copy-directory-paths").is_none())
        });
    };
    app.click(cx, "show-files");
    app.click(cx, ("directory-item", 0usize));
    select_directory(&app, cx, 1, true, false);
    app.click(cx, "copy-directory-paths");
    check_clipboard(&app, cx, "folder/find.txt");
    app.click(cx, "collapse-directory");
    cleared(cx);
    select_directory(&app, cx, 0, true, false);
    search(&app, cx, "find");
    cleared(cx);
    select_directory(&app, cx, 1, true, false);
    app.click(cx, "clear-directory");
    cleared(cx);
    select_directory(&app, cx, 0, true, false);
    app.click(cx, "reload-directory");
    cleared(cx);
    select_directory(&app, cx, 1, true, false);
    app.act(cx, |s, w, cx| {
        s.switch(Some(other.to_string_lossy().into_owned()), w, cx)
    });
    app.click(cx, "show-files");
    cleared(cx);
    app.check(cx, |s, _| {
        assert_eq!(s.directory.displayed(), [("base.txt", "")])
    });
}

fn check_folder_menu(app: &Session, cx: &mut TestAppContext, row: &'static str, actions: &[&str]) {
    app.frame(cx, |w, cx| w.right_click(row, cx));
    app.frame(cx, |w, cx| {
        let menu = w.within("popup-menu");
        let items = menu.elements();
        let labels: Vec<_> = items.iter().filter_map(|item| item.label()).collect();
        let mut expected = actions.to_vec();
        expected.extend(["忽略和取消跟踪", "复制相对路径", "复制绝对路径"]);
        assert_eq!(labels, expected);
        assert!(
            menu.find_by_label("忽略和取消跟踪").bounds().bottom()
                < menu.find_by_label("复制相对路径").bounds().top()
        );
        w.press("escape", cx);
    });
}

#[gpui_kit::test]
fn repository_roots_fold_separately_and_only_act_on_their_own_group(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().join("项目 A");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let staged = "changes/1/.";
    let working = "changes/2/.";
    app.frame(cx, |w, _| {
        assert!(w.try_find(staged).is_none() && w.try_find(working).is_none());
    });
    fs::write(dir.join("base.txt"), "staged\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::create_dir_all(dir.join("src/ui")).unwrap();
    fs::write(dir.join("src/ui/one.txt"), "working\n").unwrap();
    app.refresh(cx);
    app.frame(cx, |w, _| {
        for (header, root, child) in [
            ("changes/1/", staged, ("file", 2usize)),
            ("changes/2/", working, ("file", 4usize)),
        ] {
            assert!(w.find(header).bounds().bottom() <= w.find(root).bounds().top());
            assert!(w.find(root).bounds().bottom() <= w.find(child).bounds().top());
            assert!(w.try_find(("toggle-stage", child.1)).is_none());
        }
        assert!(w.try_find(("stage-group", 1usize)).is_none());
        assert!(w.try_find(("stage-group", 2usize)).is_none());
        assert!(w.find("changes/2/src/ui").visible());
    });
    app.click(cx, working);
    app.frame(cx, |w, _| {
        assert!(w.find(("file", 2usize)).visible());
        assert!(w.try_find("changes/2/src/ui").is_none());
        assert!(w.try_find(("file", 4usize)).is_none());
    });
    app.click(cx, "changes/2/");
    app.frame(cx, |w, _| assert!(w.try_find(working).is_none()));
    app.click(cx, "changes/2/");
    app.frame(cx, |w, _| {
        assert!(w.find(working).visible());
        assert!(w.try_find("changes/2/src/ui").is_none());
    });
    check_folder_menu(&app, cx, working, &["暂存", "储藏", "撤消更改"]);
    app.change_menu(cx, working, "复制相对路径");
    check_clipboard(&app, cx, ".");
    app.change_menu(cx, working, "复制绝对路径");
    check_clipboard(&app, cx, &repowing_core::git::display_path(&dir));
    app.change_menu(cx, working, "忽略和取消跟踪");
    let (_, detail) = app.decision(cx).unwrap();
    assert!(detail.contains("src/ui/one.txt") && !detail.contains("base.txt"));
    app.answer(cx, "取消");
    app.change_menu(cx, working, "暂存");
    assert_eq!(
        git(&dir, &["diff", "--cached", "--name-only"]),
        "base.txt\nsrc/ui/one.txt\n"
    );
    app.frame(cx, |w, _| assert!(w.try_find(working).is_none()));
    app.click(cx, staged);
    app.change_menu(cx, staged, "取消暂存");
    assert!(git(&dir, &["diff", "--cached", "--name-only"]).is_empty());
    app.frame(cx, |w, _| assert!(w.try_find(staged).is_none()));
}

#[gpui_kit::test]
fn compact_change_folders_share_preferences_but_keep_commit_and_group_folds_separate(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("config");
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::create_dir_all(dir.join("src/app/ui")).unwrap();
    let path = "src/app/ui/窗口.rs";
    fs::write(dir.join(path), "head\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "source file"]);
    fs::write(dir.join(path), "working\n").unwrap();
    let app = Session::new(cx, &config, Some(&dir));
    app.frame(cx, |w, _| {
        assert!(w.find("changes/2/src/app/ui").visible());
        assert!(w.try_find("changes/2/src").is_none());
    });
    app.click(cx, "changes/2/src/app/ui");
    app.click(cx, ("commit", 0usize));
    app.frame(cx, |w, _| {
        assert!(w.find("committed/src/app/ui").visible());
        assert!(w.find(("committed", 0usize)).visible());
    });
    app.click(cx, "compact-changes");
    app.frame(cx, |w, _| {
        for id in ["committed/src", "committed/src/app", "committed/src/app/ui"] {
            assert!(w.find(id).visible());
        }
    });
    assert!(Preferences::load(Some(config.clone())).expand_change_folders);
    app.click(cx, ("committed", 0usize));
    app.check(cx, |s, _| {
        let review = s.tabs.review().unwrap();
        assert_eq!(review.data.path, path);
        assert!(!review.can_edit());
        assert!(review.data.content.contains("head"));
    });
    app.click(cx, "git-changes-tab");
    app.frame(cx, |w, _| {
        assert!(w.find("changes/2/src").visible());
        assert!(w.find("changes/2/src/app").visible());
        assert!(w.try_find(("file", 2usize)).is_none());
    });
    app.click(cx, "changes/2/src/app/ui");
    app.click(cx, "changes/2/src");
    app.click(cx, "compact-changes");
    assert!(!Preferences::load(Some(config)).expand_change_folders);
    app.frame(cx, |w, _| {
        assert!(w.find("changes/2/src").visible());
        assert!(w.try_find("changes/2/src/app/ui").is_none());
    });
    app.click(cx, "changes/2/src");
    app.frame(cx, |w, _| assert!(w.find("changes/2/src/app/ui").visible()));
}

fn change_file_action(app: &Session, cx: &mut TestAppContext, id: usize, action: &str) {
    app.frame(cx, |w, cx| w.right_click(("file", id), cx));
    app.frame(cx, |w, cx| {
        let mut menu = w.within("popup-menu");
        let file = menu.find_by_label("文件");
        menu.hover(file.path().last().unwrap().clone(), cx);
    });
    app.frame(cx, |w, cx| {
        let mut submenu = w.within(("popup-submenu", 1usize));
        let item = submenu.find_by_label(action);
        submenu.click(item.path().last().unwrap().clone(), cx);
    });
}

#[gpui_kit::test]
fn change_menu_groups_file_actions_and_opens_the_worktree_file(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "staged\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(dir.join("base.txt"), "working\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    for (id, stage) in [(1usize, "取消暂存"), (2, "暂存")] {
        app.frame(cx, |w, cx| w.right_click(("file", id), cx));
        app.frame(cx, |w, cx| {
            let entries = w.within("popup-menu").elements();
            let labels: Vec<_> = entries.iter().filter_map(|entry| entry.label()).collect();
            let mut expected = vec![stage, "储藏"];
            if id == 2 {
                expected.push("撤消更改");
            }
            let file_index = expected.len();
            expected.extend(["文件", "查看文件历史", "忽略和取消跟踪"]);
            assert_eq!(labels, expected);
            let menu = w.within("popup-menu");
            let file = menu.find_by_label("文件").bounds();
            assert!(
                menu.find_by_label(expected[file_index - 1])
                    .bounds()
                    .bottom()
                    < file.top()
            );
            assert!(file.bottom() < menu.find_by_label("查看文件历史").bounds().top());
            w.press("home", cx);
            for _ in 0..file_index {
                w.press("down", cx);
            }
            w.press("right", cx);
        });
        app.frame(cx, |w, cx| {
            let items = w.within(("popup-submenu", 1usize)).elements();
            let labels: Vec<_> = items.iter().filter_map(|entry| entry.label()).collect();
            assert_eq!(labels, ["打开", "打开方式", "复制相对路径", "复制绝对路径"]);
            w.press("escape", cx);
            w.press("escape", cx);
        });
    }
    app.click(cx, ("file", 1usize));
    app.check(cx, |s, _| {
        assert!(s.tabs.review().unwrap().data.content.contains("+staged"))
    });
    change_file_action(&app, cx, 1, "打开");
    app.check(cx, |s, cx| {
        let file = s.tabs.current().unwrap();
        assert_eq!(file.path, "base.txt");
        assert_eq!(file.text(cx).trim(), "working");
        assert!(s.tabs.review().is_none());
    });
    change_file_action(&app, cx, 2, "打开方式");
    app.frame(cx, |w, cx| {
        assert_eq!(w.find("open-file-path").label(), Some("base.txt"));
        w.press("escape", cx);
    });
    assert_eq!(git(&dir, &["show", ":base.txt"]), "staged\n");
}

#[gpui_kit::test]
fn change_menu_opens_the_same_file_history_as_the_directory(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    let path = "文件 [1].txt";
    git(&dir, &["mv", "base.txt", path]);
    git(&dir, &["commit", "-m", "rename"]);
    git(&dir, &["commit", "--allow-empty", "-m", "unrelated"]);
    fs::write(dir.join(path), "index\n").unwrap();
    git(&dir, &["add", path]);
    fs::write(dir.join(path), "worktree\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "show-files");
    app.change_menu(cx, ("directory-item", 0usize), "查看历史记录");
    let commits = |s: &Workbench| {
        s.history
            .commits
            .iter()
            .map(|c| c.hash.clone())
            .collect::<Vec<_>>()
    };
    let expected = cx.update(|cx| commits(app.view.read(cx)));
    assert_eq!(expected.len(), 2);
    for id in [1usize, 2] {
        app.click(cx, "leave-file-history");
        app.click(cx, ("file", id));
        app.change_menu(cx, ("file", id), "查看文件历史");
        app.check(cx, |s, _| {
            let file = s.query.file.as_ref().unwrap();
            assert_eq!(file.path, path);
            assert!(!file.directory);
            assert!(s.tabs.review().is_none());
            assert_eq!(commits(s), expected);
        });
    }
}

#[gpui_kit::test]
fn change_menu_copies_and_ignores_one_selection_without_touching_other_files(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap().join("有 空格");
    fixture(&dir);
    fs::write(dir.join(".gitignore"), "# existing\r\n/base.txt\r\n").unwrap();
    fs::write(dir.join("keep.txt"), "keep\n").unwrap();
    git(&dir, &["add", ".gitignore", "keep.txt"]);
    git(&dir, &["commit", "-m", "prepare"]);
    fs::write(dir.join("keep.txt"), "staged\n").unwrap();
    git(&dir, &["add", "keep.txt"]);
    fs::write(dir.join("base.txt"), "working\n").unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/测试 [1].txt"), "new\n").unwrap();
    fs::write(dir.join("z.txt"), "unselected\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.select_file(cx, 8, false);
    app.select_file(cx, 9, true);
    app.frame(cx, |w, cx| w.right_click(("file", 8usize), cx));
    app.frame(cx, |w, cx| {
        let items = w.within("popup-menu").elements();
        let labels: Vec<_> = items.iter().filter_map(|item| item.label()).collect();
        assert_eq!(
            labels,
            ["暂存", "储藏", "撤消更改", "文件", "忽略和取消跟踪"]
        );
        w.press("end", cx);
        w.press("up", cx);
        w.press("right", cx);
    });
    app.frame(cx, |w, cx| {
        let items = w.within(("popup-submenu", 1usize)).elements();
        let labels: Vec<_> = items.iter().filter_map(|entry| entry.label()).collect();
        assert_eq!(labels, ["复制相对路径", "复制绝对路径"]);
        w.press("enter", cx);
    });
    check_clipboard(&app, cx, "base.txt\nsrc/测试 [1].txt");
    change_file_action(&app, cx, 9, "复制绝对路径");
    let paths = ["base.txt", "src/测试 [1].txt"]
        .map(|file| repowing_core::git::display_path(&dir.join(file)));
    check_clipboard(&app, cx, &paths.join("\n"));
    change_file_action(&app, cx, 10, "复制相对路径");
    check_clipboard(&app, cx, "z.txt");
    app.change_menu(cx, ("file", 9usize), "忽略和取消跟踪");
    app.answer(cx, "取消");
    assert_eq!(git(&dir, &["ls-files", "base.txt"]), "base.txt\n");
    assert_eq!(
        fs::read_to_string(dir.join(".gitignore")).unwrap(),
        "# existing\r\n/base.txt\r\n"
    );
    app.change_menu(cx, ("file", 8usize), "忽略和取消跟踪");
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        let files = &s.repo.as_ref().unwrap().files;
        assert!(files.iter().any(|f| f.path == ".gitignore" && f.unstaged));
        assert!(
            files
                .iter()
                .any(|f| f.path == "base.txt" && f.index_status == "D")
        );
        assert!(!files.iter().any(|f| f.path == "src/测试 [1].txt"));
        assert!(files.iter().any(|f| f.path == "z.txt" && f.untracked));
    });
    assert_eq!(
        fs::read_to_string(dir.join(".gitignore")).unwrap(),
        "# existing\r\n/base.txt\r\n/src/测试\\ \\[1\\].txt\r\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap(),
        "working\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("src/测试 [1].txt")).unwrap(),
        "new\n"
    );
    assert_eq!(git(&dir, &["show", ":keep.txt"]), "staged\n");
    assert_eq!(git(&dir, &["ls-files", "base.txt"]), "");
}

#[gpui_kit::test]
fn change_menu_ignores_the_folded_directory_including_unchanged_children(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::create_dir_all(dir.join("src/a/b")).unwrap();
    for path in ["src/a/b/file.txt", "src/a/b/unchanged.txt", "src/a/b-other"] {
        fs::write(dir.join(path), "start\n").unwrap();
    }
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "tracked"]);
    fs::write(dir.join("src/a/b/file.txt"), "staged\n").unwrap();
    git(&dir, &["add", "src/a/b/file.txt"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let folder = "changes/1/src/a/b";
    app.click(cx, folder);
    check_folder_menu(&app, cx, folder, &["取消暂存", "储藏"]);
    app.change_menu(cx, folder, "复制相对路径");
    check_clipboard(&app, cx, "src/a/b");
    app.change_menu(cx, folder, "忽略和取消跟踪");
    app.answer(cx, "确定");
    app.check(cx, |s, _| assert!(s.file_selection.is_none()));
    assert_eq!(
        fs::read_to_string(dir.join(".gitignore")).unwrap(),
        "/src/a/b/\n"
    );
    assert_eq!(git(&dir, &["ls-files", "src"]), "src/a/b-other\n");
    assert_eq!(
        fs::read_to_string(dir.join("src/a/b/file.txt")).unwrap(),
        "staged\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("src/a/b/unchanged.txt")).unwrap(),
        "start\n"
    );
}

#[gpui_kit::test]
fn change_menu_ignoring_an_untracked_file_only_updates_the_root_rules(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::create_dir(dir.join("logs")).unwrap();
    fs::write(dir.join("logs/today.log"), "keep\n").unwrap();
    let before = git(&dir, &["write-tree"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.frame(cx, |w, cx| w.right_click(("file", 2usize), cx));
    app.frame(cx, |w, cx| {
        let menu = w.within("popup-menu");
        assert_eq!(menu.find_by_label("查看文件历史").disabled(), Some(true));
        w.press("escape", cx);
    });
    app.change_menu(cx, ("file", 2usize), "忽略和取消跟踪");
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        let files = &s.repo.as_ref().unwrap().files;
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, ".gitignore");
        assert!(files[0].untracked);
    });
    assert_eq!(
        fs::read_to_string(dir.join(".gitignore")).unwrap(),
        "/logs/today.log\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("logs/today.log")).unwrap(),
        "keep\n"
    );
    assert_eq!(git(&dir, &["write-tree"]), before);
}

#[gpui_kit::test]
fn change_menu_rechecks_the_whole_ignore_selection_before_writing(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "working\n").unwrap();
    fs::write(dir.join("z.txt"), "new\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.select_file(cx, 4, false);
    app.select_file(cx, 5, false);
    app.change_menu(cx, ("file", 4usize), "忽略和取消跟踪");
    git(&dir, &["add", "z.txt"]);
    app.answer(cx, "确定");
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed && s.status.contains("已变化"), "{}", s.status);
    });
    assert!(!dir.join(".gitignore").exists());
    assert_eq!(git(&dir, &["ls-files"]), "base.txt\nz.txt\n");
    assert_eq!(git(&dir, &["show", ":z.txt"]), "new\n");
}

#[gpui_kit::test]
fn compact_change_menu_stages_all_folded_descendants_and_excludes_sibling_prefixes(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    for path in ["a/b/c/1", "a/b/c/2", "a-b/c/3", "z"] {
        fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        fs::write(dir.join(path), "new\n").unwrap();
    }
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "changes/2/a/b/c");
    app.select_file(cx, 8, false);
    app.select_file(cx, 9, true);
    app.check(cx, |s, _| {
        assert_eq!(s.file_selection.as_ref().unwrap().1.rows.len(), 2)
    });
    app.change_menu(cx, "changes/2/a/b/c", "暂存");
    assert_eq!(
        git(&dir, &["diff", "--cached", "--name-only"]),
        "a/b/c/1\na/b/c/2\n"
    );
    assert_eq!(git(&dir, &["ls-files", "--others"]), "a-b/c/3\nz\n");
    app.frame(cx, |w, _| {
        assert!(w.find("changes/1/a/b/c").visible());
        assert!(w.find(("file", 4usize)).visible());
    });
}

#[gpui_kit::test]
fn large_file_batch_cancel_and_retry_preserves_existing_index_and_worktree(
    cx: &mut TestAppContext,
) {
    cx.dispatcher.allow_parking();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "already staged\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    let before = git(&dir, &["write-tree"]);
    let size = 64 * 1024 * 1024;
    fs::File::create(dir.join("large.dat"))
        .unwrap()
        .set_len(size)
        .unwrap();
    fs::write(dir.join("small.txt"), "new file\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.frame(cx, |w, cx| w.right_click("changes/2/.", cx));
    app.frame(cx, |w, cx| {
        let mut menu = w.within("popup-menu");
        let item = menu.find_by_label("暂存");
        menu.click(item.path().last().unwrap().clone(), cx);
        w.render_frame(cx);
        w.click("cancel-task", cx);
    });
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed && s.output.contains("取消"), "{}", s.output);
        assert!(s.busy.is_none() && s.task_id.is_none());
    });
    assert_eq!(git(&dir, &["write-tree"]), before);
    assert!(!dir.join(".git/index.lock").exists());
    assert_eq!(fs::metadata(dir.join("large.dat")).unwrap().len(), size);
    assert_eq!(
        fs::read_to_string(dir.join("small.txt")).unwrap(),
        "new file\n"
    );
    app.change_menu(cx, "changes/2/.", "暂存");
    app.check(cx, |s, _| {
        assert!(s.task_id.is_none() && s.busy.is_none());
        assert!(
            s.repo
                .as_ref()
                .unwrap()
                .files
                .iter()
                .all(|f| f.staged && !f.unstaged)
        );
    });
    assert_eq!(
        git(&dir, &["cat-file", "-s", ":large.dat"]).trim(),
        size.to_string()
    );
    assert_eq!(git(&dir, &["show", ":small.txt"]), "new file\n");
    assert_eq!(git(&dir, &["show", ":base.txt"]), "already staged\n");
}

#[gpui_kit::test]
fn change_keys_select_the_whole_group_but_extend_only_visible_files(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "in index\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    let index = git(&dir, &["write-tree"]);
    fs::create_dir(dir.join("hidden")).unwrap();
    for path in ["a", "hidden/b", "hidden/c", "z"] {
        fs::write(dir.join(path), "work\n").unwrap();
    }
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "secondary-a"
    };
    let press = |cx: &mut TestAppContext, key: &str| app.frame(cx, |w, cx| w.press(key, cx));
    let count = |cx: &mut TestAppContext, n| {
        app.check(cx, |s, _| {
            assert_eq!(
                s.file_selection
                    .as_ref()
                    .map_or(0, |(_, set)| set.rows.len()),
                n
            );
        })
    };
    app.click(cx, "changes/2/hidden");
    app.click(cx, ("file", 10usize));
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().data.path, "a")
    });
    press(cx, "shift-down");
    count(cx, 2);
    press(cx, "shift-home");
    count(cx, 1);
    press(cx, "up");
    press(cx, all);
    count(cx, 1);
    press(cx, "enter");
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().data.path, "base.txt")
    });
    press(cx, "down");
    press(cx, all);
    count(cx, 4);
    app.select_file(cx, 11, false);
    count(cx, 3);
    press(cx, "escape");
    count(cx, 0);
    assert_eq!(git(&dir, &["write-tree"]), index);
    press(cx, "end");
    press(cx, "enter");
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().data.path, "z")
    });
    app.input(cx, "message", "只选文本");
    press(cx, all);
    count(cx, 1);
    app.check(cx, |s, cx| {
        assert_eq!(
            s.editor(s.repo.as_ref().unwrap())
                .read(cx)
                .selected_value()
                .as_str(),
            "只选文本"
        );
    });
    app.select_file(cx, 10, false);
    press(cx, all);
    app.change_menu(cx, ("file", 10usize), "暂存");
    count(cx, 0);
    assert_eq!(
        git(&dir, &["diff", "--cached", "--name-only"]),
        "a\nbase.txt\nhidden/b\nhidden/c\nz\n"
    );
}

#[gpui_kit::test]
fn change_keys_reveal_virtual_rows_before_opening_a_diff(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    const N: usize = 128;
    for i in 0..N {
        fs::write(dir.join(format!("row-{i:03}")), format!("line {i}\n")).unwrap();
    }
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| w.focus(&s.change_focus, cx));
    app.frame(cx, |w, cx| w.press("home", cx));
    app.frame(cx, |w, cx| w.press("shift-end", cx));
    app.check(cx, |s, _| {
        assert_eq!(s.file_selection.as_ref().unwrap().1.rows.len(), N);
        assert!(s.tabs.review().is_none());
    });
    app.frame(cx, |w, cx| {
        assert!(w.find(("file", 3 * N - 1)).visible());
        assert!(w.try_find(("file", 2 * N)).is_none());
        w.press("enter", cx);
    });
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().data.path, "row-127")
    });
    app.frame(cx, |w, cx| w.press("home", cx));
    app.frame(cx, |w, _| assert!(w.find(("file", 2 * N)).visible()));
    assert!(git(&dir, &["diff", "--cached", "--name-only"]).is_empty());
}

#[gpui_kit::test]
fn virtual_changes_select_across_pages_and_rebuild_after_staging(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, point};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    const N: usize = 128;
    for i in 0..N {
        let path = dir.join(format!("src/ui/panel-{i:03}.txt"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("panel {i}\n")).unwrap();
    }
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let first = 2 * N;
    let last = first + N - 1;
    app.frame(cx, |w, _| {
        assert!(w.find(("file", first)).visible());
        assert!(w.try_find(("file", last)).is_none());
        assert!(w.find(("file", first)).bounds().right() > w.viewport_size().width - px(24.));
    });
    app.select_file(cx, first, false);
    app.frame(cx, |w, cx| {
        w.scroll(
            ("file", first),
            ScrollDelta::Pixels(point(px(0.), px(-5000.))),
            cx,
        )
    });
    app.select_file(cx, last, false);
    app.frame(cx, |w, _| {
        assert!(w.try_find(("file", first)).is_none());
        assert!(w.try_find("stage-selected").is_none());
    });
    app.change_menu(cx, ("file", last), "暂存");
    assert_eq!(
        git(&dir, &["diff", "--cached", "--name-only"]),
        "src/ui/panel-000.txt\nsrc/ui/panel-127.txt\n"
    );
    app.check(cx, |s, _| assert!(s.file_selection.is_none()));
    let tail = last - 2;
    app.frame(cx, |w, cx| {
        // The staged group adds a heading and folder above the old viewport.
        w.scroll(
            ("file", tail - 5),
            ScrollDelta::Pixels(point(px(0.), px(-5000.))),
            cx,
        );
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find(("file", last)).is_none());
        assert!(w.find(("file", tail)).visible());
    });
    let position = cx
        .update_window(app.handle.into(), |_, w, _| w.find(("file", tail)).bounds())
        .unwrap();
    app.click(cx, ("file", tail));
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().data.path, "src/ui/panel-126.txt");
    });
    app.frame(cx, |w, cx| {
        assert_eq!(w.find(("file", tail)).bounds(), position);
        w.scroll(
            ("file", tail),
            ScrollDelta::Pixels(point(px(0.), px(5000.))),
            cx,
        )
    });
    app.select_file(cx, first, true);
    app.check(cx, |s, _| {
        assert_eq!(s.file_selection.as_ref().unwrap().1.rows.len(), N - 2);
    });
    app.change_menu(cx, ("file", first), "暂存");
    assert_eq!(
        git(&dir, &["diff", "--cached", "--name-only"])
            .lines()
            .count(),
        N
    );
    app.frame(cx, |w, _| {
        assert!(w.find(("file", N)).visible());
        assert!(w.try_find(("file", first)).is_none());
    });
}

#[gpui_kit::test]
fn virtual_commit_tree_opens_last_file_and_switches_to_a_smaller_commit(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, point};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    fs::create_dir_all(dir.join("dir/ui")).unwrap();
    // Git sorts "dir-sibling" before "dir/". The tree compares path components.
    fs::write(dir.join("dir-sibling"), "last in tree\n").unwrap();
    for i in 0..128 {
        fs::write(dir.join(format!("dir/ui/{i:03}")), format!("{i}\n")).unwrap();
    }
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "many"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    app.frame(cx, |w, cx| {
        assert!(w.try_find(("committed", 128usize)).is_none());
        w.scroll(
            ("committed", 0usize),
            ScrollDelta::Pixels(point(px(0.), px(-5000.))),
            cx,
        );
    });
    app.click(cx, "git-changes-tab");
    app.click(cx, "detail-tab");
    app.click(cx, ("committed", 128usize));
    app.check(cx, |s, _| {
        let diff = &s.tabs.review().unwrap().data;
        assert_eq!(diff.path, "dir-sibling");
        assert!(diff.content.contains("last in tree"));
    });
    app.click(cx, "close-detail");
    app.click(cx, ("close-tab", 0usize));
    app.click(cx, ("commit", 1usize));
    app.click(cx, ("committed", 0usize));
    app.check(cx, |s, _| {
        assert_eq!(s.tabs.review().unwrap().data.path, "base.txt")
    });
}
