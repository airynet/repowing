use super::*;
use crate::workbench::terminal::Snapshot;
use std::time::{Duration, Instant};

fn wait_for_terminal(
    app: &Session,
    cx: &mut TestAppContext,
    matches: impl Fn(&Snapshot) -> bool,
) -> Snapshot {
    let deadline = Instant::now() + Duration::from_secs(25);
    loop {
        cx.executor().advance_clock(Duration::from_millis(25));
        app.frame(cx, |_, _| {});
        let state = cx.update(|cx| {
            app.view
                .read(cx)
                .terminal_snapshot(cx)
                .expect("no active terminal")
        });
        if matches(&state) {
            return state;
        }
        assert!(
            Instant::now() < deadline && !state.ended,
            "unexpected terminal state: {state:?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn enter(app: &Session, cx: &mut TestAppContext, line: &str) {
    app.input(cx, "terminal-input", line);
    app.frame(cx, |w, cx| w.press("enter", cx));
}

#[gpui_kit::test]
fn boundaries_terminal_load_resize_reopen_and_ime(cx: &mut TestAppContext) {
    use gpui_kit::{EntityInputHandler, Focusable};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("busy");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    for _ in 0..3 {
        app.click(cx, "new-terminal");
        wait_for_terminal(&app, cx, |s| s.ready);
        app.click(cx, ("terminal-close", 1usize));
    }
    app.click(cx, "new-terminal");
    wait_for_terminal(&app, cx, |s| s.ready);
    app.click(cx, "terminal-input");
    let input = cx.update(|cx| app.view.read(cx).terminal_input(cx));
    app.frame(cx, |w, cx| {
        input.update(cx, |i, cx| {
            assert!(i.focus_handle(cx).is_focused(w));
            i.replace_and_mark_text_in_range(None, "ci", Some(2..2), w, cx);
        })
    });
    app.frame(cx, |w, cx| w.press("enter", cx));
    app.check(cx, |s, cx| {
        let v = s.terminal_snapshot(cx).unwrap();
        assert!(v.ready && v.input == "ci");
    });
    app.frame(cx, |w, cx| {
        input.update(cx, |i, cx| i.replace_text_in_range(None, "词", w, cx))
    });
    enter(
        &app,
        cx,
        "1..5000 | ForEach-Object { '中文输出-' + $_ }; 'DONE-' + 'LOAD'",
    );
    for n in 0..16 {
        app.act(cx, |s, _, cx| {
            s.layout.output_height = Some(if n % 2 == 0 { 185. } else { 310. });
            s.layout_id += 1;
            cx.notify();
        });
    }
    wait_for_terminal(&app, cx, |s| s.ready && s.screen.contains("DONE-LOAD"));
    app.frame(cx, |w, cx| w.press("pageup", cx));
    wait_for_terminal(&app, cx, |s| s.scroll > 0 && s.screen.contains("中文输出-"));
    app.click(cx, ("terminal-close", 1usize));
    app.check(cx, |s, cx| assert!(s.pending_terminals(cx).is_empty()));
}

#[gpui_kit::test]
fn terminal_shortcuts_update_live_across_completion_history_and_restart(cx: &mut TestAppContext) {
    use crate::shortcuts::Shortcut::*;
    use gpui_kit::base::{ReduceMotionPreference, set_reduce_motion_preference};
    use gpui_kit::test::TestQueryExt;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("live");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "new-terminal");
    wait_for_terminal(&app, cx, |s| s.ready);
    app.act(cx, Workbench::open_settings);
    app.click(cx, "settings-shortcuts");
    for (action, key) in [
        (OpenTerminal, "f1"),
        (TerminalSuggestions, "f2"),
        (TerminalPrevious, "f3"),
        (TerminalNext, "f4"),
        (TerminalAccept, "f5"),
        (TerminalAcceptPrediction, "f6"),
        (TerminalDismiss, "f7"),
        (TerminalExecute, "f9"),
        (TerminalInterrupt, "f10"),
    ] {
        shortcuts::record(&app, cx, action, key);
    }
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        assert_eq!(s.prefs.shortcuts.display(OpenTerminal), "F1")
    });
    app.click(cx, "show-logs");
    let press = |cx: &mut TestAppContext, key| app.frame(cx, |w, cx| w.press(key, cx));
    let check = |cx: &mut TestAppContext, expected: &str| {
        app.check(cx, |s, cx| {
            let state = s.terminal_snapshot(cx).unwrap();
            assert!(state.ready);
            assert_eq!(state.input, expected);
        })
    };
    press(cx, "f1");
    app.frame(cx, |w, _| assert!(w.find("terminal-input").visible()));
    app.input(cx, "terminal-input", "git sta");
    press(cx, "f2");
    app.frame(cx, |w, _| {
        assert!(w.find(("terminal-choice", 0usize)).visible())
    });
    press(cx, "f7");
    app.frame(cx, |w, _| {
        assert!(w.try_find(("terminal-choice", 0usize)).is_none())
    });
    press(cx, "f2");
    press(cx, "right");
    check(cx, "git sta");
    press(cx, "f6");
    check(cx, "git status ");
    app.input(cx, "terminal-input", "git sw");
    press(cx, "f2");
    press(cx, "f5");
    check(cx, "git switch ");
    let line = "'OK-' + 'LIVE'";
    app.input(cx, "terminal-input", line);
    press(cx, "enter");
    check(cx, line);
    press(cx, "f9");
    wait_for_terminal(&app, cx, |s| s.ready && s.screen.contains("OK-LIVE"));
    app.input(cx, "terminal-input", "draft");
    press(cx, "up");
    check(cx, "draft");
    press(cx, "f3");
    check(cx, line);
    press(cx, "f4");
    check(cx, "draft");
    app.input(
        cx,
        "terminal-input",
        "'IN-' + 'PROGRESS'; Start-Sleep -Seconds 60",
    );
    press(cx, "f9");
    wait_for_terminal(&app, cx, |s| s.screen.contains("IN-PROGRESS"));
    press(cx, "f10");
    wait_for_terminal(&app, cx, |s| s.ready);
    app.input(cx, "terminal-input", "exit");
    press(cx, "f9");
    wait_for_terminal(&app, cx, |s| s.ended);
    app.act(cx, |s, _, _| {
        s.toasts.show(crate::workbench::Notice::Info, "会话已结束")
    });
    let check_restart = |w: &mut Window, _: &mut App| {
        let toast = w.find_by_label("会话已结束").bounds();
        let restart = w.find("terminal-restart").bounds();
        assert!(toast.bottom() <= restart.top(), "{toast:?}, {restart:?}");
    };
    app.frame(cx, check_restart);
    cx.update(|cx| set_reduce_motion_preference(ReduceMotionPreference::Reduce, cx));
    app.frame(cx, check_restart);
    app.click(cx, "terminal-restart");
    wait_for_terminal(&app, cx, |s| s.ready);
    app.input(cx, "terminal-input", line);
    press(cx, "f9");
    wait_for_terminal(&app, cx, |s| s.ready && s.screen.contains("OK-LIVE"));
    app.click(cx, ("terminal-close", 1usize));
}

