//! The menu bar icon and its popover: a borderless window placed under the icon, hidden when
//! it loses focus.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::image::Image;
use tauri::tray::{MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, PhysicalPosition, Rect};

pub const LABEL: &str = "menu";
pub const WIDTH: f64 = 300.0;

/// When the popover last hid because it lost focus. A click on the icon while it is open
/// first takes the focus away; without this the same click would show it again.
static HIDDEN_AT: Mutex<Option<Instant>> = Mutex::new(None);

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    // The glyph of docs/design/Menu.html, black on transparent, so macOS tints it.
    let icon = Image::from_bytes(include_bytes!("../../icons/tray.png"))?;
    TrayIconBuilder::with_id("main")
        .icon_templated(icon)
        .tooltip("Multi ZT Client")
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                position,
                rect,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle(tray.app_handle(), position, rect);
            }
        })
        .build(app)?;
    Ok(())
}

pub fn hidden_by_blur() {
    *HIDDEN_AT.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
}

fn toggle(app: &AppHandle, click: PhysicalPosition<f64>, icon: Rect) {
    let Some(window) = app.get_webview_window(LABEL) else {
        return;
    };
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
        return;
    }
    let just_hidden = HIDDEN_AT
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some_and(|at| at.elapsed() < Duration::from_millis(300));
    if just_hidden {
        return;
    }
    let scale = window.scale_factor().unwrap_or(2.0);
    let position = icon.position.to_physical::<f64>(scale);
    let size = icon.size.to_physical::<f64>(scale);
    let width = WIDTH * scale;
    // Centred on the click: on the first click after a start, macOS can still report where the
    // icon was before the other icons moved.
    let mut x = click.x - width / 2.0;
    let y = position.y + size.height + 6.0 * scale;
    if let Ok(Some(monitor)) = app.monitor_from_point(click.x, click.y) {
        let left = f64::from(monitor.position().x) + 8.0 * scale;
        let right =
            f64::from(monitor.position().x) + f64::from(monitor.size().width) - width - 8.0 * scale;
        x = x.clamp(left, right.max(left));
    }
    let _ = window.set_position(PhysicalPosition::new(x, y));
    let _ = window.show();
    let _ = window.set_focus();
}
