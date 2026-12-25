use super::*;
use crate::ui::menu::PopupMenu;
use management::blame::Blame;
use review::Review;

impl Tab {
    pub(super) fn document(&self, path: &str) -> bool {
        self.path == path && !matches!(self.mode, Mode::Review(_) | Mode::Blame(_))
    }

    pub(super) fn follows_worktree(&self) -> bool {
        !matches!(&self.mode, Mode::Review(review) if !review.source.mutable())
    }

    pub(super) fn label(&self) -> String {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        match &self.mode {
            Mode::Review(review)
                if matches!(
                    review.source,
                    review::Source::Commit(..) | review::Source::Stash { .. }
                ) =>
            {
                name.to_owned()
            }
            _ => self.caption(name),
        }
    }

    pub(super) fn caption(&self, name: &str) -> String {
        match &self.mode {
            Mode::Review(review) if self.dirty => format!("● {} · {name}", review.source.caption()),
            Mode::Review(review) => format!("{} · {name}", review.source.caption()),
            Mode::Blame(_) => format!("批注 · {name}"),
            _ if self.dirty => format!("● {name}"),
            _ => name.to_owned(),
        }
    }
}

#[derive(Clone)]
pub(super) struct DragTab {
    pub id: EntityId,
    pub label: String,
}

impl Render for DragTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .bg(cx.theme().accent)
            .text_color(cx.theme().foreground)
            .child(self.label.clone())
    }
}

impl Tabs {
    pub(in crate::workbench) fn current_id(&self) -> Option<EntityId> {
        self.current().map(|tab| tab.editor.entity_id())
    }

    pub(in crate::workbench) fn review(&self) -> Option<&Review> {
        match &self.current()?.mode {
            Mode::Review(review) => Some(review),
            _ => None,
        }
    }

    pub(in crate::workbench) fn review_mut(&mut self) -> Option<&mut Review> {
        match &mut self.current_mut()?.mode {
            Mode::Review(review) => Some(review),
            _ => None,
        }
    }

    pub(in crate::workbench) fn reviews_mut(&mut self) -> impl Iterator<Item = &mut Review> {
        self.items.iter_mut().filter_map(|tab| match &mut tab.mode {
            Mode::Review(review) => Some(review.as_mut()),
            _ => None,
        })
    }

    pub(in crate::workbench) fn blame(&self) -> Option<&Blame> {
        match &self.current()?.mode {
            Mode::Blame(blame) => Some(blame),
            _ => None,
        }
    }

    pub(in crate::workbench) fn filter_blame(&mut self, input: Entity<InputState>, cx: &App) {
        for tab in &mut self.items {
            if let Mode::Blame(blame) = &mut tab.mode
                && blame.filter == input
            {
                blame.search(cx);
                break;
            }
        }
    }

    pub(super) fn invalidate_views(&mut self, editor: EntityId) {
        let Some(index) = self.index(editor) else {
            return;
        };
        let path = self.items[index].path.clone();
        for tab in &mut self.items {
            if tab.path == path && tab.follows_worktree() && tab.editor.entity_id() != editor {
                tab.stale = true;
            }
        }
    }

    pub(in crate::workbench) fn show_review(
        &mut self,
        mut review: Review,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        let index = self.items.iter().position(|tab| {
            tab.path == review.data.path && matches!(&tab.mode, Mode::Review(old) if
                match (&old.source, &review.source) {
                    (review::Source::Changes(left, _), review::Source::Changes(right, _)) => left == right,
                    (left, right) => left == right,
                })
        });
        if review.source.mutable()
            && let Some(i) = self.draft_index(&review.data.path)
            && (index == Some(i)
                || (index.is_none() && self.items[i].comparison.is_none() && review.can_edit()))
        {
            self.active = Some(i);
            self.reveal();
            if self.items[i].comparison.is_none() {
                self.items[i].version = reload::diff_version(&review.data);
                self.items[i].declined = None;
                self.items[i].mode = Mode::Review(Box::new(review));
            }
            return;
        }
        if let Some(index) = index
            && let Mode::Review(old) = &mut self.items[index].mode
        {
            review.restore_find(old, cx);
            self.items[index].comparison = None;
        }
        self.show_view(
            index,
            review.data.path.clone(),
            Mode::Review(Box::new(review)),
            w,
            cx,
        );
    }

    pub(in crate::workbench) fn show_annotations(
        &mut self,
        path: String,
        lines: Vec<LineAttribution>,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        let existing = self
            .items
            .iter()
            .position(|tab| tab.path == path && matches!(tab.mode, Mode::Blame(_)));
        if let Some(index) = existing {
            let tab = &mut self.items[index];
            if let Mode::Blame(blame) = &mut tab.mode {
                blame.lines = lines;
                blame.filter_lines(cx);
                tab.stale = false;
                self.active = Some(index);
                self.reveal();
                return;
            }
        }
        let blame = Blame::new(lines, w, cx);
        self.show_view(None, path, Mode::Blame(Box::new(blame)), w, cx);
    }

