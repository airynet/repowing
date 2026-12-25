use super::*;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Read;

pub(super) fn digest(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn diff_version(data: &FileDiff) -> u64 {
    digest((
        &data.content,
        &data.patch,
        &data.worktree,
        data.binary,
        data.truncated,
    ))
}

pub(super) fn disk_version(root: &Path, path: &str) -> AppResult<u64> {
    // Compare bytes, including BOM and line endings. Keep the read bounded
    // for very large files that can only be opened a page at a time.
    const LIMIT: u64 = 20 * 1024 * 1024;
    let target = git::worktree_entry_path(root, path)?;
    let metadata = target.metadata()?;
    if !metadata.is_file() {
        return Err(AppError::new("此路径已不是普通文件", path));
    }
    if metadata.len() > LIMIT {
        return Ok(digest((metadata.len(), metadata.modified()?)));
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    std::fs::File::open(target)?
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)?;
    Ok(digest(bytes.as_slice()))
}

#[derive(PartialEq, Eq)]
pub(in crate::workbench) struct Check {
    id: EntityId,
    file: String,
    source: Option<review::Source>,
    version: u64,
}

pub(in crate::workbench) struct CheckedDocument {
    check: Check,
    version: u64,
    diff: Option<FileDiff>,
}

impl Check {
    pub(in crate::workbench) fn read(self, root: &Path) -> AppResult<CheckedDocument> {
        let (version, diff) = match &self.source {
            Some(source) => {
                let data = source.load_file(root, &self.file)?;
                (diff_version(&data), Some(data))
            }
            None => (disk_version(root, &self.file)?, None),
        };
        Ok(CheckedDocument {
            check: self,
            version,
            diff,
        })
    }
}

impl Tabs {
    pub(in crate::workbench) fn active_check(&self) -> Option<Check> {
        let tab = self.current()?;
        let source = match &tab.mode {
            Mode::Blame(_) => return None,
            Mode::Review(r) if !r.source.mutable() => return None,
            Mode::Review(r) => Some(r.source.clone()),
            _ => None,
        };
        Some(Check {
            id: tab.editor.entity_id(),
            file: tab.path.clone(),
            source,
            version: tab.version,
        })
    }
}

impl Workbench {
    pub(in crate::workbench) fn apply_document_check(
        &mut self,
        result: CheckedDocument,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let CheckedDocument {
            check,
            version,
            diff,
        } = result;
        if self.tabs.active_check().as_ref() != Some(&check) {
            return;
        }
        let Some(tab) = self.tabs.current_mut() else {
            return;
        };
        if check.version == version {
            tab.declined = None;
            return;
        }
        if !tab.dirty && !repowing_core::settings::current().confirm_clean_reload {
            if let (Some(source), Some(data)) = (check.source, diff) {
                self.install_diff(data, source, false, w, cx);
            } else {
                self.reload_document(w, cx);
            }
            return;
        }
        // Restoring focus after Cancel must not reopen the very same prompt.
        if tab.declined == Some(version) {
            return;
        }
        tab.declined = Some(version);
        let (variant, detail) = if tab.dirty {
            (
                ButtonVariant::Danger,
                format!("{}\n加载将放弃当前未保存的编辑。", check.file),
            )
        } else {
            (ButtonVariant::Primary, check.file.clone())
        };
        self.confirm_as(
            variant,
            "检测到文件内容已变更，是否加载?",
            &detail,
            w,
            cx,
            move |s, w, cx| s.reload_confirmed(check, w, cx),
        );
    }

    fn reload_document(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.current() else {
            return;
        };
        let offset = match tab.mode {
            Mode::Hex { offset, .. } => Some(offset),
            _ => None,
        };
        self.load_file(tab.path.clone(), offset, w, cx);
    }

    fn reload_confirmed(&mut self, check: Check, w: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.active_check().as_ref() != Some(&check) {
            return;
        }
        if let Some(tab) = self.tabs.current_mut() {
            tab.declined = None;
        }
        let Some(source) = check.source.clone() else {
            self.reload_document(w, cx);
            return;
        };
        let target = source.clone();
        let file = check.file.clone();
        self.read(
            "正在重新读取差异…",
            w,
            cx,
            move |root| target.load_file(root, &file),
            move |s, data, w, cx| {
                if s.tabs.active_check().as_ref() != Some(&check) {
                    return;
                }
                // Only discard the draft after a successful read.
                if let Some(tab) = s.tabs.current_mut()
                    && tab.dirty
                {
                    tab.dirty = false;
                    tab.original.clear();
                    tab.editor
                        .update(cx, |state, cx| state.set_value("", w, cx));
                }
                s.install_diff(data, source, false, w, cx);
            },
        );
    }
}
