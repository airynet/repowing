//! Build a display-only patch. Its hunks are never sent to Git.
use super::*;
use std::{collections::HashSet, fmt::Write as _};

pub(super) struct Original {
    pub(super) files: Vec<DiffFile>,
    changes: Vec<Hunk>,
    current: usize,
    pub(super) hidden: Arc<HashSet<DiffLinePosition>>,
}

struct Projection {
    files: Vec<DiffFile>,
    hidden: HashSet<DiffLinePosition>,
}

// The legacy unified view compares nonblank lines pairwise, stripping
// ECMAScript whitespace within each line. Never concatenate adjacent lines.
fn whitespace(c: char) -> bool {
    c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}')
}

struct Line<'a> {
    position: DiffLinePosition,
    sign: u8,
    text: &'a str,
    blank: bool,
    no_newline: bool,
}

pub(in crate::workbench) fn equivalent_text<'a>(
    old: impl Iterator<Item = &'a str>,
    new: impl Iterator<Item = &'a str>,
) -> bool {
    let mut left = old.filter(|l| !l.chars().all(whitespace));
    let mut right = new.filter(|l| !l.chars().all(whitespace));
    loop {
        match (left.next(), right.next()) {
            (None, None) => return true,
            (Some(a), Some(b))
                if a.chars()
                    .filter(|c| !whitespace(*c))
                    .eq(b.chars().filter(|c| !whitespace(*c))) => {}
            _ => return false,
        }
    }
}

fn range(token: &str, sign: char) -> Option<std::ops::Range<usize>> {
    let value = token.strip_prefix(sign)?;
    let (start, count) = value.split_once(',').unwrap_or((value, "1"));
    let count: usize = count.parse().ok()?;
    let start = start
        .parse::<usize>()
        .ok()?
        .checked_add(usize::from(count == 0))?;
    Some(start..start.checked_add(count)?)
}

// A context line consumes one line on *each* side. A blank insertion
// or deletion has no counterpart, so start a fresh hunk after the gap.
// This retains actual line numbers on both sides of every later change.
struct Writer<'a> {
    patch: &'a mut String,
    start: [usize; 2],
    next: [usize; 2],
    body: String,
}

impl Writer<'_> {
    fn emit(&mut self, sign: u8, line: &Line<'_>) {
        self.body.push(sign as char);
        self.body.push_str(line.text);
        self.body.push('\n');
        if line.no_newline {
            self.body.push_str("\\ No newline at end of file\n");
        }
        self.next[0] += usize::from(sign != b'+');
        self.next[1] += usize::from(sign != b'-');
    }

    fn flush(&mut self) {
        if self.body.is_empty() {
            return;
        }
        let field = |side: usize| {
            let count = self.next[side] - self.start[side];
            (self.start[side] - usize::from(count == 0), count)
        };
        let (old, removed) = field(0);
        let (new, added) = field(1);
        writeln!(self.patch, "@@ -{old},{removed} +{new},{added} @@").unwrap();
        self.patch.push_str(&self.body);
        self.body.clear();
        self.start = self.next;
    }

    fn neutral(&mut self, mut old: &[Line<'_>], mut new: &[Line<'_>]) {
        while !old.is_empty() || !new.is_empty() {
            if let ([a, rest_a @ ..], [b, rest_b @ ..]) = (old, new)
                && a.blank == b.blank
            {
                self.emit(b' ', b);
                old = rest_a;
                new = rest_b;
            } else {
                self.flush();
                if old.first().is_some_and(|l| l.blank) {
                    self.next[0] += 1;
                    old = &old[1..];
                } else {
                    self.next[1] += 1;
                    new = &new[1..];
                }
                self.start = self.next;
            }
        }
    }
}

