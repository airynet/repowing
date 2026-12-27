use super::*;
mod view;

use base64::{Engine, engine::general_purpose::STANDARD};
use gpui_kit::component::WindowExt;
use std::sync::Arc;

pub(super) fn label(method: &OpenMethod) -> &str {
    match method {
        OpenMethod::Editor => "编辑器",
        OpenMethod::Hex => "HEX",
        OpenMethod::Preview => "预览",
        OpenMethod::System { name, .. } => name,
        OpenMethod::Custom { path } => path.rsplit(['/', '\\']).next().unwrap_or(path),
    }
}

pub(super) fn matches(a: &OpenMethod, b: &OpenMethod) -> bool {
    match (a, b) {
        (OpenMethod::System { id: a, .. }, OpenMethod::System { id: b, .. }) => a == b,
        _ => a == b,
    }
}

impl Workbench {
    pub(super) fn remember_open_method(
        &mut self,
        path: &str,
        method: OpenMethod,
        cx: &mut Context<Self>,
    ) {
        let ext = preview::extension(path);
        if !ext.is_empty() {
            self.prefs.open_defaults.insert(ext, method);
            self.persist(cx);
        }
    }

    // Defaults apply only to an explicit open from the tree. Tab navigation,
    // reloads and returning from blame must never launch another program.
    pub(in crate::workbench) fn open_entry(
        &mut self,
        path: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = self
            .prefs
            .open_defaults
            .get(&preview::extension(&path))
            .cloned();
        if self.tabs.items.iter().any(|t| t.document(&path)) || saved.is_none() {
            self.open_file(path, w, cx);
        } else if let Some(method) = saved {
            self.open_using(path, method, false, None, w, cx);
        }
    }

    fn open_using(
        &mut self,
        path: String,
        method: OpenMethod,
        remember: bool,
        picker: Option<WeakEntity<Picker>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let external = match &method {
            OpenMethod::System { id, .. } => Some(git::OpenApplication::System { id: id.clone() }),
            OpenMethod::Custom { path } => {
                Some(git::OpenApplication::Custom { path: path.clone() })
            }
            _ => None,
        };
        if let Some(app) = external {
            let Some(repo) = &self.repo else { return };
            let root = repo.path.clone();
            let backend = self.backend.clone();
            let file = path.clone();
            // Report repository lookup failures to the picker too, so it can
            // re-enable its controls even if the repository disappeared.
            self.run(
                "正在打开应用…",
                w,
                cx,
                move || {
                    Ok(actions::with_open_repository(&backend, &root, |root| {
                        git::open_with_application(root, &file, app)
                    }))
                },
                move |s, result, w, cx| match result {
                    Ok(()) => {
                        if picker.is_some() {
                            w.close_dialog(cx);
                        }
                        if remember {
                            s.remember_open_method(&path, method, cx);
                        }
                    }
                    Err(error) => {
                        if let Some(picker) = picker {
                            let _ = picker.update(cx, |p, cx| {
                                p.busy = false;
                                p.error = Some(error.message);
                                cx.notify();
                            });
                        } else {
                            // The saved application may have been removed.
                            s.open_with_dialog(path, Some(error.message), w, cx);
                        }
                    }
                },
            );
            return;
        }
        if picker.is_some() {
            w.close_dialog(cx);
        }
        if let Some(tab) = self.tabs.items.iter().find(|t| t.document(&path))
            && matches!(tab.mode, Mode::Text)
            && (tab.dirty || !tab.stale)
            && method != OpenMethod::Hex
        {
            let toggle = tab.inline.is_some() != (method == OpenMethod::Preview);
            self.tabs.activate(&path);
            if toggle {
                self.toggle_preview(remember, w, cx);
            } else if remember {
                self.remember_open_method(&path, method, cx);
            }
            cx.notify();
            return;
        }
        if self.tabs.unsaved().contains(&path) {
            self.tabs.activate(&path);
            self.error(AppError::new("请先保存文件，再切换到十六进制视图", path));
            cx.notify();
            return;
        }
        self.load_view(path, method, 0, remember, w, cx);
    }

    pub(in crate::workbench) fn open_with(
        &mut self,
        path: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_with_dialog(path, None, w, cx);
    }