#[gpui_kit::test]
fn terminal_completion_inserts_at_caret_without_execution_and_tracks_cwd(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("completion");
    fixture(&dir);
    git(&dir, &["branch", "topic/test"]);
    git(&dir, &["tag", "v1.0"]);
    git(&dir, &["remote", "add", "origin", "unused"]);
    let sub = dir.join("中文 目录");
    fs::create_dir(&sub).unwrap();
    fs::write(sub.join("a'b & sample.txt"), "data").unwrap();
    fs::write(
        sub.join("package.json"),
        r#"{"scripts":{"test:only":"echo hello"}}"#,
    )
    .unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "new-terminal");
    wait_for_terminal(&app, cx, |s| s.ready);
    app.click(cx, "terminal-input");
    for key in ["ctrl-p", "ctrl-shift-p", "ctrl-o"] {
        app.frame(cx, |w, cx| w.press(key, cx));
        app.frame(cx, |w, _| assert!(w.try_find("picker-input").is_none()));
        assert!(!cx.did_prompt_for_paths());
    }
    let complete = |cx: &mut TestAppContext, text: &str, key: &str, expected: &str| {
        app.input(cx, "terminal-input", text);
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.run_until_parked();
        app.frame(cx, |w, cx| {
            assert!(w.find(("terminal-choice", 0usize)).visible(), "{text}");
            if key == "click" {
                w.click(("terminal-choice", 0usize), cx);
            } else {
                w.press(key, cx);
            }
        });
        app.check(cx, |s, cx| {
            let snapshot = s.terminal_snapshot(cx).unwrap();
            assert!(snapshot.ready);
            assert_eq!(snapshot.input, expected);
        });
    };
    complete(cx, "git sta", "tab", "git status ");
    complete(cx, "git switch top", "right", "git switch topic/test ");
    complete(cx, "git push ori", "click", "git push origin ");
    complete(cx, "git log --one", "tab", "git log --oneline ");
    complete(
        cx,
        "git restore --source=v1",
        "tab",
        "git restore --source=v1.0 ",
    );
    app.input(cx, "terminal-input", "git sta --short");
    app.frame(cx, |w, cx| {
        w.press("home", cx);
        for _ in 0..7 {
            w.press("right", cx);
        }
        w.press("ctrl-space", cx);
    });
    app.frame(cx, |w, cx| w.press("tab", cx));
    app.check(cx, |s, cx| {
        assert_eq!(s.terminal_snapshot(cx).unwrap().input, "git status --short")
    });
    complete(cx, "cd 中", "tab", "cd '中文 目录/'");
    app.frame(cx, |w, cx| w.press("enter", cx));
    wait_for_terminal(&app, cx, |s| s.ready && s.cwd.ends_with("中文 目录"));
    complete(
        cx,
        "Get-Content a",
        "tab",
        "Get-Content 'a''b & sample.txt' ",
    );
    complete(cx, "npm run test", "tab", "npm run test:only ");
    app.input(cx, "terminal-input", "git sw");
    app.frame(cx, |w, cx| w.press("escape", cx));
    cx.executor().advance_clock(Duration::from_millis(180));
    app.frame(cx, |w, _| {
        assert!(w.try_find(("terminal-choice", 0usize)).is_none())
    });
    app.click(cx, ("terminal-close", 1usize));
    assert_eq!(git(&dir, &["branch", "--show-current"]).trim(), "main");
}

