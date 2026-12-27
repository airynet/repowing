//! The menu bar outlives the workbench. Keep only a weak reference to the
//! current window's content and validate every command again on dispatch.
use super::*;
use gpui_kit::{
    Menu as AppMenu, MenuItem as Item,
    component::{WindowExt, input},
};
use std::sync::OnceLock;

unsafe extern "C" {
    fn repowing_install_quit_handler(request: extern "C" fn()) -> bool;
    fn repowing_allow_quit();
}

#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = repowing, no_json, no_register)]
pub(super) enum Command {
    Show,
    About,
    Settings,
    Shortcuts,
    Hide,
    HideOthers,
    ShowAll,
    Quit,
    CloseWindow,
    Minimize,
    Zoom,
    Fullscreen,
    Key(Shortcut),
    Recent(String),
    Init,
    Clone,
    CloseRepo,
    Pin,
    Startup,
    Remotes,
    Tags,
    Trees,
    Log,
    Rebase(String),
    Organize,
    Lease,
    Font(u8),
    Reset,
    NewTerminal,
}

#[derive(Default)]
struct Desktop {
    current: Option<(AnyWindowHandle, WeakEntity<Workbench>)>,
    pending: Option<Command>,
    last: Option<State>,
}
impl Global for Desktop {}

static QUIT: OnceLock<async_channel::Sender<()>> = OnceLock::new();
extern "C" fn request_quit() {
    if let Some(sender) = QUIT.get() {
        let _ = sender.try_send(());
    }
}

pub(super) fn quit(cx: &App) {
    // SAFETY: menu actions run on the main thread, after confirmation.
    unsafe { repowing_allow_quit() };
    cx.quit();
}

pub(crate) fn init(cx: &mut App) {
    register(cx);
    let (tx, rx) = async_channel::bounded(1);
    let _ = QUIT.set(tx);
    // SAFETY: the C delegate keeps a static function pointer, never a GPUI reference.
    if !unsafe { repowing_install_quit_handler(request_quit) } {
        eprintln!("未能注册 macOS 退出确认回调");
    }
    cx.spawn(async move |cx| {
        while rx.recv().await.is_ok() {
            cx.update(|cx| route(Command::Quit, cx));
        }
    })
    .detach();
}

pub(super) fn register(cx: &mut App) {
    cx.set_global(Desktop::default());
    cx.on_action(|command: &Command, cx| {
        let command = command.clone();
        cx.defer(move |cx| route(command, cx));
    });
    use Command::*;
    cx.bind_keys([
        KeyBinding::new("cmd-,", Settings, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("ctrl-cmd-f", Fullscreen, None),
    ]);
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            let desktop = cx.global_mut::<Desktop>();
            desktop.current = None;
            let mut state = State::default();
            if let Some(last) = desktop.last.as_ref() {
                state.keys = last.keys.clone();
                state.recent = last.recent.clone();
            }
            state.install(cx);
        }
    })
    .detach();
}

pub(crate) fn reopen(cx: &mut App) {
    if cx.try_global::<Desktop>().is_some() {
        route(Command::Show, cx);
    }
}

/// An explicit menu command from the no-window state takes precedence over
/// automatically opening the configured startup repository.
pub(super) fn attach(
    w: &Window,
    cx: &mut Context<Workbench>,
    startup: Option<String>,
) -> Option<String> {
    if cx.try_global::<Desktop>().is_none() {
        return startup;
    }
    let weak = cx.weak_entity();
    let desktop = cx.global_mut::<Desktop>();
    desktop.current = Some((w.window_handle(), weak));
    match desktop.pending.take() {
        None | Some(Command::Show) => startup,
        Some(Command::Recent(path)) => Some(path),
        Some(command) => {
            cx.defer(move |cx| route(command, cx));
            None
        }
    }
}

