use super::*;
use crate::workbench::GitOperation;
use std::{io::Write, process::Stdio};

fn feed(dir: &Path, args: &[&str], contents: &str) {
    let mut child = Command::new("git")
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(contents.as_bytes())
        .unwrap();
    assert!(child.wait().unwrap().success());
}

#[gpui_kit::test]
fn boundaries_history_reflog_paging_and_fifty_commit_range(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("pages");
    fixture(&dir);
    let mut batch = String::new();
    for i in 1..=220 {
        let parent = if i == 1 {
            "from refs/heads/main^0\n"
        } else {
            ""
        };
        batch.push_str(&format!("commit refs/heads/main\ncommitter T <t@example.invalid> {} +0000\ndata 4\n{i:04}\n{parent}\n",1700000000 + i));
    }
    feed(&dir, &["fast-import", "--quiet"], &batch);
    let log = git(&dir, &["rev-list", "HEAD"]);
    let ids: Vec<_> = log.lines().collect();
    assert_eq!(ids.len(), 221);
    // Write a complete, deterministic reflog for the temporary history only.
    let entries = ids
        .windows(2)
        .rev()
        .enumerate()
        .map(|(i, pair)| {
            format!(
                "{} {} T <t@example.invalid> {} +0000\tstep {i}\n",
                pair[1],
                pair[0],
                1700000000 + i
            )
        })
        .collect::<String>();
    fs::write(dir.join(".git/logs/HEAD"), entries).unwrap();
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    for count in [100, 200, 221] {
        if count > 100 {
            app.click(cx, "more");
        }
        app.check(cx, |s, _| {
            assert_eq!(
                s.history
                    .commits
                    .iter()
                    .map(|c| c.hash.as_str())
                    .collect::<Vec<_>>(),
                ids[..count]
            );
            assert_eq!(s.history.has_more, count < 221);
        });
    }
    app.act(cx, |s, w, cx| {
        s.manage(Request::Log(Default::default()), w, cx)
    });
    for (key, skip) in [("log-next", 100), ("log-next", 200), ("log-prev", 100)] {
        app.click(cx, key);
        app.check(cx, |s, _| {
            let Some(Page::Log(log)) = &s.management else {
                panic!()
            };
            assert_eq!(log.query.offset, skip);
            assert_eq!(log.page().len(), 100.min(220 - skip));
            assert_eq!(log.at(log.page()[0]).entry.hash, ids[skip]);
        });
    }
    for query in [
        "HEAD@{213}".to_string(),
        ids[213].to_ascii_uppercase(),
        ids[213][..10].to_string(),
        "step 6".into(),
    ] {
        app.input(cx, "log-search", &query);
        app.check(cx, |s, _| {
            let Some(Page::Log(log)) = &s.management else {
                panic!()
            };
            assert_eq!(log.query.offset, 0);
            assert!(log.page().contains(&213), "{query}");
        });
    }
    app.click(cx, "leave-management");
    app.act(cx, Workbench::organize);
    app.act(cx, |s, _, cx| {
        let Some(Page::Organize(plan)) = &mut s.management else {
            panic!()
        };
        plan.reset(50);
        plan.reset(51);
        let Some(GitOperation::Rebase {
            expected_target,
            plan,
            ..
        }) = plan.operation()
        else {
            panic!()
        };
        assert_eq!(expected_target, ids[50]);
        assert_eq!(plan.len(), 50);
        assert_eq!(plan[0].1, ids[49]);
        assert_eq!(plan[49].1, ids[0]);
        cx.notify();
    });
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]).trim(), ids[0]);
}

#[gpui_kit::test]
fn boundaries_reopen_rebase_and_protect_locked_worktree(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("recover");
    diverging_branches(&dir, true);
    let initial = git(&dir, &["rev-parse", "HEAD"]);
    let status = Command::new("git")
        .args(["rebase", "main"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(!status.status.success());
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.check(cx, |s, _| {
        assert_eq!(
            s.repo.as_ref().unwrap().operation.as_deref(),
            Some("rebase")
        )
    });
    app.click(cx, "abort-operation");
    app.answer(cx, "确定");
    assert_eq!(git(&dir, &["rev-parse", "HEAD"]), initial);
    let side = tmp.path().join("locked");
    git(
        &dir,
        &["worktree", "add", "--lock", side.to_str().unwrap(), "main"],
    );
    app.act(cx, |s, w, cx| s.manage(Request::Trees, w, cx));
    app.check(cx, |s, _| {
        assert!(matches!(&s.management,Some(Page::Trees(list)) if list[1].locked))
    });
    app.click(cx, ("remove-tree", 1usize));
    assert!(app.decision(cx).is_none());
    assert!(side.join("base.txt").is_file());
    git(&dir, &["worktree", "unlock", side.to_str().unwrap()]);
}

#[gpui_kit::test]
fn boundaries_remote_refresh_retries_and_filters_large_lists(cx: &mut TestAppContext) {
    let tmp = tempfile::tempdir().unwrap();
    let peer = tmp.path().join("peer");
    let dir = tmp.path().join("client");
    fixture(&peer);
    fixture(&dir);
    let batch = (0..1200)
        .map(|i| format!("create refs/heads/topic/{i:04} HEAD\n"))
        .collect::<String>();
    feed(&peer, &["update-ref", "--stdin"], &batch);
    for remote in ["team", "team2/sub"] {
        git(&dir, &["remote", "add", remote, peer.to_str().unwrap()]);
    }
    git(
        &dir,
        &[
            "remote",
            "set-url",
            "--push",
            "team2/sub",
            tmp.path().join("push-only").to_str().unwrap(),
        ],
    );
    let app = Session::new(cx, &tmp.path().join("config"), Some(&dir));
    app.act(cx, |s, w, cx| s.manage(Request::Remotes, w, cx));
    app.change_menu(cx, ("remote-card", 1usize), "查看远程分支");
    app.check(cx, |s, _| {
        let Some(Page::RemoteBranches(remote, heads)) = &s.management else {
            panic!()
        };
        assert_eq!(remote.name, "team2/sub");
        assert_eq!(heads.len(), 1201);
        assert_eq!(heads[1200].name, "topic/1199");
    });
    app.input(cx, "remote-filter", "topic/1199");
    app.click(cx, ("delete-remote-branch", 1200usize));
    assert!(app.decision(cx).is_none());
    let offline = tmp.path().join("offline");
    fs::rename(&peer, &offline).unwrap();
    app.click(cx, "reload-management");
    cx.update(|cx| assert!(app.view.read(cx).failed));
    fs::rename(&offline, &peer).unwrap();
    git(&peer, &["branch", "topic/1200"]);
    app.click(cx, "reload-management");
    app.check(cx, |s, cx| {
        let Some(Page::RemoteBranches(remote, heads)) = &s.management else {
            panic!()
        };
        assert_eq!(heads.len(), 1202);
        assert_eq!(heads[1201].remote, remote.name);
        assert_eq!(s.local_filter.read(cx).value().as_str(), "topic/1199");
    });
    assert!(git(&dir, &["branch", "-r"]).trim().is_empty());
}
