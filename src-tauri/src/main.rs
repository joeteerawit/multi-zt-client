// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if multi_zt_client_lib::run_watchdog() {
        return;
    }
    multi_zt_client_lib::run()
}