    fn open_with_dialog(
        &mut self,
        path: String,
        failure: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let file = path.clone();
        self.read(
            "正在查询关联应用…",
            w,
            cx,
            move |root| {
                Ok((
                    root.to_owned(),
                    git::worktree_entry_path(root, &file)?.is_dir(),
                ))
            },
            move |s, (root, directory), w, cx| {
                let ext = if directory {
                    String::new()
                } else {
                    preview::extension(&path)
                };
                let saved = s.prefs.open_defaults.get(&ext).cloned();
                let dirty = s.tabs.unsaved().contains(&path);
                let owner = cx.weak_entity();
                let picker = cx.new(|cx| {
                    let mut p = Picker::new(owner, path, ext, directory, saved, failure, cx);
                    p.dirty = dirty;
                    p.lookup(root, cx);
                    p
                });
                let focus = picker.read(cx).focus.clone();
                ui::dialog::open(w, cx, move |dialog, _, cx| {
                    let busy = picker.read(cx).busy;
                    let cancel = picker.clone();
                    dialog
                        .title("打开方式")
                        .close_button(!busy)
                        .keyboard(!busy)
                        .on_cancel(move |_, _, cx| !cancel.read(cx).busy)
                        .on_ok(|_, _, _| false)
                        .child(picker.clone())
                        .footer(picker.update(cx, |p, cx| p.actions(cx)))
                });
                w.defer(cx, move |w, cx| w.focus(&focus, cx));
            },
        );
    }
}

struct Choice {
    // Directories use the file manager instead of a built-in document view.
    method: Option<OpenMethod>,
    icon: Option<Arc<RenderImage>>,
    disabled: Option<&'static str>,
}

impl Choice {
    fn new(method: OpenMethod) -> Self {
        Self {
            method: Some(method),
            icon: None,
            disabled: None,
        }
    }

    fn system(app: git::FileApplication) -> Self {
        let icon = app.icon.as_deref().and_then(|data| {
            let (kind, encoded) = data.split_once(";base64,")?;
            let format = match kind {
                "data:image/png" => image::ImageFormat::Png,
                "data:image/tiff" => image::ImageFormat::Tiff,
                _ => return None,
            };
            let bytes = STANDARD.decode(encoded).ok()?;
            let pixels = image::load_from_memory_with_format(&bytes, format)
                .ok()?
                .into_rgba8();
            Some(preview::Picture::from_pixels(pixels).image)
        });
        Self {
            method: Some(OpenMethod::System {
                id: app.id,
                name: app.name,
            }),
            icon,
            disabled: None,
        }
    }
}

struct Picker {
    owner: WeakEntity<Workbench>,
    path: String,
    ext: String,
    choices: Vec<Choice>,
    builtins: usize,
    selected: usize,
    default: usize,
    saved: bool,
    custom: Option<usize>,
    dirty: bool,
    busy: bool,
    loading: bool,
    warning: Option<String>,
    error: Option<String>,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

impl Picker {
    fn new(
        owner: WeakEntity<Workbench>,
        path: String,
        ext: String,
        directory: bool,
        saved: Option<OpenMethod>,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut choices = if directory {
            vec![Choice {
                method: None,
                icon: None,
                disabled: None,
            }]
        } else {
            let mut preview_item = Choice::new(OpenMethod::Preview);
            if !preview::supported(&ext) {
                preview_item.disabled = Some("此格式不支持预览");
            }
            vec![
                Choice::new(OpenMethod::Editor),
                preview_item,
                Choice::new(OpenMethod::Hex),
            ]
        };
        let builtins = choices.len();
        let fallback =
            usize::from(!directory && preview::default_method(&ext) == OpenMethod::Preview);
        let has_saved = saved.is_some();
        let default = match saved {
            Some(method @ (OpenMethod::Custom { .. } | OpenMethod::System { .. })) => {
                let mut item = Choice::new(method);
                if matches!(item.method, Some(OpenMethod::System { .. })) {
                    item.disabled = Some("查询中");
                }
                choices.push(item);
                builtins
            }
            Some(method) => choices
                .iter()
                .position(|item| item.method.as_ref() == Some(&method) && item.disabled.is_none())
                .unwrap_or(fallback),
            None => fallback,
        };
        cx.on_release(|p, cx| {
            for choice in &p.choices {
                if let Some(image) = &choice.icon {
                    cx.drop_image(image.clone(), None);
                }
            }
        })
        .detach();
        Self {
            owner,
            path,
            ext,
            choices,
            builtins,
            default,
            saved: has_saved,
            custom: None,
            selected: if error.is_some() { fallback } else { default },
            dirty: false,
            busy: false,
            loading: true,
            warning: None,
            error,
            focus: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::default(),
        }
    }

    fn is_directory(&self) -> bool {
        self.choices[0].method.is_none()
    }

