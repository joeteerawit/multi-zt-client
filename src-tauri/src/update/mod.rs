//! Updates: the app looks for a newer release, downloads it in the background, and installs it
//! only when the person chooses Restart to Update (ADR 0005).
//!
//! A worker thread checks shortly after start and then once a day, while the setting is on;
//! Check Now works even when it is off. A day is counted on the wall clock, which keeps running
//! while the Mac sleeps, and the worker looks at it every minute, so the first check after a
//! long sleep comes right after waking. A check that cannot reach the server is tried again
//! after an hour; any other failure waits for the next day. Nothing is retried in a loop, and
//! a result is only shown in Settings.
//!
//! Releases come from a [`Source`]: the updater plugin in the app (see [`plugin`]), a fake in
//! the tests. A downloaded package has passed the plugin's signature check; it is installed
//! once, on Restart to Update, and never a version that is not newer than the running one.

#[cfg(test)]
pub mod fake;
pub mod location;
pub mod plugin;
#[cfg(test)]
mod tests;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::app::storage::write_private;

/// Where releases come from.
pub trait Source: Send + Sync {
    /// The newest release if it is newer than the running app, `None` if the app is the newest.
    fn check(&self) -> Result<Option<Box<dyn Release>>, Failure>;
}

/// A newer release, found but not downloaded.
pub trait Release: Send {
    fn version(&self) -> String;
    /// Plain text, for the person to read before restarting.
    fn notes(&self) -> String;
    /// Downloads the package and checks its signature. Nothing is installed.
    fn download(self: Box<Self>) -> Result<Box<dyn Package>, Failure>;
}

/// A downloaded package whose signature matched.
pub trait Package: Send {
    /// Puts the new version in place of the app on disk. The running app goes on as it is.
    fn install(&self) -> Result<(), String>;
}

/// Why a check or a download did not work.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// In plain words, for Settings.
    pub message: String,
    /// The server could not be reached, or did not answer: worth another try in an hour.
    pub unreachable: bool,
}

/// Why this copy of the app does not update itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    pub reason: String,
    /// It runs where it cannot replace itself: the window asks the person to move it.
    pub misplaced: bool,
}

pub type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

#[derive(Clone)]
pub struct Config {
    /// Where releases come from, or why this copy does not update itself.
    pub source: Result<Arc<dyn Source>, Blocked>,
    pub timing: Timing,
    /// The wall clock. Tests move it forward to stand for a day or a long sleep.
    pub clock: Clock,
}

impl Config {
    pub fn new(source: Result<Arc<dyn Source>, Blocked>) -> Config {
        Config {
            source,
            timing: Timing::default(),
            clock: Arc::new(SystemTime::now),
        }
    }

    pub fn blocked(reason: &str) -> Config {
        Config::new(Err(Blocked {
            reason: reason.to_string(),
            misplaced: false,
        }))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// From the start to the first automatic check.
    pub first: Duration,
    /// Between automatic checks.
    pub every: Duration,
    /// After a check that could not reach the server.
    pub retry: Duration,
    /// How often the worker looks at the clock.
    pub poll: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            first: Duration::from_secs(30),
            every: Duration::from_secs(24 * 60 * 60),
            retry: Duration::from_secs(60 * 60),
            poll: Duration::from_secs(60),
        }
    }
}

/// What the window shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    /// The setting: check automatically.
    pub automatic: bool,
    pub activity: Activity,
    /// The downloaded update, while it waits for Restart to Update.
    pub ready: Option<Ready>,
    /// The last check, download or install.
    pub result: Option<Outcome>,
    /// Why this copy does not update itself. Check Now does nothing then.
    pub blocked: Option<String>,
    /// It runs where it cannot replace itself: the window asks the person to move it.
    pub misplaced: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Activity {
    Idle,
    Checking,
    Downloading,
    /// Downloaded and checked; installed on Restart to Update.
    Ready,
    Installing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ready {
    pub version: String,
    pub notes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    /// Seconds since 1970.
    pub at: u64,
    pub message: String,
    pub failed: bool,
}

/// The setting, kept between starts. A missing file means the default: on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Saved {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    automatic_check: Option<bool>,
}

