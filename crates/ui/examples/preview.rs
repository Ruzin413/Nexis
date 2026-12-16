//! The window chrome on its own: `cargo run -p ed-ui --example preview [word|excel]`

#![windows_subsystem = "windows"]

use ed_ui::{Icons, Kind, Shell};
use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};

fn main() {
    let kind = match std::env::args().nth(1).as_deref() {
        Some("word") => Some(Kind::Word),
        Some("excel") => Some(Kind::Excel),
        _ => None,
    };
    gpui_platform::application()
        .with_assets(Icons)
        .run(move |cx: &mut App| {
            ed_ui::init(cx);
            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Editor (preview)".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                cx.new(|cx| Shell::new(kind, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
