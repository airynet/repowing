use repowing_core::model::ConflictFile;
use std::{collections::HashMap, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Base,
    Ours,
    Theirs,
    Both,
    Manual,
}

impl Choice {
    pub fn includes(self, side: Self) -> bool {
        self == side || (self == Self::Both && matches!(side, Self::Ours | Self::Theirs))
    }

    pub fn toggle(self, side: Self) -> Self {
        match (self, side) {
            (Self::Manual, _) => Self::Manual,
            (Self::Both, Self::Ours) => Self::Theirs,
            (Self::Both, Self::Theirs) => Self::Ours,
            (Self::Base, _) => side,
            (old, _) if old == side => Self::Base,
            _ => Self::Both,
        }
    }
}

pub(super) struct Block {
    pub range: Range<usize>,
    pub base: Option<String>,
    pub ours: String,
    pub theirs: String,
    pub choice: Choice,
    unresolved: Option<String>,
    newline: &'static str,
}

pub(super) struct Draft {
    pub text: String,
    pub blocks: Vec<Block>,
    pub edits: Vec<Range<usize>>,
    // Keep the original auto-merged context separate from the editable draft.
    context: Vec<String>,
}

fn marker(line: &str, width: usize) -> Option<u8> {
    let bytes = line.trim_end_matches(['\r', '\n']).as_bytes();
    let &first = bytes.first()?;
    (width > 0
        && matches!(first, b'<' | b'|' | b'=' | b'>')
        && matches!(bytes.get(width), None | Some(b' '))
        && bytes.get(..width)?.iter().all(|b| *b == first))
    .then_some(first)
}

pub(super) fn has_markers(text: &str, width: usize) -> bool {
    text.lines().any(|line| marker(line, width).is_some())
}

fn parse(text: &str, width: usize) -> Vec<Block> {
    let mut out = Vec::new();
    let mut start = None;
    let mut ancestor = None;
    let mut divider = None;
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let end = pos + line.len();
        match marker(line, width) {
            Some(b'<') => {
                start = Some((pos, end));
                ancestor = None;
                divider = None;
            }
            Some(b'|') if start.is_some() && divider.is_none() => ancestor = Some((pos, end)),
            Some(b'=') if start.is_some() && divider.is_none() => divider = Some((pos, end)),
            Some(b'>') => {
                if let (Some((begin, left)), Some((split, right))) = (start.take(), divider.take())
                {
                    out.push(Block {
                        range: begin..end,
                        ours: text[left..ancestor.map_or(split, |(at, _)| at)].to_owned(),
                        base: ancestor.map(|(_, at)| text[at..split].to_owned()),
                        theirs: text[right..pos].to_owned(),
                        choice: Choice::Base,
                        unresolved: None,
                        newline: if text[begin..left].ends_with("\r\n") {
                            "\r\n"
                        } else {
                            "\n"
                        },
                    });
                }
            }
            _ => {}
        }
        pos = end;
    }
    out
}

// Git may insert a newline just to put a closing marker on its own line.
fn trim_synthetic_newline(section: &mut String, version: Option<&str>) {
    if let Some(version) = version
        && !version.ends_with('\n')
        && let Some(body) = section.strip_suffix('\n')
    {
        let body = body.strip_suffix('\r').unwrap_or(body);
        if version
            .replace("\r\n", "\n")
            .ends_with(&body.replace("\r\n", "\n"))
        {
            section.truncate(body.len());
        }
    }
}

fn projection(text: &str, blocks: &[Block], ours: bool) -> String {
    let mut result = String::new();
    let mut last = 0;
    for b in blocks {
        result.push_str(&text[last..b.range.start]);
        result.push_str(if ours { &b.ours } else { &b.theirs });
        last = b.range.end;
    }
    result.push_str(&text[last..]);
    result
}

impl Block {
    fn original(&self) -> &str {
        self.base
            .as_deref()
            .or(self.unresolved.as_deref())
            .expect("preserved conflict")
    }
}