pub const NEWEST: &str = "This is the newest version.";

pub struct Updates {
    shared: Arc<Shared>,
}

struct Shared {
    source: Result<Arc<dyn Source>, Blocked>,
    timing: Timing,
    clock: Clock,
    path: PathBuf,
    state: Mutex<State>,
    wake: Condvar,
    notify: Arc<dyn Fn() + Send + Sync>,
}

struct State {
    automatic: bool,
    activity: Activity,
    ready: Option<Ready>,
    package: Option<Box<dyn Package>>,
    result: Option<Outcome>,
    /// When the next automatic check is due.
    next: SystemTime,
    /// When the last check ran. A clock that went back before it counts as due.
    last: Option<SystemTime>,
    /// Check Now was chosen.
    manual: bool,
    stopping: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// The file with the setting, in the app's data directory.
pub fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join("updates.json")
}

impl Updates {
    /// Loads the setting and starts the worker, unless this copy does not update itself.
    /// `notify` is called when the status changed by itself.
    pub fn start(data_dir: &Path, config: Config, notify: Arc<dyn Fn() + Send + Sync>) -> Updates {
        let path = settings_path(data_dir);
        let automatic = load(&path).automatic_check.unwrap_or(true);
        if let Err(blocked) = &config.source {
            log::info!("updates: {}", blocked.reason);
        }
        let now = (config.clock)();
        let shared = Arc::new(Shared {
            source: config.source,
            timing: config.timing,
            clock: config.clock,
            path,
            state: Mutex::new(State {
                automatic,
                activity: Activity::Idle,
                ready: None,
                package: None,
                result: None,
                next: now + config.timing.first,
                last: None,
                manual: false,
                stopping: false,
            }),
            wake: Condvar::new(),
            notify,
        });
        if let Ok(source) = &shared.source {
            let source = source.clone();
            let worker = shared.clone();
            let spawned = thread::Builder::new()
                .name("updates".into())
                .spawn(move || run(&worker, source.as_ref()));
            if let Err(error) = spawned {
                log::error!("cannot start the update checks: {error}");
            }
        }
        Updates { shared }
    }

    pub fn status(&self) -> Status {
        let state = lock(&self.shared.state);
        let blocked = self.shared.source.as_ref().err();
        Status {
            automatic: state.automatic,
            activity: state.activity,
            ready: state.ready.clone(),
            result: state.result.clone(),
            blocked: blocked.map(|b| b.reason.clone()),
            misplaced: blocked.is_some_and(|b| b.misplaced),
        }
    }

    /// The Settings switch.
    pub fn set_automatic(&self, enabled: bool) -> io::Result<()> {
        let mut state = lock(&self.shared.state);
        save(
            &self.shared.path,
            &Saved {
                automatic_check: Some(enabled),
            },
        )?;
        log::info!(
            "automatic update check: {}",
            if enabled { "on" } else { "off" }
        );
        state.automatic = enabled;
        self.shared.wake.notify_all();
        Ok(())
    }

    /// Check Now: works whether the setting is on or off. Does nothing while a check runs or
    /// an update is ready.
    pub fn check_now(&self) -> Result<(), String> {
        if let Err(blocked) = &self.shared.source {
            return Err(blocked.reason.clone());
        }
        let mut state = lock(&self.shared.state);
        if state.activity == Activity::Idle {
            state.manual = true;
            self.shared.wake.notify_all();
        }
        Ok(())
    }

