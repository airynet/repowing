mod compare;
pub(super) use compare::{alignment::Block, matches_saved_patch, snapshot::Snapshot};
mod diagnostics;
mod open_defaults;
pub(super) use open_defaults::Defaults;
mod open_with;
mod pdf;
mod preview;
mod reload;
mod tabs;
mod view;

use super::*;
use crate::preferences::OpenMethod;
use gpui_kit::component::input::{EditorState, InputEditsEvent};
use std::{fmt::Write, path::Path};

pub(super) fn language(path: &str) -> &'static str {
    use gpui_kit::component::highlighter::Language;
    if path.rsplit('/').next() == Some("Cargo.lock") {
        return "toml";
    }
    let ext = preview::extension(path);
    Language::from_str(match ext.as_str() {
        "mjs" | "cjs" | "jsx" => "javascript",
        "mts" | "cts" => "typescript",
        "cc" | "cxx" | "hpp" | "hxx" => "cpp",
        "h" => "c",
        "htm" => "html",
        "patch" => "diff",
        other => other,
    })
    .name()
}

#[derive(Default)]
pub(super) struct Tabs {
    items: Vec<Tab>,
    pub active: Option<usize>,
    pub merge_selected: bool,
    scroll: ScrollHandle,
    checks: Option<diagnostics::Checks>,
    check_revision: u64,
    busy_editor: Option<(EntityId, Entity<EditorState>)>,
}

pub(super) struct Tab {
    pub path: String,
    prefer_cjk: bool,
    editor: Entity<EditorState>,
    original: String,
    mode: Mode,
    inline: Option<Entity<preview::Inline>>,
    comparison: Option<Entity<compare::Comparison>>,
    dirty: bool,
    version: u64,
    declined: Option<u64>,
    stale: bool,
    pinned: bool,
}

enum Mode {
    Review(Box<review::Review>),
    Blame(Box<management::blame::Blame>),
    Pdf(pdf::Viewer),
    Text,
    Truncated,
    Hex {
        offset: u64,
        end: u64,
        size: u64,
        notice: Option<String>,
    },
    Image {
        picture: preview::Picture,
        actual: bool,
    },
}

struct Document {
    version: u64,
    text: String,
    original: String,
    mode: Mode,
    inline: Option<AppResult<preview::Inline>>,
}

impl Document {
    fn read(root: &Path, path: &str, offset: Option<u64>, preview: bool) -> AppResult<Self> {
        let mut notice = None;
        if preview && (preview::raster(path) || preview::extension(path) == "pdf") {
            let result = git::read_file_preview(root, path).and_then(|bytes| {
                let version = reload::digest(bytes.as_slice());
                let mode = if preview::extension(path) == "pdf" {
                    Mode::Pdf(pdf::Viewer::open(bytes)?)
                } else {
                    Mode::Image {
                        picture: preview::Picture::load(bytes, path)?,
                        actual: false,
                    }
                };
                Ok((mode, version))
            });
            match result {
                Ok((mode, version)) => {
                    return Ok(Self {
                        version,
                        text: String::new(),
                        original: String::new(),
                        mode,
                        inline: None,
                    });
                }
                Err(error) => notice = Some(error.message),
            }
        } else if offset.is_none() {
            let data = git::read_worktree_file(root, path)?;
            if !data.binary {
                let original = data.content;
                let text = original.strip_prefix('\u{feff}').unwrap_or(&original);
                let text = if crlf(&original) {
                    text.replace("\r\n", "\n")
                } else {
                    text.to_owned()
                };
                return Ok(Self {
                    version: if data.truncated {
                        reload::disk_version(root, path)?
                    } else {
                        reload::digest(original.as_bytes())
                    },
                    inline: (preview && !data.truncated)
                        .then(|| preview::Inline::read(root, path, &text)),
                    text,
                    original,
                    mode: if data.truncated {
                        Mode::Truncated
                    } else {
                        Mode::Text
                    },
                });
            }
        }
        let page = git::read_hex_page(root, path, offset.unwrap_or(0))?;
        let mut text = String::new();
        for (i, row) in page.bytes.chunks(16).enumerate() {
            if i > 0 {
                text.push('\n');
            }
            let _ = write!(text, "{:08X}  ", page.offset + i as u64 * 16);
            for j in 0..16 {
                if j == 8 {
                    text.push(' ');
                }
                if let Some(byte) = row.get(j) {
                    let _ = write!(text, "{byte:02X} ");
                } else {
                    text.push_str("   ");
                }
            }
            text.push(' ');
            text.extend(row.iter().map(|byte| {
                if (32..127).contains(byte) {
                    *byte as char
                } else {
                    '.'
                }
            }));
        }
        Ok(Self {
            version: reload::disk_version(root, path)?,
            text,
            original: String::new(),
            mode: Mode::Hex {
                offset: page.offset,
                end: page.offset + page.bytes.len() as u64,
                size: page.size,
                notice,
            },
            inline: None,
        })
    }
}

