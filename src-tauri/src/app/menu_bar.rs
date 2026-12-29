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
    // The logo on a transparent background: macOS uses only its shape and tints it.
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
    let screen = match app.monitor_from_point(click.x, click.y) {
        Ok(Some(monitor)) => Some((
            f64::from(monitor.position().x),
            f64::from(monitor.size().width),
        )),
        _ => None,
    };
    let _ = window.set_position(popover_position(click, icon, scale, screen));
    let _ = window.show();
    let _ = window.set_focus();
}

/// Where the popover goes: under the icon, centred on the click and kept inside the screen
/// under the click, whose left edge and width `screen` holds, if it is known.
fn popover_position(
    click: PhysicalPosition<f64>,
    icon: Rect,
    scale: f64,
    screen: Option<(f64, f64)>,
) -> PhysicalPosition<f64> {
    let position = icon.position.to_physical::<f64>(scale);
    let size = icon.size.to_physical::<f64>(scale);
    let width = WIDTH * scale;
    // Centred on the click: on the first click after a start, macOS can still report where the
    // icon was before the other icons moved.
    let mut x = click.x - width / 2.0;
    let y = position.y + size.height + 6.0 * scale;
    if let Some((screen_x, screen_width)) = screen {
        let left = screen_x + 8.0 * scale;
        let right = screen_x + screen_width - width - 8.0 * scale;
        x = x.clamp(left, right.max(left));
    }
    PhysicalPosition::new(x, y)
}

#[cfg(test)]
mod tests {
    use tauri::{LogicalPosition, LogicalSize, PhysicalSize};

    use super::*;

    /// The menu bar icon of a Retina screen 3024 pixels wide, at `x`.
    fn icon(x: f64) -> Rect {
        Rect {
            position: PhysicalPosition::new(x, 0.0).into(),
            size: PhysicalSize::new(44.0, 48.0).into(),
        }
    }

    #[test]
    fn the_popover_opens_under_the_click_with_a_gap_below_the_icon() {
        let at = popover_position(
            PhysicalPosition::new(1500.0, 20.0),
            icon(1480.0),
            2.0,
            Some((0.0, 3024.0)),
        );

        // 300 points wide, so 300 pixels left of the click; 6 points below the icon.
        assert_eq!(at, PhysicalPosition::new(1200.0, 60.0));
    }

    #[test]
    fn the_popover_stays_inside_the_screen_under_the_click() {
        let right_edge = popover_position(
            PhysicalPosition::new(3000.0, 20.0),
            icon(2980.0),
            2.0,
            Some((0.0, 3024.0)),
        );
        assert_eq!(right_edge.x, 3024.0 - 600.0 - 16.0);

        // A second screen left of the main one starts at a negative x.
        let left_screen = popover_position(
            PhysicalPosition::new(-2500.0, 20.0),
            icon(-2520.0),
            2.0,
            Some((-2560.0, 2560.0)),
        );
        assert_eq!(left_screen.x, -2560.0 + 16.0);
    }

    #[test]
    fn an_icon_given_in_points_is_placed_in_pixels() {
        let points = Rect {
            position: LogicalPosition::new(740.0, 0.0).into(),
            size: LogicalSize::new(22.0, 24.0).into(),
        };

        let at = popover_position(PhysicalPosition::new(1500.0, 20.0), points, 2.0, None);

        assert_eq!(at, PhysicalPosition::new(1200.0, 60.0));
    }
}
