//! Native controls remain usable even when WebView2 is suspended.
use crate::mpv::MpvPlayer;
use std::sync::Arc;
use tauri::{
    menu::MenuBuilder,
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, WebviewWindow,
};

pub(super) fn install(
    app: &AppHandle,
    player: Arc<MpvPlayer>,
    transition: Arc<dyn Fn(&WebviewWindow, bool) + Send + Sync>,
) -> Result<(), Box<dyn std::error::Error>> {
    let menu = MenuBuilder::new(app)
        .text("tray-open", "Aç")
        .separator()
        .text("tray-toggle", "Oynat / Duraklat")
        .text("tray-prev", "Önceki")
        .text("tray-next", "Sonraki")
        .separator()
        .text("tray-exit", "Tamamen çık")
        .build()?;
    let open = move |app: &AppHandle| {
        if let Some(win) = app.get_webview_window("main") {
            if win.show().is_ok() {
                if win.is_minimized().unwrap_or(false) {
                    let _ = win.unminimize();
                }
                transition(&win, false);
                let _ = win.set_focus();
            }
        }
    };
    let click = open.clone();
    TrayIconBuilder::new()
        .icon(
            app.default_window_icon()
                .ok_or("Missing tray icon")?
                .clone(),
        )
        .tooltip("Flux Music")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "tray-open" => open(app),
            "tray-toggle" => player.toggle(),
            "tray-prev" => player.prev(),
            "tray-next" => player.next(),
            "tray-exit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(move |tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                click(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}
