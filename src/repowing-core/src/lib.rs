pub mod credentials;
pub mod git;
pub mod model;
mod network_proxy;
#[cfg(windows)]
pub mod process_job;
pub mod settings;

use model::{AppError, AppResult};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

type RepositoryLocks = Arc<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>>;

#[derive(Clone, Default)]
pub struct BackendState {
    locks: RepositoryLocks,
    pub git_tasks: git::GitTasks,
}

impl BackendState {
    /// Serialize worktrees sharing a common Git directory. Call from a worker thread.
    pub fn with_repository<T>(
        &self,
        path: &str,
        operation: impl FnOnce(&Path) -> AppResult<T>,
    ) -> AppResult<T> {
        let root = git::root(path)?;
        let lock_root = git::lock_root(&root)?;
        let lock = self
            .locks
            .lock()
            .map_err(|error| AppError::new("仓库锁不可用", error.to_string()))?
            .entry(lock_root)
            .or_default()
            .clone();
        let _guard = lock
            .lock()
            .map_err(|error| AppError::new("仓库操作被中断", error.to_string()))?;
        operation(&root)
    }
}
