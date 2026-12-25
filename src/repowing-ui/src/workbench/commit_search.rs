mod view;

use super::*;
use gpui_kit::component::diff::DiffSpanHighlight;
use regex::Regex;
use std::{
    cell::OnceCell,
    collections::BTreeSet,
    sync::{Arc, Mutex},
    time::Duration,
};

const CACHE_BYTES: usize = 16 * 1024 * 1024;
const BATCH: usize = 4;

#[derive(Clone)]
enum Kind {
    Commit,
    Stash { untracked: Option<(usize, String)> },
}

impl Kind {
    fn source(&self, hash: &str, index: usize, file: &CommitFile) -> review::Source {
        let original = file.original_path.clone();
        match self {
            Self::Commit => review::Source::Commit(hash.to_owned(), original),
            Self::Stash { untracked } => review::Source::Stash {
                hash: hash.to_owned(),
                untracked: untracked
                    .as_ref()
                    .filter(|(first, _)| index >= *first)
                    .map(|(_, revision)| revision.clone()),
                original,
            },
        }
    }
}

// Input, pending work and cached text all belong to this inspection. Dropping
// it (including on repository switch) cancels delivery and future batches.
pub(super) struct Detail {
    pub(super) active: bool,
    kind: Kind,
    pub(super) commit: Commit,
    pub(super) files: Arc<[CommitFile]>,
    pub(super) input: Entity<TextareaState>,
    pub(super) folded: BTreeSet<String>,
    pub(super) rows: OnceCell<changes::CommitRows>,
    pub(super) scroll: UniformListScrollHandle,
    cache: Arc<Cache>,
    searched: usize,
    pending: Option<Task<()>>,
    result: Option<Result<Results, String>>,
}

#[derive(Default)]
struct Cache {
    inner: Mutex<CachedFiles>,
}

#[derive(Default)]
struct CachedFiles {
    entries: HashMap<usize, Arc<Excerpt>>,
    bytes: usize,
}

// Only workers touch the cache. A new query can reuse completed reads from
// a cancelled search. Never keep the mutex during Git I/O or text matching.
impl Cache {
    fn get(&self, index: usize) -> Option<Arc<Excerpt>> {
        self.inner.lock().ok()?.entries.get(&index).cloned()
    }

    fn insert(&self, index: usize, excerpt: Excerpt) {
        let size = excerpt.text.capacity();
        if let Ok(mut cache) = self.inner.lock()
            && cache.bytes + size <= CACHE_BYTES
            && !cache.entries.contains_key(&index)
        {
            cache.bytes += size;
            cache.entries.insert(index, Arc::new(excerpt));
        }
    }
}

struct Excerpt {
    text: String,
    truncated: bool,
}

// Keep one row per source_lines() item, including context. A real changed
// line can start with "++" or "--", so only interpret signs inside hunks.
pub(super) fn hunk_rows(patch: &str) -> impl Iterator<Item = (bool, &str)> {
    let mut inside = false;
    patch.lines().filter_map(move |line| {
        if line.starts_with("@@ ") {
            inside = true;
        } else if inside {
            match line.as_bytes().first() {
                Some(b'+' | b'-') => return Some((true, &line[1..])),
                Some(b' ') => return Some((false, &line[1..])),
                Some(b'\\') => {}
                _ => inside = false,
            }
        }
        None
    })
}

impl Excerpt {
    fn from_diff(data: FileDiff) -> Self {
        let mut text = String::new();
        if !data.binary {
            for (changed, line) in hunk_rows(&data.content) {
                if changed {
                    text.push_str(line);
                    text.push('\n');
                }
            }
        }
        Self {
            text,
            truncated: data.truncated,
        }
    }
}

struct Results {
    pattern: Regex,
    files: HashMap<String, OnceCell<Arc<[DiffSpanHighlight]>>>,
    failed: usize,
    truncated: bool,
}

impl Results {
    fn new(query: &str) -> Result<Self, String> {
        let pattern = regex::RegexBuilder::new(&regex::escape(query))
            .case_insensitive(true)
            .build()
            .map_err(|_| "查询过长，请缩短搜索内容。".to_owned())?;
        Ok(Self {
            pattern,
            files: HashMap::new(),
            failed: 0,
            truncated: false,
        })
    }

