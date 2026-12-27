mod animation;
#[cfg(windows)]
mod boundaries;
mod commit_scope;
mod commit_search;
mod file_history;
mod files;
mod line_history;
#[cfg(target_os = "macos")]
mod macos;
mod merge;
mod navigation;
mod quick_open;
mod reflog;
mod review;
mod scrollbars;
#[cfg(windows)]
mod settings;
mod shortcuts;
mod styles;
#[cfg(windows)]
mod terminal;
mod whitespace;

use super::{Preferences, Workbench};
use gpui_kit::{AppContext, TestAppContext, base::Root, px, size, test::TestWindowExt};
use std::{fs, path::Path, process::Command};

fn git(path: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(path)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

#[gpui_kit::test]
fn review_stage_and_commit_in_an_isolated_repository(cx: &mut TestAppContext) {
    // Git streams progress from real pipe-reader threads into the GPUI executor.
    cx.dispatcher.allow_parking();
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("仓库 with spaces");
    fs::create_dir(&dir).unwrap();
    git(&dir, &["init", "-b", "main"]);
    git(&dir, &["config", "user.name", "repowing"]);
    git(&dir, &["config", "user.email", "test@example.invalid"]);
    git(&dir, &["config", "commit.gpgsign", "false"]);
    let file = dir.join("sample.txt");
    fs::write(&file, "old\nkeep\na\n").unwrap();
    git(&dir, &["add", "sample.txt"]);
    git(&dir, &["commit", "-m", "initial"]);
    git(&dir, &["branch", "snapshot"]);
    fs::write(&file, "new\nkeep\nb\n").unwrap();

    cx.update(gpui_kit::init);
    let mut entity = None;
    let prefs = Preferences::load(Some(temp.path().join("config")));
    let handle = cx.open_window(size(px(1280.), px(800.)), |w, cx| {
        let view =
            cx.new(|cx| Workbench::new(Some(dir.to_string_lossy().into_owned()), prefs, w, cx));
        entity = Some(view.clone());
        Root::new(view, w, cx)
    });
    let view = entity.unwrap();
    let app = Session {
        view: view.clone(),
        handle,
    };
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let state = view.read(cx);
        assert!(!state.failed, "{}", state.output);
        assert_eq!(state.history.commits.len(), 1);
        assert_eq!(state.repo.as_ref().unwrap().files.len(), 1);
        assert!(w.find("commit").visible());
        assert!(w.find(("commit", 0usize)).bounds().size.width > px(350.));
        w.click(("file", 2usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert!(view.read(cx).tabs.review().is_some());
        w.click("mode", cx);
        assert!(view.read(cx).prefs.unified);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        hover_editor_line(&view, w, cx, 0);
        w.click("hunk", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(git(&dir, &["show", ":sample.txt"]), "new\nkeep\na\n");
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let state = view.read(cx);
        assert!(!state.failed, "{}", state.output);
        let input = state.drafts.values().next().unwrap().clone();
        input.update(cx, |input, cx| input.set_value("只提交第一处", w, cx));
        w.click("commit", cx);
    })
    .unwrap();
    cx.run_until_parked();
    app.answer(cx, "取消");
    cx.run_until_parked();
    assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]).trim(), "1");
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(
            view.read(cx)
                .drafts
                .values()
                .next()
                .unwrap()
                .read(cx)
                .value()
                .as_str(),
            "只提交第一处"
        );
        w.click("commit", cx);
    })
    .unwrap();
    cx.run_until_parked();
    app.answer(cx, "确定");
    cx.run_until_parked();
    assert_eq!(git(&dir, &["show", "HEAD:sample.txt"]), "new\nkeep\na\n");
    assert_eq!(fs::read_to_string(file).unwrap(), "new\nkeep\nb\n");
    cx.update_window(handle.into(), |_, w, cx| {
        w.render_frame(cx);
        let state = view.read(cx);
        assert!(!state.failed, "{}", state.output);
        assert_eq!(state.history.commits[0].subject, "只提交第一处");
        w.click(("commit", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).selected.as_ref().unwrap().files[0].path,
            "sample.txt"
        )
    });
    let (index, _) = app.branch(cx, "snapshot");
    app.click(cx, ("branch", index));
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.history.commits.len(), 1);
        assert_eq!(state.history.commits[0].subject, "initial");
        assert!(state.selected.is_none());
    });
    assert_eq!(git(&dir, &["branch", "--show-current"]).trim(), "main");
    app.frame(cx, |w, cx| {
        assert!(w.try_find("checkout").is_none());
        assert!(w.find("search").visible());
        w.double_click(("branch", index), cx);
    });
    app.answer(cx, "取消");
    cx.run_until_parked();
    assert_eq!(git(&dir, &["branch", "--show-current"]).trim(), "main");
    assert_eq!(git(&dir, &["status", "--porcelain"]).trim(), "M sample.txt");
    app.frame(cx, |w, cx| w.double_click(("branch", index), cx));
    app.answer(cx, "储藏更改");
    cx.run_until_parked();
    assert_eq!(git(&dir, &["branch", "--show-current"]).trim(), "snapshot");
    assert!(git(&dir, &["status", "--porcelain"]).is_empty());
    assert_eq!(
        git(&dir, &["show", "stash@{0}:sample.txt"]),
        "new\nkeep\nb\n"
    );
    cx.update(|cx| assert_eq!(view.read(cx).repo.as_ref().unwrap().branch, "snapshot"));
}

use gpui_kit::{App, Context, ElementId, Entity, Window, WindowHandle};

#[gpui_kit::test]
fn output_can_copy_selected_lines_and_all_logs(cx: &mut TestAppContext) {
    use gpui_kit::{base::TextSelection, point};

    let tmp = tempfile::tempdir().unwrap();
    git(tmp.path(), &["init", "-b", "main"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(tmp.path()));
    let logs = "推送失败\nfatal: Authentication failed\n第三行";
    app.act(cx, |s, _, cx| {
        s.output = format!("{logs}\n");
        cx.notify();
    });
    app.frame(cx, |w, cx| {
        let origin = app.view.read(cx).output_scroll.bounds().origin;
        w.drag(
            origin + point(px(12.), px(6.)),
            origin + point(px(310.), px(25.)),
            cx,
        );
        w.press("secondary-c", cx);
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some("推送失败\nfatal: Authentication failed")
        );
    });
    app.click(cx, "copy-logs");
    app.frame(cx, |_, cx| {
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().as_deref(),
            Some(logs)
        );
    });
    app.click(cx, "clear");
    app.frame(cx, |w, cx| {
        assert!(!TextSelection::has_selection(w, cx));
        assert_eq!(w.find("copy-logs").disabled(), Some(true));
    });
}

#[gpui_kit::test]
fn output_follows_new_logs_until_scrolled_up_and_can_resume(cx: &mut TestAppContext) {
    use gpui_kit::{ScrollDelta, point};

    let tmp = tempfile::tempdir().unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), None);
    let scroll = cx.update(|cx| app.view.read(cx).output_scroll.clone());
    let append = |cx: &mut TestAppContext| {
        app.act(cx, |s, _, cx| {
            s.log(&"暂存大文件 · 素材\n".repeat(24));
            cx.notify();
        });
        app.frame(cx, |_, _| {});
    };
    append(cx);
    assert!(scroll.max_offset().y > px(150.));
    assert_eq!(scroll.offset().y, -scroll.max_offset().y);
    let previous = scroll.offset().y;
    append(cx);
    assert!(scroll.offset().y < previous);
    assert_eq!(scroll.offset().y, -scroll.max_offset().y);

    app.frame(cx, |w, cx| {
        w.scroll("logs", ScrollDelta::Pixels(point(px(0.), px(140.))), cx)
    });
    let reading = scroll.offset().y;
    assert!(reading > -scroll.max_offset().y);
    append(cx);
    assert_eq!(scroll.offset().y, reading);
    app.click(cx, "logs-bottom");
    app.frame(cx, |_, _| {});
    assert_eq!(scroll.offset().y, -scroll.max_offset().y);

    app.frame(cx, |w, cx| {
        let area = scroll.bounds();
        let x = area.right() - px(8.);
        w.drag(point(x, area.bottom() - px(12.)), point(x, area.top()), cx);
    });
    assert_eq!(scroll.offset().y, px(0.));
    append(cx);
    assert_eq!(scroll.offset().y, px(0.));
    app.click(cx, "logs-bottom");
    app.click(cx, "bottom");
    append(cx);
    app.click(cx, "bottom");
    app.frame(cx, |_, _| {});
    assert_eq!(scroll.offset().y, -scroll.max_offset().y);

    app.click(cx, "clear");
    app.check(cx, |s, _| assert!(s.output.is_empty()));
    append(cx);
    assert_eq!(scroll.offset().y, -scroll.max_offset().y);
}

fn hover_editor_line(view: &Entity<Workbench>, w: &mut Window, cx: &mut App, line: usize) {
    let e = view.read(cx).tabs.current().unwrap().editor(cx);
    hover_at(w, cx, e.row_bounds(line).unwrap().center());
}

fn hover_at(w: &mut Window, cx: &mut App, position: gpui_kit::Point<gpui_kit::Pixels>) {
    use gpui_kit::{InputEvent as _, MouseMoveEvent};
    w.dispatch_event(
        MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Default::default(),
        }
        .to_platform_input(),
        cx,
    );
    w.render_frame(cx);
}

struct Session {
    view: Entity<Workbench>,
    handle: WindowHandle<Root>,
}

impl Session {
    fn new(cx: &mut TestAppContext, config: &Path, path: Option<&Path>) -> Self {
        cx.dispatcher.allow_parking();
        cx.update(gpui_kit::init);
        let mut entity = None;
        let prefs = Preferences::load(Some(config.to_path_buf()));
        let handle = cx.open_window(size(px(1280.), px(800.)), |w, cx| {
            let view = cx.new(|cx| {
                Workbench::new(path.map(|p| p.to_string_lossy().into_owned()), prefs, w, cx)
            });
            entity = Some(view.clone());
            Root::new(view, w, cx)
        });
        cx.run_until_parked();
        Self {
            view: entity.unwrap(),
            handle,
        }
    }

