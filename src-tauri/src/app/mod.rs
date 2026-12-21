//! The app shell: the Tauri setup, windows, menu bar, storage and log.

pub mod commands;
pub mod controller;
pub mod log_file;
pub mod menu_bar;
pub mod storage;

use std::ffi::OsString;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_notification::NotificationExt;

use crate::automatic_proxy::networksetup::Networksetup;
use crate::connection::cloudflared::Cloudflared;
use crate::connection::watchdog::Watchdog;
use controller::{Config, Controller, Notice};

const MAIN: &str = "main";

pub fn run() {
    let app = tauri::Builder::default()
        // First, so a second start only shows the window of the first.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_main(app)
        }))
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::get_view,
            commands::suggest_port,
            commands::add_organization,
            commands::rename_organization,
            commands::remove_organization,
            commands::add_connection,
            commands::update_connection,
            commands::remove_connection,
            commands::set_connection_on,
            commands::add_service,
            commands::update_service,
            commands::remove_service,
            commands::open_service,
            commands::copy_service,
            commands::set_automatic_proxy,
            commands::sign_in,
            commands::cancel_sign_in,
            commands::sign_out,
            commands::import_profile,
            commands::get_settings,
            commands::set_open_at_login,
            commands::show_logs,
            commands::show_main_window,
            commands::fit_menu,
            commands::reduce_transparency,
            commands::quit,
        ])
        .setup(|app| {
            setup(app.handle())?;
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // Closing the window keeps the app and its Connections running.
            WindowEvent::CloseRequested { api, .. } if window.label() == MAIN => {
                api.prevent_close();
                let _ = window.hide();
            }
            WindowEvent::Focused(false) if window.label() == menu_bar::LABEL => {
                menu_bar::hidden_by_blur();
                let _ = window.hide();
            }
            WindowEvent::Focused(true) => {
                // Reduce Transparency is changed in System Settings, so the app has just come
                // back to the front when it matters.
                let _ = window.emit("reduce-transparency", reduce_transparency());
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("error while building the app");

    let stopped = AtomicBool::new(false);
    app.run(move |app, event| match event {
        RunEvent::Reopen { .. } => show_main(app),
        // Quit and Disconnect All asks to exit; Cmd-Q and a quit from the Dock end the
        // event loop directly. Either way every Connection stops and the earlier Automatic
        // Proxy comes back before the app goes.
        RunEvent::ExitRequested { .. } | RunEvent::Exit => {
            if !stopped.swap(true, Ordering::SeqCst)
                && let Some(controller) = app.try_state::<Controller>()
            {
                log::info!("quitting: stopping every connection");
                controller.quit();
            }
        }
        _ => {}
    });
}

fn setup(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let paths = app.path();
    let log_dir = paths.app_log_dir()?;
    match log_file::FileLog::open(&log_dir) {
        Ok(log) => {
            let _ = log.install();
        }
        Err(error) => eprintln!("cannot open the log in {}: {error}", log_dir.display()),
    }
    log::info!("Multi ZT Client {} starting", app.package_info().version);

    let cloudflared = Cloudflared::pinned(paths.resource_dir()?.join("cloudflared"));
    let watchdog = match std::env::current_exe().and_then(Watchdog::start) {
        Ok(watchdog) => Some(Arc::new(watchdog)),
        Err(error) => {
            log::error!("cannot start the watchdog helper: {error}");
            None
        }
    };
    let opener_path =
        std::env::var_os("PATH").unwrap_or_else(|| OsString::from("/usr/bin:/bin:/usr/sbin:/sbin"));
    let mut config = Config::new(
        paths.app_data_dir()?,
        cloudflared,
        opener_path,
        Networksetup::system(),
    );
    config.watchdog = watchdog;

    let handle = app.clone();
    let notify = Arc::new(move |notice: Notice| match notice {
        Notice::Changed => {
            if let Some(controller) = handle.try_state::<Controller>() {
                let _ = handle.emit("view", controller.view());
            }
        }
        Notice::SessionEnded { organization } => {
            let shown = handle
                .notification()
                .builder()
                .title(format!("{organization}: session ended"))
                .body("Sign in again to turn its connections back on.")
                .show();
            if let Err(error) = shown {
                log::warn!("cannot show a notification: {error}");
            }
        }
    });
    let controller = Controller::start(config, notify)?;
    app.manage(controller);
    let _ = app.emit("view", app.state::<Controller>().view());

    menu_bar::create(app)?;
    Ok(())
}

pub fn show_main(app: &AppHandle) {
    if let Some(menu) = app.get_webview_window(menu_bar::LABEL) {
        let _ = menu.hide();
    }
    if let Some(window) = app.get_webview_window(MAIN) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// The Mac's Reduce Transparency setting. WebKit does not support the
/// `prefers-reduced-transparency` media query, so the window gets it from here.
pub fn reduce_transparency() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency()
}
