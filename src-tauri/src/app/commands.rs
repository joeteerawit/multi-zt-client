//! The commands the windows call. Every input is checked here or in the domain code, never
//! only in the window.

use std::fs;
use std::io::{Read, Write};
use std::path::Path;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;

use super::controller::{Controller, Refusal, View};
use crate::connection::ConnectionDraft;
use crate::connection::cloudflared;
use crate::organization::OrganizationDraft;
use crate::problem::{Field, Problem};
use crate::profile::Profile;
use crate::service::Service;

type Answer<T> = Result<T, Refusal>;

fn refuse(message: impl std::fmt::Display) -> Refusal {
    Refusal {
        message: Some(message.to_string()),
        problems: Vec::new(),
    }
}

/// Runs blocking controller work off the main thread.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Answer<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(refuse)
}

#[tauri::command]
pub fn get_view(controller: State<'_, Controller>) -> View {
    controller.view()
}

#[tauri::command]
pub fn suggest_port(controller: State<'_, Controller>) -> u16 {
    controller.suggest_port()
}

#[tauri::command]
pub async fn add_organization(
    controller: State<'_, Controller>,
    organization: OrganizationDraft,
) -> Answer<String> {
    let controller = controller.inner().clone();
    blocking(move || controller.add_organization(organization)).await?
}

#[tauri::command]
pub async fn rename_organization(
    controller: State<'_, Controller>,
    organization_id: String,
    name: String,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.rename_organization(&organization_id, &name)).await?
}

#[tauri::command]
pub async fn replace_organization(
    controller: State<'_, Controller>,
    organization_id: String,
    organization: OrganizationDraft,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.replace_organization(&organization_id, organization)).await?
}

#[tauri::command]
pub async fn remove_organization(
    controller: State<'_, Controller>,
    organization_id: String,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.remove_organization(&organization_id)).await?
}

#[tauri::command]
pub async fn add_connection(
    controller: State<'_, Controller>,
    organization_id: String,
    connection: ConnectionDraft,
) -> Answer<String> {
    let controller = controller.inner().clone();
    blocking(move || controller.add_connection(&organization_id, connection)).await?
}

#[tauri::command]
pub async fn update_connection(
    controller: State<'_, Controller>,
    organization_id: String,
    connection_id: String,
    connection: ConnectionDraft,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.update_connection(&organization_id, &connection_id, connection))
        .await?
}

#[tauri::command]
pub async fn remove_connection(
    controller: State<'_, Controller>,
    organization_id: String,
    connection_id: String,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.remove_connection(&organization_id, &connection_id)).await?
}

#[tauri::command]
pub async fn set_connection_on(
    controller: State<'_, Controller>,
    connection_id: String,
    on: bool,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.set_connection_on(&connection_id, on)).await?
}

#[tauri::command]
pub async fn add_service(
    controller: State<'_, Controller>,
    connection_id: String,
    service: Service,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.add_service(&connection_id, service)).await?
}

/// `index` and `name` name the Service as the window saw it.
#[tauri::command]
pub async fn update_service(
    controller: State<'_, Controller>,
    connection_id: String,
    index: usize,
    name: String,
    service: Service,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.update_service(&connection_id, index, &name, service)).await?
}

#[tauri::command]
pub async fn remove_service(
    controller: State<'_, Controller>,
    connection_id: String,
    index: usize,
    name: String,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.remove_service(&connection_id, index, &name)).await?
}

/// Opens a saved web app. The window names the Service; the URL comes from the saved file.
#[tauri::command]
pub async fn open_service(
    controller: State<'_, Controller>,
    connection_id: String,
    index: usize,
    name: String,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.open_service(&connection_id, index, &name)).await?
}

/// Puts a Service's address, or its kubectl command, on the clipboard with `pbcopy`, which
/// needs no permission.
#[tauri::command]
pub async fn copy_service(
    controller: State<'_, Controller>,
    connection_id: String,
    index: usize,
    name: String,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || {
        let text = controller.copy_text(&connection_id, index, &name)?;
        copy_to_clipboard(&text).map_err(|error| refuse(format!("Could not copy: {error}.")))
    })
    .await?
}

fn copy_to_clipboard(text: &str) -> std::io::Result<()> {
    let mut child = std::process::Command::new("/usr/bin/pbcopy")
        .env_clear()
        // pbcopy reads its input in the locale's encoding.
        .env("LANG", "en_US.UTF-8")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let written = child
        .stdin
        .take()
        .ok_or(std::io::ErrorKind::BrokenPipe)?
        .write_all(text.as_bytes());
    let status = child.wait()?;
    written?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!(
            "pbcopy exited with {status}"
        )))
    }
}

/// The first-time question's answer, or the Settings switch.
#[tauri::command]
pub async fn set_automatic_proxy(controller: State<'_, Controller>, enabled: bool) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.set_automatic_proxy(enabled)).await?
}

#[tauri::command]
pub async fn sign_in(
    controller: State<'_, Controller>,
    organization_id: String,
    connection_id: Option<String>,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.sign_in(&organization_id, connection_id.as_deref())).await?
}

#[tauri::command]
pub async fn cancel_sign_in(
    controller: State<'_, Controller>,
    organization_id: String,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.cancel_sign_in(&organization_id)).await
}

#[tauri::command]
pub async fn sign_out(controller: State<'_, Controller>, organization_id: String) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.sign_out(&organization_id)).await?
}