impl Draft {
    pub fn new(file: &ConflictFile) -> Self {
        let mut working = file.result.as_deref().unwrap_or_default().to_owned();
        let mut blocks = parse(&working, file.marker_size);
        if blocks.iter().any(|b| b.base.is_none())
            && let Some(reference) = &file.ancestor_merge
        {
            let mut reference = reference.replace("\r\n", "\n");
            if working.contains("\r\n") && !working.replace("\r\n", "").contains('\n') {
                reference = reference.replace('\n', "\r\n");
            }
            let parsed = parse(&reference, file.marker_size);
            // Only replace context if both projections agree. A partially
            // resolved file may already contain valuable edits between blocks.
            if !parsed.is_empty()
                && [true, false].into_iter().all(|side| {
                    projection(&working, &blocks, side) == projection(&reference, &parsed, side)
                })
            {
                working = reference;
                blocks = parsed;
            } else {
                let mut known = HashMap::new();
                for b in parsed {
                    known
                        .entry((b.ours, b.theirs))
                        .and_modify(|old: &mut Option<String>| {
                            if old != &b.base {
                                *old = None;
                            }
                        })
                        .or_insert(b.base);
                }
                for b in &mut blocks {
                    if b.base.is_none() {
                        b.base = known
                            .get(&(b.ours.clone(), b.theirs.clone()))
                            .cloned()
                            .flatten();
                    }
                }
            }
        }
        let mut text = String::new();
        let mut context = Vec::with_capacity(blocks.len() + 1);
        let mut last = 0;
        for b in &mut blocks {
            if b.range.end == working.len() {
                trim_synthetic_newline(&mut b.ours, file.ours.as_deref());
                trim_synthetic_newline(&mut b.theirs, file.theirs.as_deref());
                if let Some(base) = &mut b.base {
                    trim_synthetic_newline(base, file.base.as_deref());
                }
            }
            if file.base.as_deref().is_none_or(str::is_empty) {
                b.base.get_or_insert_default();
            }
            context.push(working[last..b.range.start].to_owned());
            text.push_str(&working[last..b.range.start]);
            let start = text.len();
            // Do not guess an ancestor for unmatched two-way markers.
            if b.base.is_none() {
                b.unresolved = Some(working[b.range.clone()].to_owned());
            }
            text.push_str(b.original());
            last = b.range.end;
            b.range = start..text.len();
        }
        text.push_str(&working[last..]);
        context.push(working[last..].to_owned());
        Self {
            text,
            blocks,
            context,
            edits: Vec::new(),
        }
    }

    // Project the two sides into the same rows. Git's raw index versions can
    // have entirely different context after independent non-conflicting edits.
    // Padding and deletion labels are display-only and never enter the result.
    pub fn sources(&self, full: bool, show_base: bool) -> ([String; 3], Vec<Range<usize>>) {
        let mut text: [String; 3] = Default::default();
        let mut rows = Vec::with_capacity(self.blocks.len());
        let mut row = 0;
        for (i, b) in self.blocks.iter().enumerate() {
            let context = if full { &self.context[i] } else { "" };
            row += context.lines().count();
            let section = [
                b.ours.as_str(),
                b.base.as_deref().unwrap_or("（无法确定共同祖先）"),
                b.theirs.as_str(),
            ];
            let mut height = section[0]
                .lines()
                .count()
                .max(section[2].lines().count())
                .max(1);
            if show_base {
                height = height.max(section[1].lines().count());
            }
            for (index, part) in section.into_iter().enumerate() {
                if index == 1 && !show_base {
                    continue;
                }
                let target = &mut text[index];
                target.push_str(context);
                let display = match (index, part) {
                    (1, "") => "（无祖先内容）",
                    (_, "") => "（删除此段）",
                    _ => part,
                };
                target.push_str(display);
                let padding =
                    height - display.lines().count() + usize::from(!display.ends_with('\n'));
                target.extend(std::iter::repeat_n('\n', padding));
            }
            rows.push(row..row + height);
            row += height;
        }
        if full {
            for (index, target) in text.iter_mut().enumerate() {
                if index != 1 || show_base {
                    target.push_str(&self.context[self.blocks.len()]);
                }
            }
        }
        (text, rows)
    }

    pub fn pending(&self) -> usize {
        self.blocks
            .iter()
            .filter(|b| b.choice == Choice::Base)
            .count()
    }

