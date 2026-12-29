//! The app shell: the Tauri setup, windows, menu bar, storage and log.

pub mod commands;
pub mod controller;
pub mod log_file;
pub mod menu_bar;
pub mod programs;
pub mod storage;

use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{AppHandle, Builder, Emitter, Manager, RunEvent, Runtime, Window, WindowEvent};
use tauri_plugin_notification::NotificationExt;

use crate::connection::watchdog::Watchdog;
use crate::update;
use controller::{Config, Controller, Notice};

pub const MAIN: &str = "main";

#[cfg(all(feature = "e2e", not(debug_assertions)))]
compile_error!("the e2e feature is for debug builds only: it adds a WebDriver server");

pub fn run() {
    let builder = tauri::Builder::default()
        // First, so a second start only shows the window of the first.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_main(app)
        }));
    // The whole-app tests (`make e2e`) drive the windows through an embedded WebDriver server.
    // It is compiled in only with the `e2e` feature, and listens only while
    // TAURI_WEBDRIVER_PORT is set.
    // The app under test does not take the focus from the app in front when it starts.
    #[cfg(feature = "e2e")]
    let builder = builder
        .plugin(tauri_plugin_wdio_webdriver::init())
        .activate_ignoring_other_apps(false);
    let app = with_app(builder)
        .setup(|app| {
            setup(app.handle())?;
            Ok(())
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

/// The plugins, the commands and what the windows do, after the single-instance lock. The
/// tests build the same app on Tauri's mock runtime.
fn with_app<R: Runtime>(builder: Builder<R>) -> Builder<R> {
    builder
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        // No window may call it: only the app's own commands use it.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            commands::get_view,
            commands::suggest_port,
            commands::add_organization,
            commands::rename_organization,
            commands::replace_organization,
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
            commands::set_automatic_update_check,
            commands::check_for_updates,
            commands::restart_to_update,
            commands::review_update,
            commands::show_main_window,
            commands::fit_menu,
            commands::reduce_transparency,
            commands::quit,
        ])
        .on_window_event(|window: &Window<R>, event| match event {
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

    let cloudflared = programs::cloudflared(paths.resource_dir()?.join("cloudflared"));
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
        programs::networksetup(),
    );
    config.watchdog = watchdog;
    config.updates = update::Config::new(update::plugin::source(app));
    start_controller(app, config)?;

    menu_bar::create(app)?;
    Ok(())
}

/// Starts the controller for the commands, tells the windows each time the [`View`] changes
/// and shows a notification when a Session ends. The tests start it on the mock runtime.
///
/// [`View`]: controller::View
fn start_controller<R: Runtime>(app: &AppHandle<R>, config: Config) -> std::io::Result<()> {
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
    Ok(())
}

/// The end of Restart to Update, once the new version is in place and every Connection has
/// stopped: starts the new version and ends this one. The single-instance lock goes first, so
/// the new process does not take this one for the running app and quit. It is started
/// directly, not through LaunchServices, so it keeps this process's environment.
pub fn relaunch<R: Runtime>(app: &AppHandle<R>) {
    tauri_plugin_single_instance::destroy(app);
    let started = tauri::utils::platform::current_exe().and_then(|binary| {
        log::info!("starting the new version: {}", binary.display());
        Command::new(binary)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
    });
    if let Err(error) = started {
        log::error!("cannot start the new version, so it starts when the app is opened: {error}");
    }
    app.exit(0);
}

pub fn show_main<R: Runtime>(app: &AppHandle<R>) {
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
