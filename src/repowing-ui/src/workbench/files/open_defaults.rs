mod formats;
mod view;

use super::*;
use std::collections::BTreeMap;

type Methods = BTreeMap<String, OpenMethod>;

struct Format {
    ext: String,
    name: &'static str,
    category: &'static str,
    custom: bool,
}

fn suffix(input: &str) -> Option<String> {
    let trimmed = input.trim();
    let ext = trimmed.strip_prefix('.').unwrap_or(trimmed);
    if ext.is_empty()
        || ext.contains(['.', '/', '\\', ':', '"', '*', '?', '<', '>', '|'])
        || ext.contains(|c: char| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    Some(ext.to_lowercase())
}

fn common(ext: &str) -> bool {
    formats::GROUPS
        .iter()
        .any(|(_, items)| items.iter().any(|(key, _)| *key == ext))
}

fn matching(methods: &Methods, query: &str) -> Vec<Format> {
    let search = query.trim().to_lowercase();
    let standard = formats::GROUPS.iter().flat_map(|&(category, items)| {
        items.iter().map(move |&(ext, name)| Format {
            ext: ext.to_owned(),
            name,
            category,
            custom: false,
        })
    });
    let extra = methods.keys().filter(|ext| !common(ext)).map(|ext| Format {
        ext: ext.clone(),
        name: "自定义",
        category: "自定义格式",
        custom: true,
    });
    standard
        .chain(extra)
        .filter(|f| {
            search.is_empty()
                || format!(".{}", f.ext).contains(&search)
                || f.name.to_lowercase().contains(&search)
                || f.category.contains(&search)
        })
        .collect()
}

pub(in crate::workbench) struct Defaults {
    pub(in crate::workbench) draft: Methods,
    search: Entity<InputState>,
    suffix: Entity<InputState>,
    formats: Vec<Format>,
    index: usize,
    scroll: UniformListScrollHandle,
    apps: Vec<OpenMethod>,
    lookup: Option<Task<()>>,
    warning: Option<String>,
    error: Option<String>,
    pub(in crate::workbench) choosing: bool,
}

impl Defaults {
    pub(in crate::workbench) fn new(
        draft: Methods,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder("搜索后缀、格式或分类…")
                .clean_on_escape()
        });
        let suffix = cx.new(|cx| InputState::new(w, cx).placeholder("输入新后缀，如 .xyz"));
        cx.subscribe(&search, |s, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                s.filter(None, cx);
            }
        })
        .detach();
        cx.subscribe_in(&suffix, w, |s, _, event: &InputEvent, w, cx| match event {
            InputEvent::Change => cx.notify(),
            InputEvent::PressEnter { .. } => s.add(w, cx),
            _ => {}
        })
        .detach();
        let mut settings = Self {
            draft,
            search,
            suffix,
            formats: Vec::new(),
            index: 0,
            scroll: UniformListScrollHandle::new(),
            apps: Vec::new(),
            lookup: None,
            warning: None,
            error: None,
            choosing: false,
        };
        settings.filter(None, cx);
        settings
    }

    fn active(&self) -> Option<&str> {
        self.formats.get(self.index).map(|f| f.ext.as_str())
    }

    fn filter(&mut self, select: Option<&str>, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value();
        let previous = self.active().map(str::to_owned);
        self.formats = matching(&self.draft, &query);
        let exact = suffix(&query);
        let target = select.or(exact.as_deref());
        self.index = self
            .formats
            .iter()
            .position(|f| Some(f.ext.as_str()) == target)
            .unwrap_or(0);
        if self.active() != previous.as_deref() {
            self.lookup_apps(cx);
        }
        self.scroll
            .scroll_to_item(self.index, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index == self.index || index >= self.formats.len() || self.choosing {
            return;
        }
        self.index = index;
        self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        self.lookup_apps(cx);
        cx.notify();
    }

    fn add(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.choosing {
            return;
        }
        let Some(ext) = suffix(&self.suffix.read(cx).value()) else {
            return;
        };
        if !common(&ext) {
            self.draft
                .entry(ext.clone())
                .or_insert_with(|| preview::default_method(&ext));
        }
        self.suffix.update(cx, |v, cx| v.set_value("", w, cx));
        self.search.update(cx, |v, cx| v.set_value("", w, cx));
        self.filter(Some(&ext), cx);
    }

    fn remove(&mut self, cx: &mut Context<Self>) {
        if let Some(format) = self.formats.get(self.index)
            && format.custom
        {
            self.draft.remove(&format.ext);
            self.filter(None, cx);
        }
    }

    fn change(&mut self, method: OpenMethod, cx: &mut Context<Self>) {
        let Some(f) = self.formats.get(self.index) else {
            return;
        };
        // An explicit entry keeps a custom format in the list even when reset.
        if !f.custom && method == preview::default_method(&f.ext) {
            self.draft.remove(&f.ext);
        } else {
            self.draft.insert(f.ext.clone(), method);
        }
        self.error = None;
        cx.notify();
    }

    fn lookup_apps(&mut self, cx: &mut Context<Self>) {
        self.lookup = None;
        self.apps.clear();
        self.warning = None;
        self.error = None;
        let Some(ext) = self.active().map(str::to_owned) else {
            return;
        };
        if let Some(saved @ OpenMethod::Custom { .. }) = self.draft.get(&ext) {
            self.apps.push(saved.clone());
        }
        self.lookup = Some(cx.spawn(async move |this, cx| {
            let dotted = format!(".{ext}");
            let result = cx
                .background_executor()
                .spawn(async move { git::extension_applications(&dotted) })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.active() != Some(&ext) {
                    return;
                }
                s.lookup = None;
                match result {
                    Ok(apps) => s
                        .apps
                        .extend(apps.into_iter().map(|app| OpenMethod::System {
                            id: app.id,
                            name: app.name,
                        })),
                    Err(e) => s.warning = Some(e.message),
                }
                cx.notify();
            });
        }));
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let Some(ext) = self.active().map(str::to_owned) else {
            return;
        };
        self.choosing = true;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: cfg!(target_os = "macos"),
            multiple: false,
            prompt: Some("自定义打开应用".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = picker.await;
            let _ = this.update(cx, |s, cx| {
                s.choosing = false;
                cx.notify();
                if s.active() != Some(&ext) {
                    return;
                }
                match result {
                    Ok(Ok(Some(paths))) => {
                        let Some(path) = paths.first() else { return };
                        if !path.is_absolute()
                            || (cfg!(target_os = "macos")
                                && !repowing_core::settings::valid_editor(path))
                            || (cfg!(windows)
                                && !path
                                    .extension()
                                    .is_some_and(|v| v.eq_ignore_ascii_case("exe")))
                        {
                            s.error = Some("请选择有效的应用程序".to_owned());
                            return;
                        }
                        let method = OpenMethod::Custom {
                            path: git::display_path(path),
                        };
                        if !s.apps.contains(&method) {
                            s.apps.insert(0, method.clone());
                        }
                        s.change(method, cx);
                    }
                    Ok(Err(e)) => s.error = Some(format!("无法选择应用，{e}")),
                    _ => {}
                }
            });
        })
        .detach();
        cx.notify();
    }
}