    fn show_view(
        &mut self,
        index: Option<usize>,
        path: String,
        mode: Mode,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        let prefer_cjk = matches!(&mode, Mode::Review(review)
            if long_lines::needs_cjk_font(&review.data.content));
        let version = match &mode {
            Mode::Review(r) if r.source.mutable() => reload::diff_version(&r.data),
            _ => 0,
        };
        if let Some(index) = index {
            let tab = &mut self.items[index];
            tab.version = version;
            tab.declined = None;
            tab.prefer_cjk = prefer_cjk;
            tab.mode = mode;
            tab.stale = false;
            self.active = Some(index);
        } else {
            self.active = Some(self.items.len());
            let mutable = matches!(&mode, Mode::Review(r) if r.source.mutable());
            let editor = cx.new(|cx| {
                let editor = EditorState::new(w, cx);
                if mutable {
                    editor
                        .language(language(&path))
                        .line_number(true)
                        .searchable(true)
                        .folding(false)
                        .soft_wrap(false)
                } else {
                    editor
                }
            });
            if mutable {
                Workbench::watch_editor(&editor, cx);
            }
            self.items.push(Tab {
                path,
                prefer_cjk,
                editor,
                original: String::new(),
                mode,
                inline: None,
                comparison: None,
                dirty: false,
                version,
                declined: None,
                stale: false,
                pinned: false,
            });
        }
        self.reveal();
    }

    pub(super) fn reveal(&self) {
        if let Some(index) = self.active {
            self.scroll.scroll_to_item(index);
        }
    }

    fn index(&self, id: EntityId) -> Option<usize> {
        self.items
            .iter()
            .position(|tab| tab.editor.entity_id() == id)
    }

    pub(super) fn reorder(&mut self, from: EntityId, to: EntityId) {
        let (Some(from), Some(to)) = (self.index(from), self.index(to)) else {
            return;
        };
        let active = self.current().map(|tab| tab.editor.entity_id());
        let moved = self.items.remove(from);
        self.items.insert(to, moved);
        self.active = active.and_then(|id| self.index(id));
        self.reveal();
    }
}

impl menus::Menu {
    pub(super) fn tab_menu(
        &self,
        menu: PopupMenu,
        id: EntityId,
        pinned: bool,
        busy: bool,
    ) -> PopupMenu {
        menu.item(
            self.action(
                if pinned {
                    "取消固定"
                } else {
                    "固定标签"
                },
                move |s, _, cx| {
                    s.toggle_pin(id, cx);
                },
            )
            .disabled(busy),
        )
        .separator()
        .item(
            self.action("关闭其他标签", move |s, w, cx| {
                s.close_files(|tab| tab.editor.entity_id() != id, w, cx)
            })
            .disabled(busy),
        )
        .item(
            self.action("关闭未固定标签", |s, w, cx| {
                s.close_files(|_| true, w, cx)
            })
            .disabled(busy),
        )
    }
}

impl Workbench {
    pub(in crate::workbench) fn open_tab(
        &mut self,
        id: EntityId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let Some(index) = self.tabs.index(id) else {
            return;
        };
        self.view_load = None;
        let tab = &self.tabs.items[index];
        if tab.document(&tab.path)
            && let Some(draft) = self.tabs.draft_index(&tab.path)
        {
            self.tabs.active = Some(draft);
            self.tabs.reveal();
            self.check_active_document(cx);
            cx.notify();
            return;
        }
        if tab.dirty || !tab.stale {
            self.tabs.active = Some(index);
            self.tabs.reveal();
            self.check_active_document(cx);
            cx.notify();
            return;
        }
        let path = tab.path.clone();
        match &tab.mode {
            Mode::Review(review) => self.diff(path, review.source.clone(), w, cx),
            Mode::Blame(_) => self.show_blame(path, w, cx),
            _ => self.open_file(path, w, cx),
        }
    }

    pub(super) fn toggle_pin(&mut self, id: EntityId, cx: &mut Context<Self>) {
        if self.busy.is_none()
            && let Some(index) = self.tabs.index(id)
        {
            let tab = &mut self.tabs.items[index];
            tab.pinned = !tab.pinned;
            cx.notify();
        }
    }

    pub(super) fn close_files(
        &mut self,
        selected: impl Fn(&Tab) -> bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.view_load = None;
        let mut closing = Vec::new();
        let mut dirty = Vec::new();
        for tab in &self.tabs.items {
            if !tab.pinned && selected(tab) {
                closing.push(tab.editor.entity_id());
                if tab.dirty {
                    dirty.push(tab.path.clone());
                }
            }
        }
        if dirty.is_empty() {
            self.remove_tabs(closing, w, cx);
            return;
        }
        self.confirm_as(
            ButtonVariant::Danger,
            "放弃未保存的文件编辑并关闭？",
            &dirty.join("\n"),
            w,
            cx,
            move |s, w, cx| s.remove_tabs(closing, w, cx),
        );
    }

    fn remove_tabs(&mut self, closing: Vec<EntityId>, w: &mut Window, cx: &mut Context<Self>) {
        let active = self
            .tabs
            .current()
            .is_some_and(|t| closing.contains(&t.editor.entity_id()));
        for id in closing.into_iter().rev() {
            if let Some(index) = self.tabs.index(id) {
                self.tabs.remove(index);
            }
        }
        if active
            && let Some(tab) = self.tabs.current()
            && tab.stale
            && !tab.dirty
        {
            let id = tab.editor.entity_id();
            self.tabs.active = None;
            self.open_tab(id, w, cx);
        } else if active {
            self.check_active_document(cx);
        }
        self.tabs.reveal();
        cx.notify();
    }
}