    fn frame(&self, cx: &mut TestAppContext, f: impl FnOnce(&mut Window, &mut App)) {
        cx.update_window(self.handle.into(), |_, w, cx| {
            w.render_frame(cx);
            f(w, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }

    fn click(&self, cx: &mut TestAppContext, id: impl Into<ElementId>) {
        self.frame(cx, |w, cx| w.click(id, cx));
    }

    fn refresh(&self, cx: &mut TestAppContext) {
        self.frame(cx, |w, cx| w.press("secondary-r", cx));
    }

    fn act(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut Workbench, &mut Window, &mut Context<Workbench>),
    ) {
        self.frame(cx, |w, cx| self.view.update(cx, |s, cx| f(s, w, cx)));
    }

    fn check(&self, cx: &mut TestAppContext, f: impl FnOnce(&Workbench, &App)) {
        cx.update(|cx| {
            let s = self.view.read(cx);
            assert!(!s.failed, "{}", s.output);
            f(s, cx);
        });
    }

    fn decision(&self, cx: &mut TestAppContext) -> Option<(String, String)> {
        let mut result = None;
        self.frame(cx, |w, _| {
            if let Some(title) = w.try_find("decision") {
                result = Some((
                    title.label().unwrap().to_owned(),
                    w.find("decision-detail").label().unwrap().to_owned(),
                ));
            }
        });
        result
    }

    fn answer(&self, cx: &mut TestAppContext, choice: &str) {
        self.frame(cx, |w, cx| {
            assert!(w.find("decision").visible());
            let mut dialog = w.within("surface");
            let action = dialog.find_by_label(choice);
            dialog.click(action.path().last().unwrap().clone(), cx);
        });
    }
}

#[gpui_kit::test]
fn initialize_switch_keep_drafts_and_guard_exit(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let first = tmp.path().join("项目 A");
    let second = tmp.path().join("项目 B");
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    git(&second, &["init", "-b", "main"]);
    let app = Session::new(cx, &tmp.path().join("config"), None);
    #[cfg(not(target_os = "macos"))]
    {
        app.click(cx, "file-menu");
        app.frame(cx, |w, cx| {
            assert!(w.find("popup-menu").visible());
            w.press("escape", cx);
        });
    }
    #[cfg(target_os = "macos")]
    app.frame(cx, |w, _| assert!(w.try_find("file-menu").is_none()));
    app.click(cx, "initialize");
    app.click(cx, "browse");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![first.clone()]));
    cx.run_until_parked();
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        assert!(first.join(".git").is_dir(), "{}", s.output);
        assert!(s.repo.as_ref().is_some_and(|r| !r.has_head));
    });
    app.click(cx, "left");
    app.act(cx, |s, w, cx| {
        assert!(s.layout.hide_left);
        s.drafts[&s.repo.as_ref().unwrap().path].update(cx, |d, cx| d.set_value("待编辑", w, cx));
        s.choose(w, cx);
        assert!(!s.can_close(w, cx));
        s.switch(None, w, cx);
        assert!(s.repo.is_some());
    });
    cx.simulate_path_prompt_response(|_| Some(vec![second.clone()]));
    cx.run_until_parked();
    app.answer(cx, "取消");
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().name, "项目 A")
    });
    app.act(cx, |s, w, cx| {
        s.switch(Some(second.to_string_lossy().into_owned()), w, cx)
    });
    app.answer(cx, "确定");
    app.check(cx, |s, cx| {
        assert!(!s.layout.hide_left);
        assert_eq!(s.repo.as_ref().unwrap().name, "项目 B");
        assert!(
            s.drafts[&s.repo.as_ref().unwrap().path]
                .read(cx)
                .value()
                .is_empty()
        );
    });
    app.act(cx, |s, w, cx| assert!(!s.can_close(w, cx)));
    app.answer(cx, "取消");
    app.act(cx, |s, w, cx| s.switch(None, w, cx));
    app.click(cx, ("pin", 1usize));
    app.click(cx, ("forget", 1usize));
    app.click(cx, ("recent", 0usize));
    app.check(cx, |s, cx| {
        assert!(s.layout.hide_left);
        assert_eq!(s.prefs.recent.len(), 1);
        let path = &s.repo.as_ref().unwrap().path;
        assert!(s.prefs.pinned.contains(path));
        assert_eq!(s.drafts[path].read(cx).value().as_str(), "待编辑");
        assert!(second.join(".git").is_dir());
    });
}

fn fixture(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-b", "main"]);
    identity(dir);
    fs::write(dir.join("base.txt"), "start\n").unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-m", "start"]);
}
fn identity(dir: &Path) {
    git(dir, &["config", "user.name", "repowing"]);
    git(dir, &["config", "user.email", "test@example.invalid"]);
    git(dir, &["config", "commit.gpgsign", "false"]);
}

#[gpui_kit::test]
fn clone_stage_all_cancel_retry_push_fetch_and_pull(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let peer = tmp.path().join("peer");
    fixture(&peer);
    let bare = tmp.path().join("origin.git");
    let mirror = tmp.path().join("other.git");
    for remote in [&bare, &mirror] {
        git(
            tmp.path(),
            &["init", "--bare", "-b", "main", remote.to_str().unwrap()],
        );
    }
    git(&peer, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git(&peer, &["push", "-u", "origin", "main"]);
    let dir = tmp.path().join("克隆 副本");
    let app = Session::new(cx, &tmp.path().join("config"), None);
    app.click(cx, "clone");
    for (id, path) in [("clone-url", &bare), ("destination", &dir)] {
        app.frame(cx, |w, cx| {
            w.click(id, cx);
            w.input(path.to_str().unwrap(), cx);
        });
    }
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        assert_eq!(s.history.commits.len(), 1, "{}", s.output)
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find("push-target").is_none());
        assert!(w.find("left").visible());
    });
    app.click(cx, "push");
    assert!(app.decision(cx).unwrap().1.contains("origin/main"));
    app.answer(cx, "取消");
    identity(&dir);
    git(&dir, &["remote", "add", "other", mirror.to_str().unwrap()]);
    fs::write(dir.join("new.txt"), "new\n").unwrap();
    app.refresh(cx);
    app.change_menu(cx, ("file", 2usize), "暂存");
    assert_eq!(
        git(&dir, &["diff", "--cached", "--name-only"]).trim(),
        "new.txt"
    );
    app.change_menu(cx, ("file", 1usize), "取消暂存");
    assert!(git(&dir, &["diff", "--cached", "--name-only"]).is_empty());
    app.act(cx, |s, w, cx| {
        s.drafts[&s.repo.as_ref().unwrap().path].update(cx, |d, cx| d.set_value("提交全部", w, cx));
        cx.notify();
    });
    app.click(cx, "staged-only");
    app.frame(cx, |w, _| {
        assert_eq!(w.find("staged-only").checked(), Some(true));
        assert_eq!(w.find("commit").disabled(), Some(true));
    });
    app.click(cx, "commit");
    assert!(app.decision(cx).is_none());
    app.click(cx, "staged-only");
    app.click(cx, "commit");
    app.answer(cx, "确定");
    assert_eq!(git(&dir, &["show", "HEAD:new.txt"]), "new\n");
    app.frame(cx, |w, cx| {
        w.click("fetch", cx);
        w.render_frame(cx);
        w.click("cancel-task", cx);
    });
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed && s.output.contains("取消"), "{}", s.output);
        assert!(s.busy.is_none() && s.task_id.is_none());
    });
    app.click(cx, "fetch");
    app.frame(cx, |w, _| {
        assert!(w.try_find("refresh").is_none());
        let target = w.find("push-target").bounds();
        let panels = w.find("left").bounds();
        assert!(target.left() > w.find("push").bounds().right());
        assert!((px(0.)..px(12.)).contains(&(panels.left() - target.right())));
    });
    app.click(cx, "push-target");
    app.frame(cx, |w, cx| {
        assert!(w.find("popup-menu").visible());
        w.press("down", cx);
        w.press("down", cx);
        w.press("enter", cx);
    });
    app.check(cx, |s, _| {
        assert_eq!(s.push_remote(s.repo.as_ref().unwrap()), Some("other"))
    });
    app.click(cx, "push");
    app.answer(cx, "确定");
    assert_eq!(
        git(&mirror, &["rev-parse", "HEAD"]),
        git(&dir, &["rev-parse", "HEAD"])
    );
    assert_ne!(
        git(&bare, &["rev-parse", "HEAD"]),
        git(&dir, &["rev-parse", "HEAD"])
    );
    app.act(cx, |s, _, cx| {
        s.prefs.push_remotes.clear();
        s.persist(cx);
    });
    app.click(cx, "push");
    app.answer(cx, "确定");
    assert_eq!(
        git(&bare, &["rev-parse", "HEAD"]),
        git(&dir, &["rev-parse", "HEAD"])
    );
    git(&peer, &["pull", "--ff-only"]);
    fs::write(peer.join("base.txt"), "peer\n").unwrap();
    git(&peer, &["commit", "-am", "peer update"]);
    git(&peer, &["push"]);
    app.click(cx, "fetch");
    app.check(cx, |s, _| assert_eq!(s.repo.as_ref().unwrap().behind, 1));
    app.click(cx, "pull");
    app.answer(cx, "确定");
    assert_eq!(
        git(&dir, &["rev-parse", "HEAD"]),
        git(&peer, &["rev-parse", "HEAD"])
    );
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap().trim(),
        "peer"
    );
    app.check(cx, |s, _| assert_eq!(s.repo.as_ref().unwrap().behind, 0));
    git(&dir, &["remote", "remove", "other"]);
    app.refresh(cx);
    app.frame(cx, |w, _| assert!(w.try_find("push-target").is_none()));
}

impl Session {
    fn branch(&self, cx: &mut TestAppContext, name: &str) -> (usize, super::Branch) {
        cx.update(|cx| {
            let view = self.view.read(cx);
            assert!(!view.failed, "{}", view.output);
            let (i, b) = view
                .repo
                .as_ref()
                .unwrap()
                .branches
                .iter()
                .enumerate()
                .find(|(_, b)| b.name == name)
                .unwrap();
            (i, b.clone())
        })
    }

    fn input(&self, cx: &mut TestAppContext, id: &'static str, value: &str) {
        self.frame(cx, |w, cx| {
            w.click(id, cx);
            w.press("secondary-a", cx);
            w.input(value, cx);
        });
    }
}

#[gpui_kit::test]
fn branch_folders_merge_and_revalidate_delete(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("branch");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "new-branch");
    app.input(cx, "branch-name", "topic/app");
    app.click(cx, "ok");
    let (index, target) = app.branch(cx, "topic/app");
    app.click(cx, "refs/heads/topic");
    app.frame(cx, |w, _| assert!(w.try_find(("branch", index)).is_none()));
    app.click(cx, "refs/heads/topic");
    app.frame(cx, |w, cx| w.right_click(("branch", index), cx));
    app.frame(cx, |w, cx| {
        assert!(w.find("popup-menu").visible());
        w.press("escape", cx);
    });
    app.act(cx, |s, w, cx| s.rename_branch(target, w, cx));
    app.input(cx, "branch-name", "topic/renamed");
    app.click(cx, "ok");
    let (index, _) = app.branch(cx, "topic/renamed");
    app.frame(cx, |w, cx| {
        w.click(("branch", index), cx);
        w.double_click(("branch", index), cx);
    });
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().branch, "topic/renamed");
        assert!(s.history.revision.is_none());
    });
    fs::write(dir.join("base.txt"), "change").unwrap();
    git(&dir, &["commit", "-am", "new"]);
    git(&dir, &["switch", "main"]);
    app.refresh(cx);
    let (_, branch) = app.branch(cx, "topic/renamed");
    app.act(cx, |s, w, cx| s.delete_branch(branch.clone(), w, cx));
    app.answer(cx, "确定");
    app.answer(cx, "取消");
    app.act(cx, |s, w, cx| s.merge_branch(branch.clone(), w, cx));
    app.answer(cx, "确定");
    assert_eq!(git(&dir, &["log", "-1", "--format=%s"]).trim(), "new");
    app.act(cx, |s, w, cx| s.delete_branch(branch, w, cx));
    git(&dir, &["branch", "-f", "topic/renamed", "HEAD~"]);
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(
        git(&dir, &["rev-parse", "topic/renamed"]),
        git(&dir, &["rev-parse", "HEAD~"])
    );
    app.refresh(cx);
    let (_, branch) = app.branch(cx, "topic/renamed");
    app.act(cx, |s, w, cx| s.delete_branch(branch, w, cx));
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().branches.len(), 1)
    });
    assert!(git(&dir, &["branch", "--list", "topic/renamed"]).is_empty());
}

#[gpui_kit::test]
fn tracking_checkout_rechecks_worktree_and_keeps_remote_on_carry(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("tracking");
    fixture(&dir);
    let bare = tmp.path().join("origin.git");
    git(
        tmp.path(),
        &["init", "--bare", "-b", "main", bare.to_str().unwrap()],
    );
    git(&dir, &["remote", "add", "upstream", bare.to_str().unwrap()]);
    git(&dir, &["push", "upstream", "HEAD:refs/heads/team/one"]);
    let file = dir.join("base.txt");
    fs::write(&file, "edit").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let (index, _) = app.branch(cx, "upstream/team/one");
    app.click(cx, ("branch", index));
    app.frame(cx, |w, cx| {
        assert!(w.try_find("checkout").is_none());
        w.double_click(("branch", index), cx);
    });
    app.click(cx, "ok");
    app.answer(cx, "放弃更改");
    fs::write(&file, "second edit").unwrap();
    app.answer(cx, "确定");
    assert_eq!(fs::read_to_string(&file).unwrap(), "second edit");
    assert_eq!(git(&dir, &["branch", "--show-current"]).trim(), "main");
    app.answer(cx, "携带更改");
    let (_, local) = app.branch(cx, "team/one");
    assert!(local.current);
    assert_eq!(local.upstream, "upstream/team/one");
    assert_eq!(fs::read_to_string(&file).unwrap(), "second edit");
    app.act(cx, |s, w, cx| s.track_branch(local, None, w, cx));
    app.answer(cx, "确定");
    let (_, local) = app.branch(cx, "team/one");
    assert!(local.upstream.is_empty());
    app.act(cx, |s, w, cx| {
        s.track_branch(local, Some("upstream/team/one".into()), w, cx)
    });
    app.answer(cx, "确定");
    assert_eq!(app.branch(cx, "team/one").1.upstream, "upstream/team/one");
}