fn route(command: Command, cx: &mut App) {
    match command {
        Command::Hide => return cx.hide(),
        Command::HideOthers => return cx.hide_other_apps(),
        Command::ShowAll => return cx.unhide_other_apps(),
        _ => {}
    }
    if let Some((handle, view)) = cx.global::<Desktop>().current.clone() {
        let _ = handle.update(cx, |_, w, cx| {
            if matches!(command, Command::Show | Command::Quit) {
                w.activate_window();
            }
            let _ = view.update(cx, |s, cx| s.menu_command(command, w, cx));
        });
    } else if command == Command::Quit {
        quit(cx);
    } else if cx.windows().is_empty() && cx.global::<Desktop>().pending.is_none() {
        cx.global_mut::<Desktop>().pending = Some(command);
        crate::open_workbench(None, cx);
    }
}

#[derive(Default, PartialEq)]
struct State {
    window: bool,
    repo: bool,
    blocked: bool,
    pinned: bool,
    startup: bool,
    organize: bool,
    lease: bool,
    save: bool,
    find: bool,
    replace: bool,
    shell: bool,
    font: u8,
    keys: Shortcuts,
    recent: Vec<(String, bool)>,
    targets: Vec<String>,
}

impl Workbench {
    fn menu_state(&self, w: &mut Window, cx: &mut App) -> State {
        let repo = self.repo.as_ref();
        let blocked = self.busy.is_some()
            || self.refresh_required
            || w.has_active_dialog(cx)
            || w.has_active_prompt()
            || self.conflict.as_ref().is_some_and(|m| m.composing(cx));
        let organize = !blocked && repo.is_some_and(rebase::available);
        // The first render has no dispatch tree yet.
        let editor = w.focused(cx).is_some_and(|focus| focus.is_rendered(w))
            && w.context_stack().iter().any(|c| c.contains("RepowingFile"));
        State {
            window: true,
            repo: repo.is_some(),
            blocked,
            organize,
            pinned: repo.is_some_and(|r| self.prefs.pinned.contains(&r.path)),
            startup: repo.is_some_and(|r| self.prefs.startup.as_ref() == Some(&r.path)),
            lease: repo.is_some_and(|r| {
                r.has_head && !r.detached && r.operation.is_none() && !r.remotes.is_empty()
            }),
            save: self.tabs.active_draft(),
            find: editor || self.tabs.review().is_some(),
            replace: editor,
            shell: repowing_terminal::shell_available(),
            font: self.prefs.font_px(),
            keys: self.prefs.shortcuts.clone(),
            recent: self
                .prefs
                .recent
                .iter()
                .map(|p| (p.clone(), self.prefs.pinned.contains(p)))
                .collect(),
            targets: repo
                .filter(|_| organize)
                .into_iter()
                .flat_map(|r| &r.branches)
                .filter(|b| !b.current && !b.remote)
                .map(|b| b.name.clone())
                .collect(),
        }
    }

    pub(super) fn sync_menus(&self, w: &mut Window, cx: &mut Context<Self>) {
        if cx.try_global::<Desktop>().is_none() {
            return;
        }
        let state = self.menu_state(w, cx);
        if cx.global::<Desktop>().last.as_ref() != Some(&state) {
            state.install(cx);
        }
    }