#[gpui_kit::test]
fn terminal_prediction_follows_cursor_and_read_errors_can_be_dismissed(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("completion");
    fixture(&dir);
    fs::write(dir.join("package.json"), "invalid json").unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "new-terminal");
    wait_for_terminal(&app, cx, |s| s.ready);
    let press = |cx: &mut TestAppContext, key| app.frame(cx, |w, cx| w.press(key, cx));
    let visible = |cx: &mut TestAppContext, yes| {
        app.frame(cx, |w, _| {
            assert_eq!(w.try_find("terminal-prediction").is_some(), yes);
        })
    };
    app.input(cx, "terminal-input", "git sw");
    press(cx, "ctrl-space");
    visible(cx, true);
    press(cx, "left");
    visible(cx, false);
    press(cx, "right");
    visible(cx, true);
    press(cx, "right");
    visible(cx, false);
    app.check(cx, |s, cx| {
        assert_eq!(s.terminal_snapshot(cx).unwrap().input, "git switch ")
    });
    for (line, source) in [("npm run test", "package.json"), ("cd missing/sub", "目录")] {
        app.input(cx, "terminal-input", line);
        press(cx, "ctrl-space");
        app.check(cx, |s, cx| {
            let state = s.terminal_snapshot(cx).unwrap();
            assert!(state.warning.unwrap().contains(source));
            assert!(state.ready && state.message.is_empty());
            assert_eq!(state.input, line);
        });
        press(cx, "escape");
        app.check(cx, |s, cx| {
            assert!(s.terminal_snapshot(cx).unwrap().warning.is_none())
        });
    }
    app.click(cx, ("terminal-close", 1usize));
}