#[gpui_kit::test]
fn filter_history_and_compare_selected_commits(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("history");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "next\n").unwrap();
    git(&dir, &["commit", "-am", "next"]);
    fs::write(dir.join("another.txt"), "last\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "last"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    app.frame(cx, |w, cx| {
        w.click_with_modifiers(
            ("commit", 2usize),
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        )
    });
    app.check(cx, |s, _| assert_eq!(s.selection.rows.len(), 3));
    app.frame(cx, |w, cx| {
        w.click_with_modifiers(
            ("commit", 1usize),
            gpui_kit::Modifiers {
                control: true,
                ..Default::default()
            },
            cx,
        )
    });
    app.click(cx, "compare");
    app.check(cx, |s, _| {
        let data = &s.tabs.review().unwrap().data;
        assert!(
            data.content.contains("-start")
                && data.content.contains("+next")
                && data.content.contains("+last")
        );
    });
    app.click(cx, "return-workbench");
    app.click(cx, "filters");
    for (id, value) in [
        ("author", "test@example.invalid"),
        ("since", "2000-01-01"),
        ("until", "2099-12-31"),
        ("history-path", "base.txt"),
    ] {
        app.input(cx, id, value);
    }
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        assert_eq!(s.history.commits.len(), 2);
        assert_eq!(s.history.commits[0].subject, "next");
        assert!(s.selection.rows.is_empty());
    });
    app.input(cx, "search", "start");
    app.click(cx, "find");
    app.check(cx, |s, _| assert_eq!(s.history.commits.len(), 1));
    app.click(cx, "reset-filters");
    app.check(cx, |s, _| {
        assert_eq!(s.history.commits.len(), 1);
        assert!(!s.query.filtered());
    });
}

#[gpui_kit::test]
fn amend_uses_a_separate_draft_and_template_for_its_repository(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("amend");
    let other = temp.path().join("other");
    fixture(&dir);
    fixture(&other);
    let config = temp.path().join("settings");
    let app = Session::new(cx, &config, Some(&dir));
    app.frame(cx, |w, _| {
        let amend = w.find("amend");
        let staged = w.find("staged-only");
        assert_eq!(amend.checked(), Some(false));
        assert_eq!(staged.checked(), Some(false));
        assert!(amend.bounds().bottom() < staged.bounds().top());
        assert!(staged.bounds().bottom() < w.find("commit").bounds().top());
    });
    app.click(cx, "staged-only");
    app.click(cx, "edit-template");
    app.input(cx, "template-body", "普通草稿");
    app.click(cx, "ok");
    app.act(cx, |s, w, cx| {
        s.set_font_px(16, w, cx);
        s.layout.right_width = Some(260.);
        s.layout_id += 1;
        cx.notify();
    });
    app.frame(cx, |w, _| {
        let insert = w.find("insert-template").bounds();
        let edit = w.find("edit-template").bounds();
        assert!(w.find("amend").bounds().right() < insert.left());
        assert!(insert.right() < edit.left());
        assert!(edit.right() <= w.find("commit").bounds().right());
    });
    app.click(cx, "insert-template");
    app.click(cx, "amend");
    app.frame(cx, |w, cx| {
        use gpui_kit::Focusable;
        let state = app.view.read(cx);
        assert_eq!(w.find("amend").checked(), Some(true));
        assert_eq!(w.find("staged-only").checked(), Some(true));
        assert!(
            state
                .editor(state.repo.as_ref().unwrap())
                .focus_handle(cx)
                .is_focused(w)
        );
    });
    app.check(cx, |s, cx| {
        assert_eq!(s.pending_drafts(None, cx).len(), 1);
        assert_eq!(
            s.editor(s.repo.as_ref().unwrap()).read(cx).value().as_str(),
            "start"
        );
    });
    app.input(cx, "message", "修改说明");
    app.click(cx, "commit");
    app.answer(cx, "取消");
    app.click(cx, "amend");
    app.frame(cx, |w, _| {
        assert_eq!(w.find("amend").checked(), Some(false))
    });
    app.check(cx, |s, cx| {
        assert_eq!(s.pending_drafts(None, cx).len(), 2);
        assert_eq!(
            s.editor(s.repo.as_ref().unwrap()).read(cx).value().as_str(),
            "普通草稿"
        );
    });
    app.click(cx, "amend");
    app.click(cx, "commit");
    app.answer(cx, "确定");
    assert_eq!(git(&dir, &["log", "-1", "--format=%s"]).trim(), "修改说明");
    assert_eq!(git(&dir, &["rev-list", "--count", "HEAD"]).trim(), "1");
    app.check(cx, |s, cx| {
        assert!(!s.amend);
        assert_eq!(s.pending_drafts(None, cx).len(), 1);
        assert_eq!(
            s.editor(s.repo.as_ref().unwrap()).read(cx).value().as_str(),
            "普通草稿"
        );
    });
    app.act(cx, |s, w, cx| {
        s.switch(Some(other.to_string_lossy().into_owned()), w, cx)
    });
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(!s.staged_only());
        assert!(
            !s.prefs
                .templates
                .contains_key(&s.repo.as_ref().unwrap().path)
        );
    });
    let saved = Preferences::load(Some(config));
    assert_eq!(saved.templates.len(), 1);
    assert_eq!(saved.staged_only.len(), 1);
}

#[gpui_kit::test]
fn protected_push_rejects_a_changed_remote_and_needs_the_branch_name(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("work");
    let bare = temp.path().join("origin.git");
    let peer = temp.path().join("peer");
    fixture(&dir);
    git(
        temp.path(),
        &["init", "--bare", "-b", "main", bare.to_str().unwrap()],
    );
    git(&dir, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git(&dir, &["push", "-u", "origin", "main"]);
    git(
        temp.path(),
        &["clone", bare.to_str().unwrap(), peer.to_str().unwrap()],
    );
    identity(&peer);
    git(&dir, &["commit", "--amend", "-m", "local replacement"]);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.act(cx, Workbench::lease_push);
    app.input(cx, "confirm-branch", "other");
    app.click(cx, "ok");
    app.frame(cx, |w, _| assert!(w.find("confirm-branch").visible()));
    git(&peer, &["commit", "--allow-empty", "-m", "new remote"]);
    git(&peer, &["push"]);
    app.input(cx, "confirm-branch", "main");
    app.click(cx, "ok");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(
        git(&bare, &["rev-parse", "HEAD"]),
        git(&peer, &["rev-parse", "HEAD"])
    );
    app.act(cx, Workbench::lease_push);
    app.input(cx, "confirm-branch", "main");
    app.click(cx, "ok");
    app.check(cx, |s, _| assert_eq!(s.status, "受保护推送"));
    assert_eq!(
        git(&bare, &["rev-parse", "HEAD"]),
        git(&dir, &["rev-parse", "HEAD"])
    );
}

#[gpui_kit::test]
fn refresh_recovers_a_deleted_branch_and_never_stages_in_parent(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let parent = temp.path().join("outer");
    fixture(&parent);
    let nested = parent.join("inner");
    let metadata = temp.path().join("metadata");
    git(
        &parent,
        &[
            "init",
            "-b",
            "main",
            "--separate-git-dir",
            metadata.to_str().unwrap(),
            "inner",
        ],
    );
    identity(&nested);
    git(&nested, &["commit", "--allow-empty", "-m", "nested"]);
    git(&nested, &["branch", "gone"]);
    fs::write(nested.join("base.txt"), "nested").unwrap();
    fs::write(parent.join("base.txt"), "parent").unwrap();
    let app = Session::new(cx, &temp.path().join("config"), Some(&nested));
    let (i, _) = app.branch(cx, "gone");
    app.click(cx, ("branch", i));
    git(&nested, &["branch", "-d", "gone"]);
    app.refresh(cx);
    app.check(cx, |s, _| assert!(s.history.revision.is_none()));
    fs::rename(nested.join(".git"), nested.join(".hidden-git")).unwrap();
    app.change_menu(cx, ("file", 2usize), "暂存");
    cx.update(|cx| assert!(app.view.read(cx).status.contains("根目录已变化")));
    assert!(git(&parent, &["diff", "--cached", "--name-only"]).is_empty());
    fs::rename(nested.join(".hidden-git"), nested.join(".git")).unwrap();
    app.refresh(cx);
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().name, "inner")
    });
}

#[gpui_kit::test]
fn carry_conflict_retains_stash_and_disables_commit(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("conflict");
    fixture(&dir);
    git(&dir, &["switch", "-c", "other"]);
    fs::write(dir.join("base.txt"), "other\n").unwrap();
    git(&dir, &["commit", "-am", "other"]);
    git(&dir, &["switch", "main"]);
    fs::write(dir.join("base.txt"), "mine\n").unwrap();
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    let (index, _) = app.branch(cx, "other");
    app.frame(cx, |w, cx| w.double_click(("branch", index), cx));
    app.answer(cx, "携带更改");
    app.check(cx, |s, _| {
        let repo = s.repo.as_ref().unwrap();
        assert_eq!(repo.branch, "other");
        assert_eq!(repo.stashes.len(), 1);
        assert!(repo.files[0].conflicted);
        assert!(s.status.contains("冲突"));
    });
    app.input(cx, "message", "blocked");
    app.click(cx, "commit");
    assert!(app.decision(cx).is_none());
    assert_eq!(git(&dir, &["show", "stash@{0}:base.txt"]), "mine\n");
    app.click(cx, ("file", 0usize));
    app.click(cx, ("take-theirs", 0usize));
    app.click(cx, "accept-merge");
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.conflict.is_none());
        assert_eq!(s.repo.as_ref().unwrap().stashes.len(), 1);
    });
    assert_eq!(git(&dir, &["show", ":base.txt"]), "mine\n");
    assert!(git(&dir, &["ls-files", "-u"]).is_empty());
}

fn conflict_fixture(dir: &Path, operation: &str, deleted: bool) {
    fixture(dir);
    git(dir, &["config", "merge.conflictStyle", "merge"]);
    git(dir, &["config", "rerere.enabled", "false"]);
    git(dir, &["switch", "-c", "incoming"]);
    if deleted {
        git(dir, &["rm", "base.txt"]);
    } else {
        fs::write(dir.join("base.txt"), "incoming\n").unwrap();
    }
    git(dir, &["commit", "-am", "incoming"]);
    git(dir, &["switch", "main"]);
    fs::write(dir.join("base.txt"), "current\n").unwrap();
    git(dir, &["commit", "-am", "current"]);
    let status = Command::new("git")
        .current_dir(dir)
        .args([operation, "incoming"])
        .output()
        .unwrap()
        .status;
    assert!(!status.success());
    assert!(!git(dir, &["ls-files", "-u"]).is_empty());
}

