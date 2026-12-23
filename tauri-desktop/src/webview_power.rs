//! Only the UI thread changes WebView2 and process power state.
use crate::{ctx, mpv::MpvPlayer};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use tauri::WebviewWindow;

#[derive(Clone)]
pub(super) struct Power {
    generation: Arc<AtomicU64>,
    app: Arc<ctx::App>,
    player: Arc<MpvPlayer>,
}

impl Power {
    pub(super) fn new(app: Arc<ctx::App>, player: Arc<MpvPlayer>) -> Self {
        Self {
            generation: Arc::default(),
            app,
            player,
        }
    }

    pub(super) fn transition(&self, window: &WebviewWindow, hidden: bool) {
        let ticket = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        if !hidden {
            self.apply(window, ticket, false);
            return;
        }
        let power = self.clone();
        let window = window.clone();
        crate::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            if power.generation.load(Ordering::SeqCst) == ticket {
                power.apply(&window, ticket, true);
            }
        });
    }

    fn apply(&self, window: &WebviewWindow, ticket: u64, hidden: bool) {
        let power = self.clone();
        let win = window.clone();
        // Restore can happen between the timer firing and the UI callback running.
        let result = window.with_webview(move |webview| {
            if power.generation.load(Ordering::SeqCst) != ticket
                || (hidden
                    && win.is_visible().unwrap_or(true)
                    && !win.is_minimized().unwrap_or(false))
            {
                return;
            }
            let app = power.app;
            if !set_current_process_background(hidden) {
                app.log.add("WARN", "Windows güç ayarı uygulanamadı");
            }
            // MediaSession actions (including Play on a paused track) execute in JS.
            let mode = Mode::select(hidden, power.player.current_id().is_some());
            let (visible, memory, action) = set_webview_background(webview, mode, app.clone());
            app.log.add(
                if visible && memory && action.is_ok() {
                    "SYS"
                } else {
                    "WARN"
                },
                &format!(
                    "WebView2 {mode:?}: görünürlük={visible}, bellek={memory}, işlem={action:?}"
                ),
            );
        });
        if result.is_err() {
            self.app.log.add("WARN", "WebView2 güç ayarı iletilemedi");
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Mode {
    Visible,
    Media,
    Idle,
}

impl Mode {
    fn select(hidden: bool, has_track: bool) -> Self {
        match (hidden, has_track) {
            (false, _) => Self::Visible,
            (true, true) => Self::Media,
            (true, false) => Self::Idle,
        }
    }
}

/// Let Windows reduce scheduling and timer-resolution costs only after the
/// window has remained minimized through the grace period.
fn set_current_process_background(background: bool) -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, ProcessPowerThrottling, SetProcessInformation,
        PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE,
    };
    let flags =
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION;
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: flags,
        StateMask: if background { flags } else { 0 },
    };
    unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            &state as *const _ as *const std::ffi::c_void,
            std::mem::size_of_val(&state) as u32,
        ) != 0
    }
}

/// Ask WebView2 to suspend its renderer and trim memory while the app is
/// minimized. MPV is a separate process, so audio continues uninterrupted.
fn set_webview_background(
    webview: tauri::webview::PlatformWebview,
    mode: Mode,
    app: Arc<ctx::App>,
) -> (bool, bool, Result<(), String>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;

    let core = match unsafe { webview.controller().CoreWebView2() } {
        Ok(core) => core,
        Err(error) => return (false, false, Err(format!("CoreWebView2: {error:?}"))),
    };
    let hidden = mode != Mode::Visible;
    let level = if hidden {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    // Older runtimes may support suspension without the memory target API.
    let memory_ok = core
        .cast::<ICoreWebView2_19>()
        .is_ok_and(|v| unsafe { v.SetMemoryUsageTargetLevel(level).is_ok() });
    let v3 = match core.cast::<ICoreWebView2_3>() {
        Ok(webview) => webview,
        Err(error) => return (false, memory_ok, Err(format!("ICoreWebView2_3: {error:?}"))),
    };
    let visibility_ok = unsafe { webview.controller().SetIsVisible(!hidden).is_ok() };
    if mode == Mode::Media {
        return (visibility_ok, memory_ok, Ok(()));
    }
    let action_result = if hidden {
        let callback_app = app.clone();
        let callback =
            webview2_com::TrySuspendCompletedHandler::create(Box::new(move |error, success| {
                let done = error.is_ok() && success;
                callback_app.log.add(
                    if done { "SYS" } else { "WARN" },
                    &format!("WebView2 askıya alma tamamlandı={done}, sonuç={error:?}"),
                );
                Ok(())
            }));
        unsafe {
            v3.TrySuspend(&callback)
                .map_err(|error| format!("TrySuspend: {error:?}"))
        }
    } else {
        unsafe { v3.Resume().map_err(|error| format!("Resume: {error:?}")) }
    };
    (visibility_ok, memory_ok, action_result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_minimized_empty_player_suspends() {
        assert_eq!(Mode::select(true, false), Mode::Idle);
        assert_eq!(Mode::select(true, true), Mode::Media);
        for track in [true, false] {
            assert_eq!(Mode::select(false, track), Mode::Visible);
        }
    }
}
