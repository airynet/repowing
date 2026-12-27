mod appearance;
mod shortcuts;
mod view;

use super::*;
use gpui_kit::component::WindowExt;
use repowing_core::settings::{self, GitSettings};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Appearance,
    Shortcuts,
    Git,
    Editor,
    Defaults,
    About,
}

struct Settings {
    owner: WeakEntity<Workbench>,
    file: Option<PathBuf>,
    repo: Option<String>,
    page: Page,
    light: bool,
    font_px: u8,
    shortcuts: Shortcuts,
    recording: Option<Shortcut>,
    shortcut_focus: FocusHandle,
    shortcut_error: Option<String>,
    _keys: Subscription,
    defaults: Option<Entity<files::Defaults>>,
    git: Entity<InputState>,
    name: Entity<InputState>,
    email: Entity<InputState>,
    editor: Entity<InputState>,
    project: Entity<InputState>,
    confirm_clean_reload: bool,
    choosing: bool,
    saving: bool,
    discard: bool,
    copied_version: bool,
    error: Option<String>,
}

impl Workbench {
    pub(super) fn set_font_px(&mut self, size: u8, w: &mut Window, cx: &mut Context<Self>) {
        if !(11..=16).contains(&size) || self.prefs.font_px() == size {
            return;
        }
        let old = self.prefs.font_size.replace(size);
        if let Err(error) = self.prefs.save() {
            self.prefs.font_size = old;
            self.error(AppError::new("无法保存字号", error.to_string()));
        } else {
            crate::theme::apply(self.prefs.mode(), size, w, cx);
            w.refresh();
        }
        cx.notify();
    }

    pub(super) fn external_editor_button(
        &self,
        file: &str,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> Option<Button> {
        settings::external_editor(&self.repo.as_ref()?.path)?;
        let file = file.to_owned();
        Some(
            tool(
                "external-editor",
                IconName::ExternalLink,
                "用外部编辑器打开磁盘文件",
            )
            .disabled(locked)
            .on_click(cx.listener(move |s, _, w, cx| s.launch_editor(file.clone(), w, cx))),
        )
    }

    pub(super) fn launch_editor(&mut self, file: String, w: &mut Window, cx: &mut Context<Self>) {
        self.read(
            "正在打开外部编辑器…",
            w,
            cx,
            move |root| git::open_external_editor(root, &file),
            |_, _, _, _| {},
        );
    }

    pub(super) fn open_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.settings_page(Page::Appearance, w, cx);
    }

    pub(super) fn settings_page(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() || w.has_active_dialog(cx) || w.has_active_prompt() {
            return;
        }
        self.interrupt_focus_refresh(cx);
        let owner = cx.weak_entity();
        let repo = self.repo.as_ref().map(|r| r.path.clone());
        let form = cx.new(|cx| Settings::new(owner, &self.prefs, repo, w, cx));
        form.update(cx, |s, cx| s.select_page(page, w, cx));
        ui::dialog::open(w, cx, move |dialog, _, cx| {
            let cancel = form.clone();
            let save = form.clone();
            let discard = form.read(cx).discard;
            dialog
                .title(if discard {
                    "放弃设置更改？"
                } else {
                    "设置"
                })
                .width(px(if discard { 420. } else { 968. }))
                .confirm()
                .cancel_text(if discard { "继续编辑" } else { "取消" })
                .ok_text(if discard { "确定放弃" } else { "保存" })
                .when_else(
                    discard,
                    |d| {
                        d.ok_variant(ButtonVariant::Danger)
                            .description("所有分组中未保存的更改都将丢失。")
                    },
                    |d| d.child(form.clone()),
                )
                .on_cancel(move |_, w, cx| cancel.update(cx, |s, cx| s.cancel(w, cx)))
                .on_ok(move |_, w, cx| save.update(cx, |s, cx| s.discard || s.save(w, cx)))
        });
    }
}