#[gpui_kit::test]
fn edit_three_way_merge_and_continue(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("merge");
    conflict_fixture(&dir, "merge", false);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.click(cx, "changes/0/.");
    app.frame(cx, |w, _| {
        assert!(w.find("changes/0/").visible());
        assert!(w.try_find(("file", 0usize)).is_none());
    });
    app.click(cx, "changes/0/.");
    app.click(cx, "continue-operation");
    assert!(app.decision(cx).is_none());
    app.click(cx, ("file", 0usize));
    app.click(cx, "accept-merge");
    assert!(app.decision(cx).unwrap().1.contains("共同祖先"));
    app.answer(cx, "取消");
    app.click(cx, ("take-ours", 0usize));
    app.click(cx, ("take-theirs", 0usize));
    app.act(cx, |s, w, cx| assert!(!s.can_close(w, cx)));
    app.answer(cx, "取消");
    app.click(cx, "merge-back");
    app.answer(cx, "取消");
    app.click(cx, "source-scope");
    app.input(cx, "merge-result", "手工合并后的内容");
    app.click(cx, "all-ours");
    app.click(cx, "accept-merge");
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.conflict.is_none());
        assert_eq!(s.repo.as_ref().unwrap().operation.as_deref(), Some("merge"));
    });
    assert_eq!(git(&dir, &["show", ":base.txt"]).trim(), "手工合并后的内容");
    app.click(cx, "continue-operation");
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.repo.as_ref().unwrap().operation.is_none())
    });
    assert_eq!(
        git(&dir, &["rev-list", "--parents", "-1", "HEAD"])
            .split_whitespace()
            .count(),
        3
    );
    assert_eq!(
        git(&dir, &["show", "HEAD:base.txt"]).trim(),
        "手工合并后的内容"
    );
}

#[gpui_kit::test]
fn stale_conflict_rejects_write_keeps_draft_then_recovers_and_aborts(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("stale");
    conflict_fixture(&dir, "merge", false);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    app.click(cx, ("take-ours", 0usize));
    app.click(cx, "accept-merge");
    fs::write(dir.join("base.txt"), "external\n").unwrap();
    app.answer(cx, "确定");
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed && s.status.contains("变化"), "{}", s.output);
        assert!(s.conflict.as_ref().unwrap().dirty());
    });
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap(),
        "external\n"
    );
    assert!(!git(&dir, &["ls-files", "-u"]).is_empty());
    app.click(cx, "reload-merge");
    app.answer(cx, "确定");
    app.click(cx, "merge-back");
    app.click(cx, "abort-operation");
    app.answer(cx, "取消");
    assert!(!git(&dir, &["ls-files", "-u"]).is_empty());
    app.click(cx, "abort-operation");
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.repo.as_ref().unwrap().operation.is_none())
    });
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap().trim(),
        "current"
    );
}

#[gpui_kit::test]
fn resolve_modify_delete_and_skip_an_empty_pick(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("deleted");
    conflict_fixture(&dir, "cherry-pick", true);
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    app.click(cx, "take-theirs");
    app.click(cx, "accept-merge");
    assert!(app.decision(cx).unwrap().1.contains("删除"));
    app.answer(cx, "取消");
    assert!(dir.join("base.txt").exists());
    app.click(cx, "take-ours");
    app.click(cx, "accept-merge");
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.repo.as_ref().unwrap().files.is_empty())
    });
    let before = git(&dir, &["rev-parse", "HEAD"]);
    app.click(cx, "continue-operation");
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.repo.as_ref().unwrap().operation.is_none())
    });
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), before);
}

#[gpui_kit::test]
fn commit_confirmation_binds_only_the_content_in_scope(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("scope");
    fixture(&dir);
    let file = dir.join("base.txt");
    fs::write(&file, "first\n").unwrap();
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    let head = git(&dir, &["rev-parse", "HEAD"]);
    app.input(cx, "message", "keep draft");
    app.click(cx, "commit");
    fs::write(&file, "second\n").unwrap();
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), head);
    app.change_menu(cx, ("file", 2usize), "暂存");
    app.click(cx, "commit");
    fs::write(&file, "third\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), head);
    app.click(cx, "commit");
    fs::write(&file, "unstaged\n").unwrap();
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert_eq!(s.history.commits[0].subject, "keep draft")
    });
    assert_eq!(git(&dir, &["show", "HEAD:base.txt"]), "third\n");
    assert_eq!(fs::read_to_string(&file).unwrap(), "unstaged\n");
}

#[gpui_kit::test]
fn block_writes_after_snapshot_failure_until_reloaded(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("retry");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "new\n").unwrap();
    let app = Session::new(cx, &temp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.install_snapshot(Err(super::AppError::new("读取失败", "")), w, cx);
        s.stage(vec!["base.txt".into()], false, w, cx);
    });
    app.frame(cx, |w, _| assert!(w.try_find("commit").is_none()));
    assert!(git(&dir, &["diff", "--cached", "--name-only"]).is_empty());
    app.click(cx, "retry-snapshot");
    app.check(cx, |s, _| assert!(!s.refresh_required));
    app.change_menu(cx, ("file", 2usize), "暂存");
    assert_eq!(git(&dir, &["show", ":base.txt"]), "new\n");
}

impl Session {
    fn stash_action(&self, cx: &mut TestAppContext, action: super::stash::Action) {
        self.act(cx, |s, w, cx| {
            let stash = s.repo.as_ref().unwrap().stashes[0].clone();
            s.confirm_stash(&stash, action, w, cx);
        });
    }

    fn change_menu(&self, cx: &mut TestAppContext, row: impl Into<ElementId>, action: &str) {
        self.frame(cx, |w, cx| w.right_click(row, cx));
        self.frame(cx, |w, cx| {
            let mut menu = w.within("popup-menu");
            let item = menu.find_by_label(action);
            menu.click(item.path().last().unwrap().clone(), cx);
        });
    }

    fn select_file(&self, cx: &mut TestAppContext, index: usize, shift: bool) {
        self.frame(cx, |w, cx| {
            w.click_with_modifiers(
                ("file", index),
                gpui_kit::Modifiers {
                    control: !shift,
                    shift,
                    ..Default::default()
                },
                cx,
            )
        });
    }
}

#[gpui_kit::test]
fn stash_rows_follow_changes_and_remain_accessible_on_a_clean_worktree(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "stored\n").unwrap();
    git(&dir, &["stash", "push", "-m", "saved"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "left");
    app.frame(cx, |w, _| {
        assert!(w.try_find("section/local").is_none());
        let stash = w.find(("stash", 0usize)).bounds();
        let message = w.find("message").bounds();
        assert!(stash.left() <= message.left() && stash.right() >= message.right());
        assert!(stash.bottom() < message.top());
    });
    fs::write(dir.join("base.txt"), "staged\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(dir.join("base.txt"), "working\n").unwrap();
    app.refresh(cx);
    app.frame(cx, |w, _| {
        let staged = w.find("changes/1/").bounds();
        let working = w.find("changes/2/").bounds();
        let stashes = w.find("section/stashes").bounds();
        assert!(staged.top() < working.top() && working.top() < stashes.top());
        assert!(w.find(("stash", 0usize)).bounds().top() >= stashes.bottom());
    });
    app.select_file(cx, 2, false);
    app.click(cx, "section/stashes");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("stash", 0usize)).is_none());
        assert!(w.try_find("stage-selected").is_none());
    });
    app.check(cx, |s, _| {
        assert_eq!(s.file_selection.as_ref().unwrap().1.rows.len(), 1)
    });
    app.click(cx, "section/stashes");
    app.frame(cx, |w, _| assert!(w.find(("stash", 0usize)).visible()));
    git(&dir, &["stash", "drop"]);
    #[cfg(not(target_os = "macos"))]
    {
        app.click(cx, "repo-menu");
        app.frame(cx, |w, cx| {
            w.press("down", cx);
            w.press("enter", cx);
        });
    }
    #[cfg(target_os = "macos")]
    app.act(cx, |s, w, cx| {
        s.menu_command(
            crate::workbench::macos::Command::Key(crate::shortcuts::Shortcut::Refresh),
            w,
            cx,
        )
    });
    app.frame(cx, |w, _| assert!(w.try_find("section/stashes").is_none()));
}

#[gpui_kit::test]
fn stash_selection_pop_and_batch_stage_preserve_unrelated_changes(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("selected");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "index\n").unwrap();
    fs::write(dir.join("kept.txt"), "unrelated\n").unwrap();
    git(&dir, &["add", "."]);
    fs::write(dir.join("base.txt"), "disk\n").unwrap();
    fs::write(dir.join("new.txt"), "new\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.select_file(cx, 6, false);
    app.select_file(cx, 7, true);
    app.change_menu(cx, ("file", 7usize), "储藏");
    app.input(cx, "stash-message", "两项变更");
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        assert!(s.file_selection.is_none());
        let repo = s.repo.as_ref().unwrap();
        assert!(repo.stashes[0].message.contains("两项变更"));
        assert_eq!(repo.files.len(), 1);
    });
    assert_eq!(git(&dir, &["show", ":kept.txt"]), "unrelated\n");
    assert_eq!(git(&dir, &["show", ":base.txt"]), "start\n");
    assert!(!dir.join("new.txt").exists());
    app.click(cx, ("stash", 0usize));
    app.check(cx, |s, _| {
        let detail = s.active_detail().unwrap();
        assert!(detail.is_stash());
        assert_eq!(detail.files.len(), 2);
        assert!(s.tabs.review().is_none());
    });
    for (index, file, expected) in [(0usize, "base.txt", "+disk"), (1, "new.txt", "+new")] {
        app.click(cx, ("committed", index));
        app.check(cx, |s, _| {
            let review = s.tabs.review().unwrap();
            assert_eq!(review.data.path, file);
            assert!(!review.can_edit());
            assert!(
                review.data.content.contains(expected),
                "{}",
                review.data.content
            );
            assert_eq!(review.data.content.matches("diff --git").count(), 1);
        });
        app.frame(cx, |w, _| {
            assert_eq!(w.find(("file-tab", index)).label(), Some(file))
        });
    }
    app.click(cx, "git-changes-tab");
    app.frame(cx, |w, cx| w.right_click(("stash", 0usize), cx));
    app.frame(cx, |w, cx| {
        assert!(w.find("popup-menu").visible());
        w.press("escape", cx);
    });
    app.stash_action(cx, super::stash::Action::Pop);
    app.answer(cx, "取消");
    assert!(!dir.join("new.txt").exists());
    app.stash_action(cx, super::stash::Action::Pop);
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.repo.as_ref().unwrap().stashes.is_empty())
    });
    assert_eq!(git(&dir, &["show", ":kept.txt"]), "unrelated\n");
    assert_eq!(git(&dir, &["show", ":base.txt"]), "index\n");
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap().trim(),
        "disk"
    );
    assert!(dir.join("new.txt").exists());
    app.select_file(cx, 6, false);
    app.select_file(cx, 7, false);
    app.change_menu(cx, ("file", 6usize), "暂存");
    assert_eq!(git(&dir, &["show", ":base.txt"]), "disk\n");
    assert_eq!(git(&dir, &["show", ":new.txt"]), "new\n");
    app.select_file(cx, 3, false);
    app.select_file(cx, 5, false);
    app.change_menu(cx, ("file", 5usize), "取消暂存");
    assert_eq!(
        git(&dir, &["diff", "--cached", "--name-only"]),
        "kept.txt\n"
    );
}

#[gpui_kit::test]
fn whole_stash_checks_contents_and_drop_tracks_hash_after_renumbering(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("stash");
    fixture(&dir);
    let file = dir.join("base.txt");
    fs::write(&file, "first\n").unwrap();
    fs::write(dir.join("extra.txt"), "keep\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "stash-create");
    fs::write(&file, "changed\n").unwrap();
    app.click(cx, "ok");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert!(git(&dir, &["stash", "list"]).is_empty());
    assert_eq!(fs::read_to_string(&file).unwrap(), "changed\n");
    app.click(cx, "stash-create");
    app.click(cx, "stash-untracked");
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().stashes.len(), 1)
    });
    assert!(dir.join("extra.txt").exists());
    app.stash_action(cx, super::stash::Action::Apply);
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().stashes.len(), 1)
    });
    assert_eq!(fs::read_to_string(&file).unwrap().trim(), "changed");
    app.stash_action(cx, super::stash::Action::Drop);
    app.answer(cx, "取消");
    app.stash_action(cx, super::stash::Action::Drop);
    git(&dir, &["stash", "push", "-m", "other"]);
    let other = git(&dir, &["rev-parse", "stash"]);
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        let list = &s.repo.as_ref().unwrap().stashes;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].hash, other.trim());
    });
}