fn crlf(text: &str) -> bool {
    text.contains("\r\n")
        && text
            .match_indices('\n')
            .all(|(i, _)| text[..i].ends_with('\r'))
}

impl Tab {
    pub(super) fn history_text(
        &self,
        patch: bool,
        cx: &App,
    ) -> Option<(String, Option<SharedString>)> {
        if patch {
            let Mode::Review(review) = &self.mode else {
                return None;
            };
            // The visible index may differ from the worktree. Only reconstruct
            // complete patches, never assign new line numbers to partial hunks.
            review.data.patch.as_ref()?;
            let [_, right] = compare::patch_sides(&review.data.content)?;
            return Some((right, None));
        }
        Some((
            self.original.clone(),
            self.dirty.then(|| self.editor.read(cx).value()),
        ))
    }

    pub(super) fn prefer_cjk(&self, cx: &App) -> bool {
        self.inline.is_none()
            && (self.prefer_cjk
                || self
                    .comparison
                    .as_ref()
                    .is_some_and(|pair| pair.read(cx).prefer_cjk))
    }

    #[cfg(test)]
    pub(super) fn editor<'a>(&self, cx: &'a App) -> &'a EditorState {
        self.editor.read(cx)
    }

    #[cfg(test)]
    pub(super) fn image_handle(&self) -> std::sync::Weak<RenderImage> {
        let Mode::Image { picture, .. } = &self.mode else {
            panic!("expected an image preview")
        };
        std::sync::Arc::downgrade(&picture.image)
    }

    #[cfg(test)]
    pub(super) fn syntax(&self, cx: &App) -> SharedString {
        self.editor.read(cx).language_name()
    }

    #[cfg(test)]
    pub(super) fn text(&self, cx: &App) -> SharedString {
        self.editor.read(cx).value()
    }

    fn disk_text(&self, text: &str) -> String {
        // Keep the original BOM and uniform Windows line endings on every save.
        let mut value = if crlf(&self.original) {
            text.replace("\r\n", "\n").replace('\n', "\r\n")
        } else {
            text.to_owned()
        };
        if self.original.starts_with('\u{feff}') {
            value.insert(0, '\u{feff}');
        }
        value
    }
}

impl Tabs {
    pub(super) fn current(&self) -> Option<&Tab> {
        self.items.get(self.active?)
    }

    fn current_mut(&mut self) -> Option<&mut Tab> {
        self.items.get_mut(self.active?)
    }

    pub(super) fn active_draft(&self) -> bool {
        self.current().is_some_and(|t| t.dirty)
    }

    pub(super) fn unsaved(&self) -> Vec<String> {
        self.items
            .iter()
            .filter(|t| t.dirty)
            .map(|t| t.path.clone())
            .collect()
    }