    pub(super) fn menu_command(
        &mut self,
        command: Command,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use Command::*;
        match command {
            Quit => {
                if self.confirm_close(true, w, cx) {
                    quit(cx);
                }
                return;
            }
            CloseWindow => {
                if self.can_close(w, cx) {
                    w.remove_window();
                }
                return;
            }
            Minimize => return w.minimize_window(),
            Zoom => return w.zoom_window(),
            Fullscreen => return w.toggle_fullscreen(),
            Show | Hide | HideOthers | ShowAll => return,
            _ => {}
        }
        let state = self.menu_state(w, cx);
        if !state.enabled(&command) || self.composing(cx) {
            return;
        }
        match command {
            Settings => self.open_settings(w, cx),
            About => self.settings_page(settings::Page::About, w, cx),
            Shortcuts => self.settings_page(settings::Page::Shortcuts, w, cx),
            Key(key) => self.run_shortcut(key, w, cx),
            Recent(path) => self.switch(Some(path), w, cx),
            Init | Clone => self.create_dialog(command == Clone, w, cx),
            CloseRepo => self.switch(None, w, cx),
            Pin | Startup => {
                if let Some(repo) = &self.repo {
                    if command == Pin {
                        self.prefs.toggle_pin(&repo.path);
                    } else {
                        self.prefs.startup = (!state.startup).then(|| repo.path.clone());
                    }
                    self.persist(cx);
                }
            }
            Remotes => self.manage(management::Request::Remotes, w, cx),
            Tags => self.manage(management::Request::Tags, w, cx),
            Trees => self.manage(management::Request::Trees, w, cx),
            Log => self.manage(management::Request::Log(Default::default()), w, cx),
            Rebase(name) => {
                if let Some(target) = self
                    .repo
                    .as_ref()
                    .and_then(|r| {
                        r.branches
                            .iter()
                            .find(|b| !b.remote && !b.current && b.name == name)
                    })
                    .cloned()
                {
                    self.rebase_branch(&target, w, cx);
                }
            }
            Organize => self.organize(w, cx),
            Lease => self.lease_push(w, cx),
            Font(size) => self.set_font_px(size, w, cx),
            Reset => self.toggle(menus::Panel::Reset, cx),
            NewTerminal => self.open_terminal(true, w, cx),
            _ => {}
        }
    }
}

impl State {
    fn enabled(&self, command: &Command) -> bool {
        use Command::*;
        match command {
            Hide | HideOthers | ShowAll | Quit | Show => true,
            CloseWindow | Minimize | Zoom | Fullscreen => self.window,
            _ if self.blocked => false,
            Settings | About | Shortcuts | Key(Shortcut::OpenRepository) | Init | Clone => true,
            Recent(path) => self.recent.iter().any(|(p, _)| p == path),
            Font(_) | Reset => self.window,
            _ if !self.repo => false,
            Key(Shortcut::SaveFile) => self.save,
            Key(Shortcut::Find) => self.find,
            Key(Shortcut::Replace) => self.replace,
            Key(Shortcut::OpenTerminal) | NewTerminal => self.shell,
            Organize => self.organize,
            Rebase(name) => self.targets.contains(name),
            Lease => self.lease,
            _ => true,
        }
    }

