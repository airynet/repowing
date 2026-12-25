use super::*;

impl Tree {
    pub(super) fn entry(&self, index: usize) -> Option<&DirectoryEntry> {
        self.rows.get(index)?.entry.as_deref()
    }

    pub(super) fn reveal(&mut self, index: usize) {
        self.viewport.cursor = self.entry(index).map(|entry| Cursor {
            index,
            path: entry.path.clone(),
        });
        self.viewport.pending = None;
        // The toolbar takes up one row. When extending upwards, keep the
        // bottom of a visible selection in view if the cursor still fits.
        let scroll = &self.viewport.scroll;
        let target = self
            .selection
            .as_ref()
            .and_then(|selection| selection.rows.last().copied())
            .filter(|&last| {
                if last <= index {
                    return false;
                }
                let state = scroll.0.borrow();
                let top = -state.base_handle.offset().y;
                let height = px(ROW_HEIGHT);
                state.last_item_size.is_some_and(|size| {
                    top <= height * index
                        && height * (last + 1) <= top + size.item.height
                        && height * (last - index + 2) <= size.item.height
                })
            })
            .unwrap_or(index);
        scroll.scroll_to_item(target, ScrollStrategy::Nearest);
    }

    pub(super) fn cursor_index(&self) -> Option<usize> {
        let cursor = self.viewport.cursor.as_ref()?;
        if self
            .entry(cursor.index)
            .is_some_and(|e| e.path == cursor.path)
        {
            return Some(cursor.index);
        }
        // A refresh or a newly loaded sibling can change the flattened row index.
        self.index_of(&cursor.path)
    }

    fn destination(&self, key: &str, current: Option<usize>) -> Option<usize> {
        let rows = &self.rows;
        let real = |&i: &usize| rows[i].entry.is_some();
        match key {
            "home" => (0..rows.len()).find(real),
            "end" => (0..rows.len()).rfind(real),
            "up" => (0..current.unwrap_or(rows.len())).rfind(real),
            "down" => (current.map_or(0, |i| i + 1)..rows.len()).find(real),
            "left" => {
                let i = current?;
                (0..i).rfind(|&j| rows[j].depth < rows[i].depth && rows[j].entry.is_some())
            }
            "right" => {
                let i = current?;
                let child = rows.get(i + 1)?;
                (child.depth > rows[i].depth && child.entry.is_some()).then_some(i + 1)
            }
            _ => None,
        }
    }
}

impl Workbench {
    pub(super) fn clear_directory_query(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.dir_filter
            .update(cx, |input, cx| input.set_value("", w, cx));
        self.search_files(false, cx);
    }

    pub(super) fn activate_directory_row(
        &mut self,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.directory.selection = None;
        self.directory.reveal(index);
        cx.notify();
        let Some(entry) = self.directory.entry(index) else {
            return;
        };
        if entry.expandable {
            self.toggle_directory(entry.path.clone(), cx);
        } else if !entry.directory && !entry.protected && self.busy.is_none() {
            self.open_entry(entry.path.clone(), w, cx);
        }
    }

    pub(super) fn directory_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if !self.directory_focus.is_focused(w)
            || modifiers.control
            || modifiers.platform
            || modifiers.alt
        {
            return;
        }
        match key {
            "escape" => {
                if self.directory.selection.take().is_some() {
                    cx.notify();
                } else if !self.directory.query.is_empty() {
                    self.clear_directory_query(w, cx);
                } else {
                    return;
                }
                cx.stop_propagation();
                return;
            }
            "up" | "down" | "home" | "end" => {}
            "left" | "right" | "enter" if !modifiers.shift => {}
            _ => return,
        }
        cx.stop_propagation();
        let tree = &mut self.directory;
        let current = tree.cursor_index();
        if let Some(index) = current {
            let row = &tree.rows[index];
            let toggle = row.entry.as_ref().is_some_and(|e| e.expandable)
                && matches!((key, row.open), ("left", true) | ("right", false));
            if key == "enter" || toggle {
                self.activate_directory_row(index, w, cx);
                return;
            }
        }
        let Some(index) = tree.destination(key, current) else {
            return;
        };
        if modifiers.shift {
            tree.select(index, modifiers, current);
        } else {
            tree.selection = None;
        }
        tree.reveal(index);
        cx.notify();
    }
}
