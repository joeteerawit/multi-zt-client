use std::fs;

/// Commands the windows may call. Listing them makes each one a permission, so
/// `capabilities/` grants every window only what it uses.
const COMMANDS: &[&str] = &[
    "get_view",
    "suggest_port",
    "add_organization",
    "rename_organization",
    "replace_organization",
    "remove_organization",
    "add_connection",
    "update_connection",
    "remove_connection",
    "set_connection_on",
    "add_service",
    "update_service",
    "remove_service",
    "open_service",
    "copy_service",
    "set_automatic_proxy",
    "sign_in",
    "cancel_sign_in",
    "sign_out",
    "import_profile",
    "get_settings",
    "set_open_at_login",
    "show_logs",
    "set_automatic_update_check",
    "check_for_updates",
    "restart_to_update",
    "review_update",
    "show_main_window",
    "fit_menu",
    "reduce_transparency",
    "quit",
];

fn main() {
    pin_cloudflared();
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("tauri build");
}

/// Hands the cloudflared pin from `cloudflared.env` to the code as compile-time variables.
fn pin_cloudflared() {
    println!("cargo:rerun-if-changed=cloudflared.env");
    let pin = fs::read_to_string("cloudflared.env").expect("read cloudflared.env");
    for key in [
        "CLOUDFLARED_VERSION",
        "CLOUDFLARED_ARCHIVE_SHA256",
        "CLOUDFLARED_SHA256",
    ] {
        let value = pin
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
            .unwrap_or_else(|| panic!("cloudflared.env has no {key}"));
        println!("cargo:rustc-env={key}={}", value.trim());
    }
}