    fn draft_index(&self, path: &str) -> Option<usize> {
        self.items.iter().position(|t| t.path == path && t.dirty)
    }

    pub(super) fn activate(&mut self, path: &str) {
        self.active = self
            .draft_index(path)
            .or_else(|| self.items.iter().position(|t| t.document(path)));
        self.reveal();
    }

    pub(super) fn invalidate(&mut self) {
        for tab in &mut self.items {
            tab.stale = tab.follows_worktree();
        }
    }

    pub(super) fn invalidate_annotations(&mut self) {
        for tab in &mut self.items {
            if matches!(tab.mode, Mode::Blame(_)) {
                tab.stale = true;
            }
        }
    }

    pub(super) fn relocate(&mut self, old: &str, new: Option<&str>) {
        // A removed destination can still have clean, stale tabs. Drop them
        // before moving the source, so each path retains only one editor.
        if let Some(target) = new
            && target != old
        {
            self.relocate(target, None);
        }
        for index in (0..self.items.len()).rev() {
            let tab = &mut self.items[index];
            if !tab.follows_worktree() {
                continue;
            }
            if let Some(suffix) = tab
                .path
                .strip_prefix(old)
                .filter(|p| p.is_empty() || p.starts_with('/'))
            {
                if let Some(new) = new
                    && !matches!(tab.mode, Mode::Review(_))
                {
                    tab.path = format!("{new}{suffix}");
                } else {
                    self.remove(index);
                }
            }
        }
    }

    fn remove(&mut self, index: usize) {
        self.items.remove(index);
        self.active = match self.active {
            Some(i) if i == index => self.items.len().checked_sub(1).map(|last| i.min(last)),
            Some(i) if i > index => Some(i - 1),
            other => other,
        };
    }
}

impl Workbench {
    pub(super) fn show_history_tab(&mut self) {
        self.view_load = None;
        self.tabs.active = None;
        self.tabs.merge_selected = false;
    }

    pub(super) fn show_merge(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.conflict.as_ref().is_none_or(|m| m.composing(cx)) {
            return;
        }
        self.view_load = None;
        self.tabs.active = None;
        self.tabs.merge_selected = true;
        self.tabs.scroll.scroll_to_item(self.tabs.items.len());
        w.focus(&self.document_focus, cx);
        cx.notify();
    }

    pub(super) fn file_composing(&self, cx: &App) -> bool {
        self.tabs
            .current()
            .is_some_and(|tab| tab.editor.read(cx).is_composing())
    }

    pub(super) fn open_file(&mut self, path: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.view_load = None;
        if let Some(index) = self.tabs.draft_index(&path) {
            self.tabs.active = Some(index);
            self.tabs.reveal();
            self.check_active_document(cx);
            cx.notify();
            return;
        }
        if let Some(tab) = self.tabs.items.iter().find(|t| t.document(&path))
            && (tab.dirty || !tab.stale)
        {
            self.tabs.activate(&path);
            self.check_active_document(cx);
            cx.notify();
            return;
        }
        let offset = self
            .tabs
            .items
            .iter()
            .find(|tab| tab.document(&path))
            .and_then(|tab| match tab.mode {
                Mode::Hex { offset, .. } => Some(offset),
                _ => None,
            });
        self.load_file(path, offset, w, cx);
    }

    fn load_file(
        &mut self,
        path: String,
        offset: Option<u64>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ext = preview::extension(&path);
        let method = if offset.is_some() {
            OpenMethod::Hex
        } else if preview::inline(&ext)
            && let Some(tab) = self.tabs.items.iter().find(|tab| tab.document(&path))
        {
            if tab.inline.is_some() {
                OpenMethod::Preview
            } else {
                OpenMethod::Editor
            }
        } else {
            preview::default_method(&ext)
        };
        self.load_view(path, method, offset.unwrap_or(0), false, w, cx);
    }

