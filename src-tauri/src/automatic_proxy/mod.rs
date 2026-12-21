//! Automatic Proxy: the macOS setting that points browsers at a proxy auto-config (PAC) file.
//! While at least one Connection is on, and the person said yes, the app sets it on every
//! enabled network service to its own PAC file, which it serves itself (ADR 0003).
//!
//! The controller says what is wanted (`want`); a worker thread makes the Mac match, because
//! `networksetup` is slow and may wait for a password. It changes nothing until the person
//! answered, and after a failure it does not try again until the person does something: turns
//! a Connection on or changes the Settings switch. At start it first repairs what a crash left
//! behind (see `previous`).

#[cfg(test)]
pub mod fake_networksetup;
pub mod networksetup;
pub mod pac;
pub mod previous;
pub mod server;
#[cfg(test)]
mod tests;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;

use serde::{Deserialize, Serialize};

use crate::app::storage::write_private;
use networksetup::Networksetup;
use previous::{Backup, NotSet};
use server::Server;

/// The person's answer and the PAC server's port, kept between starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Settings {
    /// `None` until the person answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
}

/// What the window shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// The person's answer, `None` until they gave one.
    pub setting: Option<bool>,
    /// The Mac points at the app's PAC file now.
    pub active: bool,
    /// Why it is not set, or what was not restored.
    pub problem: Option<String>,
}

pub struct AutomaticProxy {
    shared: Arc<Shared>,
}

struct Shared {
    networksetup: Networksetup,
    backup: Backup,
    settings_path: PathBuf,
    server: Server,
    state: Mutex<State>,
    wake: Condvar,
    /// Held while `networksetup` runs, so quitting waits for a change in progress.
    working: Mutex<()>,
    notify: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Default)]
struct State {
    settings: Settings,
    any_on: bool,
    pac: String,
    /// The URL the Mac has now, if the app set it.
    applied: Option<String>,
    problem: Option<String>,
    /// The last try failed; the next one waits for the person.
    gave_up: bool,
    stopping: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The file with the earlier settings, in the app's data directory.
pub fn backup_path(data_dir: &Path) -> PathBuf {
    data_dir.join("previous-proxy.json")
}

impl AutomaticProxy {
    /// Starts the PAC server and the worker. `notify` is called when the status changed.
    pub fn start(
        data_dir: &Path,
        networksetup: Networksetup,
        pac: String,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<AutomaticProxy> {
        let settings_path = data_dir.join("automatic-proxy.json");
        let mut settings = match fs::read(&settings_path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                log::warn!("automatic-proxy.json does not parse, so the app asks again: {error}");
                Settings::default()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Settings::default(),
            Err(error) => return Err(error),
        };
        let server = Server::start(settings.port, pac.clone())?;
        if settings.port != Some(server.port()) {
            settings.port = Some(server.port());
            save(&settings_path, &settings)?;
        }
        log::info!("proxy auto-config file at {}", server.base_url());
        let shared = Arc::new(Shared {
            networksetup,
            backup: Backup::new(backup_path(data_dir)),
            settings_path,
            server,
            state: Mutex::new(State {
                settings,
                pac,
                ..State::default()
            }),
            wake: Condvar::new(),
            working: Mutex::new(()),
            notify,
        });
        let worker = shared.clone();
        thread::Builder::new()
            .name("automatic-proxy".into())
            .spawn(move || run(&worker))?;
        Ok(AutomaticProxy { shared })
    }

    pub fn status(&self) -> Status {
        let state = lock(&self.shared.state);
        Status {
            setting: state.settings.enabled,
            active: state.applied.is_some(),
            problem: state.problem.clone(),
        }
    }

    pub fn backup(&self) -> &Backup {
        &self.shared.backup
    }

    pub fn base_url(&self) -> String {
        self.shared.server.base_url()
    }

    /// The person's answer, from the first-time question or the Settings switch.
    pub fn set_setting(&self, enabled: bool) -> io::Result<()> {
        let mut state = lock(&self.shared.state);
        let settings = Settings {
            enabled: Some(enabled),
            ..state.settings
        };
        save(&self.shared.settings_path, &settings)?;
        log::info!("automatic proxy: {}", if enabled { "on" } else { "off" });
        state.settings = settings;
        state.gave_up = false;
        state.problem = None;
        self.shared.wake.notify_all();
        Ok(())
    }

    /// What the Connections need: whether one is on, and the PAC file for the saved
    /// Organizations. A Connection turning on is a new try after a failure.
    pub fn want(&self, any_on: bool, pac: String) {
        let mut state = lock(&self.shared.state);
        if state.pac != pac {
            self.shared.server.set(pac.clone());
            state.pac = pac;
        }
        if any_on && !state.any_on {
            state.gave_up = false;
        }
        state.any_on = any_on;
        self.shared.wake.notify_all();
    }

    /// Quitting: waits for a change in progress, puts the earlier setting back, and stops the
    /// PAC server, so a new start (after Restart to Update) gets the same port.
    pub fn shut_down(&self) {
        lock(&self.shared.state).stopping = true;
        self.shared.wake.notify_all();
        let _working = lock(&self.shared.working);
        if let Err(message) = previous::restore(&self.shared.networksetup, &self.shared.backup) {
            log::warn!("{message}");
        }
        lock(&self.shared.state).applied = None;
        self.shared.server.stop();
    }
}

impl Drop for AutomaticProxy {
    fn drop(&mut self) {
        lock(&self.shared.state).stopping = true;
        self.shared.wake.notify_all();
    }
}

fn save(path: &Path, settings: &Settings) -> io::Result<()> {
    let mut json = serde_json::to_vec_pretty(settings)?;
    json.push(b'\n');
    write_private(path, &json)
}

impl State {
    /// The URL the Mac should have, or `None` for its own setting.
    fn target(&self, server: &Server) -> Option<String> {
        (self.any_on && self.settings.enabled == Some(true))
            .then(|| server.versioned_url(&self.pac))
    }