    fn lookup(&self, root: std::path::PathBuf, cx: &mut Context<Self>) {
        let file = self.path.clone();
        let task = cx.background_executor().spawn(async move {
            git::file_applications(&root, &file)
                .map(|apps| apps.into_iter().map(Choice::system).collect::<Vec<_>>())
        });
        cx.spawn(async move |this, cx| {
            let apps = task.await;
            let _ = this.update(cx, |p, cx| {
                p.loading = false;
                let mut apps = match apps {
                    Ok(apps) => apps,
                    Err(error) => {
                        p.warning = Some(error.message);
                        Vec::new()
                    }
                };
                if apps.is_empty() && !p.is_directory() && p.warning.is_none() {
                    p.warning = Some("系统未提供关联应用".to_owned());
                }
                if let Some(saved @ OpenMethod::System { .. }) = &p.choices[p.default].method {
                    if let Some(index) = apps.iter().position(|item| {
                        item.method.as_ref().is_some_and(|app| matches(app, saved))
                    }) {
                        p.choices[p.default] = apps.remove(index);
                    } else {
                        p.choices[p.default].disabled = Some("不可用");
                    }
                }
                p.choices.extend(apps);
                p.scroll.scroll_to_item(p.selected);
                cx.notify();
            });
        })
        .detach();
    }

    fn select(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.choices[index].disabled.is_some() {
            return;
        }
        self.selected = index;
        self.error = None;
        self.scroll.scroll_to_item(index);
        w.focus(&self.focus, cx);
        cx.notify();
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: cfg!(target_os = "macos"),
            multiple: false,
            prompt: Some("自定义打开应用".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = prompt.await;
            let _ = this.update(cx, |p, cx| {
                p.busy = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            #[cfg(target_os = "macos")]
                            if !repowing_core::settings::valid_editor(path) {
                                p.error = Some("请选择 .app 应用或可执行文件".into());
                                cx.notify();
                                return;
                            }
                            let method = OpenMethod::Custom {
                                path: git::display_path(path),
                            };
                            let index = if let Some(index) = p
                                .choices
                                .iter()
                                .position(|c| c.method.as_ref() == Some(&method))
                            {
                                index
                            } else if let Some(i) = p.custom {
                                p.choices[i] = Choice::new(method);
                                i
                            } else {
                                let i = p.builtins + usize::from(p.default >= p.builtins);
                                p.choices.insert(i, Choice::new(method));
                                p.custom = Some(i);
                                i
                            };
                            p.selected = index;
                            p.scroll.scroll_to_item(index);
                            p.error = None;
                        }
                    }
                    Ok(Err(e)) => p.error = Some(format!("无法选择应用，{e}")),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reset(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !self.saved {
            return;
        }
        let Ok(result) = self.owner.update(cx, |s, cx| {
            let previous = s.prefs.open_defaults.remove(&self.ext);
            if let Err(error) = s.prefs.save() {
                if let Some(method) = previous {
                    s.prefs.open_defaults.insert(self.ext.clone(), method);
                }
                return Err(error);
            }
            cx.notify();
            Ok(())
        }) else {
            w.close_dialog(cx);
            return;
        };
        if let Err(error) = result {
            self.error = Some(format!("无法恢复默认，{error}"));
            cx.notify();
            return;
        }
        if self.default >= self.builtins
            && (self.choices[self.default].disabled.is_some()
                || matches!(
                    self.choices[self.default].method,
                    Some(OpenMethod::Custom { .. })
                ))
        {
            self.choices.remove(self.default);
            self.custom = self.custom.map(|i| i - 1);
        }
        self.saved = false;
        self.default = usize::from(preview::default_method(&self.ext) == OpenMethod::Preview);
        self.select(self.default, w, cx);
    }

    fn submit(&mut self, remember: bool, w: &mut Window, cx: &mut Context<Self>) {
        let item = &self.choices[self.selected];
        if self.busy || item.disabled.is_some() || (remember && self.ext.is_empty()) {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            w.close_dialog(cx);
            return;
        };
        let workbench = owner.read(cx);
        if workbench.busy.is_some() || workbench.repo.is_none() {
            return;
        }
        let path = self.path.clone();
        let method = item.method.clone();
        let picker = cx.weak_entity();
        self.busy = true;
        owner.update(cx, |s, cx| {
            if let Some(method) = method {
                s.open_using(path, method, remember, Some(picker), w, cx);
            } else {
                w.close_dialog(cx);
                s.reveal_entry(path, w, cx);
            }
        });
        cx.notify();
    }
}
