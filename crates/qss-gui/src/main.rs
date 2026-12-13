#![cfg_attr(not(test), windows_subsystem = "windows")]

extern crate gpui_kit as gpui;

mod app;
mod canvas;
mod inspector;
mod modals;
mod sidebar;
mod state;
mod theme;

use crate::app::QssGuiApp;
use gpui::{
    AppContext as _, Bounds, TaskExt as _, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use qss_core::{SingleInstanceGuard, focus_existing_gui_window};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() {
    // SAFETY: Valid constant DPI awareness context handle; safe to call at process startup.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    let Some(_instance_guard) = SingleInstanceGuard::try_acquire("Local\\QuickScreenSwitchGui")
    else {
        focus_existing_gui_window();
        return;
    };

    let start_new_from_current = std::env::args().any(|a| a == "--new-from-current");

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);

            let bounds = Bounds::centered(None, size(px(1220.0), px(820.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1024.0), px(720.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Quick Screen Switch".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                ..Default::default()
            };

            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| QssGuiApp::new(start_new_from_current, window, cx))
            })
            .detach_and_log_err(cx);
        });
}