    /// The next change to make, if there is one.
    fn next(&self, server: &Server) -> Option<Option<String>> {
        let target = self.target(server);
        if target == self.applied || (self.applied.is_none() && self.gave_up) {
            None
        } else {
            Some(target)
        }
    }
}

fn run(shared: &Shared) {
    let repaired = {
        let _working = lock(&shared.working);
        previous::restore(&shared.networksetup, &shared.backup)
    };
    if let Err(message) = repaired {
        lock(&shared.state).problem = Some(message);
        (shared.notify)();
    }
    loop {
        let target = {
            let mut state = lock(&shared.state);
            loop {
                if state.stopping {
                    return;
                }
                if let Some(target) = state.next(&shared.server) {
                    break target;
                }
                state = shared
                    .wake
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        if change(shared, target) {
            (shared.notify)();
        } else {
            return;
        }
    }
}

/// Makes one change, holding `working` so quitting waits for it. Returns false if the app is
/// quitting.
fn change(shared: &Shared, target: Option<String>) -> bool {
    let _working = lock(&shared.working);
    let applied = {
        let state = lock(&shared.state);
        if state.stopping {
            return false;
        }
        state.applied.clone()
    };
    let ns = &shared.networksetup;
    let backup = &shared.backup;
    match (target, applied) {
        (None, Some(_)) => {
            let result = previous::restore(ns, backup);
            let mut state = lock(&shared.state);
            state.applied = None;
            state.problem = result.err();
        }
        (Some(url), None) => {
            let result = previous::apply(ns, backup, &shared.server.base_url(), &url);
            let mut state = lock(&shared.state);
            match result {
                Ok(_) => {
                    state.applied = Some(url);
                    state.problem = None;
                }
                Err(NotSet::OtherProxy(message) | NotSet::Failed(message)) => {
                    log::warn!("automatic proxy not set: {message}");
                    state.gave_up = true;
                    state.problem = Some(message);
                }
            }
        }
        (Some(url), Some(_)) => {
            let result = previous::update(ns, backup, &url);
            let mut state = lock(&shared.state);
            match result {
                // The person set every service to something else: theirs now.
                Ok(0) => {
                    state.applied = None;
                    state.gave_up = true;
                }
                Ok(_) => state.applied = Some(url),
                Err(error) => {
                    // Not tried again: the old URL still gets the current file.
                    log::warn!("the new proxy auto-config URL was not set: {error}");
                    state.applied = Some(url);
                }
            }
        }
        (None, None) => {}
    }
    true
}