impl Settings {
    fn new(
        owner: WeakEntity<Workbench>,
        prefs: &Preferences,
        repo: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shortcut_focus = cx.focus_handle();
        let keys = Self::bind_recording(&shortcut_focus, w, cx);
        let current = settings::current();
        let project = repo
            .as_ref()
            .and_then(|r| current.project_editors.get(r))
            .cloned()
            .unwrap_or_default();
        let mut field = |value: String, hint: &'static str| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(hint)
                    .default_value(value)
            })
        };
        Self {
            owner,
            file: prefs.settings_path(),
            repo,
            page: Page::Appearance,
            light: prefs.light,
            font_px: prefs.font_px(),
            shortcuts: prefs.shortcuts.clone(),
            recording: None,
            shortcut_focus,
            shortcut_error: None,
            _keys: keys,
            defaults: None,
            git: field(current.git_path, "留空使用系统 PATH"),
            name: field(current.user_name, "使用 Git 配置"),
            email: field(current.user_email, "使用 Git 配置"),
            editor: field(current.editor_path, "选择编辑器可执行文件"),
            project: field(project, "留空跟随全局设置"),
            confirm_clean_reload: current.confirm_clean_reload,
            choosing: false,
            saving: false,
            discard: false,
            copied_version: false,
            error: None,
        }
    }

    fn select_page(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        if self.page == page || self.busy(cx) {
            return;
        }
        // Query the system for associated applications only on the first visit.
        if page == Page::Defaults && self.defaults.is_none() {
            let Some(owner) = self.owner.upgrade() else {
                return;
            };
            let methods = owner.read(cx).prefs.open_defaults.clone();
            self.defaults = Some(cx.new(|cx| files::Defaults::new(methods, w, cx)));
        }
        self.recording = None;
        self.shortcut_error = None;
        self.error = None;
        self.copied_version = false;
        self.page = page;
        cx.notify();
    }

    fn busy(&self, cx: &App) -> bool {
        self.saving || self.choosing || self.defaults.as_ref().is_some_and(|d| d.read(cx).choosing)
    }

    fn choose(
        &mut self,
        field: Entity<InputState>,
        label: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.choosing || self.saving {
            return;
        }
        self.choosing = true;
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: cfg!(target_os = "macos") && field != self.git,
            multiple: false,
            prompt: Some(format!("选择{label}").into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.choosing = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            s.error = None;
                            field.update(cx, |input, cx| {
                                input.set_value(git::display_path(path), w, cx)
                            });
                        }
                    }
                    Ok(Err(err)) => s.error = Some(format!("无法选择{label}，{err}")),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn git_changes(&self, cx: &App) -> Option<GitSettings> {
        let value = |field: &Entity<InputState>| field.read(cx).value().trim().to_owned();
        let current = settings::current();
        let mut draft = GitSettings {
            git_path: value(&self.git),
            user_name: value(&self.name),
            user_email: value(&self.email),
            editor_path: value(&self.editor),
            confirm_clean_reload: self.confirm_clean_reload,
            project_editors: current.project_editors.clone(),
        };
        if let Some(path) = &self.repo {
            let editor = value(&self.project);
            if editor.is_empty() {
                draft.project_editors.remove(path);
            } else {
                draft.project_editors.insert(path.clone(), editor);
            }
        }
        (draft != current).then_some(draft)
    }

    fn preferences_changed(&self, prefs: &Preferences, cx: &App) -> bool {
        self.light != prefs.light
            || self.font_px != prefs.font_px()
            || self.shortcuts != prefs.shortcuts
            || self
                .defaults
                .as_ref()
                .is_some_and(|d| d.read(cx).draft != prefs.open_defaults)
    }

    fn cancel(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy(cx) {
            return false;
        }
        let Some(owner) = self.owner.upgrade() else {
            return true;
        };
        if !self.preferences_changed(&owner.read(cx).prefs, cx) && self.git_changes(cx).is_none() {
            return true;
        }
        self.recording = None;
        self.discard = !self.discard;
        cx.notify();
        w.refresh();
        false
    }

    fn save(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy(cx)
            || [
                &self.git,
                &self.name,
                &self.email,
                &self.editor,
                &self.project,
            ]
            .iter()
            .any(|f| f.read(cx).is_composing())
        {
            return false;
        }
        let Some(owner) = self.owner.upgrade() else {
            return true;
        };
        let prefs = &owner.read(cx).prefs;
        let git_changes = self.git_changes(cx);
        let ui_changes = self.preferences_changed(prefs, cx).then(|| {
            let mut next = prefs.clone();
            next.light = self.light;
            if self.font_px != prefs.font_px() {
                next.font_size = Some(self.font_px);
            }
            next.shortcuts = self.shortcuts.clone();
            if let Some(defaults) = &self.defaults {
                next.open_defaults = defaults.read(cx).draft.clone();
            }
            (prefs.clone(), next)
        });
        if git_changes.is_none() && ui_changes.is_none() {
            return true;
        }
        let Some(file) = self.file.clone() else {
            self.error = Some("无法定位应用配置目录".into());
            cx.notify();
            return false;
        };
        if git_changes.is_some() {
            for (label, field) in [
                ("外部编辑器", &self.editor),
                ("当前仓库编辑器", &self.project),
            ] {
                let path = field.read(cx).value();
                let path = path.trim();
                if cfg!(windows)
                    && !path.is_empty()
                    && !Path::new(path)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
                {
                    self.page = Page::Editor;
                    self.error = Some(format!("请选择有效的{label}可执行文件（.exe）"));
                    field.update(cx, |input, cx| input.focus(w, cx));
                    cx.notify();
                    return false;
                }
            }
        }
        self.saving = true;
        self.recording = None;
        self.error = None;
        cx.notify();
        let page = self.page;
        let work = cx.background_executor().spawn(async move {
            // Appearance, key bindings and file associations work without a Git installation.
            let version = git_changes
                .as_ref()
                .map(|draft| git::check_git_executable(&draft.git_path))
                .transpose()
                .map_err(|e| (Page::Git, e))?;
            if let Some((_, next)) = &ui_changes {
                next.save()
                    .map_err(|e| (page, AppError::new("无法保存界面偏好", e.to_string())))?;
            }
            if let Some(draft) = git_changes
                && let Err(mut error) = settings::save(&file, draft)
            {
                // The two settings files share one Save button. Restore the first
                // file if the second write fails, keeping both drafts editable.
                if let Some((previous, _)) = &ui_changes
                    && let Err(e) = previous.save()
                {
                    error.details.push_str(&format!(" · 无法还原界面偏好，{e}"));
                }
                return Err((page, error));
            }
            Ok((version, ui_changes.map(|(_, next)| next)))
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.saving = false;
                match result {
                    Ok((version, prefs)) => {
                        w.close_dialog(cx);
                        let _ = s.owner.update(cx, |owner, cx| {
                            if let Some(prefs) = prefs {
                                if prefs.mode() != owner.prefs.mode()
                                    || prefs.font_px() != owner.prefs.font_px()
                                {
                                    crate::theme::apply(prefs.mode(), prefs.font_px(), w, cx);
                                    w.refresh();
                                }
                                owner.prefs = prefs;
                            }
                            if let Some(version) = version {
                                owner.version = version;
                                owner.request_focus_refresh(cx);
                            }
                            owner.notice(Notice::Success, "设置已保存");
                            cx.notify();
                        });
                    }
                    Err((page, error)) => {
                        s.page = page;
                        s.error = Some(if error.details.is_empty() {
                            error.message
                        } else {
                            format!("{} · {}", error.message, error.details)
                        });
                    }
                }
                cx.notify();
            });
        })
        .detach();
        false
    }
}