#[gpui_kit::test]
fn pop_conflict_keeps_stash_and_exposes_merge_editor(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("pop");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "draft\n").unwrap();
    git(&dir, &["stash", "push"]);
    let hash = git(&dir, &["rev-parse", "stash"]);
    fs::write(dir.join("base.txt"), "committed\n").unwrap();
    git(&dir, &["commit", "-am", "different"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.stash_action(cx, super::stash::Action::Pop);
    app.answer(cx, "确定");
    assert_eq!(git(&dir, &["rev-parse", "stash"]), hash);
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(
            s.failed && s.repo.as_ref().unwrap().files[0].conflicted,
            "{}",
            s.output
        );
    });
    app.click(cx, ("file", 0usize));
    app.check(cx, |s, _| assert!(s.conflict.is_some()));
}

use super::management::{Page, Request};

#[gpui_kit::test]
fn tag_history_publish_and_revalidate_target(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("tags");
    fixture(&dir);
    let bare = tmp.path().join("origin.git");
    let mirror = tmp.path().join("different.git");
    for remote in [&bare, &mirror] {
        git(
            tmp.path(),
            &["init", "--bare", "-b", "main", remote.to_str().unwrap()],
        );
    }
    git(&dir, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git(&dir, &["tag", "other"]);
    git(&dir, &["commit", "--allow-empty", "-m", "release"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.act(cx, |s, w, cx| s.manage(Request::Tags, w, cx));
    app.click(cx, "new-tag");
    app.input(cx, "tag-name", "v1");
    app.input(cx, "tag-annotation", "发布说明");
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        let Some(Page::Tags(tags)) = &s.management else {
            panic!()
        };
        assert_eq!(tags.len(), 2);
        assert_eq!(tags[1].annotation.as_deref(), Some("发布说明"));
    });
    app.input(cx, "tag-filter", "v1");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("tag-history", 0usize)).is_none())
    });
    app.click(cx, ("tag-history", 1usize));
    app.refresh(cx);
    app.check(cx, |s, _| {
        assert_eq!(s.history.revision.as_deref(), Some("refs/tags/v1"));
        assert_eq!(s.history.commits[0].subject, "release");
    });
    app.act(cx, |s, w, cx| s.manage(Request::Tags, w, cx));
    let publish = |s: &mut Workbench, w: &mut Window, cx: &mut Context<Workbench>| {
        let Some(Page::Tags(tags)) = &s.management else {
            panic!()
        };
        let remote = s.repo.as_ref().unwrap().remotes[0].clone();
        s.publish_tag(&tags[1].clone(), &remote, w, cx);
    };
    app.act(cx, publish);
    git(
        &dir,
        &["remote", "set-url", "origin", mirror.to_str().unwrap()],
    );
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert!(git(&mirror, &["tag"]).is_empty());
    git(
        &dir,
        &["remote", "set-url", "origin", bare.to_str().unwrap()],
    );
    app.click(cx, "reload-management");
    let offline = tmp.path().join("offline.git");
    fs::rename(&bare, &offline).unwrap();
    app.act(cx, publish);
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    fs::rename(&offline, &bare).unwrap();
    assert!(git(&bare, &["tag"]).is_empty());
    assert_eq!(git(&dir, &["tag", "-l", "v1"]).trim(), "v1");
    app.click(cx, "reload-management");
    app.act(cx, publish);
    app.answer(cx, "确定");
    app.check(cx, |_, _| {});
    assert_eq!(git(&bare, &["tag"]).trim(), "v1");
    assert_eq!(
        git(&bare, &["rev-parse", "refs/tags/v1"]),
        git(&dir, &["rev-parse", "refs/tags/v1"])
    );
    app.click(cx, ("delete-tag", 1usize));
    git(&dir, &["tag", "-f", "v1", "HEAD~1"]);
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(
        git(&dir, &["rev-parse", "v1"]),
        git(&dir, &["rev-parse", "HEAD~1"])
    );
    app.click(cx, ("delete-tag", 1usize));
    app.answer(cx, "确定");
    app.check(cx, |_, _| {});
    assert_eq!(git(&dir, &["tag"]).trim(), "other");
    assert_eq!(git(&bare, &["tag"]).trim(), "v1");
}

#[gpui_kit::test]
fn worktree_create_recheck_dirty_remove_and_prune(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    let other = tmp.path().join("额外 工作树");
    fs::create_dir(&other).unwrap();
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.act(cx, |s, w, cx| s.manage(Request::Trees, w, cx));
    app.click(cx, "create-tree");
    app.input(cx, "tree-branch", "side");
    app.click(cx, "browse");
    cx.simulate_path_prompt_response(|_| Some(vec![other.clone()]));
    cx.run_until_parked();
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        let Some(Page::Trees(trees)) = &s.management else {
            panic!()
        };
        assert_eq!(trees.len(), 2);
        assert!(trees[0].current && trees[0].main);
        assert_eq!(trees[1].branch.as_deref(), Some("side"));
    });
    app.click(cx, ("remove-tree", 0usize));
    assert!(app.decision(cx).is_none());
    app.click(cx, ("remove-tree", 1usize));
    fs::write(other.join("unsaved.txt"), "preserve").unwrap();
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert!(other.join("unsaved.txt").exists());
    app.click(cx, ("remove-tree", 1usize));
    assert!(app.decision(cx).is_none());
    fs::remove_file(other.join("unsaved.txt")).unwrap();
    app.click(cx, "reload-management");
    app.click(cx, ("remove-tree", 1usize));
    app.answer(cx, "确定");
    app.check(cx, |_, _| {});
    assert!(!other.exists());
    git(&dir, &["worktree", "add", other.to_str().unwrap(), "side"]);
    app.click(cx, "reload-management");
    app.click(cx, ("open-tree", 1usize));
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().branch, "side")
    });
    app.act(cx, |s, w, cx| s.manage(Request::Trees, w, cx));
    app.click(cx, ("open-tree", 0usize));
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().branch, "main")
    });
    fs::rename(&other, tmp.path().join("moved")).unwrap();
    app.act(cx, |s, w, cx| s.manage(Request::Trees, w, cx));
    app.click(cx, "prune-trees");
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(matches!(&s.management,Some(Page::Trees(list)) if list.len()==1))
    });
    assert_eq!(
        git(&dir, &["rev-parse", "side"]),
        git(&dir, &["rev-parse", "main"])
    );
}

#[gpui_kit::test]
fn recover_reflog_entry_as_a_new_branch_without_switching(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("reflog");
    fixture(&dir);
    fs::write(dir.join("base.txt"), "lost\n").unwrap();
    git(&dir, &["commit", "-am", "recover me"]);
    let lost = git(&dir, &["rev-parse", "HEAD"]);
    git(&dir, &["reset", "--hard", "HEAD~1"]);
    let original = git(&dir, &["rev-parse", "HEAD"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.manage(Request::Log(Default::default()), w, cx)
    });
    app.click(cx, ("reflog-entry", 1usize));
    app.check(cx, |s, _| {
        let detail = s.selected.as_ref().unwrap();
        assert_eq!(detail.commit.hash, lost.trim());
        assert!(matches!(
            &s.management,
            Some(Page::Log(log)) if log.selected_row == Some(1)
        ));
        assert_eq!(detail.files[0].path, "base.txt");
    });
    app.click(cx, "log-source");
    app.frame(cx, |w, cx| {
        let mut menu = w.within("popup-menu");
        let item = menu.find_by_label("main");
        menu.click(item.path().last().unwrap().clone(), cx);
    });
    app.click(cx, ("reflog-entry", 1usize));
    app.click(cx, "recover-branch");
    app.input(cx, "branch-name", "restored");
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().branch, "main")
    });
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), original);
    assert_eq!(git(&dir, &["rev-parse", "restored"]), lost);
    app.click(cx, "leave-management");
    app.check(cx, |s, _| assert!(s.management.is_none()));
}

#[gpui_kit::test]
fn folded_change_tree_selects_visible_files_and_unstages_both_rename_paths(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("paths");
    fixture(&dir);
    git(&dir, &["config", "status.renames", "true"]);
    fs::create_dir(dir.join("middle")).unwrap();
    git(&dir, &["mv", "base.txt", "middle/renamed.txt"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 1usize));
    app.check(cx, |s, _| {
        assert!(
            s.tabs
                .review()
                .unwrap()
                .data
                .content
                .contains("rename from base.txt")
        )
    });
    app.change_menu(cx, ("file", 1usize), "取消暂存");
    assert!(git(&dir, &["diff", "--cached", "--name-only"]).is_empty());
    fs::write(dir.join("z.txt"), "last\n").unwrap();
    app.refresh(cx);
    app.click(cx, "changes/2/middle");
    app.select_file(cx, 6, false);
    app.select_file(cx, 7, true);
    app.change_menu(cx, ("file", 7usize), "暂存");
    app.check(cx, |s, _| assert!(s.file_selection.is_none()));
    assert_eq!(
        git(&dir, &["diff", "--cached", "--name-only"]),
        "base.txt\nz.txt\n"
    );
    assert_eq!(
        git(&dir, &["ls-files", "--others"]).trim(),
        "middle/renamed.txt"
    );
    app.change_menu(cx, "changes/1/.", "取消暂存");
    assert!(git(&dir, &["diff", "--cached", "--name-only"]).is_empty());
    app.click(cx, "changes/2/middle");
    app.frame(cx, |w, cx| w.right_click("changes/2/middle", cx));
    app.frame(cx, |w, cx| {
        assert!(w.find("popup-menu").visible());
        w.press("escape", cx);
    });
}

#[gpui_kit::test]
fn discard_revalidates_the_entire_batch_and_preserves_index(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("discard");
    fixture(&dir);
    let file = dir.join("base.txt");
    let extra = dir.join("new.txt");
    fs::write(&file, "staged\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(&file, "draft\n").unwrap();
    fs::write(&extra, "extra\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let select = |cx: &mut TestAppContext| {
        app.select_file(cx, 4, false);
        app.select_file(cx, 5, true);
        app.change_menu(cx, ("file", 4usize), "撤消更改");
    };
    select(cx);
    app.answer(cx, "取消");
    assert!(extra.exists());
    app.change_menu(cx, ("file", 4usize), "撤消更改");
    fs::write(&extra, "external change\n").unwrap();
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(fs::read_to_string(&file).unwrap(), "draft\n");
    assert_eq!(fs::read_to_string(&extra).unwrap(), "external change\n");
    select(cx);
    app.answer(cx, "确定");
    app.check(cx, |_, _| {});
    assert!(!extra.exists());
    assert_eq!(fs::read_to_string(&file).unwrap().trim(), "staged");
    assert_eq!(git(&dir, &["show", ":base.txt"]), "staged\n");
}

#[gpui_kit::test]
fn discard_hunk_rejects_outdated_diff_and_keeps_other_block(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("hunks");
    fixture(&dir);
    let file = dir.join("base.txt");
    fs::write(&file, "start\nkeep\nend\n").unwrap();
    git(&dir, &["add", "base.txt"]);
    fs::write(&file, "left\nkeep\nright\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 2usize));
    app.frame(cx, |w, cx| hover_editor_line(&app.view, w, cx, 0));
    app.click(cx, "discard-hunk");
    fs::write(&file, "external\nkeep\nright\n").unwrap();
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "external\nkeep\nright\n"
    );
    app.click(cx, ("file", 2usize));
    app.frame(cx, |w, cx| hover_editor_line(&app.view, w, cx, 2));
    app.click(cx, "discard-hunk");
    app.answer(cx, "确定");
    app.check(cx, |_, _| {});
    assert_eq!(
        fs::read_to_string(&file).unwrap().replace("\r\n", "\n"),
        "external\nkeep\nend\n"
    );
    assert_eq!(git(&dir, &["show", ":base.txt"]), "start\nkeep\nend\n");
}

#[gpui_kit::test]
fn full_file_merge_choice_requires_confirmation_after_manual_edit(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("manual");
    conflict_fixture(&dir, "merge", true);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, ("file", 0usize));
    app.input(cx, "merge-result", "retain draft");
    app.click(cx, "take-theirs");
    app.answer(cx, "取消");
    app.click(cx, "accept-merge");
    app.answer(cx, "确定");
    app.check(cx, |s, _| assert!(s.conflict.is_none()));
    assert_eq!(git(&dir, &["show", ":base.txt"]).trim(), "retain draft");
}