/// An imported Profile, for the Add sheet, with what is wrong with it.
#[derive(Serialize)]
pub struct Imported {
    organization: Option<OrganizationDraft>,
    /// The id of the Organization with the same name, which the Profile would replace.
    replaces: Option<String>,
    problems: Vec<Problem>,
}

/// Profiles are small; a bigger file is not one.
const MAX_PROFILE_BYTES: u64 = 256 * 1024;

/// Asks for a Profile file, reads it and checks it like typed input. The window never sees
/// the file system: the dialog runs here.
#[tauri::command]
pub async fn import_profile<R: Runtime>(
    app: AppHandle<R>,
    controller: State<'_, Controller>,
) -> Answer<Option<Imported>> {
    let controller = controller.inner().clone();
    blocking(move || {
        let picked = app
            .dialog()
            .file()
            .set_title("Import Profile")
            .add_filter("Profile", &["json"])
            .blocking_pick_file()?;
        Some(match picked.into_path() {
            Ok(path) => read_profile(&path, &controller),
            Err(error) => not_a_profile(format!("The file cannot be opened: {error}.")),
        })
    })
    .await
}

fn not_a_profile(message: String) -> Imported {
    Imported {
        organization: None,
        replaces: None,
        problems: vec![Problem::new(Field::Profile, message)],
    }
}

/// The picked file as a Profile, checked like typed input, or why it is not one.
fn read_profile(path: &Path, controller: &Controller) -> Imported {
    let mut text = String::new();
    let read = fs::File::open(path)
        .and_then(|file| file.take(MAX_PROFILE_BYTES + 1).read_to_string(&mut text));
    if let Err(error) = read {
        return not_a_profile(format!("The file cannot be read: {error}."));
    }
    if text.len() as u64 > MAX_PROFILE_BYTES {
        return not_a_profile("The file is too big to be a profile.".into());
    }
    match Profile::from_json(&text) {
        Ok(profile) => {
            let (replaces, problems) = controller.check_profile(&profile.organization);
            Imported {
                organization: Some(profile.organization),
                replaces,
                problems,
            }
        }
        Err(error) => not_a_profile(format!("This file is not a profile: {error}.")),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    open_at_login: bool,
    app_version: String,
    cloudflared_version: &'static str,
}

#[tauri::command]
pub fn get_settings<R: Runtime>(app: AppHandle<R>) -> Settings {
    Settings {
        open_at_login: app.autolaunch().is_enabled().unwrap_or(false),
        app_version: app.package_info().version.to_string(),
        cloudflared_version: cloudflared::VERSION,
    }
}

#[tauri::command]
pub fn set_open_at_login<R: Runtime>(app: AppHandle<R>, enabled: bool) -> Answer<()> {
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    log::info!("open at login: {enabled}");
    result.map_err(|error| refuse(format!("Could not change Open at Login: {error}.")))
}

/// Opens the log folder in the Finder.
#[tauri::command]
pub fn show_logs<R: Runtime>(app: AppHandle<R>) -> Answer<()> {
    let dir = app.path().app_log_dir().map_err(refuse)?;
    std::process::Command::new("open")
        .arg(dir)
        .status()
        .map_err(refuse)
        .and_then(|status| {
            if status.success() {
                Ok(())
            } else {
                Err(refuse("The log folder did not open."))
            }
        })
}

/// The Settings switch for the automatic update check.
#[tauri::command]
pub async fn set_automatic_update_check(
    controller: State<'_, Controller>,
    enabled: bool,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.set_automatic_update_check(enabled)).await?
}

/// Check Now. The result shows in the View.
#[tauri::command]
pub fn check_for_updates(controller: State<'_, Controller>) -> Answer<()> {
    controller.check_for_updates()
}

/// Restart to Update: installs the downloaded update; only if that worked, stops every
/// Connection, puts the earlier Automatic Proxy back and starts the new version. If the
/// install fails, the app keeps running as it was and the refusal says why.
#[tauri::command]
pub async fn restart_to_update<R: Runtime>(
    app: AppHandle<R>,
    controller: State<'_, Controller>,
) -> Answer<()> {
    let controller = controller.inner().clone();
    blocking(move || controller.install_update_and_quit()).await??;
    super::relaunch(&app);
    Ok(())
}

/// Restart to Update in the menu bar popover: the window shows the new version's notes first.
#[tauri::command]
pub fn review_update<R: Runtime>(app: AppHandle<R>) {
    super::show_main(&app);
    let _ = app.emit_to(super::MAIN, "review-update", ());
}

#[tauri::command]
pub fn show_main_window<R: Runtime>(app: AppHandle<R>) {
    super::show_main(&app);
}

/// Sizes the menu bar popover to its content, from the popover itself.
#[tauri::command]
pub fn fit_menu<R: Runtime>(app: AppHandle<R>, height: f64) {
    if let Some(menu) = app.get_webview_window(super::menu_bar::LABEL)
        && (40.0..=900.0).contains(&height)
    {
        let _ = menu.set_size(tauri::LogicalSize::new(
            super::menu_bar::WIDTH,
            height.ceil(),
        ));
    }
}

#[tauri::command]
pub fn reduce_transparency() -> bool {
    super::reduce_transparency()
}

/// Quit and Disconnect All: the exit handler stops every Connection first.
#[tauri::command]
pub fn quit<R: Runtime>(app: AppHandle<R>) {
    app.exit(0);
}

#[cfg(test)]
mod tests;
