pub mod app;
pub mod automatic_proxy;
pub mod connection;
pub mod organization;
pub mod problem;
pub mod profile;
pub mod service;
pub mod update;

use connection::watchdog;

pub fn run() {
    app::run();
}

/// The helper that ends cloudflared processes the app leaves behind; see
/// `connection::watchdog`. Returns false if this start is not the helper.
pub fn run_watchdog() -> bool {
    if std::env::args().nth(1).as_deref() != Some(watchdog::ARG) {
        return false;
    }
    watchdog::serve(std::io::stdin().lock(), watchdog::GRACE);
    true
}