    pub fn choose(&mut self, index: Option<usize>, choice: Choice) {
        let mut text = String::with_capacity(self.text.len());
        let mut last = 0;
        // Only unedited blocks can be replaced. Move the hand-edited spans
        // between them along with their text, in a single forward pass.
        let mut spans = self.edits.iter_mut().peekable();
        for (i, b) in self.blocks.iter_mut().enumerate() {
            while let Some(span) = spans.next_if(|span| span.start < b.range.end) {
                let shift = text.len() as isize - last as isize;
                *span =
                    span.start.saturating_add_signed(shift)..span.end.saturating_add_signed(shift);
            }
            text.push_str(&self.text[last..b.range.start]);
            let start = text.len();
            if b.choice == Choice::Manual || index.is_some_and(|n| n != i) {
                text.push_str(&self.text[b.range.clone()]);
            } else {
                b.choice = choice;
                match choice {
                    Choice::Ours => text.push_str(&b.ours),
                    Choice::Theirs => text.push_str(&b.theirs),
                    Choice::Both => {
                        text.push_str(&b.ours);
                        if !b.ours.is_empty() && !b.theirs.is_empty() && !b.ours.ends_with('\n') {
                            text.push_str(b.newline);
                        }
                        text.push_str(&b.theirs);
                    }
                    Choice::Base => text.push_str(b.original()),
                    Choice::Manual => unreachable!(),
                }
            }
            last = b.range.end;
            b.range = start..text.len();
        }
        let shift = text.len() as isize - last as isize;
        for span in spans {
            *span = span.start.saturating_add_signed(shift)..span.end.saturating_add_signed(shift);
        }
        text.push_str(&self.text[last..]);
        self.text = text;
    }