    /// Installs the downloaded update. On success the caller restarts the app; on failure the
    /// update stays ready, so the person can try again, and the message says why.
    pub fn install(&self) -> Result<(), String> {
        let (package, version) = {
            let mut state = lock(&self.shared.state);
            let (Activity::Ready, Some(ready)) = (state.activity, state.ready.clone()) else {
                return Err("No update is ready to install.".to_string());
            };
            let Some(package) = state.package.take() else {
                return Err("No update is ready to install.".to_string());
            };
            state.activity = Activity::Installing;
            (package, ready.version)
        };
        (self.shared.notify)();
        log::info!("installing version {version}");
        let installed = package.install();
        let mut state = lock(&self.shared.state);
        match installed {
            Ok(()) => {
                log::info!("version {version} is installed");
                Ok(())
            }
            Err(reason) => {
                log::error!("version {version} was not installed: {reason}");
                let message = format!(
                    "Version {version} could not be installed: {reason}. Multi ZT Client keeps \
                     running as it is."
                );
                state.activity = Activity::Ready;
                state.package = Some(package);
                state.result = Some(Outcome {
                    at: seconds((self.shared.clock)()),
                    message: message.clone(),
                    failed: true,
                });
                drop(state);
                (self.shared.notify)();
                Err(message)
            }
        }
    }
}

impl Drop for Updates {
    fn drop(&mut self) {
        lock(&self.shared.state).stopping = true;
        self.shared.wake.notify_all();
    }
}

fn load(path: &Path) -> Saved {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            log::warn!("updates.json does not parse, so the default applies: {error}");
            Saved::default()
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Saved::default(),
        Err(error) => {
            log::warn!("updates.json cannot be read, so the default applies: {error}");
            Saved::default()
        }
    }
}

fn save(path: &Path, saved: &Saved) -> io::Result<()> {
    let mut json = serde_json::to_vec_pretty(saved)?;
    json.push(b'\n');
    write_private(path, &json)
}

impl State {
    /// Whether a check should run now, and whether it was asked for.
    fn due(&self, now: SystemTime) -> Option<bool> {
        if self.activity != Activity::Idle {
            return None;
        }
        if self.manual {
            return Some(true);
        }
        let clock_went_back = self.last.is_some_and(|last| now < last);
        (self.automatic && (now >= self.next || clock_went_back)).then_some(false)
    }
}

fn run(shared: &Shared, source: &dyn Source) {
    loop {
        let manual = {
            let mut state = lock(&shared.state);
            loop {
                if state.stopping {
                    return;
                }
                if let Some(manual) = state.due((shared.clock)()) {
                    state.manual = false;
                    state.activity = Activity::Checking;
                    break manual;
                }
                state = shared
                    .wake
                    .wait_timeout(state, shared.timing.poll)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        };
        (shared.notify)();
        check(shared, source, manual);
        (shared.notify)();
    }
}

/// One check, and the download if it found a newer release.
fn check(shared: &Shared, source: &dyn Source, manual: bool) {
    log::info!(
        "checking for updates ({})",
        if manual { "Check Now" } else { "automatic" }
    );
    let outcome = match source.check() {
        Ok(None) => Ok(None),
        Ok(Some(release)) => {
            let ready = Ready {
                version: release.version(),
                notes: release.notes(),
            };
            log::info!("version {} found, downloading", ready.version);
            lock(&shared.state).activity = Activity::Downloading;
            (shared.notify)();
            release.download().map(|package| Some((ready, package)))
        }
        Err(failure) => Err(failure),
    };
    let now = (shared.clock)();
    let mut state = lock(&shared.state);
    state.last = Some(now);
    let (message, failed) = match outcome {
        Ok(None) => {
            log::info!("no newer version");
            state.next = now + shared.timing.every;
            state.activity = Activity::Idle;
            (NEWEST.to_string(), false)
        }
        Ok(Some((ready, package))) => {
            log::info!(
                "version {} is downloaded and its signature matches",
                ready.version
            );
            let message = format!(
                "Version {} is ready. It is installed when you choose Restart to Update.",
                ready.version
            );
            state.ready = Some(ready);
            state.package = Some(package);
            state.activity = Activity::Ready;
            (message, false)
        }
        Err(failure) => {
            log::warn!("update check failed: {}", failure.message);
            let wait = if failure.unreachable {
                shared.timing.retry
            } else {
                shared.timing.every
            };
            state.next = now + wait;
            state.activity = Activity::Idle;
            (failure.message, true)
        }
    };
    state.result = Some(Outcome {
        at: seconds(now),
        message,
        failed,
    });
}
