use super::*;

pub struct ComparisonCommit {
    pub hash: String,
    pub author: String,
    pub authored: String,
    pub committer: String,
    pub committed: String,
    pub message: String,
}

impl ComparisonCommit {
    fn read(root: &Path, hash: &str) -> AppResult<Self> {
        validate_hash(hash)?;
        let output = run(
            root,
            [
                "show",
                "-s",
                "--format=%H%x00%an%x00%aI%x00%cn%x00%cI%x00%B",
                hash,
                "--",
            ],
            "无法读取比较提交",
        )?;
        let text = String::from_utf8_lossy(&output.stdout);
        let mut fields = text.splitn(6, '\0');
        let mut next = || {
            fields
                .next()
                .map(str::to_owned)
                .ok_or_else(|| AppError::new("无法解析比较提交", hash))
        };
        let commit = Self {
            hash: next()?,
            author: next()?,
            authored: next()?,
            committer: next()?,
            committed: next()?,
            message: next()?.trim_end().to_owned(),
        };
        validate_hash(&commit.hash)?;
        Ok(commit)
    }
}

pub struct CommitComparison {
    pub base: ComparisonCommit,
    pub target: ComparisonCommit,
    pub files: Vec<CommitFile>,
}

/// File history compares the paths touched by the two selected commits.
/// An ordinary branch comparison still compares the entire trees.
pub fn compare_commit_changes(root: &Path, from: &str, to: &str) -> AppResult<CommitComparison> {
    let base = ComparisonCommit::read(root, from)?;
    let target = ComparisonCommit::read(root, to)?;
    let mut touched = HashSet::new();
    for hash in [&base.hash, &target.hash] {
        for file in commit_files(root, hash)? {
            // Count a rename once. A different file may have reused the
            // original path in a commit outside the selection.
            touched.insert(file.path);
        }
    }
    // Intersect names before reading any patches. This also omits identical
    // versions and avoids passing a potentially huge path list to Git on Windows.
    let output = run(
        root,
        [
            "diff",
            "--name-status",
            "-z",
            "--find-renames",
            "--no-ext-diff",
            "--no-textconv",
            &base.hash,
            &target.hash,
            "--",
        ],
        "无法比较提交文件",
    )?;
    let mut files = parse_commit_files(&output.stdout)?;
    files.retain(|file| {
        touched.contains(&file.path)
            || file
                .original_path
                .as_ref()
                .is_some_and(|old| touched.contains(old))
    });
    Ok(CommitComparison {
        base,
        target,
        files,
    })
}

impl CommitComparison {
    /// Load only the requested patch, so each file gets its own display limit.
    pub fn diff(&self, root: &Path, index: usize) -> AppResult<FileDiff> {
        let file = self
            .files
            .get(index)
            .ok_or_else(|| AppError::new("没有对应的比较文件", ""))?;
        validate_file(&file.path)?;
        let from = self.base.hash.as_str();
        let to = self.target.hash.as_str();
        if let Some(old) = &file.original_path {
            validate_file(old)?;
            return compare_commit_paths(root, from, to, &file.path, &[old, &file.path]);
        }
        // A path that is absent as a file can be a directory on the other
        // side. Don't pull its children into the selected addition or deletion.
        let diff = |a, b| compare_commit_paths(root, a, b, &file.path, &[&file.path]);
        match file.status.as_str() {
            "A" => diff(&empty_tree_hash(root)?, to),
            "D" => diff(from, &empty_tree_hash(root)?),
            _ => diff(from, to),
        }
    }
}