    fn check(&mut self, file: &CommitFile, excerpt: &Excerpt) {
        self.truncated |= excerpt.truncated;
        if excerpt.text.lines().any(|line| self.pattern.is_match(line)) {
            self.files.insert(file.path.clone(), OnceCell::new());
        }
    }

    fn warning(&self) -> Option<String> {
        let mut text = String::new();
        if self.failed > 0 {
            text.push_str(&format!("{} 个文件读取失败。", self.failed));
        }
        if self.truncated {
            text.push_str("部分差异过大，仅搜索已加载内容。");
        }
        (!text.is_empty()).then(|| format!("{text}搜索结果可能不完整。"))
    }

    fn highlights(&self, data: &FileDiff, files: &[DiffFile]) -> Option<&Arc<[DiffSpanHighlight]>> {
        let spans = self.files.get(&data.path)?;
        Some(spans.get_or_init(|| {
            // Let GPUI resolve filenames, sides and line numbers (including
            // renames and separate delete/add sections) in unified patch order.
            let mut highlights = Vec::new();
            let mut remaining = review::HIGHLIGHT_LIMIT;
            for ((_, line), (position, _)) in hunk_rows(&data.content)
                .zip(files.iter().flat_map(DiffFile::source_lines))
                .filter(|((changed, line), (_, text))| *changed && *line == text.as_str())
            {
                // Count matches before coalescing so a dense line cannot
                // bypass the per-file limit.
                let ranges = self.pattern.find_iter(line).take(remaining).map(|m| {
                    remaining -= 1;
                    m.range()
                });
                for (range, _) in review::paint_ranges(ranges, None) {
                    highlights.push(
                        DiffSpanHighlight::new(position.clone(), range)
                            .with_background(rgb(0xffdc91))
                            .with_foreground(rgb(0x301e02)),
                    );
                }
                if remaining == 0 {
                    break;
                }
            }
            highlights.into()
        }))
    }
}

struct Scan {
    backend: BackendState,
    path: String,
    hash: String,
    kind: Kind,
    files: Arc<[CommitFile]>,
    cache: Arc<Cache>,
    next: usize,
    results: Results,
}

