use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use gpui_kit::base::{ReduceMotionPreference, set_reduce_motion_preference};

// Two 24 × 24 solid frames. Red lasts 200 ms, blue 360 ms.
fn animation_fixture(dir: &Path) {
    fixture(dir);
    for (file, data) in [
        (
            "a.gif",
            "R0lGODlhGAAYAIAAAAAAAAAAACH/C05FVFNDQVBFMi4wAwEAAAAh+QQEFAAAACwAAAAAGAAYAIDFQCgAAAACFoSPqcvtD6OctNqLs968+w+G4kiWUwEAIfkEBCQAAAAsAAAAABgAGACAEX6uAAAAAhaEj6nL7Q+jnLTai7PevPsPhuJIllMBADs=",
        ),
        (
            "b.webp",
            "UklGRogAAABXRUJQVlA4WAoAAAACAAAAFwAAFwAAQU5JTQYAAAAAAAAAAABBTk1GKgAAAAAAAAAAABcAABcAAMgAAABWUDhMEQAAAC8XwAUAB1CgFhel/4GI6H8AAEFOTUYqAAAAAAAAAAAAFwAAFwAAaAEAAFZQOEwRAAAALxfABQAHUL9G1LX/gYjofwAA",
        ),
    ] {
        fs::write(dir.join(file), STANDARD.decode(data).unwrap()).unwrap();
    }
}

#[gpui_kit::test]
fn animations_remain_read_only_across_motion_and_tab_changes(cx: &mut TestAppContext) {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("work");
    animation_fixture(&dir);
    let app = Session::new(cx, &temp.path().join("prefs"), Some(&dir));
    for file in ["a.gif", "b.webp"] {
        app.act(cx, |s, w, cx| s.open_file(file.into(), w, cx));
        app.frame(cx, |w, _| assert!(w.find("image-preview").visible()));
    }
    for (index, pref) in [
        (0usize, ReduceMotionPreference::Reduce),
        (1, ReduceMotionPreference::Allow),
    ] {
        cx.update(|cx| set_reduce_motion_preference(pref, cx));
        app.click(cx, ("file-tab", index));
        app.click(cx, "image-size");
        app.frame(cx, |w, cx| {
            assert_eq!(cx.reduce_motion(), pref == ReduceMotionPreference::Reduce);
            assert!(w.find("image-preview").visible());
            assert!(w.try_find("save-file").is_none());
        });
        app.click(cx, "image-hex");
        app.frame(cx, |w, _| assert!(w.try_find("image-preview").is_none()));
        app.click(cx, "hex-image");
        app.frame(cx, |w, _| assert!(w.find("image-preview").visible()));
    }
    app.check(cx, |s, _| assert!(s.tabs.unsaved().is_empty()));
}