    fn load_view(
        &mut self,
        path: String,
        method: OpenMethod,
        offset: u64,
        remember: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let file = path.clone();
        let preview = method == OpenMethod::Preview;
        let offset = (method == OpenMethod::Hex).then_some(offset);
        let restore = self
            .tabs
            .current()
            .filter(|t| t.document(&path) && t.inline.is_none() && matches!(t.mode, Mode::Text))
            .map(|t| {
                let editor = t.editor.read(cx);
                (
                    editor.selected_range(),
                    editor.scroll_offset(),
                    t.editor.focus_handle(cx).is_focused(w),
                )
            });
        // A confirmed reload may replace the draft that was present at the
        // time of the request, but never edits made while reading the file.
        let draft = self
            .tabs
            .draft_index(&path)
            .map(|index| self.tabs.items[index].editor.read(cx).value());
        self.load(
            "正在打开文件…",
            w,
            cx,
            move |root| Document::read(root, &file, offset, preview),
            move |s, document, w, cx| {
                if let Some(tab) = s.tabs.items.iter().find(|tab| tab.document(&path)) {
                    let editor = tab.editor.read(cx);
                    if editor.is_composing() || (tab.dirty && draft != Some(editor.value())) {
                        return;
                    }
                }
                // A refresh of unchanged text should keep the live selection,
                // scroll position, IME and undo history on the same editor.
                if restore.is_some()
                    && !remember
                    && matches!(document.mode, Mode::Text)
                    && document.inline.is_none()
                    && let Some(tab) = s.tabs.current_mut()
                    && tab.document(&path)
                    && !tab.dirty
                    && tab.original == document.original
                {
                    tab.stale = false;
                    return;
                }
                if let Mode::Hex {
                    notice: Some(error),
                    ..
                } = &document.mode
                    && s.tabs
                        .items
                        .iter()
                        .any(|t| t.path == path && matches!(t.mode, Mode::Pdf(_)))
                {
                    s.tabs.activate(&path);
                    s.error(AppError::new(format!("{error}，已保留上次预览"), path));
                    return;
                }
                let text = matches!(document.mode, Mode::Text);
                if remember
                    && match method {
                        OpenMethod::Editor => text || matches!(document.mode, Mode::Truncated),
                        OpenMethod::Preview => {
                            matches!(document.inline, Some(Ok(_)))
                                || matches!(document.mode, Mode::Image { .. } | Mode::Pdf(_))
                        }
                        OpenMethod::Hex => true,
                        _ => false,
                    }
                {
                    s.remember_open_method(&path, method, cx);
                }
                s.install_document(path, document, w, cx);
                if text
                    && let Some((range, scroll, focused)) = restore
                    && let Some(tab) = s.tabs.current().filter(|t| t.inline.is_none())
                {
                    tab.editor.update(cx, |editor, cx| {
                        let value = editor.value();
                        let start = value.floor_char_boundary(range.start);
                        let end = value.floor_char_boundary(range.end);
                        editor.set_selected_range(start..end, cx);
                        editor.set_scroll_offset(scroll, cx);
                        if focused {
                            editor.focus(w, cx);
                        }
                    });
                }
            },
        );
    }

    fn watch_editor(editor: &Entity<EditorState>, cx: &mut Context<Self>) {
        cx.subscribe(editor, |s, entity, event: &InputEditsEvent, cx| {
            if let Some(tab) = s.tabs.items.iter_mut().find(|tab| tab.editor == entity)
                && let Some((_, after)) = event.edits().last()
            {
                let text = after.to_string();
                let dirty = tab.disk_text(&text) != tab.original;
                let prefer_cjk = long_lines::needs_cjk_font(&text);
                let changed = tab.dirty != dirty || tab.prefer_cjk != prefer_cjk;
                tab.prefer_cjk = prefer_cjk;
                tab.dirty = dirty;
                // GPUI clears the underlines on each edit. Drop the pending
                // check and its footer even if this tab was already dirty.
                let tab_is_review = tab.comparison.is_some();
                let reset = s.tabs.invalidate_diagnostics(entity.entity_id(), cx);
                if reset || changed || tab_is_review {
                    cx.notify();
                }
            }
        })
        .detach();
    }

