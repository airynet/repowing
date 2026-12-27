use super::*;
use crate::credentials::macos::{self, Method};
use std::time::Duration;

mod install;

const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);

fn missing_manager() -> AppError {
    AppError::new(
        "请在「仓库 → 远程库管理」点击「GitHub 授权」",
        "未找到 Git Credential Manager。可通过「GitHub 授权」安装，或用钥匙按钮保存个人访问令牌。",
    )
}

/// Explicit login bypasses an old Keychain entry. Installation is only
/// permitted after the user confirms the download in the remote manager.
pub fn github_login(
    path: &Path,
    remote: &str,
    push: bool,
    allow_install: bool,
    task: &GitTask,
) -> AppResult<ActionResult> {
    let url = credential_url(path, remote, push)?;
    if !macos::github_https(&url) {
        return Err(AppError::new("此地址不支持 GitHub 浏览器授权", remote));
    }
    let root = lock_root(path)?;
    let manager = match macos::manager() {
        Some(exe) => exe,
        None if allow_install => install::manager(task)?,
        None => return Err(missing_manager()),
    };
    let mut login = Command::new(manager);
    login.args(["github", "login", "--browser", "--force"]);
    macos::manager_env(&mut login);
    crate::network_proxy::configure(&mut login, &url);
    task.send("请在浏览器中完成 GitHub 授权。".into());
    // Only report the exit status. OAuth responses do not belong in logs.
    let status =
        tasks::run_with_timeout(&mut login, Some(task), &|_| Vec::new(), LOGIN_TIMEOUT)?.status;
    if !status.success() {
        return Err(AppError::new(
            "GitHub 授权未完成",
            "请检查浏览器授权状态和网络，或使用个人访问令牌。",
        ));
    }
    if credential_url(path, remote, push)? != url {
        return Err(AppError::new("授权期间远程地址已变化", "请刷新后重新确认"));
    }
    macos::remember(&root, &url, Method::Browser);
    Ok(success("GitHub 授权完成，本次会话将优先使用该授权"))
}

// Git runs with LC_ALL=C. Only retry the initial credential challenge for
// this exact remote. In particular, a hook, a 403, or a broken connection
// after uploading objects must never trigger a second push.
fn challenge(stderr: &[u8], url: &str) -> bool {
    let text = String::from_utf8_lossy(stderr);
    let mut lines = text.lines();
    let Some(last) = lines.next_back() else {
        return false;
    };
    if !lines.all(|s| s.is_empty() || s.starts_with("remote: ") || s.starts_with("warning: ")) {
        return false;
    }
    if let Some(address) = last
        .strip_prefix("fatal: Authentication failed for '")
        .and_then(|s| s.strip_suffix('\''))
        .or_else(|| {
            last.strip_prefix("fatal: unable to access '")
                .and_then(|s| s.strip_suffix("': The requested URL returned error: 401"))
        })
    {
        return address.trim_end_matches('/') == url.trim_end_matches('/');
    }
    let Some(prompt) = last.strip_suffix("': terminal prompts disabled") else {
        return false;
    };
    let Some(address) = prompt
        .strip_prefix("fatal: could not read Username for '")
        .or_else(|| prompt.strip_prefix("fatal: could not read Password for '"))
    else {
        return false;
    };
    let (Ok(request), Ok(target)) = (url::Url::parse(address), url::Url::parse(url)) else {
        return false;
    };
    request.origin() == target.origin()
        && (request.path() == "/"
            || request.path().trim_end_matches('/') == target.path().trim_end_matches('/'))
}

fn report(task: Option<&GitTask>, message: &str) {
    if let Some(task) = task {
        task.send(message.to_owned());
    }
}

