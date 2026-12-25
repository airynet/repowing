use super::*;

fn deleted_branch(dir: &Path) -> (String, String) {
    fixture(dir);
    fs::write(dir.join("base.txt"), "project\n").unwrap();
    git(dir, &["commit", "-am", "更新项目配置"]);
    let main = git(dir, &["rev-parse", "HEAD"]);
    git(dir, &["switch", "-c", "feature/login"]);
    for (body, message) in [
        ("login", "调整登录页布局"),
        ("validation", "增加登录表单校验"),
        ("retry", "修复登录超时后无法重试的问题"),
    ] {
        fs::write(dir.join("base.txt"), body).unwrap();
        git(dir, &["commit", "-am", message]);
        if body == "login" {
            git(dir, &["switch", "main"]);
            git(dir, &["switch", "feature/login"]);
        }
    }
    let tip = git(dir, &["rev-parse", "HEAD"]);
    git(dir, &["switch", "main"]);
    git(dir, &["branch", "-D", "feature/login"]);
    (main.trim().to_owned(), tip.trim().to_owned())
}

fn pick_operation(app: &Session, cx: &mut TestAppContext, name: &str) {
    app.click(cx, "log-operation");
    app.frame(cx, |w, cx| {
        let mut menu = w.within("popup-menu");
        let item = menu.find_by_label(name);
        menu.click(item.path().last().unwrap().clone(), cx);
    });
}

#[gpui_kit::test]
fn reflog_switch_filter_recovers_deleted_branch_from_the_selected_side(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    let (main, tip) = deleted_branch(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.manage(Request::Log(Default::default()), w, cx)
    });
    app.input(cx, "log-search", "FEATURE/Login");
    pick_operation(&app, cx, "切换分支");
    app.check(cx, |s, _| {
        let Some(Page::Log(log)) = &s.management else {
            panic!()
        };
        assert_eq!(log.page(), &[0, 3, 4, 6]);
        assert_eq!(log.at(0).entry.hash, main);
        assert_eq!(log.at(0).entry.before.as_ref(), Some(&tip));
    });
    app.click(cx, ("reflog-entry", 0usize));
    app.click(cx, "recover-branch");
    assert!(app.decision(cx).is_none());
    app.click(cx, "log-after");
    app.check(cx, |s, _| {
        assert_eq!(s.selected.as_ref().unwrap().commit.hash, main)
    });
    app.click(cx, "log-before");
    app.check(cx, |s, _| {
        assert_eq!(s.selected.as_ref().unwrap().commit.hash, tip)
    });
    app.click(cx, "recover-branch");
    app.click(cx, "ok");
    app.check(cx, |s, _| {
        assert_eq!(s.repo.as_ref().unwrap().branch, "main")
    });
    assert_eq!(git(&dir, &["rev-parse", "feature/login"]).trim(), tip);
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]).trim(), main);
}

#[gpui_kit::test]
fn reflog_search_filters_before_paging_resets_selection_and_keeps_its_query(
    cx: &mut TestAppContext,
) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    let (_, tip) = deleted_branch(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.manage(Request::Log(Default::default()), w, cx)
    });
    app.input(cx, "log-search", "超时后");
    pick_operation(&app, cx, "提交");
    let check_hit = |s: &Workbench, cx: &App| {
        let Some(Page::Log(log)) = &s.management else {
            panic!()
        };
        assert_eq!(s.reflog_filter.read(cx).value().as_str(), "超时后");
        assert_eq!(log.page(), &[1]);
        assert_eq!(log.at(log.page()[0]).entry.hash, tip);
    };
    app.check(cx, check_hit);
    app.click(cx, "reload-management");
    app.check(cx, check_hit);
    app.click(cx, ("reflog-entry", 0usize));
    app.check(cx, |s, _| {
        assert_eq!(s.selected.as_ref().unwrap().commit.hash, tip)
    });
    app.input(cx, "log-search", "[.*]");
    app.check(cx, |s, _| {
        let Some(Page::Log(log)) = &s.management else {
            panic!()
        };
        assert!(log.page().is_empty());
        assert!(s.selected.is_none());
    });
    app.click(cx, "recover-branch");
    assert!(app.decision(cx).is_none());
    app.input(cx, "log-search", &tip[..10]);
    pick_operation(&app, cx, "切换分支");
    app.check(cx, |s, _| {
        let Some(Page::Log(log)) = &s.management else {
            panic!()
        };
        assert_eq!(log.page(), &[0]);
    });
}

#[gpui_kit::test]
fn reflog_responsive_controls_and_expansion_stay_in_the_center(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("work");
    deleted_branch(&dir);
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| {
        s.manage(Request::Log(Default::default()), w, cx)
    });
    app.click(cx, ("reflog-entry", 0usize));
    for (width, narrow) in [(1380., false), (1050., true)] {
        cx.simulate_window_resize(app.handle.into(), size(px(width), px(680.)));
        for _ in 0..3 {
            app.frame(cx, |w, cx| {
                w.simulate_next_frame(cx);
            });
        }
        app.frame(cx, |w, _| {
            let center = w.find("middle-panel").bounds();
            let bottom = w.find("logs").bounds().top();
            let source = w.find("log-source").bounds();
            let search = w.find("log-search").bounds();
            assert_eq!(
                search.top() >= source.bottom(),
                narrow,
                "{source:?} {search:?}"
            );
            for id in [
                "log-source",
                "log-operation",
                "log-search",
                "log-before",
                "log-after",
                "recover-branch",
                "log-prev",
                "log-next",
            ] {
                let b = w.find(id).bounds();
                assert!(
                    b.left() >= center.left()
                        && b.right() <= center.right()
                        && b.bottom() <= bottom,
                    "{id}: {b:?}"
                );
            }
        });
    }
}
