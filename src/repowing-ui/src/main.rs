#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod graph;
mod preferences;
mod shortcuts;
mod theme;
mod ui;
mod workbench;

use gpui_kit::{
    component::{self, TitleBar},
    *,
};
use repowing_core::{credentials, git};
use workbench::Workbench;

fn main() {
    if let Some(code) = git::run_sequence_editor().or_else(credentials::run_askpass) {
        std::process::exit(code);
    }
    let prefs = preferences::load_profile();
    let path = std::env::args().nth(1);
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            component::set_locale("zh-CN");
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let available = cx.primary_display().map_or([1280, 800], |display| {
                let area = display.visible_bounds().size;
                [f32::from(area.width) as u32, f32::from(area.height) as u32]
            });
            let [width, height] = prefs.restored_size(available);
            let bounds = Bounds::centered(None, size(px(width as f32), px(height as f32)), cx);
            let options = WindowOptions {
                window_bounds: Some(if prefs.maximized {
                    WindowBounds::Maximized(bounds)
                } else {
                    WindowBounds::Windowed(bounds)
                }),
                window_min_size: Some(size(px(1050.), px(680.))),
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("repowing · Git 工作台");
                cx.new(|cx| Workbench::new(path, prefs, window, cx))
            })
            .detach_and_log_err(cx);
        });
}