fn project(content: &str, files: &[DiffFile], truncated: bool) -> Option<Projection> {
    let mut patch = String::with_capacity(content.len());
    let mut hidden = HashSet::new();
    let mut source = files.iter().flat_map(DiffFile::source_lines);
    let mut lines = content.lines().peekable();
    while let Some(header) = lines.next() {
        let Some(ranges) = header.strip_prefix("@@ ") else {
            writeln!(patch, "{header}").unwrap();
            continue;
        };
        let mut tokens = ranges.split_whitespace();
        let old = range(tokens.next()?, '-')?;
        let new = range(tokens.next()?, '+')?;
        let start = [old.start, new.start];
        let end = [old.end, new.end];
        let mut next = start;
        let mut rows = Vec::new();
        while next != end {
            let Some(&raw) = lines.peek() else { break };
            let Some(&sign @ (b' ' | b'-' | b'+')) = raw.as_bytes().first() else {
                break;
            };
            lines.next();
            let (position, text) = source.next()?;
            let side = if sign == b'-' {
                DiffSide::Original
            } else {
                DiffSide::Modified
            };
            if position.side() != side
                || position.line() != next[usize::from(sign != b'-')]
                || text.as_str() != &raw[1..]
            {
                return None;
            }
            next[0] += usize::from(sign != b'+');
            next[1] += usize::from(sign != b'-');
            if next[0] > end[0] || next[1] > end[1] {
                return None;
            }
            let no_newline = lines.next_if_eq(&"\\ No newline at end of file").is_some();
            rows.push(Line {
                position,
                sign,
                text: &raw[1..],
                blank: sign != b' ' && raw[1..].chars().all(whitespace),
                no_newline,
            });
        }
        let incomplete = next != end;
        if incomplete && !truncated {
            return None;
        }
        let mut writer = Writer {
            patch: &mut patch,
            start,
            next: start,
            body: String::new(),
        };
        let mut rest = rows.as_slice();
        while let Some(first) = rest.first() {
            if first.sign == b' ' {
                writer.emit(b' ', first);
                rest = &rest[1..];
                continue;
            }
            let removed = rest.iter().take_while(|l| l.sign == b'-').count();
            let added = rest[removed..]
                .iter()
                .take_while(|l| l.sign == b'+')
                .count();
            let (block, tail) = rest.split_at(removed + added);
            let (before, after) = block.split_at(removed);
            // An incomplete final run can still contain a substantive edit
            // beyond the display limit. Never suppress that run.
            if !(incomplete && tail.is_empty())
                && equivalent_text(before.iter().map(|l| l.text), after.iter().map(|l| l.text))
            {
                hidden.extend(block.iter().map(|l| l.position.clone()));
                writer.neutral(before, after);
            } else {
                for row in block {
                    writer.emit(row.sign, row);
                }
            }
            rest = tail;
        }
        writer.flush();
    }
    if source.next().is_some() {
        return None;
    }
    let filtered = if hidden.is_empty() {
        files.to_vec()
    } else {
        DiffFile::parse(&patch).ok()?
    };
    if filtered.len() != files.len()
        || filtered
            .iter()
            .zip(files)
            .any(|(a, b)| a.path() != b.path())
    {
        return None;
    }
    Some(Projection {
        files: filtered,
        hidden,
    })
}

impl Review {
    fn replace_files(&self, files: Vec<DiffFile>, cx: &mut App) {
        let Some(display) = &self.display else { return };
        display.state.update(cx, |state, cx| {
            state.set_files(files, cx);
            if let Some(h) = self.changes.get(self.current) {
                state.scroll_to_line(h.first_line(), cx);
            }
        });
        if let Some(find) = &self.find {
            find.update(cx, |s, cx| s.search(true, cx));
        }
    }

    fn apply_projection(&mut self, projection: Projection, cx: &mut App) {
        let Some(display) = &self.display else { return };
        let full = Original {
            files: display.state.read(cx).files().to_vec(),
            changes: std::mem::take(&mut self.changes),
            current: self.current,
            hidden: projection.hidden.into(),
        };
        // Keep the original operation number inside every retained hunk.
        // Removing earlier whitespace must never shift a Git write target.
        self.current = 0;
        for (index, hunk) in full.changes.iter().enumerate() {
            if full.hidden.contains(&hunk.anchor) {
                continue;
            }
            if index < full.current {
                self.current = self.changes.len() + 1;
            }
            self.changes.push(hunk.clone());
        }
        self.current = self.current.min(self.changes.len().saturating_sub(1));
        self.original = Some(full);
        self.replace_files(projection.files, cx);
    }

    pub(super) fn restore_full(&mut self, cx: &mut App) {
        self.filtering = None;
        let Some(full) = self.original.take() else {
            return;
        };
        self.current = self
            .changes
            .get(self.current)
            .and_then(|current| full.changes.iter().position(|h| h.anchor == current.anchor))
            .unwrap_or(full.current);
        self.changes = full.changes;
        self.replace_files(full.files, cx);
    }

    pub(super) fn filter_notice(&self) -> Option<&'static str> {
        if self.filtering.is_some() {
            return Some("正在筛选空白改动…");
        }
        let full = self.original.as_ref()?;
        Some(if full.hidden.is_empty() {
            "已忽略空白 · 没有纯空白改动"
        } else if self.changes.is_empty() {
            "已忽略空白 · 没有其他文本改动"
        } else {
            "已忽略空白 · 显示原始行号"
        })
    }
}