#[gpui_kit::test]
fn terminal_select_output_copies_without_interrupting_running_command(cx: &mut TestAppContext) {
    use gpui_kit::{component::ActiveTheme, point};
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("selection");
    fixture(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.click(cx, "new-terminal");
    wait_for_terminal(&app, cx, |s| s.ready);
    enter(
        &app,
        cx,
        "Clear-Host; 'ABC'+'DEF'; 'GHI'+'JKL'; Start-Sleep -Seconds 60",
    );
    let state = wait_for_terminal(&app, cx, |s| s.screen.contains("ABCDEF\nGHIJKL"));
    let row = state.screen.lines().position(|l| l == "ABCDEF").unwrap() as f32;
    app.frame(cx, |w, cx| {
        let origin = w.find("terminal-screen").bounds().origin;
        let font = f32::from(cx.theme().mono_font_size);
        let start = point(px(1.), px((row + 0.5) * (font + 5.)));
        let mut run = w.text_style().to_run(3);
        run.font = gpui_kit::font("Consolas");
        let width = w
            .text_system()
            .shape_line("GHI".into(), px(font), &[run], None)
            .width;
        let end = point(width, px((row + 1.5) * (font + 5.)));
        w.drag(origin + start, origin + end, cx);
    });
    app.frame(cx, |w, cx| {
        assert!(w.find("copy-selection").visible());
        w.press("ctrl-c", cx);
        let text = cx.read_from_clipboard().unwrap().text().unwrap();
        assert_eq!(text, "ABCDEF\nGHI");
    });
    app.check(cx, |s, cx| assert!(!s.terminal_snapshot(cx).unwrap().ready));
    app.frame(cx, |w, cx| {
        w.press("escape", cx);
        w.press("ctrl-c", cx);
    });
    wait_for_terminal(&app, cx, |s| s.ready);
    app.click(cx, ("terminal-close", 1usize));
}

#[gpui_kit::test]
fn terminal_powershell_chinese_replies_resize_history_and_restart(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("仓库 A");
    fixture(&dir);
    fs::create_dir(dir.join("中文 目录")).unwrap();
    let app = Session::new(cx, &tmp.path().join("prefs"), Some(&dir));
    app.click(cx, "new-terminal");
    let initial = wait_for_terminal(&app, cx, |s| s.ready);
    assert!(initial.message.is_empty());
    assert!(initial.size.0 >= 4 && initial.size.1 > 30);
    app.act(cx, |s, w, cx| s.set_font_px(16, w, cx));
    wait_for_terminal(&app, cx, |s| s.size.1 < initial.size.1);
    app.act(cx, |s, w, cx| s.set_font_px(13, w, cx));
    wait_for_terminal(&app, cx, |s| s.size == initial.size);
    app.act(cx, |s, _, cx| {
        s.layout.output_height = Some(345.);
        s.layout_id += 1;
        cx.notify();
    });
    let resized = wait_for_terminal(&app, cx, |s| s.size.0 > initial.size.0);
    enter(
        &app,
        cx,
        "Set-Location -LiteralPath '中文 目录'; 'ROWS=' + [Console]::WindowHeight",
    );
    let location = wait_for_terminal(&app, cx, |s| {
        s.ready && s.screen.contains(&format!("ROWS={}", resized.size.0))
    });
    assert!(location.cwd.ends_with("中文 目录"), "{location:?}");
    let command = "$a = Read-Host 'REPLY'; '返回=' + $a";
    enter(&app, cx, command);
    wait_for_terminal(&app, cx, |s| s.screen.contains("REPLY: "));
    enter(&app, cx, "测试回答");
    wait_for_terminal(&app, cx, |s| s.ready && s.screen.contains("返回=测试回答"));
    app.input(cx, "terminal-input", "草稿");
    app.frame(cx, |w, cx| w.press("up", cx));
    wait_for_terminal(&app, cx, |s| s.input == command);
    app.frame(cx, |w, cx| w.press("down", cx));
    wait_for_terminal(&app, cx, |s| s.input == "草稿");
    enter(&app, cx, "1..120 | ForEach-Object { 'ROW-' + $_ }");
    wait_for_terminal(&app, cx, |s| s.ready && s.screen.contains("ROW-120"));
    app.frame(cx, |w, cx| w.press("pageup", cx));
    wait_for_terminal(&app, cx, |s| s.scroll > 0 && !s.screen.contains("ROW-120"));
    app.click(cx, "terminal-bottom");
    wait_for_terminal(&app, cx, |s| s.scroll == 0);
    enter(&app, cx, "exit");
    let ended = wait_for_terminal(&app, cx, |s| s.ended);
    assert!(ended.message.contains("退出码 0"), "{ended:?}");
    app.click(cx, "terminal-restart");
    let restarted = wait_for_terminal(&app, cx, |s| s.ready);
    assert!(restarted.cwd.ends_with("仓库 A"));
    app.click(cx, ("terminal-close", 1usize));
    app.frame(cx, |w, _| assert!(w.find("logs").visible()));
}

#[gpui_kit::test]
fn terminal_sessions_survive_switch_and_guard_hidden_running_processes(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("one");
    let other = tmp.path().join("two");
    fixture(&dir);
    fixture(&other);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.frame(cx, |w, cx| w.press("ctrl-\u{60}", cx));
    wait_for_terminal(&app, cx, |s| s.ready);
    app.input(cx, "terminal-input", "first draft");
    app.click(cx, "new-terminal");
    let second = wait_for_terminal(&app, cx, |s| s.ready);
    assert!(second.input.is_empty());
    enter(&app, cx, "'WORK-' + 'START'; Start-Sleep -Seconds 90");
    wait_for_terminal(&app, cx, |s| s.screen.contains("WORK-START"));
    app.input(cx, "terminal-input", "unfinished reply");
    app.click(cx, ("terminal-close", 2usize));
    app.answer(cx, "取消");
    app.click(cx, ("terminal-tab", 1usize));
    wait_for_terminal(&app, cx, |s| s.input == "first draft");
    app.click(cx, "show-logs");
    app.act(cx, |s, w, cx| {
        s.switch(Some(other.to_string_lossy().into_owned()), w, cx)
    });
    app.check(cx, |s, cx| {
        assert!(s.terminal_snapshot(cx).is_none());
        assert_eq!(s.pending_terminals(cx).len(), 1);
    });
    app.act(cx, |s, w, cx| s.exit(w, cx));
    app.answer(cx, "取消");
    app.act(cx, |s, w, cx| {
        s.switch(Some(dir.to_string_lossy().into_owned()), w, cx)
    });
    app.click(cx, ("terminal-tab", 2usize));
    wait_for_terminal(&app, cx, |s| s.input == "unfinished reply");
    app.click(cx, "terminal-input");
    app.frame(cx, |w, cx| {
        w.press("ctrl-a", cx);
        w.press("ctrl-c", cx);
    });
    app.check(cx, |s, cx| {
        let snapshot = s.terminal_snapshot(cx).unwrap();
        assert!(!snapshot.ready);
        assert_eq!(snapshot.input, "unfinished reply");
    });
    app.frame(cx, |w, cx| {
        w.press("end", cx);
        w.press("ctrl-c", cx);
    });
    wait_for_terminal(&app, cx, |s| s.ready && s.input.is_empty());
    enter(&app, cx, "'NEXT-' + 'START'; Start-Sleep -Seconds 90");
    wait_for_terminal(&app, cx, |s| s.screen.contains("NEXT-START"));
    app.click(cx, ("terminal-close", 2usize));
    app.answer(cx, "确定");
    wait_for_terminal(&app, cx, |s| s.input == "first draft");
    app.check(cx, |s, cx| assert!(s.pending_terminals(cx).is_empty()));
    app.click(cx, ("terminal-close", 1usize));
    assert!(git(&dir, &["status", "--porcelain"]).is_empty());
}