pub(super) fn run(
    path: &Path,
    remote: &str,
    push: bool,
    url: &str,
    args: &[impl AsRef<OsStr>],
    task: Option<&GitTask>,
) -> AppResult<Output> {
    let root = lock_root(path)?;
    let mut method = macos::preferred(&root, url);
    // The source can be a selected, non-current branch. Lease and tag pushes
    // already specify an immutable object id. Deletes have an empty source.
    let source = args
        .last()
        .and_then(|a| a.as_ref().to_str())
        .and_then(|s| s.split_once(':'))
        .map(|(source, _)| source)
        .filter(|s| push && (*s == "HEAD" || s.starts_with("refs/heads/")));
    let tip = || source.map(|s| optional(path, &["rev-parse", "--verify", s]));
    let original_tip = tip();
    let mut retry = false;
    loop {
        if retry && (credential_url(path, remote, push)? != url || original_tip != tip()) {
            return Err(AppError::new(
                "授权期间远程地址或提交已变化",
                "请刷新后重新确认",
            ));
        }
        let mut command = git_command(Some(path));
        crate::network_proxy::configure(&mut command, url);
        let redaction = if method == Method::Saved {
            let saved = credentials::configure(&mut command, &root, url).map_err(|mut e| {
                if macos::github_https(url) {
                    e.message
                        .push_str("，可在「远程库管理」选择「GitHub 授权」");
                }
                e
            })?;
            if saved.is_none() {
                method = Method::System;
            }
            saved
        } else {
            None
        };
        if method == Method::Browser {
            let exe = macos::manager().ok_or_else(missing_manager)?;
            macos::browser(&mut command, &exe);
            report(task, "正在使用 GitHub 授权。如浏览器打开，请完成登录。");
        }
        let clean = |bytes: &[u8]| tasks::redact(bytes, url, redaction.as_ref());
        let output = if method == Method::Browser {
            tasks::run_with_timeout(command.args(args), task, &clean, LOGIN_TIMEOUT)?
        } else {
            tasks::run(command.args(args), task, clean)?
        };
        if output.status.success() {
            if retry {
                macos::remember(&root, url, method);
                report(task, "授权成功，后续操作将优先复用本次授权。");
            }
            return Ok(output);
        }
        if !output.stdout.is_empty() || !challenge(&output.stderr, url) {
            return Ok(output);
        }
        method = match method {
            Method::Saved => {
                report(task, "远端未接受已保存的凭据，正在尝试 Git 凭据助手…");
                Method::System
            }
            Method::System if macos::github_https(url) => Method::Browser,
            Method::Browser | Method::System => {
                return Err(AppError::new(
                    if method == Method::Browser {
                        "请在「远程库管理」重新进行 GitHub 授权，或使用个人访问令牌"
                    } else {
                        "远程认证失败，请检查「远程库管理」中的凭据和 Git 凭据助手"
                    },
                    String::from_utf8_lossy(&output.stderr),
                ))
            }
        };
        retry = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_retries_the_matching_initial_http_challenge() {
        let url = "https://github.com/example/repo.git";
        for line in [
            "remote: Invalid username or token. Password authentication is not supported for Git operations.\nfatal: Authentication failed for 'https://github.com/example/repo.git/'",
            "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
            "fatal: unable to access 'https://github.com/example/repo.git/': The requested URL returned error: 401",
            "fatal: could not read Password for 'https://test@github.com/example/repo.git': terminal prompts disabled",
        ] {
            assert!(challenge(line.as_bytes(), url), "{line}");
        }
        for line in [
            "fatal: unable to access 'https://github.com/example/repo.git/': The requested URL returned error: 403",
            "fatal: Authentication failed for 'https://github.com/example/other.git/'",
            "fatal: could not read Username for 'https://github.com.example.org': terminal prompts disabled",
            "fatal: could not read Password for 'https://github.com/other': terminal prompts disabled",
            "remote: fatal: Authentication failed for 'https://github.com/example/repo.git/'",
            "Writing objects: 100%\nfatal: Authentication failed for 'https://github.com/example/repo.git/'",
            "fatal: User cancelled dialog.\nfatal: could not read Username for 'https://github.com': terminal prompts disabled",
            "! [rejected] master -> master (non-fast-forward)",
        ] {
            assert!(!challenge(line.as_bytes(), url), "{line}");
        }
    }
}
