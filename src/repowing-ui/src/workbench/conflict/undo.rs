use super::*;
use gpui_kit::component::WindowExt;
use std::{
    collections::VecDeque,
    ops::Range,
    time::{Duration, Instant},
};

// An editor-only undo cannot recover which blocks were deliberately chosen,
// were edited by hand, or represented deletion of the whole file. Source text
// stays immutable; store only the result and each block's mutable metadata.
struct Snapshot {
    text: String,
    blocks: Vec<(Range<usize>, Choice)>,
    edits: Vec<Range<usize>>,
    deleted: bool,
    manual_file: bool,
    current: usize,
    selection: Range<usize>,
}

impl Snapshot {
    fn new(draft: &Draft, deleted: bool) -> Self {
        Self {
            text: draft.text.clone(),
            edits: draft.edits.clone(),
            blocks: draft
                .blocks
                .iter()
                .map(|b| (b.range.clone(), b.choice))
                .collect(),
            deleted,
            manual_file: false,
            current: 0,
            selection: 0..0,
        }
    }

    fn matches(&self, merge: &Merge) -> bool {
        self.deleted == merge.deleted
            && (self.deleted
                || (self.text == merge.draft.text
                    && self.blocks.iter().zip(&merge.draft.blocks).all(
                        |((range, choice), block)| *range == block.range && *choice == block.choice,
                    )))
    }

    fn size(&self) -> usize {
        self.text.len()
            + std::mem::size_of_val(self.blocks.as_slice())
            + std::mem::size_of_val(self.edits.as_slice())
    }
}

struct Typing {
    at: Instant,
    caret: usize,
    deleting: bool,
}

pub(super) struct History {
    baseline: Snapshot,
    undo: VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
    typing: Option<Typing>,
}

impl History {
    pub(super) fn new(draft: &Draft, deleted: bool) -> Self {
        Self {
            baseline: Snapshot::new(draft, deleted),
            undo: VecDeque::new(),
            redo: Vec::new(),
            typing: None,
        }
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(super) fn break_group(&mut self) {
        self.typing = None;
    }

    fn push(&mut self, state: Snapshot) {
        // Keep the newest step even after a large paste. Bound both the
        // number of operations and the cost of keeping long merge results.
        self.undo.push_back(state);
        let mut bytes: usize = self.undo.iter().map(Snapshot::size).sum();
        while self.undo.len() > 1 && (self.undo.len() > 100 || bytes > 16 * 1024 * 1024) {
            bytes -= self.undo.pop_front().unwrap().size();
        }
    }
}

impl Merge {
    pub fn dirty(&self) -> bool {
        !self.history.baseline.matches(self)
    }

    pub(super) fn mark_saved(&mut self) {
        self.history.baseline = Snapshot::new(&self.draft, self.deleted);
    }

    fn snapshot(&self, selection: Range<usize>) -> Snapshot {
        let mut state = Snapshot::new(&self.draft, self.deleted);
        state.manual_file = self.manual_file;
        state.current = self.current;
        state.selection = selection;
        state
    }

    pub(super) fn record_edit(&mut self, old: Range<usize>, end: usize, coalesce: bool) {
        let deleting = end == old.start;
        let previous = self.history.typing.take();
        let group = previous.is_some_and(|t| {
            coalesce
                && t.at.elapsed() < Duration::from_millis(700)
                && t.deleting == deleting
                && if deleting {
                    t.caret == old.end || t.caret == old.start
                } else {
                    old.is_empty() && old.start == t.caret
                }
        });
        self.history.redo.clear();
        if !group {
            let selection = if deleting { old.end..old.end } else { old };
            self.history.push(self.snapshot(selection));
        }
        if coalesce {
            self.history.typing = Some(Typing {
                at: Instant::now(),
                caret: end,
                deleting,
            });
        }
    }

    pub(super) fn choose(&mut self, choice: Choice, index: Option<usize>, cx: &App) -> bool {
        let previous = self.snapshot(self.editor.read(cx).selected_range());
        if self.draft.blocks.is_empty() {
            let version = match choice {
                Choice::Ours => &self.file.ours,
                Choice::Theirs => &self.file.theirs,
                Choice::Base if self.file.base.is_some() => &self.file.base,
                _ => return false,
            };
            self.deleted = version.is_none();
            if let Some(text) = version {
                self.draft.text.clone_from(text);
            }
        } else {
            self.draft.choose(index, choice);
            if let Some(index) = index {
                self.current = index;
            }
        }
        if previous.matches(self) {
            return false;
        }
        if self.draft.blocks.is_empty() {
            self.draft.edits.clear();
        }
        self.manual_file = false;
        self.history.break_group();
        self.history.redo.clear();
        self.history.push(previous);
        true
    }

    fn replay(&mut self, redo: bool, w: &mut Window, cx: &mut Context<Workbench>) {
        let step = if redo {
            self.history.redo.pop()
        } else {
            self.history.undo.pop_back()
        };
        let Some(step) = step else { return };
        self.history.break_group();
        let current = self.snapshot(self.editor.read(cx).selected_range());
        if redo {
            self.history.push(current);
        } else {
            self.history.redo.push(current);
        }
        for (block, (range, choice)) in self.draft.blocks.iter_mut().zip(step.blocks) {
            block.range = range;
            block.choice = choice;
        }
        self.draft.text = step.text;
        self.draft.edits = step.edits;
        self.manual_file = step.manual_file;
        self.deleted = step.deleted;
        self.current = step.current;
        self.refresh_result(Some(step.selection), w, cx);
    }
}

impl Workbench {
    pub(super) fn merge_history(&mut self, redo: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_none()
            && !w.has_active_dialog(cx)
            && let Some(merge) = &mut self.conflict
            && !merge.composing(cx)
        {
            merge.replay(redo, w, cx);
        }
    }

    pub(in crate::workbench) fn merge_shortcuts(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(merge) = &self.conflict else { return };
        let key = &event.keystroke;
        let mods = key.modifiers;
        if !(mods.control || mods.platform)
            || mods.alt
            || w.has_active_dialog(cx)
            || merge.composing(cx)
        {
            return;
        }
        let redo = match key.key.as_str() {
            "z" => mods.shift,
            "y" if !mods.shift => true,
            _ => return,
        };
        cx.stop_propagation();
        self.merge_history(redo, w, cx);
    }
}