    // GPUI reports UTF-8 byte ranges, in the order the edits were applied.
    pub fn edited(&mut self, old: Range<usize>, end: usize, new_len: usize) {
        let delta = end as isize - old.end as isize;
        // Edits in the common context also need line highlights. Merge
        // touching runs so consecutive keystrokes cost one span.
        let first = self.edits.partition_point(|r| r.end < old.start);
        let after = self.edits.partition_point(|r| r.start <= old.end);
        let mut changed = old.start..end;
        if first < after {
            changed.start = changed.start.min(self.edits[first].start);
            changed.end = changed
                .end
                .max(self.edits[after - 1].end.saturating_add_signed(delta));
        }
        for span in &mut self.edits[after..] {
            *span = span.start.saturating_add_signed(delta)..span.end.saturating_add_signed(delta);
        }
        self.edits.splice(first..after, [changed]);
        let mut insertion_claimed = false;
        for b in &mut self.blocks {
            let range = &mut b.range;
            let inside = old.is_empty()
                && (range.contains(&old.start)
                    || old.start == range.start
                    || (old.start == range.end && (end == new_len || b.choice == Choice::Manual)));
            if inside && !insertion_claimed {
                insertion_claimed = true;
                range.end = range.end.saturating_add_signed(delta);
                b.choice = Choice::Manual;
            } else if old.end <= range.start {
                range.start = range.start.saturating_add_signed(delta);
                range.end = range.end.saturating_add_signed(delta);
            } else if old.start < range.end {
                if range.start > old.start {
                    range.start = end;
                }
                range.end = range.end.max(old.end).saturating_add_signed(delta);
                b.choice = Choice::Manual;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> ConflictFile {
        ConflictFile {
            marker_size: 3,
            ancestor_merge: None,
            base: Some("根\n".into()),
            ours: Some("左\n".into()),
            theirs: Some("右\n".into()),
            result: Some(text.into()),
            fingerprint: String::new(),
        }
    }

    #[test]
    fn ancestor_alignment_preserves_partial_edits_and_line_endings() {
        let mut source = file("自定义\r\n<<< HEAD\r\n左\r\n===\r\n右\r\n>>> input\r\n");
        source.ancestor_merge =
            Some("old\n<<< ours\n左\n||| base\n根\n===\n右\n>>> theirs\n".into());
        let mut draft = Draft::new(&source);
        assert_eq!(draft.text, "自定义\r\n根\r\n");
        draft.choose(Some(0), Choice::Both);
        assert_eq!(draft.text, "自定义\r\n左\r\n右\r\n");
        source.ours = Some("左".into());
        source.theirs = Some("右".into());
        let mut draft = Draft::new(&source);
        draft.choose(None, Choice::Theirs);
        assert_eq!(draft.text, "自定义\r\n右");
        draft.choose(None, Choice::Both);
        assert_eq!(draft.text, "自定义\r\n左\r\n右");
    }

    #[test]
    fn ambiguous_ancestor_keeps_markers_and_manual_edits_survive_bulk_selection() {
        let plain = "<<< current\n左\n===\n右\n>>> incoming\n";
        let mut source = file(&format!("{plain}middle\n{plain}"));
        source.ancestor_merge =
            Some("<<<\n左\n|||\n1\n===\n右\n>>>\nother\n<<<\n左\n|||\n2\n===\n右\n>>>\n".into());
        let mut draft = Draft::new(&source);
        assert!(has_markers(&draft.text, 3));
        assert!(!has_markers("<<<<\n====\n", 3));
        let old = draft.blocks[0].range.clone();
        draft.text.replace_range(old.clone(), "手动\n");
        draft.edited(old, "手动\n".len(), draft.text.len());
        draft.choose(None, Choice::Theirs);
        assert_eq!(draft.text, "手动\nmiddle\n右\n");
        assert_eq!(draft.pending(), 0);
        assert!(!has_markers(&draft.text, 3));
        assert_eq!(draft.blocks[0].choice, Choice::Manual);
    }

    #[test]
    fn source_blocks_align_even_with_unrelated_auto_merges_and_deleted_lines() {
        let mut source =
            file("自动合并😀\r\n<<<\n左\n左2\n|||\n根\n===\n右\n>>>\n中\n<<<\n===\n新\n>>>\n尾");
        source.ours = Some("本地\n左\n左2\n中\n尾".into());
        source.theirs = Some("旧\n右\n中\n新\n另一侧\n".into());
        let mut draft = Draft::new(&source);
        let original = draft.text.clone();
        let (sides, ranges) = draft.sources(true, false);
        assert_eq!(ranges, [1..3, 4..5]);
        assert_eq!(sides[0], "自动合并😀\r\n左\n左2\n中\n（删除此段）\n尾");
        assert_eq!(sides[2], "自动合并😀\r\n右\n\n中\n新\n尾");
        draft.choose(Some(1), Choice::Theirs);
        assert_eq!(draft.sources(true, false), (sides, ranges));
        let (filtered, rows) = draft.sources(false, true);
        assert_eq!(rows, [0..2, 2..3]);
        assert_eq!(filtered[2], "右\n\n新\n");
        assert!(filtered[1].contains("无法确定"));
        draft.choose(Some(1), Choice::Base);
        assert_eq!(draft.text, original);
        assert!(has_markers(&draft.text, 3));
    }

    #[test]
    fn merge_highlights_follow_edits_between_blocks_during_bulk_choices() {
        let block = "<<<\n当前加长\n|||\n根\n===\n右\n>>>\n";
        let mut draft = Draft::new(&file(&format!("{block}中间\n{block}尾部\n")));
        for (old, new) in [("尾部", "末尾😀"), ("中间", "手"), ("手", "手写")] {
            let start = draft.text.find(old).unwrap();
            let range = start..start + old.len();
            draft.text.replace_range(range.clone(), new);
            draft.edited(range, start + new.len(), draft.text.len());
        }
        for choice in [Choice::Ours, Choice::Both, Choice::Theirs, Choice::Base] {
            draft.choose(None, choice);
            let highlighted: Vec<_> = draft
                .edits
                .iter()
                .map(|span| &draft.text[span.clone()])
                .collect();
            assert_eq!(highlighted, ["手写", "末尾😀"]);
        }
    }

    #[test]
    fn typing_at_the_end_of_a_manually_replaced_block_preserves_its_range() {
        let block = "<<<\n左\n|||\n根\n===\n右\n>>>\n";
        let mut draft = Draft::new(&file(&format!("{block}保留\n{block}")));
        for (i, text) in ["自", "定义", "😀", "\n"].into_iter().enumerate() {
            let range = draft.blocks[0].range.clone();
            let edit = if i == 0 { range } else { range.end..range.end };
            draft.text.replace_range(edit.clone(), text);
            draft.edited(edit.clone(), edit.start + text.len(), draft.text.len());
        }
        draft.choose(None, Choice::Ours);
        assert_eq!(draft.text, "自定义😀\n保留\n左\n");
        assert_eq!(&draft.text[draft.blocks[0].range.clone()], "自定义😀\n");
        assert_eq!(&draft.text[draft.blocks[1].range.clone()], "左\n");
    }

    #[test]
    fn edit_across_multiple_blocks_does_not_duplicate_or_overwrite_results() {
        let block = "<<<\n左\n|||\n根\n===\n右\n>>>\n";
        let mut draft = Draft::new(&file(&format!("{block}a\n{block}b\n{block}")));
        let edit = 0..draft.blocks[1].range.end;
        draft.text.replace_range(edit.clone(), "合并\n");
        draft.edited(edit, "合并\n".len(), draft.text.len());
        draft.choose(None, Choice::Ours);
        assert_eq!(draft.text, "合并\nb\n左\n");
    }
}