    fn menus(&self) -> Vec<AppMenu> {
        use Command::*;
        use Shortcut::{Find, OpenRepository, OpenTerminal, QuickOpen, Refresh, Replace, SaveFile};
        let item = |name: &'static str, command: Command| {
            if self.enabled(&command) {
                Item::action(name, command)
            } else {
                // AppKit revalidates enabled items when a menu opens.
                Item::action(name, NoAction).disabled(true)
            }
        };
        let mut file = vec![item("打开仓库…", Key(OpenRepository))];
        if !self.recent.is_empty() && !self.blocked {
            file.push(Item::submenu(AppMenu::new("最近打开").items(
                self.recent.iter().map(|(path, pinned)| {
                    Item::action(path.clone(), Recent(path.clone())).checked(*pinned)
                }),
            )));
        }
        file.extend([
            item("初始化仓库…", Init),
            item("克隆仓库…", Clone),
            Item::separator(),
            item("快速打开文件…", Key(QuickOpen)),
            item("保存文件", Key(SaveFile)),
            Item::separator(),
            item("关闭仓库", CloseRepo),
            item("关闭窗口", CloseWindow),
        ]);
        let mut view = vec![
            Item::submenu(
                AppMenu::new("界面和命令行字号")
                    .items((11..=16).map(|size| {
                        Item::action(format!("{size} px"), Font(size)).checked(self.font == size)
                    }))
                    .disabled(self.blocked || !self.window),
            ),
            item("重置面板布局", Reset),
        ];
        if self.shell {
            view.extend([
                Item::separator(),
                item("打开命令行", Key(OpenTerminal)),
                item("新建命令行", NewTerminal),
            ]);
        }
        let mut repo = vec![
            item("刷新", Key(Refresh)),
            item("固定当前仓库", Pin).checked(self.pinned),
            item("启动时打开此仓库", Startup).checked(self.startup),
            Item::separator(),
            item("远程库管理", Remotes),
            item("本地标签", Tags),
            item("工作树管理", Trees),
            item("Reflog 恢复", Log),
            Item::separator(),
        ];
        if !self.targets.is_empty() {
            repo.push(Item::submenu(
                AppMenu::new("变基当前分支到").items(
                    self.targets
                        .iter()
                        .map(|b| Item::action(b.clone(), Rebase(b.clone()))),
                ),
            ));
        }
        repo.extend([item("整理提交…", Organize), item("受保护推送…", Lease)]);
        vec![
            AppMenu::new("repowing").items([
                item("关于 repowing", About),
                Item::separator(),
                item("设置…", Settings),
                Item::separator(),
                item("隐藏 repowing", Hide),
                item("隐藏其他", HideOthers),
                item("全部显示", ShowAll),
                Item::separator(),
                item("退出 repowing", Quit),
            ]),
            AppMenu::new("文件").items(file),
            AppMenu::new("编辑").items([
                Item::os_action("撤销", input::Undo, OsAction::Undo),
                Item::os_action("重做", input::Redo, OsAction::Redo),
                Item::separator(),
                Item::os_action("剪切", input::Cut, OsAction::Cut),
                Item::os_action("复制", input::Copy, OsAction::Copy),
                Item::os_action("粘贴", input::Paste, OsAction::Paste),
                Item::os_action("全选", input::SelectAll, OsAction::SelectAll),
                Item::separator(),
                item("查找", Key(Find)),
                item("替换", Key(Replace)),
            ]),
            AppMenu::new("视图").items(view),
            AppMenu::new("仓库").items(repo),
            AppMenu::new("窗口").items([
                item("显示工作台", Show),
                item("最小化", Minimize),
                item("缩放", Zoom),
                item("切换全屏", Fullscreen),
            ]),
            AppMenu::new("帮助").items([item("快捷键说明", Shortcuts), item("版本信息", About)]),
        ]
    }

    fn install(self, cx: &mut App) {
        if cx
            .global::<Desktop>()
            .last
            .as_ref()
            .is_none_or(|old| old.keys != self.keys)
        {
            // Register key equivalents for AppKit only. The existing capture
            // handler owns focus, IME, custom bindings and key-repeat rules.
            let mut bindings: Vec<_> = cx
                .key_bindings()
                .borrow()
                .bindings()
                .filter(|b| {
                    !matches!(
                        b.action().as_any().downcast_ref::<Command>(),
                        Some(Command::Key(_))
                    )
                })
                .cloned()
                .collect();
            let predicate = KeyBindingContextPredicate::parse("RepowingMenuOnly").unwrap();
            let predicate = std::rc::Rc::new(predicate);
            use Shortcut::*;
            for key in [
                OpenRepository,
                QuickOpen,
                Refresh,
                SaveFile,
                Find,
                Replace,
                OpenTerminal,
            ] {
                if let Ok(binding) = KeyBinding::load(
                    &self.keys.menu_key(key),
                    Box::new(Command::Key(key)),
                    Some(predicate.clone()),
                    false,
                    None,
                    cx,
                ) {
                    bindings.push(binding);
                }
            }
            cx.clear_key_bindings();
            cx.bind_keys(bindings);
        }
        cx.set_menus(self.menus());
        cx.global_mut::<Desktop>().last = Some(self);
    }
}
