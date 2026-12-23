//! Temporary presentation of the existing main window. Only the UI thread
//! touches the saved placement, including the page reload fallback.
use std::cell::Cell;
use tauri::{LogicalSize, PhysicalPosition, WebviewWindow};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowLongW, GetWindowPlacement, SetWindowPlacement, SetWindowPos, GWL_EXSTYLE,
    HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WINDOWPLACEMENT,
    WS_EX_TOPMOST,
};

thread_local! {
    static MAIN: Cell<Option<WINDOWPLACEMENT>> = const { Cell::new(None) };
}

fn corner(origin: i32, extent: u32, size: u32, margin: u32) -> i32 {
    origin + extent.saturating_sub(size + margin) as i32
}

// Tao tracks the requested flag, but the native z-order may disagree after
// the frame changes. Reconcile it synchronously on the owning UI thread.
fn set_topmost(w: &WebviewWindow, enabled: bool) -> tauri::Result<bool> {
    w.set_always_on_top(enabled)?;
    let hwnd = w.hwnd()?.0;
    let matches =
        || unsafe { (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0) == enabled };
    if matches() {
        return Ok(true);
    }
    let order = if enabled {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    let ok = unsafe {
        SetWindowPos(
            hwnd,
            order,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )
    };
    Ok(ok != 0 && matches())
}

fn enter(w: &WebviewWindow) -> tauri::Result<bool> {
    if MAIN.get().is_some() || w.is_fullscreen()? {
        return Ok(false);
    }
    let Some(monitor) = w.current_monitor()? else {
        return Ok(false);
    };
    let mut saved = WINDOWPLACEMENT::default();
    saved.length = std::mem::size_of_val(&saved) as u32;
    // Preserve native workspace coordinates and maximized/normal state.
    if unsafe { GetWindowPlacement(w.hwnd()?.0, &mut saved) } == 0 {
        return Ok(false);
    }
    MAIN.set(Some(saved));
    w.unmaximize()?;
    w.set_min_size(None::<LogicalSize<f64>>)?;
    w.set_maximizable(false)?;
    w.set_resizable(false)?;
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    // Move to the target monitor first, even if unmaximize changed monitors.
    w.set_position(area.position)?;
    w.set_size(LogicalSize::new(368.0, 104.0))?;
    let size = w.outer_size()?;
    let pad = (16.0 * scale).round() as u32;
    w.set_position(PhysicalPosition::new(
        corner(area.position.x, area.size.width, size.width, pad),
        corner(area.position.y, area.size.height, size.height, pad),
    ))?;
    if !set_topmost(w, true)? {
        restore(w)?;
        return Ok(false);
    }
    Ok(true)
}

pub fn restore(w: &WebviewWindow) -> tauri::Result<bool> {
    let Some(saved) = MAIN.get() else {
        return Ok(true);
    };
    if !set_topmost(w, false)? {
        return Ok(false);
    }
    w.set_resizable(true)?;
    w.set_maximizable(true)?;
    w.set_min_size(Some(LogicalSize::new(480.0, 420.0)))?;
    // Windows also corrects an off-screen placement after monitor removal.
    let ok = unsafe { SetWindowPlacement(w.hwnd()?.0, &saved) } != 0;
    if ok {
        MAIN.set(None);
    }
    Ok(ok)
}

pub fn change(w: &WebviewWindow, enabled: bool) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    let win = w.clone();
    let queued = w.run_on_main_thread(move || {
        let ok = if enabled {
            enter(&win).unwrap_or_else(|_| {
                let _ = restore(&win);
                false
            })
        } else {
            restore(&win).unwrap_or(false)
        };
        let _ = tx.send(ok);
    });
    queued.is_ok() && rx.recv().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mini_uses_signed_work_area_and_physical_frame_on_each_monitor() {
        // Secondary to the left, and another above with a top taskbar at 150%.
        assert_eq!(corner(-1920, 1920, 384, 16), -400);
        assert_eq!(corner(-1380, 1380, 216, 24), -240);
        assert_eq!(corner(2560, 1920, 576, 24), 3880);
        assert_eq!(corner(-320, 320, 384, 16), -320);
    }
}