use super::history_actions::Action as HistoryAction;

impl Session {
    fn history_action(&self, cx: &mut TestAppContext, i: usize, action: HistoryAction) {
        self.act(cx, |s, w, cx| {
            let commit = s.history.commits[i].clone();
            s.history_action(&commit, action, None, w, cx);
        })
    }
}

#[gpui_kit::test]
fn pick_conflict_resolve_continue_then_revert(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("pick");
    fixture(&dir);
    git(&dir, &["switch", "-c", "side"]);
    fs::write(dir.join("base.txt"), "side\n").unwrap();
    git(&dir, &["commit", "-am", "from side"]);
    git(&dir, &["switch", "main"]);
    fs::write(dir.join("base.txt"), "main\n").unwrap();
    git(&dir, &["commit", "-am", "on main"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    let (index, _) = app.branch(cx, "side");
    app.click(cx, ("branch", index));
    app.frame(cx, |w, cx| w.right_click(("commit", 0usize), cx));
    app.frame(cx, |w, cx| {
        assert!(w.find("popup-menu").visible());
        w.press("escape", cx);
    });
    app.history_action(cx, 0, HistoryAction::Revert);
    assert!(app.decision(cx).is_none());
    cx.update(|cx| assert!(app.view.read(cx).failed));
    app.history_action(cx, 0, HistoryAction::Pick);
    app.answer(cx, "确定");
    cx.update(|cx| {
        assert_eq!(
            app.view
                .read(cx)
                .repo
                .as_ref()
                .unwrap()
                .operation
                .as_deref(),
            Some("cherry-pick")
        )
    });
    app.click(cx, ("file", 0usize));
    app.click(cx, ("take-theirs", 0usize));
    app.click(cx, "accept-merge");
    app.answer(cx, "确定");
    app.click(cx, "continue-operation");
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert_eq!(s.history.commits[0].subject, "from side")
    });
    assert_eq!(git(&dir, &["show", "HEAD:base.txt"]), "side\n");
    app.history_action(cx, 0, HistoryAction::Revert);
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.history.commits[0].subject.contains("Revert"))
    });
    assert_eq!(git(&dir, &["show", "HEAD:base.txt"]), "main\n");
}

#[gpui_kit::test]
fn mixed_and_hard_reset_recheck_worktree_and_detach(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("reset");
    fixture(&dir);
    let initial = git(&dir, &["rev-parse", "HEAD"]);
    let file = dir.join("base.txt");
    fs::write(&file, "second\n").unwrap();
    git(&dir, &["commit", "-am", "second"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.history_action(cx, 1, HistoryAction::Mixed);
    app.answer(cx, "确定");
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), initial);
    assert_eq!(git(&dir, &["show", ":base.txt"]), "start\n");
    assert_eq!(fs::read_to_string(&file).unwrap().trim(), "second");
    app.history_action(cx, 0, HistoryAction::Hard);
    fs::write(&file, "external\n").unwrap();
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(fs::read_to_string(&file).unwrap().trim(), "external");
    app.history_action(cx, 0, HistoryAction::Hard);
    app.answer(cx, "取消");
    assert_eq!(fs::read_to_string(&file).unwrap().trim(), "external");
    app.history_action(cx, 0, HistoryAction::Hard);
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.repo.as_ref().unwrap().files.is_empty())
    });
    assert_eq!(fs::read_to_string(&file).unwrap().trim(), "start");
    app.history_action(cx, 0, HistoryAction::Detach);
    app.answer(cx, "确定");
    app.check(cx, |s, _| assert!(s.repo.as_ref().unwrap().detached));
    assert_eq!(git(&dir, &["rev-parse", "main"]), initial);
}

#[gpui_kit::test]
fn squash_only_tip_range_keeps_tree_and_message(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("squash");
    fixture(&dir);
    let initial = git(&dir, &["rev-parse", "HEAD"]);
    for name in ["second", "third"] {
        fs::write(dir.join("base.txt"), name).unwrap();
        git(&dir, &["commit", "-am", name]);
    }
    let tree = git(&dir, &["rev-parse", "HEAD^{tree}"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.click(cx, ("commit", 0usize));
    let toggle = |i: usize, cx: &mut TestAppContext| {
        app.frame(cx, |w, cx| {
            w.click_with_modifiers(
                ("commit", i),
                gpui_kit::Modifiers {
                    control: true,
                    ..Default::default()
                },
                cx,
            )
        })
    };
    toggle(2, cx);
    app.check(cx, |s, _| {
        assert!(s.squash_range(&s.history.commits[0].hash).is_none())
    });
    toggle(2, cx);
    toggle(1, cx);
    app.act(cx, |s, w, cx| {
        let hash = s.history.commits[1].hash.clone();
        assert_eq!(s.squash_range(&hash).unwrap().len(), 2);
        s.squash_selected(&hash, w, cx)
    });
    app.input(cx, "squash-message", "压缩两次修改");
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        assert_eq!(s.history.commits[0].subject, "压缩两次修改")
    });
    assert_eq!(git(&dir, &["rev-parse", "HEAD^{tree}"]), tree);
    assert_eq!(git(&dir, &["rev-parse", "HEAD~1"]), initial);
}

#[gpui_kit::test]
fn revert_merge_with_second_parent_keeps_the_selected_mainline(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mainline");
    fixture(&dir);
    git(&dir, &["switch", "-c", "side"]);
    fs::write(dir.join("side.txt"), "side\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "side"]);
    git(&dir, &["switch", "main"]);
    fs::write(dir.join("main.txt"), "main\n").unwrap();
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "-m", "main"]);
    git(&dir, &["merge", "--no-edit", "side"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| {
        let merge = s.history.commits[0].clone();
        assert_eq!(merge.parents.len(), 2);
        s.history_action(&merge, HistoryAction::Revert, Some(2), w, cx)
    });
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().branch, "main")
    });
    assert_eq!(
        git(&dir, &["rev-parse", "HEAD^{tree}"]),
        git(&dir, &["rev-parse", "side^{tree}"])
    );
}

fn diverging_branches(dir: &Path, conflict: bool) {
    fixture(dir);
    git(dir, &["config", "rerere.enabled", "false"]);
    git(dir, &["switch", "-c", "topic"]);
    fs::write(dir.join("base.txt"), "topic\n").unwrap();
    git(dir, &["commit", "-am", "topic change"]);
    git(dir, &["switch", "main"]);
    fs::write(
        dir.join(if conflict { "base.txt" } else { "main.txt" }),
        "main\n",
    )
    .unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-m", "main change"]);
    git(dir, &["switch", "topic"]);
}

impl Session {
    fn rebase_onto_main(&self, cx: &mut TestAppContext) {
        self.act(cx, |s, w, cx| {
            let target = s
                .repo
                .as_ref()
                .unwrap()
                .branches
                .iter()
                .find(|branch| branch.name == "main" && !branch.remote)
                .unwrap()
                .clone();
            s.rebase_branch(&target, w, cx)
        });
    }
}

#[gpui_kit::test]
fn rebase_preview_pins_both_tips_then_replays_the_local_commit(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("rebase");
    diverging_branches(&dir, false);
    let initial = git(&dir, &["rev-parse", "topic"]);
    let base = git(&dir, &["rev-parse", "main"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.rebase_onto_main(cx);
    app.answer(cx, "取消");
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), initial);
    app.rebase_onto_main(cx);
    git(&dir, &["branch", "-f", "main", "topic~1"]);
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), initial);
    git(&dir, &["branch", "-f", "main", base.trim()]);
    app.refresh(cx);
    app.rebase_onto_main(cx);
    git(&dir, &["commit", "--allow-empty", "-m", "concurrent"]);
    app.answer(cx, "确定");
    cx.update(|cx| {
        let state = app.view.read(cx);
        assert!(state.failed && state.status.contains("当前提交已变化"));
        assert_eq!(state.history.commits[0].subject, "concurrent");
    });
    assert_eq!(git(&dir, &["rev-parse", "HEAD^"]), initial);
    app.rebase_onto_main(cx);
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert_eq!(s.history.commits[0].subject, "concurrent");
        assert_eq!(s.history.commits[1].subject, "topic change");
        assert_eq!(s.history.commits[2].hash, base.trim());
        assert_eq!(s.repo.as_ref().unwrap().branch, "topic");
    });
    app.rebase_onto_main(cx);
    assert!(app.decision(cx).is_none());
    app.check(cx, |s, _| assert!(s.status.contains("无需变基")));
}

#[gpui_kit::test]
fn rebase_conflict_can_abort_then_retry_resolve_and_continue(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("rebase-conflict");
    diverging_branches(&dir, true);
    let initial = git(&dir, &["rev-parse", "topic"]);
    let base = git(&dir, &["rev-parse", "main"]);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    for abort in [true, false] {
        app.rebase_onto_main(cx);
        app.answer(cx, "确定");
        cx.update(|cx| {
            let s = app.view.read(cx);
            let repo = s.repo.as_ref().unwrap();
            assert_eq!(repo.operation.as_deref(), Some("rebase"), "{}", s.output);
            assert!(repo.files[0].conflicted && repo.detached && !s.layout.hide_right);
        });
        app.click(cx, "continue-operation");
        assert!(app.decision(cx).is_none());
        if abort {
            app.click(cx, "abort-operation");
            app.answer(cx, "确定");
            app.check(cx, |s, _| {
                assert_eq!(s.repo.as_ref().unwrap().branch, "topic")
            });
            assert_eq!(git(&dir, &["rev-parse", "HEAD"]), initial);
        } else {
            app.click(cx, ("file", 0usize));
            app.click(cx, ("take-theirs", 0usize));
            app.click(cx, "accept-merge");
            app.answer(cx, "确定");
            app.click(cx, "continue-operation");
            app.answer(cx, "确定");
            app.check(cx, |s, _| {
                let repo = s.repo.as_ref().unwrap();
                assert_eq!(repo.branch, "topic");
                assert!(repo.operation.is_none() && repo.files.is_empty());
            });
            assert_eq!(git(&dir, &["rev-parse", "HEAD^"]), base);
            assert_eq!(git(&dir, &["show", "HEAD:base.txt"]), "topic\n");
        }
    }
}

#[gpui_kit::test]
fn interactive_plan_pins_original_base_and_rejects_invalid_or_stale_edits(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plan");
    fixture(&dir);
    let base = git(&dir, &["rev-parse", "HEAD"]);
    let mut ids = vec![];
    for name in ["one", "two", "three"] {
        fs::write(dir.join(name), name).unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-m", name]);
        ids.push(git(&dir, &["rev-parse", "HEAD"]).trim().to_owned());
    }
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.act(cx, Workbench::organize);
    app.click(cx, ("fixup", 0usize));
    app.click(cx, "apply-plan");
    assert!(app.decision(cx).is_none());
    for i in 0..3usize {
        app.click(cx, ("drop", i));
    }
    app.click(cx, "apply-plan");
    assert!(app.decision(cx).is_none());
    app.click(cx, "plan-reset");
    app.click(cx, ("later", 0usize));
    app.click(cx, ("fixup", 1usize));
    app.click(cx, ("drop", 2usize));
    app.click(cx, "apply-plan");
    app.answer(cx, "取消");
    app.check(cx, |s, _| {
        let Some(Page::Organize(plan)) = &s.management else {
            panic!()
        };
        let Some(super::GitOperation::Rebase {
            expected_target,
            expected_head,
            plan,
            ..
        }) = plan.operation()
        else {
            panic!()
        };
        assert_eq!(expected_target, base.trim());
        assert_eq!(expected_head, ids[2]);
        assert_eq!(
            plan,
            vec![
                ("pick".into(), ids[1].clone()),
                ("fixup".into(), ids[0].clone()),
                ("drop".into(), ids[2].clone())
            ]
        );
    });
    app.click(cx, "apply-plan");
    fs::write(dir.join("changed"), "external").unwrap();
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]).trim(), ids[2]);
    assert!(dir.join("changed").exists());
}

