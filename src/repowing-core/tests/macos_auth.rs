#![cfg(target_os = "macos")]

use keyring::credential::{Credential, CredentialBuilderApi};
use repowing_core::git;
use security_framework::os::macos::keychain::SecKeychain;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::Command,
    sync::{Arc, Mutex},
};

const URL: &str = "https://github.com/example/test.git";

#[derive(Debug)]
struct RequiresApproval;

impl CredentialBuilderApi for RequiresApproval {
    fn build(&self, _: Option<&str>, _: &str, _: &str) -> keyring::Result<Box<Credential>> {
        assert!(!SecKeychain::user_interaction_allowed().unwrap());
        let credential = keyring::mock::MockCredential::default();
        credential.set_error(keyring::Error::PlatformFailure(Box::new(
            security_framework::base::Error::from_code(-25308), // errSecInteractionNotAllowed
        )));
        Ok(Box::new(credential))
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn executable(path: &Path, script: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn github_fallback_uses_the_repo_url_once_and_checks_the_target_again() {
    // Isolate HOME, PATH, and the session cache without changing the other tests.
    if let Ok(case) = std::env::var("REPOWING_TEST_LOGIN_CASE") {
        check_case(&case);
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let bin = home.join("bin");
    executable(
        &bin.join("git"),
        r#"#!/bin/sh
set -eu
case " $* " in
    *" repowing-test-transport "*) ;;
    *) exec /usr/bin/git "$@" ;;
esac
if test -z "${GCM_NAMESPACE:-}"; then
    echo system >> "$HOME/calls"
    echo "fatal: could not read Username for 'https://github.com': terminal prompts disabled" >&2
elif test "$GCM_INTERACTIVE" = false; then
    echo cache >> "$HOME/calls"
    if test "$REPOWING_TEST_LOGIN_CASE" = stale; then
        echo "fatal: Authentication failed for 'https://github.com/example/test.git/'" >&2
    else
        echo 'fatal: Cannot prompt because user interactivity has been disabled.' >&2
        echo "fatal: could not read Username for 'https://github.com/example/test.git': terminal prompts disabled" >&2
    fi
else
    echo retry >> "$HOME/calls"
    if test "$REPOWING_TEST_LOGIN_CASE" != rejected; then exit 0; fi
    echo "fatal: Authentication failed for 'https://github.com/example/test.git/'" >&2
fi
exit 128
"#,
    );
    executable(
        &home.join(".local/share/repowing/gcm/git-credential-manager"),
        r#"#!/bin/sh
set -eu
test "$*" = "github login --browser --force --url https://github.com/example/test.git"
test "$GCM_NAMESPACE" = repowing
echo login >> "$HOME/calls"
echo private-response
echo private-response >&2
case "$REPOWING_TEST_LOGIN_CASE" in
    changed) /usr/bin/git remote set-url origin https://github.com/example/changed.git ;;
    cancel) exit 1 ;;
esac
"#,
    );
    for case in [
        "missing", "locked", "stale", "rejected", "changed", "cancel", "disabled", "manual",
    ] {
        let work = home.join(case);
        fs::create_dir(&work).unwrap();
        fs::write(home.join("calls"), "").unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .current_dir(&work)
            .env("HOME", home)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("REPOWING_TEST_LOGIN_CASE", case)
            .env(
                "GCM_INTERACTIVE",
                if case == "disabled" { "never" } else { "true" },
            )
            .env_remove("GCM_NAMESPACE")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{case}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

fn check_case(case: &str) {
    // The isolated home has no login keychain. Do not touch the user's vault.
    if case == "locked" {
        keyring::set_default_credential_builder(Box::new(RequiresApproval));
    } else {
        keyring::set_default_credential_builder(keyring::mock::default_credential_builder());
    }
    let _quiet = (case == "disabled").then(|| SecKeychain::disable_user_interaction().unwrap());
    let initial_ui = SecKeychain::user_interaction_allowed().unwrap();
    let root = std::env::current_dir().unwrap();
    for args in [vec!["init", "-q"], vec!["remote", "add", "origin", URL]] {
        assert!(Command::new("/usr/bin/git")
            .args(args)
            .status()
            .unwrap()
            .success());
    }
    let output = Arc::new(Mutex::new(String::new()));
    let events = output.clone();
    let task = git::GitTasks::default()
        .begin(
            None,
            Some(Box::new(move |e| events.lock().unwrap().push_str(&e.text))),
        )
        .unwrap();
    if case == "manual" {
        git::github_login(&root, "origin", true, false, &task).unwrap();
        assert_eq!(
            fs::read_to_string(root.parent().unwrap().join("calls")).unwrap(),
            "login\n"
        );
        assert!(!output.lock().unwrap().contains("private-response"));
        return;
    }
    // A dummy Git subcommand cannot accidentally contact a real remote.
    let result = git::network(
        &root,
        "origin",
        true,
        ["repowing-test-transport"],
        Some(&task),
    );
    let calls = fs::read_to_string(std::env::home_dir().unwrap().join("calls")).unwrap();
    let log = output.lock().unwrap();
    assert_eq!(SecKeychain::user_interaction_allowed().unwrap(), initial_ui);
    assert_eq!(log.contains("无法直接读取已保存的凭据"), case == "locked");
    assert!(!log.contains("private-response"));
    assert_eq!(
        log.contains("请在浏览器中完成"),
        case != "disabled",
        "calls={calls:?}"
    );
    let expected = match case {
        "disabled" => "system\ncache\n",
        "cancel" | "changed" => "system\ncache\nlogin\n",
        _ => "system\ncache\nlogin\nretry\n",
    };
    assert_eq!(calls, expected);
    match case {
        "missing" | "locked" | "stale" => assert!(result.unwrap().status.success()),
        "changed" => assert!(result.unwrap_err().message.contains("已变化")),
        _ => assert!(result.is_err()),
    }
}
