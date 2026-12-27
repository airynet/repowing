//! Keep external credentials inside Git and its helpers. A successful fallback
//! applies only to this repository and address, until the user edits the entry.
use super::{credential_id, http_url, AppError, AppResult};
use security_framework::os::macos::keychain::SecKeychain;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    sync::{LazyLock, Mutex, MutexGuard},
};

// The file-based Keychain used by keyring has a process-wide UI switch.
// Serialize changes with explicit credential management, which may prompt.
static KEYCHAIN: Mutex<()> = Mutex::new(());

pub(super) fn keychain() -> MutexGuard<'static, ()> {
    KEYCHAIN.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn read_for_git(id: &str, url: &str) -> AppResult<Option<super::Secret>> {
    if !github_https(url) {
        let _access = keychain();
        return super::read(id);
    }
    // A new ad-hoc signature can require approval to access the old build's
    // entry. An automatic push must not wait for that dialog before Git starts.
    let _access = KEYCHAIN
        .try_lock()
        .map_err(|_| AppError::new("钥匙串正在使用中", "请稍后重试"))?;
    let error =
        |e: security_framework::base::Error| AppError::new("无法非交互读取钥匙串", e.to_string());
    let _quiet = SecKeychain::user_interaction_allowed()
        .map_err(error)?
        .then(SecKeychain::disable_user_interaction)
        .transpose()
        .map_err(error)?;
    super::read(id)
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    Saved,
    System,
    Manager,
}

static SESSION: LazyLock<Mutex<HashMap<String, Method>>> = LazyLock::new(Default::default);

pub(crate) fn preferred(root: &Path, url: &str) -> Method {
    SESSION
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&credential_id(root, url))
        .copied()
        .unwrap_or(Method::Saved)
}

pub(crate) fn remember(root: &Path, url: &str, method: Method) {
    SESSION
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(credential_id(root, url), method);
}

pub(super) fn reset(id: &str) {
    SESSION.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
}

pub fn github_https(url: &str) -> bool {
    http_url(url).is_some_and(|u| {
        u.scheme() == "https"
            && u.host_str() == Some("github.com")
            && u.port().is_none()
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none()
    })
}

pub(crate) fn private_dir() -> Option<PathBuf> {
    std::env::home_dir()
        .filter(|p| p.is_absolute())
        .map(|p| p.join(".local/share/repowing/gcm"))
}

pub fn manager_available() -> bool {
    manager().is_some()
}

pub(crate) fn manager() -> Option<PathBuf> {
    // A Finder launch often has a system-only PATH. Never use a helper from
    // the working tree or resolve an executable relative to the repository.
    let private = private_dir().map(|p| p.join("git-credential-manager"));
    private
        .into_iter()
        .chain(
            [
                "/opt/homebrew/bin/git-credential-manager",
                "/usr/local/bin/git-credential-manager",
                "/usr/local/share/gcm-core/git-credential-manager",
                "/usr/local/share/gcm/git-credential-manager",
            ]
            .map(PathBuf::from),
        )
        .find(|path| crate::settings::is_executable(path))
}

pub(crate) fn use_manager(command: &mut Command, exe: &Path, interactive: bool) {
    // Git runs !-helpers through a shell, appending get/store/erase itself.
    let path = exe.to_string_lossy().replace('\'', "'\\''");
    command.args([
        "-c",
        "credential.helper=",
        "-c",
        "credential.useHttpPath=true",
        "-c",
        "http.followRedirects=false",
        "-c",
        &format!("credential.https://github.com.helper=!'{path}'"),
    ]);
    manager_env(command);
    if !interactive {
        // Probe the same repository-scoped credential Git will actually use.
        // GCM's "github list" only checks the host, ignoring useHttpPath.
        command.env("GCM_INTERACTIVE", "false");
    }
}

pub(crate) fn manager_env(command: &mut Command) {
    // The desktop client has no terminal. Permit browser interaction while
    // respecting an explicit non-interactive setting from the caller.
    if std::env::var_os("GCM_INTERACTIVE").is_none() {
        command.env("GCM_INTERACTIVE", "true");
    }
    command
        .env("GCM_GITHUB_AUTHMODES", "browser")
        .env("GCM_CREDENTIAL_STORE", "keychain")
        .env("GCM_NAMESPACE", "repowing");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_login_only_targets_plain_github_https_remotes() {
        assert!(github_https("https://github.com/team/repo.git"));
        for url in [
            "http://github.com/team/repo",
            "git@github.com:team/repo",
            "https://github.com.example.org/team/repo",
            "https://github.com@elsewhere.invalid/team/repo",
            "https://alice@github.com/team/repo",
            "https://github.com:8443/team/repo",
            "https://github.com/team/repo?query",
            "https://github.com/team/repo#fragment",
        ] {
            assert!(!github_https(url), "{url}");
        }
    }

    #[test]
    fn preferred_method_is_local_to_the_repo_and_remote() {
        let root = tempfile::tempdir().unwrap();
        let url = "https://github.com/team/repo.git";
        remember(root.path(), url, Method::Manager);
        assert_eq!(preferred(root.path(), url), Method::Manager);
        assert_eq!(
            preferred(root.path(), "https://github.com/team/other.git"),
            Method::Saved
        );
        assert_eq!(preferred(&root.path().join("other"), url), Method::Saved);
        reset(&credential_id(root.path(), url));
        assert_eq!(preferred(root.path(), url), Method::Saved);
    }
}