#[gpui_kit::test]
fn bulk_cleanup_protects_favorites_worktrees_and_checks_all_tips_first(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("branches");
    fixture(&dir);
    for name in ["a", "b", "saved", "occupied"] {
        git(&dir, &["branch", name]);
    }
    let tree = tmp.path().join("other");
    git(
        &dir,
        &["worktree", "add", tree.to_str().unwrap(), "occupied"],
    );
    git(&dir, &["switch", "-c", "unmerged"]);
    git(&dir, &["commit", "--allow-empty", "-m", "unmerged"]);
    git(&dir, &["switch", "main"]);
    git(&dir, &["commit", "--allow-empty", "-m", "new tip"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.change_menu(cx, "section/local", "本地分支管理");
    app.click(cx, "clean-saved");
    app.click(cx, "star-saved");
    for name in [
        "clean-main",
        "clean-unmerged",
        "clean-occupied",
        "clean-saved",
    ] {
        app.click(cx, name);
    }
    app.click(cx, "cleanup-branches");
    assert!(app.decision(cx).is_none());
    app.click(cx, "clean-a");
    app.click(cx, "clean-b");
    app.click(cx, "cleanup-branches");
    app.answer(cx, "取消");
    app.click(cx, "cleanup-branches");
    git(&dir, &["branch", "-f", "b", "main"]);
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(
        git(&dir, &["rev-parse", "a"]),
        git(&dir, &["rev-parse", "main~"])
    );
    app.click(cx, "clean-a");
    app.click(cx, "clean-b");
    app.click(cx, "cleanup-branches");
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        let names = s
            .repo
            .as_ref()
            .unwrap()
            .branches
            .iter()
            .map(|b| b.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["main", "occupied", "saved", "unmerged"]);
    });
    app.input(cx, "local-filter", "occup");
    app.frame(cx, |w, _| {
        assert!(w.find("clean-occupied").visible());
        assert!(w.try_find("clean-main").is_none());
    });
}

#[gpui_kit::test]
fn checkout_and_rename_keep_favorites_and_recents_scoped_to_the_repository(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("rename");
    let config = tmp.path().join("config");
    fixture(&dir);
    git(&dir, &["branch", "topic"]);
    let app = Session::new(cx, &config, Some(&dir));
    app.act(cx, |s, w, cx| s.manage(Request::Branches, w, cx));
    app.click(cx, "star-topic");
    app.click(cx, "switch-topic");
    let (_, branch) = app.branch(cx, "topic");
    app.act(cx, |s, w, cx| s.rename_branch(branch.clone(), w, cx));
    app.input(cx, "branch-name", "main");
    app.click(cx, "ok");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    app.act(cx, |s, w, cx| s.rename_branch(branch, w, cx));
    app.input(cx, "branch-name", "feature/next");
    app.click(cx, "ok");
    let prefs = Preferences::load(Some(config));
    app.check(cx, |s, _| {
        let repo = s.repo.as_ref().unwrap();
        assert_eq!(repo.branch, "feature/next");
        assert_eq!(prefs.recent_branches[&repo.path], ["feature/next"]);
        let set = &prefs.favorite_branches[&repo.path];
        assert!(set.contains("refs/heads/feature/next"));
        assert!(!set.contains("refs/heads/topic"));
    });
}

#[gpui_kit::test]
fn remotes_edit_separate_urls_pin_target_and_guard_removal(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    let bare = tmp.path().join("local origin.git");
    fixture(&dir);
    git(tmp.path(), &["init", "--bare", bare.to_str().unwrap()]);
    let config = tmp.path().join("config");
    let app = Session::new(cx, &config, Some(&dir));
    app.frame(cx, |w, _| {
        assert!(w.try_find("push-target").is_none());
        assert_eq!(w.find("push").disabled(), Some(true));
    });
    app.act(cx, |s, w, cx| {
        s.manage(super::management::Request::Remotes, w, cx)
    });
    app.click(cx, "add-remote");
    app.frame(cx, |w, _| {
        assert_eq!(w.find("remote-name").value(), Some("origin"));
        assert!(w.try_find("browse-fetch").is_none());
        assert!(w.try_find("browse-push").is_none());
    });
    app.input(cx, "remote-fetch", &super::git::display_path(&bare));
    app.input(cx, "remote-push", "ssh://git@example.invalid/project");
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        let r = &s.repo.as_ref().unwrap().remotes[0];
        assert_eq!(r.name, "origin");
        assert_eq!(r.url, super::git::display_path(&bare));
        assert_eq!(r.push_url, "ssh://git@example.invalid/project");
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find("push-target").is_none());
        assert!(w.try_find(("remote-branches", 0usize)).is_none());
        for (id, tip) in [
            ("edit-remote", "编辑远程库"),
            ("remove-remote", "移除远程库"),
            ("fetch-credential", "管理提取地址的凭据"),
            ("push-credential", "管理推送地址的凭据"),
        ] {
            let button = w.find((id, 0usize));
            assert_eq!(button.label(), Some(tip));
            let size = button.bounds().size;
            assert_eq!(size.width, size.height);
        }
    });
    app.act(cx, |s, _, cx| {
        s.toggle_favorite("refs/remotes/origin/feature/search", cx);
        s.toggle_favorite("refs/remotes/origin2/main", cx);
        s.layout.collapsed.insert("refs/remotes/origin".into());
        s.prefs
            .push_remotes
            .insert(s.repo.as_ref().unwrap().path.clone(), "origin".into());
        s.persist(cx);
    });
    app.click(cx, ("edit-remote", 0usize));
    app.input(cx, "remote-name", "mirror");
    app.frame(cx, |w, cx| {
        w.click("remote-push", cx);
        w.press("secondary-a", cx);
        w.press("backspace", cx);
    });
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        let repo = s.repo.as_ref().unwrap();
        assert_eq!(repo.remotes[0].name, "mirror");
        assert!(s.layout.collapsed.contains("refs/remotes/mirror"));
        assert!(
            s.prefs.favorite_branches[&repo.path].contains("refs/remotes/mirror/feature/search")
        );
        assert_eq!(repo.remotes[0].push_url, repo.remotes[0].url);
        assert_eq!(
            Preferences::load(Some(config.clone())).push_remotes[&repo.path],
            "mirror"
        );
    });
    app.frame(cx, |w, cx| {
        assert_eq!(
            w.find(("fetch-credential", 0usize)).label(),
            Some("管理远程库凭据")
        );
        assert!(w.try_find(("push-credential", 0usize)).is_none());
        w.click(("edit-remote", 0usize), cx);
    });
    app.frame(cx, |w, cx| {
        assert_eq!(w.find("remote-name").value(), Some("mirror"));
        assert!(w.try_find("browse-fetch").is_none());
        assert!(w.try_find("browse-push").is_none());
        w.press("escape", cx);
    });
    app.click(cx, ("remove-remote", 0usize));
    app.answer(cx, "取消");
    app.click(cx, ("remove-remote", 0usize));
    git(
        &dir,
        &[
            "remote",
            "set-url",
            "mirror",
            "ssh://git@example.invalid/changed",
        ],
    );
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(
        git(&dir, &["remote", "get-url", "mirror"]).trim(),
        "ssh://git@example.invalid/changed"
    );
    app.click(cx, ("remove-remote", 0usize));
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.repo.as_ref().unwrap().remotes.is_empty());
        assert!(s.prefs.push_remotes.is_empty());
        assert!(!s.layout.collapsed.contains("refs/remotes/mirror"));
        let favorites = &s.prefs.favorite_branches[&s.repo.as_ref().unwrap().path];
        assert_eq!(favorites.len(), 1);
        assert!(favorites.contains("refs/remotes/origin2/main"));
    });
    assert!(bare.join("HEAD").is_file());
}

#[gpui_kit::test]
fn remote_editor_rejects_embedded_password_and_stale_edits(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    fixture(&dir);
    git(
        &dir,
        &["remote", "add", "origin", "https://example.invalid/one"],
    );
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.manage(super::management::Request::Remotes, w, cx)
    });
    app.click(cx, ("edit-remote", 0usize));
    app.input(
        cx,
        "remote-fetch",
        "https://fake:invalid-example-value@example.invalid/two",
    );
    app.click(cx, "ok");
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed && s.status.contains("嵌入凭据"));
        assert!(!s.output.contains("invalid-example-value"));
    });
    assert_eq!(
        git(&dir, &["remote", "get-url", "origin"]).trim(),
        "https://example.invalid/one"
    );
    app.click(cx, ("edit-remote", 0usize));
    app.input(cx, "remote-name", "backup");
    git(
        &dir,
        &[
            "remote",
            "set-url",
            "origin",
            "https://example.invalid/three",
        ],
    );
    app.click(cx, "ok");
    cx.update(|cx| assert!(app.view.read(cx).status.contains("地址已变化")));
    assert_eq!(
        git(&dir, &["remote", "get-url", "origin"]).trim(),
        "https://example.invalid/three"
    );
}

#[gpui_kit::test]
fn remote_credential_is_scoped_to_the_push_url_and_removed(cx: &mut TestAppContext) {
    use super::git::{remote_credential, remove_credential};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    let config = tmp.path().join("config");
    fixture(&dir);
    git(
        &dir,
        &["remote", "add", "origin", "https://example.invalid/read"],
    );
    git(
        &dir,
        &[
            "remote",
            "set-url",
            "--push",
            "origin",
            "https://example.invalid/write",
        ],
    );
    struct Cleanup<'a>(&'a Path);
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            for push in [true, false] {
                let _ = remove_credential(self.0, "origin", push);
            }
        }
    }
    let _cleanup = Cleanup(&dir);
    let app = Session::new(cx, &config, Some(&dir));
    app.act(cx, |s, w, cx| {
        s.manage(super::management::Request::Remotes, w, cx)
    });
    app.click(cx, ("push-credential", 0usize));
    app.input(cx, "credential-user", "fixture");
    let fake = "temporary-test-credential";
    app.input(cx, "credential-password", fake);
    app.click(cx, "ok");
    app.check(cx, |s, _| assert!(!s.output.contains(fake)));
    assert!(
        !fs::read_to_string(config.join("native-ui.json"))
            .unwrap()
            .contains(fake)
    );
    assert!(!remote_credential(&dir, "origin", false).unwrap().saved);
    let info = remote_credential(&dir, "origin", true).unwrap();
    assert!(info.saved && info.username == "fixture");
    app.click(cx, ("push-credential", 0usize));
    app.click(cx, "remove-credential");
    app.answer(cx, "取消");
    assert!(remote_credential(&dir, "origin", true).unwrap().saved);
    app.click(cx, ("push-credential", 0usize));
    app.click(cx, "remove-credential");
    app.answer(cx, "确定");
    assert!(!remote_credential(&dir, "origin", true).unwrap().saved);
    app.check(cx, |s, _| assert!(!s.output.contains(fake)));
}