#[cfg(windows)]
#[test]
#[ignore = "opens a real foreground window on the Windows desktop"]
fn foreground_animation_playback() {
    use gpui_kit::{Bounds, WindowBounds, WindowOptions, component::TitleBar};
    use std::time::{Duration, Instant};
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("work");
    animation_fixture(&dir);
    let prefs = Preferences::load(Some(temp.path().join("prefs")));
    let (tx, rx) = std::sync::mpsc::channel();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1050.), px(680.)),
                    cx,
                ))),
                ..TitleBar::window_options()
            };
            let task = gpui_kit::open_window(options, cx, move |w, cx| {
                w.set_window_title("repowing · 动图播放测试");
                cx.new(|cx| Workbench::new(Some(dir.to_string_lossy().into_owned()), prefs, w, cx))
            });
            cx.spawn(async move |cx| {
                let (window, view) = task.await.unwrap();
                let mut traces = Vec::new();
                for (i, file) in ["a.gif", "b.webp"].into_iter().enumerate() {
                    for _ in 0..100 {
                        cx.background_executor()
                            .timer(Duration::from_millis(50))
                            .await;
                        if window
                            .update(cx, |_, _, cx| view.read(cx).busy.is_none())
                            .unwrap()
                        {
                            break;
                        }
                    }
                    window
                        .update(cx, |_, w, cx| {
                            set_reduce_motion_preference(ReduceMotionPreference::Allow, cx);
                            view.update(cx, |s, cx| s.open_file(file.into(), w, cx));
                        })
                        .unwrap();
                    for _ in 0..100 {
                        cx.background_executor()
                            .timer(Duration::from_millis(50))
                            .await;
                        if window
                            .update(cx, |_, w, cx| {
                                view.read(cx).busy.is_none()
                                    && w.try_find("image-preview").is_some()
                            })
                            .unwrap()
                        {
                            break;
                        }
                    }
                    for (stage, ms) in [("playing", 1550), ("paused", 800), ("resumed", 1250)] {
                        window
                            .update(cx, |_, w, cx| {
                                if stage == "paused" {
                                    set_reduce_motion_preference(
                                        ReduceMotionPreference::Reduce,
                                        cx,
                                    );
                                } else if stage == "resumed" {
                                    if i == 1 {
                                        w.click(("file-tab", 0usize), cx);
                                        w.click(("file-tab", 1usize), cx);
                                    }
                                    w.click("image-size", cx);
                                    set_reduce_motion_preference(ReduceMotionPreference::Allow, cx);
                                }
                            })
                            .unwrap();
                        cx.background_executor()
                            .timer(Duration::from_millis(90))
                            .await;
                        let deadline = Instant::now() + Duration::from_secs(5);
                        let mut start = Instant::now();
                        let mut trace = Vec::new();
                        while start.elapsed().as_millis() < ms && Instant::now() < deadline {
                            // Sample the last presented scene. Forcing frames here would mask a stalled animation.
                            let color = window
                                .update(cx, |_, w, _| {
                                    if !w.is_window_active() {
                                        return None;
                                    }
                                    let bounds = w.find("image-preview").bounds();
                                    let center = if stage == "resumed" {
                                        bounds.origin + gpui_kit::point(px(12.), px(12.))
                                    } else {
                                        bounds.center()
                                    };
                                    let scale = w.scale_factor();
                                    let frame = w.render_to_image().unwrap();
                                    let pixel = frame.get_pixel(
                                        (f32::from(center.x) * scale) as u32,
                                        (f32::from(center.y) * scale) as u32,
                                    );
                                    Some(pixel.0)
                                })
                                .unwrap();
                            if let Some(color) = color {
                                if trace.last().is_none_or(|&(_, c)| c != color) {
                                    trace.push((start.elapsed().as_millis(), color));
                                }
                            } else {
                                // GPUI suspends playback on blur. Require an uninterrupted active interval.
                                trace.clear();
                                start = Instant::now();
                            }
                            cx.background_executor()
                                .timer(Duration::from_millis(20))
                                .await;
                        }
                        if start.elapsed().as_millis() < ms {
                            eprintln!("No uninterrupted foreground interval for {file} {stage}");
                            trace.clear();
                            traces.push((file, stage, trace));
                            tx.send(traces).unwrap();
                            cx.update(|cx| cx.quit());
                            return;
                        }
                        eprintln!("{file} {stage}: {trace:?}");
                        traces.push((file, stage, trace));
                    }
                }
                tx.send(traces).unwrap();
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    let traces = rx.recv().unwrap();
    for (file, stage, trace) in traces {
        assert!(!trace.is_empty(), "lost foreground window");
        for &(_, rgba) in &trace {
            assert!(
                matches!(rgba, [197, 64, 40, 255] | [17, 126, 174, 255]),
                "{file} {stage}: {rgba:?}"
            );
        }
        if stage == "paused" {
            assert_eq!(trace.len(), 1);
        } else {
            assert!(trace.len() >= 4, "{file} {stage}: {trace:?}");
            // The first observation may be in the middle of a frame. Allow
            // for readback and scheduling delay on both ends of each sample.
            for pair in trace.windows(2).skip(1) {
                let elapsed = pair[1].0 - pair[0].0;
                let expected = if pair[0].1[0] == 197 { 200 } else { 360 };
                assert!(
                    elapsed.abs_diff(expected) <= 125,
                    "{file} {stage}: {trace:?}"
                );
            }
        }
    }
}
