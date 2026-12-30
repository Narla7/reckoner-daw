mod audio;
mod dsp;
mod export;
mod import;
mod model;
mod storage;
mod ui;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;
use ui::DawApp;

fn main() {
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1320.0), px(840.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Reckoner DAW".into()),
                    ..Default::default()
                }),
                app_id: Some("reckoner-daw".into()),
                app_owns_titlebar_drag: false,
                ..Default::default()
            },
            |window, cx| cx.new(|cx| DawApp::new(window, cx)),
        )
        .detach();
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.activate(true);
    });
}