#[gpui_kit::test]
fn unpublished_branch_counts_follow_selection_without_a_remote(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    fixture(&dir);
    git(&dir, &["switch", "-c", "feature/topic"]);
    for text in ["first", "second"] {
        fs::write(dir.join("base.txt"), text).unwrap();
        git(&dir, &["commit", "-am", text]);
    }
    git(&dir, &["switch", "main"]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let (topic, _) = app.branch(cx, "feature/topic");
    let (main, _) = app.branch(cx, "main");
    let counts = "feature/topic · 传入 0，传出 2";
    app.frame(cx, |w, cx| {
        assert!(w.try_find("theme").is_none());
        let path = w.find("repository-path");
        assert_eq!(
            path.label(),
            Some(app.view.read(cx).repo.as_ref().unwrap().path.as_str())
        );
        assert!(path.visible() && path.bounds().origin.y >= px(770.));
        assert!(w.try_find("selected-branch-sync").is_none());
        let badge = w.within(("branch", topic)).find("sync-feature/topic");
        assert!(badge.visible());
        assert_eq!(badge.label(), Some(counts));
    });
    app.click(cx, ("branch", topic));
    app.frame(cx, |w, _| {
        let sync = w.find("selected-branch-sync");
        assert!(sync.visible() && sync.bounds().origin.y >= px(770.));
        assert_eq!(sync.label(), Some(counts));
        for i in 0..2 {
            assert!(w.find(("outgoing", i as usize)).visible());
        }
    });
    app.click(cx, ("branch", main));
    app.frame(cx, |w, _| {
        assert!(w.try_find("selected-branch-sync").is_none());
        assert!(w.find("sync-feature/topic").visible());
    });
    // A terminal can advance the branch while the workbench stays focused.
    let next = git(
        &dir,
        &[
            "commit-tree",
            "feature/topic^{tree}",
            "-p",
            "feature/topic",
            "-m",
            "third",
        ],
    );
    git(
        &dir,
        &["update-ref", "refs/heads/feature/topic", next.trim()],
    );
    app.click(cx, ("branch", topic));
    app.frame(cx, |w, _| {
        assert!(w.find(("outgoing", 2usize)).visible());
        for id in ["selected-branch-sync", "sync-feature/topic"] {
            assert_eq!(w.find(id).label(), Some("feature/topic · 传入 0，传出 3"));
        }
    });
    assert_eq!(git(&dir, &["branch", "--show-current"]).trim(), "main");
}

#[gpui_kit::test]
fn selected_branch_sync_marks_history_and_keeps_checkout_untouched(cx: &mut TestAppContext) {
    use super::{branch_sync::Action, history::Direction};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    let bare = tmp.path().join("origin.git");
    let peer = tmp.path().join("peer");
    fixture(&dir);
    git(
        tmp.path(),
        &["init", "--bare", "-b", "shared", bare.to_str().unwrap()],
    );
    git(&dir, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git(&dir, &["push", "origin", "main:shared", "main:untouched"]);
    git(&dir, &["branch", "--track", "topic", "origin/shared"]);
    git(
        tmp.path(),
        &["clone", bare.to_str().unwrap(), peer.to_str().unwrap()],
    );
    identity(&peer);
    fs::write(peer.join("incoming.txt"), "upstream\n").unwrap();
    git(&peer, &["add", "."]);
    git(&peer, &["commit", "-m", "from peer"]);
    git(&peer, &["push", "origin", "shared", "shared:untouched"]);
    let incoming = git(&peer, &["rev-parse", "HEAD"]).trim().to_owned();
    let base = git(&dir, &["rev-parse", "HEAD"]);
    fs::write(dir.join("base.txt"), "my edit\n").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let (i, topic) = app.branch(cx, "topic");
    app.click(cx, ("branch", i));
    app.act(cx, |s, w, cx| s.sync_branch(&topic, Action::Fetch, w, cx));
    app.check(cx, |s, _| {
        assert_eq!(s.history.revision.as_deref(), Some("refs/heads/topic"));
        assert_eq!(s.history.markers.get(&incoming), Some(&Direction::Incoming));
        assert_eq!(s.history.commits[0].hash, incoming);
    });
    app.frame(cx, |w, _| {
        assert!(w.find(("incoming", 0usize)).visible());
        for id in ["selected-branch-sync", "sync-topic"] {
            assert_eq!(w.find(id).label(), Some("topic · 传入 1，传出 0"));
        }
    });
    assert_eq!(git(&dir, &["rev-parse", "topic"]), base);
    assert_eq!(git(&dir, &["rev-parse", "origin/untouched"]), base);
    app.act(cx, |s, w, cx| s.sync_branch(&topic, Action::Pull, w, cx));
    app.answer(cx, "取消");
    assert_eq!(git(&dir, &["rev-parse", "topic"]), base);
    app.act(cx, |s, w, cx| s.sync_branch(&topic, Action::Pull, w, cx));
    app.answer(cx, "确定");
    app.check(cx, |s, _| {
        assert!(s.history.markers.is_empty());
        assert_eq!(s.repo.as_ref().unwrap().branch, "main");
    });
    app.frame(cx, |w, _| {
        assert!(w.try_find("sync-topic").is_none());
        assert_eq!(
            w.find("selected-branch-sync").label(),
            Some("topic · 传入 0，传出 0")
        );
    });
    assert_eq!(git(&dir, &["rev-parse", "topic"]).trim(), incoming);
    assert!(!dir.join("incoming.txt").exists());
    let next = git(
        &dir,
        &[
            "commit-tree",
            "topic^{tree}",
            "-p",
            "topic",
            "-m",
            "from local",
        ],
    )
    .trim()
    .to_owned();
    git(&dir, &["update-ref", "refs/heads/topic", &next, &incoming]);
    app.refresh(cx);
    app.frame(cx, |w, _| {
        assert!(w.find(("outgoing", 0usize)).visible());
        for id in ["selected-branch-sync", "sync-topic"] {
            assert_eq!(w.find(id).label(), Some("topic · 传入 0，传出 1"));
        }
    });
    let (_, topic) = app.branch(cx, "topic");
    app.act(cx, |s, w, cx| s.sync_branch(&topic, Action::Push, w, cx));
    app.answer(cx, "确定");
    app.check(cx, |s, _| assert!(s.history.markers.is_empty()));
    assert_eq!(git(&bare, &["rev-parse", "shared"]).trim(), next);
    assert_eq!(git(&bare, &["branch", "--list", "topic"]), "");
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), base);
    assert_eq!(
        fs::read_to_string(dir.join("base.txt")).unwrap(),
        "my edit\n"
    );
}

#[gpui_kit::test]
fn selected_branch_sync_rejects_changed_push_url_or_tip(cx: &mut TestAppContext) {
    use super::branch_sync::Action;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    let bare = tmp.path().join("origin.git");
    let other = tmp.path().join("other.git");
    fixture(&dir);
    for remote in [&bare, &other] {
        git(tmp.path(), &["init", "--bare", remote.to_str().unwrap()]);
    }
    git(&dir, &["branch", "topic"]);
    git(&dir, &["commit", "--allow-empty", "-m", "second"]);
    git(&dir, &["remote", "add", "origin", bare.to_str().unwrap()]);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let (_, topic) = app.branch(cx, "topic");
    for change in ["url", "tip"] {
        app.act(cx, |s, w, cx| s.sync_branch(&topic, Action::Push, w, cx));
        if change == "url" {
            git(
                &dir,
                &[
                    "remote",
                    "set-url",
                    "--push",
                    "origin",
                    other.to_str().unwrap(),
                ],
            );
        } else {
            git(&dir, &["branch", "-f", "topic", "main"]);
        }
        app.answer(cx, "确定");
        cx.update(|cx| assert!(app.view.read(cx).status.contains("同步目标已变化")));
    }
    for remote in [&bare, &other] {
        assert!(git(remote, &["branch", "--list"]).is_empty());
    }
}

#[gpui_kit::test]
fn remote_branch_query_fetches_one_and_guards_local_and_server_deletion(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    let peer = tmp.path().join("peer");
    let bare = tmp.path().join("origin.git");
    fixture(&peer);
    git(
        tmp.path(),
        &["init", "--bare", "-b", "main", bare.to_str().unwrap()],
    );
    git(&peer, &["remote", "add", "origin", bare.to_str().unwrap()]);
    git(
        &peer,
        &[
            "push",
            "origin",
            "main",
            "main:topic/nested",
            "main:untouched",
        ],
    );
    git(
        tmp.path(),
        &[
            "clone",
            "--single-branch",
            bare.to_str().unwrap(),
            dir.to_str().unwrap(),
        ],
    );
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    let query = |cx: &mut TestAppContext| {
        app.act(cx, |s, w, cx| {
            s.manage(super::management::Request::Remotes, w, cx)
        });
        app.change_menu(cx, ("remote-card", 0usize), "查看远程分支");
        app.input(cx, "remote-filter", "nested");
    };
    let advance = || {
        git(&peer, &["commit", "--allow-empty", "-m", "advance"]);
        git(
            &peer,
            &["push", "origin", "main:topic/nested", "main:untouched"],
        );
    };
    query(cx);
    app.frame(cx, |w, _| {
        assert!(w.find(("fetch-remote-branch", 1usize)).visible());
        assert!(w.try_find(("fetch-remote-branch", 0usize)).is_none());
    });
    app.click(cx, ("fetch-remote-branch", 1usize));
    app.check(cx, |s, _| {
        assert_eq!(
            s.history.revision.as_deref(),
            Some("refs/remotes/origin/topic/nested")
        );
        assert_eq!(s.repo.as_ref().unwrap().branch, "main");
    });
    assert!(git(&dir, &["branch", "-r", "--list", "origin/untouched"]).is_empty());
    let (_, tracked) = app.branch(cx, "origin/topic/nested");
    advance();
    query(cx);
    app.click(cx, ("fetch-remote-branch", 1usize));
    assert_eq!(
        git(&dir, &["rev-parse", "origin/topic/nested"]),
        git(&peer, &["rev-parse", "HEAD"])
    );
    app.act(cx, |s, w, cx| s.remove_tracking_branch(tracked, w, cx));
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    app.refresh(cx);
    let (_, tracked) = app.branch(cx, "origin/topic/nested");
    app.act(cx, |s, w, cx| s.remove_tracking_branch(tracked, w, cx));
    app.answer(cx, "确定");
    app.check(cx, |s, _| assert!(s.history.revision.is_none()));
    assert!(git(&dir, &["branch", "-r", "--list", "origin/topic/nested"]).is_empty());
    assert_eq!(
        git(&bare, &["rev-parse", "topic/nested"]),
        git(&peer, &["rev-parse", "HEAD"])
    );
    query(cx);
    app.click(cx, ("delete-remote-branch", 1usize));
    advance();
    app.answer(cx, "确定");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    assert_eq!(
        git(&bare, &["rev-parse", "topic/nested"]),
        git(&peer, &["rev-parse", "HEAD"])
    );
    query(cx);
    app.click(cx, ("delete-remote-branch", 1usize));
    app.answer(cx, "取消");
    app.click(cx, ("delete-remote-branch", 1usize));
    app.answer(cx, "确定");
    app.check(cx, |s, _| assert_eq!(s.status, "删除远程分支"));
    assert!(git(&bare, &["branch", "--list", "topic/nested"]).is_empty());
    assert_eq!(
        git(&bare, &["rev-parse", "untouched"]),
        git(&peer, &["rev-parse", "HEAD"])
    );
    assert_eq!(
        git(&dir, &["rev-parse", "HEAD"]),
        git(&bare, &["rev-parse", "main"])
    );
}

#[gpui_kit::test]
fn bulk_cleanup_partial_failure_keeps_only_existing_recents(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("repo");
    let config = tmp.path().join("config");
    fixture(&dir);
    for branch in ["a", "b"] {
        git(&dir, &["branch", branch]);
    }
    let app = Session::new(cx, &config, Some(&dir));
    app.act(cx, |s, w, cx| {
        let path = &s.repo.as_ref().unwrap().path;
        s.prefs.remember_branch(path, "a");
        s.prefs.remember_branch(path, "b");
        s.persist(cx);
        s.manage(Request::Branches, w, cx);
    });
    app.click(cx, "clean-a");
    app.click(cx, "clean-b");
    app.click(cx, "cleanup-branches");
    let lock = dir.join(".git/refs/heads/b.lock");
    fs::write(&lock, "temporary test lock").unwrap();
    app.answer(cx, "确定");
    cx.update(|cx| {
        let s = app.view.read(cx);
        assert!(s.failed && s.status.contains("已删除 1 项"));
        let prefs = Preferences::load(Some(config));
        assert_eq!(prefs.recent_branches[&s.repo.as_ref().unwrap().path], ["b"]);
    });
    assert!(lock.exists());
    assert_eq!(
        git(&dir, &["branch", "--format=%(refname:short)"]),
        "b\nmain\n"
    );
}
