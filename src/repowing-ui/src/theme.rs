use crate::ui;
use gpui_kit::{
    App, Hsla, Window,
    component::{Theme, ThemeMode},
    rgb, rgba,
};

#[cfg(target_os = "macos")]
pub const UI_FONT: &str = ".SystemUIFont";
#[cfg(not(target_os = "macos"))]
pub const UI_FONT: &str = "Microsoft YaHei UI";
#[cfg(target_os = "macos")]
pub const MONO_FONT: &str = "Menlo";
#[cfg(not(target_os = "macos"))]
pub const MONO_FONT: &str = "Consolas";

// The settings previews and the workbench use the same surface colors.
pub struct Palette {
    pub background: Hsla,
    pub sidebar: Hsla,
    pub title_bar: Hsla,
    pub muted_foreground: Hsla,
    pub selection: Hsla,
    pub link: Hsla,
    pub status_bar: Hsla,
}

pub fn palette(light: bool) -> Palette {
    let color = |dark, bright| rgb(if light { bright } else { dark }).into();
    Palette {
        background: color(0x1e1e1e, 0xffffff),
        sidebar: color(0x252526, 0xf5f5f7),
        title_bar: color(0x2d2d30, 0xeeeef2),
        muted_foreground: color(0xa0a0a8, 0x62626f),
        selection: color(0x49395f, 0xe5d8f8),
        link: color(0xc29cf7, 0x68429e),
        status_bar: color(0x53387f, 0x664398),
    }
}

pub fn apply(mode: ThemeMode, font_px: u8, window: &mut Window, cx: &mut App) {
    Theme::change(mode, Some(window), cx);
    let palette = palette(!mode.is_dark());
    let color = |dark, light| rgb(if mode.is_dark() { dark } else { light }).into();
    Theme::update(cx, |theme| {
        theme.font_family = UI_FONT.into();
        theme.mono_font_family = MONO_FONT.into();
        // Kit controls use a 16 px rem at the default 13 px workbench size.
        theme.font_size = gpui_kit::px(f32::from(font_px) + 3.);
        theme.mono_font_size = gpui_kit::px(f32::from(font_px));
        theme.radius = ui::RADIUS;
        theme.radius_lg = ui::RADIUS;
        // Retain the focus border and keyboard indicator without the outer halo.
        theme.focus_ring = false;
        theme.shadow = false;
        theme.motion.duration_fast = ui::FAST;
        theme.motion.duration_normal = ui::MOTION;
        theme.background = palette.background;
        theme.foreground = color(0xd4d4d4, 0x34343c);
        theme.muted_foreground = palette.muted_foreground;
        theme.sidebar = palette.sidebar;
        theme.title_bar = palette.title_bar;
        theme.border = color(0x414146, 0xd7d7e0);
        theme.input = color(0x535359, 0xc5c5d0);
        theme.ring = color(0xb99ae9, 0x7445ad);
        theme.caret = theme.foreground;
        theme.muted = color(0x303034, 0xf0f0f5);
        theme.popover = color(0x29292d, 0xffffff);
        theme.popover_foreground = theme.foreground;
        theme.overlay = rgba(if mode.is_dark() {
            0x00000080
        } else {
            0x18152445
        })
        .into();
        theme.sidebar_border = theme.border;
        theme.title_bar_border = theme.border;
        theme.sidebar_foreground = theme.foreground;
        theme.status_bar = palette.status_bar;

        // Kit has independent component tokens for buttons. Set both palettes
        // so built-in dialog actions and toolbar buttons agree.
        theme.primary = color(0x7650ae, 0x68429e);
        theme.primary_hover = color(0x855cb9, 0x7750ad);
        theme.primary_active = color(0x654197, 0x573684);
        theme.primary_foreground = rgb(0xffffff).into();
        theme.button_primary = theme.primary;
        theme.button_primary_hover = theme.primary_hover;
        theme.button_primary_active = theme.primary_active;
        theme.button_primary_foreground = theme.primary_foreground;
        theme.secondary = color(0x353539, 0xf3f3f7);
        theme.secondary_hover = color(0x414147, 0xe9e9f0);
        theme.secondary_active = color(0x494950, 0xdddde7);
        theme.secondary_foreground = theme.foreground;
        theme.button = theme.secondary;
        theme.button_hover = theme.secondary_hover;
        theme.button_active = theme.secondary_active;
        theme.button_foreground = theme.foreground;
        theme.button_secondary = theme.button;
        theme.button_secondary_hover = theme.button_hover;
        theme.button_secondary_active = theme.button_active;
        theme.button_secondary_foreground = theme.button_foreground;
        theme.link = palette.link;
        theme.link_hover = color(0xd5b8ff, 0x58318f);
        theme.link_active = color(0xb48de8, 0x48237c);

        // Text colors need a different lightness from solid action backgrounds.
        theme.danger = color(0xff9099, 0xb1243c);
        theme.warning = color(0xeac06e, 0x885209);
        theme.success = color(0x7bd6a4, 0x17683e);
        theme.info = color(0x94c6ff, 0x1f5997);
        theme.button_danger = color(0xb53850, 0xae2d44);
        theme.button_danger_hover = color(0xc3415a, 0xc13951);
        theme.button_danger_active = color(0xa12a41, 0x962238);
        theme.button_danger_foreground = theme.primary_foreground;

        theme.accent = color(0x514065, 0xeee7f9);
        theme.accent_foreground = theme.foreground;
        theme.colors.list = theme.background;
        theme.list_hover = color(0x36343b, 0xeeedf3);
        theme.list_active = palette.selection;
        theme.list_active_border = theme.list_active;
        theme.sidebar_accent = theme.list_active;
        theme.sidebar_accent_foreground = theme.foreground;
        theme.tab_bar = color(0x2c2c2f, 0xe7e7ed);
        theme.tab = theme.sidebar;
        theme.tab_active = theme.list_active;
        theme.tab_active_foreground = theme.foreground;
        theme.tab_foreground = theme.muted_foreground;
        theme.drag_border = theme.ring;
        theme.drop_target = theme.list_hover;
        theme.scrollbar = theme.transparent;
        theme.scrollbar_thumb = color(0x5c5c65, 0xbcbcc8);
        theme.scrollbar_thumb_hover = color(0x797985, 0x9696a6);
    });
}