impl Workbench {
    pub(super) fn toggle_whitespace(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.toggle_draft_whitespace(cx) {
            return;
        }
        let Some(review) = self.tabs.review_mut() else {
            return;
        };
        let Some(display) = review.display.as_ref().map(|d| d.state.clone()) else {
            return;
        };
        if !self.prefs.unified {
            return;
        }
        w.focus(&display.focus_handle(cx), cx);
        if review.original.is_some() || review.filtering.is_some() {
            review.restore_full(cx);
            cx.notify();
            return;
        }
        let content = review.data.content.clone();
        let truncated = review.data.truncated;
        let files = display.read(cx).files().to_vec();
        review.filtering = Some(cx.spawn(async move |this, cx| {
            let projection = cx
                .background_executor()
                .spawn(async move { project(&content, &files, truncated) })
                .await;
            let _ = this.update(cx, |s, cx| {
                // A reload or a closed tab invalidates the old display entity.
                let Some(review) = s
                    .tabs
                    .reviews_mut()
                    .find(|r| r.display.as_ref().is_some_and(|d| d.state == display))
                else {
                    return;
                };
                review.filtering = None;
                if let Some(projection) = projection {
                    review.apply_projection(projection, cx);
                } else {
                    s.notice(Notice::Warning, "无法确认补丁行号，已保留完整差异");
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{DiffFile, DiffParseOptions, DiffSide, Projection, project};

    fn filtered(content: &str, truncated: bool) -> Projection {
        let files =
            DiffFile::parse_with(content, DiffParseOptions::new().truncated_hunks(truncated))
                .unwrap();
        project(content, &files, truncated).expect("coordinates should agree with GPUI")
    }

    #[test]
    fn whitespace_pairs_nonblank_lines_and_keeps_absolute_coordinates_after_gaps() {
        let view = filtered(
            concat!(
                "diff --git a/before b/after\nrename from before\nrename to after\n--- a/before\n+++ b/after\n",
                "@@ -40,7 +50,8 @@\n",
                "-\t\n- old value\n-a b\n+old\tvalue\n+\n+  \n+ab\n",
                " context\n-before\n+after\n keep\n- x \n+x\n",
            ),
            false,
        );
        let file = &view.files[0];
        assert_eq!(file.original_path().unwrap().as_str(), "before");
        assert_eq!(file.path().as_str(), "after");
        assert_eq!((file.deletions(), file.additions()), (1, 1));
        assert_eq!(view.hidden.len(), 9);
        use DiffSide::{Modified as M, Original as O};
        let rows = file
            .source_lines()
            .map(|(p, s)| (p.side(), p.line(), s.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            rows,
            [
                (M, 50, "old\tvalue"),
                (M, 53, "ab"),
                (M, 54, "context"),
                (O, 44, "before"),
                (M, 55, "after"),
                (M, 56, "keep"),
                (M, 57, "x")
            ]
        );
    }

    #[test]
    fn whitespace_keeps_mixed_runs_line_boundaries_and_header_like_content() {
        let view = filtered(
            concat!(
                "--- a/f\n+++ b/f\n@@ -1,7 +1,6 @@\n",
                "-value \n--- source\n+value\n+++ source\n",
                " anchor\n-a\n-b\n+ab\n",
                " c\n-\u{feff}文　字\r\n+文字\n\\ No newline at end of file\n"
            ),
            false,
        );
        let f = &view.files[0];
        assert_eq!((f.deletions(), f.additions()), (4, 3));
        assert_eq!(view.hidden.len(), 2);
        assert_eq!(f.source_lines().last().unwrap().1.as_str(), "文字");
    }

    #[test]
    fn whitespace_handles_added_and_deleted_empty_lines_across_files() {
        let view = filtered(
            concat!(
                "diff --git a/new b/new\nnew file mode 100644\n--- /dev/null\n+++ b/new\n@@ -0,0 +1 @@\n+   \n",
                "diff --git a/old b/old\ndeleted file mode 100644\n--- a/old\n+++ /dev/null\n@@ -1 +0,0 @@\n-\t\n",
                "diff --git a/other b/other\n--- a/other\n+++ b/other\n@@ -1 +1 @@\n-foo\n+bar\n"
            ),
            false,
        );
        assert_eq!(view.files.len(), 3);
        assert_eq!(view.hidden.len(), 2);
        assert_eq!(view.files[0].source_lines().count(), 0);
        assert_eq!(view.files[1].source_lines().count(), 0);
        assert_eq!(view.files[2].additions(), 1);
    }

    #[test]
    fn whitespace_never_suppresses_a_partially_loaded_change() {
        let content = "--- a/f\n+++ b/f\n@@ -1,3 +1,20 @@\n-old \n+old\n context\n- word\n+word\n";
        let view = filtered(content, true);
        assert_eq!(view.hidden.len(), 2);
        assert_eq!(
            (view.files[0].deletions(), view.files[0].additions()),
            (1, 1)
        );
        assert!(project(content, &view.files, true).is_none());
    }
}
