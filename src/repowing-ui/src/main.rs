#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod graph;
mod preferences;
mod shortcuts;
mod theme;
mod ui;
mod workbench;

use gpui_kit::*;
use repowing_core::{credentials, git};
use workbench::Workbench;

fn main() {
    if let Some(code) = git::run_sequence_editor().or_else(credentials::run_askpass) {
        std::process::exit(code);
    }
    let path = std::env::args().nth(1);
    let app = gpui_kit::application().with_assets(gpui_kit::assets::AllAssets);
    #[cfg(target_os = "macos")]
    app.on_reopen(workbench::macos::reopen);
    app.run(move |cx| {
        gpui_kit::init(cx);
        component::set_locale("zh-CN");
        #[cfg(target_os = "macos")]
        workbench::macos::init(cx);
        #[cfg(not(target_os = "macos"))]
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        open_workbench(path, cx);
    });
}

fn open_workbench(path: Option<String>, cx: &mut App) {
    let prefs = preferences::load_profile();
    #[cfg(target_os = "macos")]
    let chrome = WindowOptions::default();
    #[cfg(not(target_os = "macos"))]
    let chrome = component::TitleBar::window_options();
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
        ..chrome
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        #[cfg(target_os = "macos")]
        cx.activate(true);
        window.set_window_title("repowing · Git 工作台");
        cx.new(|cx| Workbench::new(path, prefs, window, cx))
    })
    .detach_and_log_err(cx);
}