    fn install_document(
        &mut self,
        path: String,
        document: Document,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = matches!(document.mode, Mode::Text);
        let prefer_cjk = long_lines::needs_cjk_font(&document.text);
        let editor = cx.new(|cx| {
            if let Mode::Image { picture, .. } = &document.mode {
                let image = picture.image.clone();
                cx.on_release(move |_, cx| cx.drop_image(image, None))
                    .detach();
            }
            EditorState::new(w, cx)
                .language(if text { language(&path) } else { "text" })
                .searchable(true)
                .replaceable(text)
                .line_number(!matches!(document.mode, Mode::Hex { .. }))
                .soft_wrap(false)
                .default_value(document.text)
        });
        if text {
            Self::watch_editor(&editor, cx);
        }
        let mut tab = Tab {
            path,
            prefer_cjk,
            editor,
            comparison: None,
            original: document.original,
            mode: document.mode,
            inline: match document.inline {
                Some(Ok(doc)) => Some(doc.attach(cx)),
                Some(Err(error)) => {
                    self.error(error);
                    None
                }
                None => None,
            },
            dirty: false,
            version: document.version,
            declined: None,
            stale: false,
            pinned: false,
        };
        let index = self
            .tabs
            .items
            .iter()
            .position(|t| t.document(&tab.path))
            .unwrap_or(self.tabs.items.len());
        if let Mode::Pdf(view) = &mut tab.mode {
            if let Some(Tab {
                mode: Mode::Pdf(previous),
                ..
            }) = self.tabs.items.get(index)
            {
                view.restore(previous);
            }
            view.request(tab.editor.entity_id(), cx);
        }
        if index == self.tabs.items.len() {
            self.tabs.items.push(tab);
        } else {
            tab.pinned = self.tabs.items[index].pinned;
            self.tabs.items[index] = tab;
        }
        self.tabs.active = Some(index);
        self.tabs.reveal();
    }

    pub(super) fn save_file(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.current() else {
            return;
        };
        if !tab.dirty
            || (!matches!(tab.mode, Mode::Text) && tab.comparison.is_none())
            || self.refresh_required
        {
            return;
        }
        let path = tab.path.clone();
        let expected = tab.original.clone();
        let contents = tab.disk_text(&tab.editor.read(cx).value());
        let editor = tab.editor.clone();
        let source = self.tabs.review().map(|r| r.source.clone());
        self.read(
            "正在保存文件…",
            w,
            cx,
            move |root| {
                let result = git::save_worktree_file(root, &path, &expected, &contents)?;
                let updated = source.map(|source| (source.load_file(root, &path), source));
                Ok((result, contents, git::changed_files(root), updated))
            },
            move |s, (action, saved, files, updated), w, cx| {
                if let Some(tab) = s.tabs.items.iter_mut().find(|t| t.editor == editor) {
                    tab.version = reload::digest(saved.as_bytes());
                    tab.declined = None;
                    tab.original = saved;
                    tab.dirty = tab.disk_text(&tab.editor.read(cx).value()) != tab.original;
                    tab.stale = false;
                }
                s.notice(Notice::Success, action.message);
                s.tabs.invalidate_views(editor.entity_id());
                if let Some((view, source)) = updated {
                    match view {
                        Ok(data) => s.install_diff(data, source, false, w, cx),
                        Err(error) => s.error(error),
                    }
                }
                s.reset_changes();
                match files {
                    Ok(files) => {
                        if let Some(repo) = &mut s.repo {
                            repo.files = files;
                        }
                        s.reload_directory(cx);
                    }
                    Err(error) => {
                        s.refresh_required = true;
                        s.error(error);
                    }
                }
            },
        );
    }
}