impl Scan {
    // Release the repository lock between batches, and never acquire it
    // for a query that can run entirely against the in-memory excerpts.
    fn batch(&mut self) {
        let mut missing = Vec::new();
        while self.next < self.files.len() && missing.len() < BATCH {
            let i = self.next;
            self.next += 1;
            if let Some(excerpt) = self.cache.get(i) {
                self.results.check(&self.files[i], &excerpt);
            } else {
                missing.push(i);
            }
        }
        if missing.is_empty() {
            return;
        }
        let loaded = actions::with_open_repository(&self.backend, &self.path, |root| {
            std::thread::scope(|scope| {
                let jobs = missing
                    .iter()
                    .map(|&i| {
                        let file = &self.files[i];
                        let source = self.kind.source(&self.hash, i, file);
                        scope.spawn(move || {
                            source.load_file(root, &file.path).map(Excerpt::from_diff)
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(jobs
                    .into_iter()
                    .map(|job| job.join().ok().and_then(Result::ok))
                    .collect::<Vec<_>>())
            })
        });
        let Ok(loaded) = loaded else {
            // Repository validation itself failed. Preserve cached matches,
            // without retrying the same failed root probe for every batch.
            self.results.failed += missing.len();
            for i in self.next..self.files.len() {
                if let Some(excerpt) = self.cache.get(i) {
                    self.results.check(&self.files[i], &excerpt);
                } else {
                    self.results.failed += 1;
                }
            }
            self.next = self.files.len();
            return;
        };
        for (i, excerpt) in missing.into_iter().zip(loaded) {
            let Some(excerpt) = excerpt else {
                self.results.failed += 1;
                continue;
            };
            self.results.check(&self.files[i], &excerpt);
            self.cache.insert(i, excerpt);
        }
    }
}

impl Detail {
    pub(super) fn is_stash(&self) -> bool {
        matches!(self.kind, Kind::Stash { .. })
    }

    pub(super) fn source(&self, index: usize) -> review::Source {
        self.kind
            .source(&self.commit.hash, index, &self.files[index])
    }

    #[cfg(test)]
    pub(super) fn progress(&self) -> (bool, usize, Option<String>) {
        (
            self.pending.is_some(),
            self.cache.inner.lock().unwrap().entries.len(),
            self.results().and_then(Results::warning),
        )
    }

    pub(super) fn filtering(&self) -> bool {
        self.pending.is_some() || self.result.is_some()
    }

    fn results(&self) -> Option<&Results> {
        self.result.as_ref()?.as_ref().ok()
    }

    pub(super) fn visible_indices(&self) -> Vec<usize> {
        if !self.filtering() {
            return (0..self.files.len()).collect();
        }
        let Some(result) = self.results() else {
            return vec![];
        };
        (0..self.files.len())
            .filter(|&i| result.files.contains_key(&self.files[i].path))
            .collect()
    }

    pub(super) fn highlights(
        &self,
        source: &review::Source,
        data: &FileDiff,
        files: &[DiffFile],
    ) -> Option<&Arc<[DiffSpanHighlight]>> {
        let hash = match (&self.kind, source) {
            (Kind::Commit, review::Source::Commit(hash, _))
            | (Kind::Stash { .. }, review::Source::Stash { hash, .. }) => hash,
            _ => return None,
        };
        if hash != &self.commit.hash {
            return None;
        }
        self.results()?.highlights(data, files)
    }
}

impl Workbench {
    pub(super) fn active_detail(&self) -> Option<&Detail> {
        self.selected
            .as_ref()
            .filter(|d| d.active && self.active_comparison().is_none())
    }

    pub(super) fn stash(&mut self, hash: String, w: &mut Window, cx: &mut Context<Self>) {
        self.load(
            "读取储藏…",
            w,
            cx,
            move |root| git::stash_detail(root, &hash),
            |s, (commit, mut files, extra), w, cx| {
                let untracked = commit
                    .parents
                    .get(2)
                    .map(|hash| (files.len(), hash.clone()));
                files.extend(extra);
                s.selection = history::Selection::default();
                s.show_detail(Kind::Stash { untracked }, commit, files, w, cx);
            },
        );
    }

    pub(super) fn show_commit(
        &mut self,
        commit: Commit,
        files: Vec<CommitFile>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_detail(Kind::Commit, commit, files, w, cx);
    }

    fn show_detail(
        &mut self,
        kind: Kind,
        commit: Commit,
        files: Vec<CommitFile>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| {
            search_field::state(w, cx)
                .placeholder("搜索新增、删除的文本…")
                .clean_on_escape()
        });
        cx.subscribe(&input, |s, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(detail) = &s.selected
                && detail.input == input
            {
                s.search_commit(cx);
            }
        })
        .detach();
        if let Some(comparison) = &mut self.commit_comparison {
            comparison.active = false;
        }
        self.selected = Some(Detail {
            active: true,
            kind,
            commit,
            files: files.into(),
            input,
            folded: Default::default(),
            rows: OnceCell::new(),
            scroll: UniformListScrollHandle::default(),
            cache: Arc::default(),
            searched: 0,
            pending: None,
            result: None,
        });
        self.layout.hide_right = false;
    }

    fn search_commit(&mut self, cx: &mut Context<Self>) {
        let (Some(detail), Some(repo)) = (&mut self.selected, &self.repo) else {
            return;
        };
        detail.pending = None;
        detail.result = None;
        detail.searched = 0;
        detail.folded.clear();
        detail.rows.take();
        detail.scroll = UniformListScrollHandle::default();
        cx.notify();
        let query = detail.input.read(cx).value();
        if query.is_empty() {
            return;
        }
        let input = detail.input.entity_id();
        let hash = detail.commit.hash.clone();
        let kind = detail.kind.clone();
        let files = detail.files.clone();
        let cache = detail.cache.clone();
        let path = repo.path.clone();
        let backend = self.backend.clone();
        detail.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let results = cx
                .background_executor()
                .spawn(async move { Results::new(&query) })
                .await;
            let response = match results {
                Ok(results) => {
                    let mut scan = Scan {
                        backend,
                        path,
                        hash,
                        kind,
                        files,
                        cache,
                        next: 0,
                        results,
                    };
                    while scan.next < scan.files.len() {
                        scan = cx
                            .background_executor()
                            .spawn(async move {
                                scan.batch();
                                scan
                            })
                            .await;
                        if scan.next < scan.files.len() {
                            let _ = this.update(cx, |s, cx| {
                                if let Some(detail) = &mut s.selected
                                    && detail.input.entity_id() == input
                                {
                                    detail.searched = scan.next;
                                    cx.notify();
                                }
                            });
                        }
                    }
                    Ok(scan.results)
                }
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |s, cx| {
                let Some(detail) = &mut s.selected else {
                    return;
                };
                if detail.input.entity_id() != input {
                    return;
                }
                detail.pending = None;
                detail.result = Some(response);
                if s.active_detail().is_some() {
                    s.reveal_commit_match(cx);
                }
                cx.notify();
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::{CACHE_BYTES, Cache, CommitFile, DiffFile, Excerpt, FileDiff, Results, Scan};
    use gpui_kit::component::diff::DiffSide;

    fn patch(text: &str) -> FileDiff {
        FileDiff {
            path: "after".into(),
            content: text.into(),
            patch: None,
            worktree: None,
            history_source: None,
            binary: false,
            truncated: false,
        }
    }

    #[test]
    fn commit_search_reuses_completed_batches_and_caps_cached_text() {
        let cache = std::sync::Arc::new(Cache::default());
        let excerpt = || Excerpt {
            text: "hit\n".to_owned(),
            truncated: false,
        };
        cache.insert(0, excerpt());
        cache.insert(6, excerpt());
        cache.insert(0, excerpt());
        let bytes = cache.inner.lock().unwrap().bytes;
        assert_eq!(bytes, 8);
        cache.inner.lock().unwrap().bytes = CACHE_BYTES - 1;
        cache.insert(1, excerpt());
        assert!(cache.get(1).is_none());
        let tmp = tempfile::tempdir().unwrap();
        let mut scan = Scan {
            backend: Default::default(),
            path: tmp.path().join("missing").to_string_lossy().into_owned(),
            hash: "a".repeat(40),
            kind: super::Kind::Commit,
            files: (0..7)
                .map(|i| CommitFile {
                    path: i.to_string(),
                    original_path: None,
                    status: "M".into(),
                })
                .collect(),
            cache,
            next: 0,
            results: Results::new("HIT").unwrap(),
        };
        scan.batch();
        assert_eq!(scan.next, 7);
        assert!(scan.results.files.contains_key("0") && scan.results.files.contains_key("6"));
        assert_eq!(scan.results.failed, 5);
    }

    #[test]
    fn commit_search_handles_real_header_like_text_crlf_and_multiple_sections() {
        let data = patch(concat!(
            "diff --git a/before b/before\ndeleted file mode 100644\n",
            "--- a/before\n+++ /dev/null\n@@ -1,2 +0,0 @@ metadata\n",
            "--- removed\r\n-DEL\r\n\\ No newline at end of file\n",
            "diff --git a/after b/after\nnew file mode 100644\n",
            "--- /dev/null\n+++ b/after\n@@ -0,0 +1,2 @@\n",
            "+++ added\r\n+end\r\n",
        ));
        let files = DiffFile::parse(&data.content).unwrap();
        let excerpt = Excerpt::from_diff(data.clone());
        assert_eq!(excerpt.text, "-- removed\nDEL\n++ added\nend\n");
        let file = CommitFile {
            path: data.path.clone(),
            original_path: Some("before".into()),
            status: "R".into(),
        };
        for (query, side, path) in [
            ("-- removed", DiffSide::Original, "before"),
            ("++ added", DiffSide::Modified, "after"),
        ] {
            let mut result = Results::new(query).unwrap();
            result.check(&file, &excerpt);
            let hits = result.highlights(&data, &files).unwrap();
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].position().path().as_str(), path);
            assert_eq!(hits[0].position().side(), side);
            assert_eq!(hits[0].position().line(), 1);
            assert_eq!(hits[0].span(), 0..query.len());
        }
    }

    #[test]
    fn commit_search_does_not_paint_context_or_unbounded_spans() {
        let data = patch(&format!(
            "--- a/after\n+++ b/after\n@@ -1 +1,2 @@\n x\n+{}\n",
            "x".repeat(12000)
        ));
        let files = DiffFile::parse(&data.content).unwrap();
        let file = CommitFile {
            path: data.path.clone(),
            original_path: None,
            status: "M".into(),
        };
        let mut result = Results::new("x").unwrap();
        result.check(&file, &Excerpt::from_diff(data.clone()));
        let hits = result.highlights(&data, &files).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits.iter().all(|hit| hit.position().line() == 2));
        assert_eq!(hits[0].span(), 0..4096);
    }
}
