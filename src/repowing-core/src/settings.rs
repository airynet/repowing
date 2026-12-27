use crate::model::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::Path,
    sync::{LazyLock, RwLock},
};

static SETTINGS: LazyLock<RwLock<GitSettings>> = LazyLock::new(RwLock::default);

#[derive(Clone, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct GitSettings {
    pub git_path: String,
    pub user_name: String,
    pub user_email: String,
    pub editor_path: String,
    pub confirm_clean_reload: bool,
    pub project_editors: std::collections::HashMap<String, String>,
}

pub fn current() -> GitSettings {
    SETTINGS
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

pub fn external_editor(repo: &str) -> Option<String> {
    let settings = SETTINGS.read().unwrap_or_else(|error| error.into_inner());
    let editor = settings
        .project_editors
        .get(repo)
        .filter(|path| !path.is_empty())
        .unwrap_or(&settings.editor_path);
    (!editor.is_empty()).then(|| editor.clone())
}

pub fn load(path: &Path) {
    let Some(settings) = fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
    else {
        return;
    };
    *SETTINGS.write().unwrap_or_else(|error| error.into_inner()) = settings;
}

pub(crate) fn is_executable(path: &Path) -> bool {
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(target_os = "macos"))]
    path.is_file()
}

#[cfg(target_os = "macos")]
pub(crate) fn is_bundle(path: &Path) -> bool {
    path.extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("app"))
        && path.join("Contents/Info.plist").is_file()
}

pub fn valid_editor(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    #[cfg(target_os = "macos")]
    if is_bundle(path) {
        return true;
    }
    is_executable(path)
}

pub fn save(path: &Path, mut settings: GitSettings) -> AppResult<GitSettings> {
    for value in [
        &mut settings.git_path,
        &mut settings.user_name,
        &mut settings.user_email,
        &mut settings.editor_path,
    ] {
        *value = value.trim().to_owned();
        if value.contains(['\r', '\n', '\0']) {
            return Err(AppError::new("设置需要单行值", ""));
        }
    }
    let git = Path::new(&settings.git_path);
    if !settings.git_path.is_empty() && (!git.is_absolute() || !is_executable(git)) {
        return Err(AppError::new("请选择有效的Git 路径", &settings.git_path));
    }
    if !settings.editor_path.is_empty() && !valid_editor(Path::new(&settings.editor_path)) {
        return Err(AppError::new(
            "请选择有效的外部编辑器路径",
            &settings.editor_path,
        ));
    }
    let mut current = SETTINGS
        .write()
        .map_err(|_| AppError::new("无法锁定 repowing 设置", ""))?;
    settings
        .project_editors
        .retain(|_, editor| !editor.is_empty());
    for (repo, editor) in &settings.project_editors {
        if current.project_editors.get(repo) != Some(editor) && !valid_editor(Path::new(editor)) {
            return Err(AppError::new("请选择有效的仓库编辑器路径", editor));
        }
    }
    let directory = path
        .parent()
        .ok_or_else(|| AppError::new("无法定位 repowing 设置目录", ""))?;
    fs::create_dir_all(directory)?;
    let draft = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer_pretty(draft.as_file(), &settings)
        .map_err(|error| AppError::new("无法保存 repowing 设置", error.to_string()))?;
    draft.persist(path).map_err(|error| error.error)?;
    *current = settings.clone();
    Ok(settings)
}
