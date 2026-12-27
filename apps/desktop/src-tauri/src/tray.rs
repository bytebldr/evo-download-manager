use std::sync::atomic::Ordering;
use tauri::Manager;

use crate::{epoch_ms_now, LAST_FLYOUT_BLUR_MS, LAST_FLYOUT_OPEN_MS};

pub(crate) fn is_main_window_visible(app: &tauri::AppHandle) -> bool {
    if let Some(main_win) = app.get_webview_window("main") {
        let visible = main_win.is_visible().unwrap_or(false);
        let minimized = main_win.is_minimized().unwrap_or(false);
        return visible && !minimized;
    }
    false
}

pub(crate) fn toggle_tray_flyout(app: &tauri::AppHandle, rect: tauri::Rect) {
    const FLYOUT_W: f64 = 360.0;
    const FLYOUT_H: f64 = 300.0;

    // Mutual exclusion invariant: never open tray-flyout when main app window is already open
    if is_main_window_visible(app) {
        if let Some(existing) = app.get_webview_window("tray-flyout") {
            let _ = existing.destroy();
            crate::os::trim_process_working_set();
        }
        if let Some(main_win) = app.get_webview_window("main") {
            let _ = main_win.set_focus();
        }
        return;
    }

    let now_ms = epoch_ms_now();
    let last_blur = LAST_FLYOUT_BLUR_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(last_blur) < 300 && app.get_webview_window("tray-flyout").is_none() {
        return;
    }

    let win = if let Some(existing) = app.get_webview_window("tray-flyout") {
        if existing.is_visible().unwrap_or(false) {
            let _ = existing.destroy();
            crate::os::trim_process_working_set();
            return;
        }
        existing
    } else {
        let builder = tauri::WebviewWindowBuilder::new(
            app,
            "tray-flyout",
            tauri::WebviewUrl::App("index.html#tray-flyout".into()),
        )
        .title("EDM Downloads")
        .inner_size(FLYOUT_W, FLYOUT_H)
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false);

        match builder.build() {
            Ok(w) => {
                let w_clone = w.clone();
                w.on_window_event(move |event| {
                    if let tauri::WindowEvent::Focused(false) = event {
                        let now = epoch_ms_now();
                        let opened_at = LAST_FLYOUT_OPEN_MS.load(Ordering::Relaxed);
                        // Ignore transient Windows taskbar focus bounce immediately after opening
                        if now.saturating_sub(opened_at) < 450 {
                            return;
                        }
                        LAST_FLYOUT_BLUR_MS.store(now, Ordering::Relaxed);
                        let _ = w_clone.destroy();
                        crate::os::trim_process_working_set();
                    }
                });
                w
            }
            Err(e) => {
                tracing::error!("Failed to build tray-flyout window: {}", e);
                return;
            }
        }
    };

    let monitors = app.available_monitors().unwrap_or_default();
    let mut chosen_monitor = app.primary_monitor().ok().flatten();

    let (raw_ix, raw_iy, raw_iw, raw_ih) = match (rect.position, rect.size) {
        (tauri::Position::Physical(p), tauri::Size::Physical(s)) => {
            (p.x as f64, p.y as f64, s.width as f64, s.height as f64)
        }
        (tauri::Position::Logical(p), tauri::Size::Logical(s)) => (p.x, p.y, s.width, s.height),
        (tauri::Position::Physical(p), tauri::Size::Logical(s)) => {
            (p.x as f64, p.y as f64, s.width, s.height)
        }
        (tauri::Position::Logical(p), tauri::Size::Physical(s)) => {
            (p.x, p.y, s.width as f64, s.height as f64)
        }
    };

    for m in &monitors {
        let pos = m.position();
        let size = m.size();
        let scale = m.scale_factor();
        let (cx, cy) = match rect.position {
            tauri::Position::Logical(_) => (
                (raw_ix + raw_iw / 2.0) * scale,
                (raw_iy + raw_ih / 2.0) * scale,
            ),
            tauri::Position::Physical(_) => (raw_ix + raw_iw / 2.0, raw_iy + raw_ih / 2.0),
        };
        if cx >= pos.x as f64
            && cx < (pos.x + size.width as i32) as f64
            && cy >= pos.y as f64
            && cy < (pos.y + size.height as i32) as f64
        {
            chosen_monitor = Some(m.clone());
            break;
        }
    }

    if let Some(monitor) = chosen_monitor {
        let scale = monitor.scale_factor();
        let wa = monitor.work_area();
        let fw = (FLYOUT_W * scale).round() as i32;
        let fh = (FLYOUT_H * scale).round() as i32;
        let wa_x = wa.position.x;
        let wa_y = wa.position.y;
        let wa_w = wa.size.width as i32;
        let wa_h = wa.size.height as i32;

        let margin = (12.0 * scale).round() as i32;
        let target_x = (wa_x + wa_w - fw - margin).max(wa_x);
        let target_y = (wa_y + wa_h - fh - margin).max(wa_y);

        let _ = win.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
            target_x, target_y,
        )));
    }

    LAST_FLYOUT_OPEN_MS.store(epoch_ms_now(), Ordering::Relaxed);
    let _ = win.show();
    let _ = win.unminimize();
    let _ = win.set_focus();
    crate::os::assets::schedule_working_set_trim(1200);
}

