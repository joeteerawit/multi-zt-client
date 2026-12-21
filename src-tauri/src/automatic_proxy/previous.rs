//! Setting the Automatic Proxy and putting the earlier one back.
//!
//! Before the first change, the earlier setting of every enabled network service is written
//! to a file readable by the person only, atomically. It is deleted after a full restore. The
//! app restores from it when the last Connection turns off, when the person turns the Settings
//! switch off and on quit; the watchdog helper restores from it when the app is gone in any
//! other way, `kill -9` included; and the next start repairs anything left behind. A lock file
//! next to it makes sure two of them never work on it at the same time.
//!
//! The rules:
//!
//! - If any enabled service already has a proxy the app did not set (Automatic Proxy, proxy
//!   auto-discovery, or a manual web, secure web or SOCKS proxy), nothing is changed.
//! - A service is only restored while it still has the app's setting. If the person changed
//!   it meanwhile, their change wins.
//! - An earlier URL comes back exactly, on or off. A URL that was never set cannot become
//!   `(null)` again (`networksetup` refuses an empty URL), so the Automatic Proxy is turned off.
//! - A partial failure restores what it can and names the services it could not restore;
//!   they stay in the file for the next try.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::networksetup::{AutoProxy, Networksetup};
use crate::app::storage::write_private;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Saved {
    /// The app's URL without its version: a setting that starts with it is the app's.
    pub url: String,
    pub services: Vec<Previous>,
}

/// One network service's Automatic Proxy before the app set it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Previous {
    pub service: String,
    /// `None` if it was never set.
    pub url: Option<String>,
    pub enabled: bool,
}

/// The file with the earlier settings.
#[derive(Debug, Clone)]
pub struct Backup {
    path: PathBuf,
}

impl Backup {
    pub fn new(path: PathBuf) -> Backup {
        Backup { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Holds the lock file until the returned file is dropped.
    fn lock(&self) -> io::Result<File> {
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(self.path.with_extension("lock"))?;
        // SAFETY: flock only takes a lock on a descriptor this function owns.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(file)
    }

    pub fn read(&self) -> io::Result<Option<Saved>> {
        match fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn write(&self, saved: &Saved) -> io::Result<()> {
        let mut json = serde_json::to_vec_pretty(saved)?;
        json.push(b'\n');
        write_private(&self.path, &json)
    }

    fn delete(&self) -> io::Result<()> {
        match fs::remove_file(&self.path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// Whether `url` is one the app sets: `base`, with or without a version.
pub fn is_app_url(base: &str, url: Option<&str>) -> bool {
    url.is_some_and(|url| {
        url == base
            || url
                .strip_prefix(base)
                .is_some_and(|rest| rest.starts_with('?'))
    })
}

/// Whether a service has the app's setting: on, and pointing at the app.
fn is_ours(base: &str, now: &AutoProxy) -> bool {
    now.enabled && is_app_url(base, now.url.as_deref())
}

/// Why the app did not set the Automatic Proxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotSet {
    /// Another proxy is on. Nothing was changed.
    OtherProxy(String),
    /// `networksetup` failed. What was changed was put back as far as it could be.
    Failed(String),
}

/// Sets `url` (the app's `base` with a version) on every enabled network service, after
/// writing down what each one had. Returns how many services it set.
pub fn apply(ns: &Networksetup, backup: &Backup, base: &str, url: &str) -> Result<usize, NotSet> {
    // Something left from an earlier run comes back first, so it is never written over.
    restore(ns, backup).map_err(NotSet::Failed)?;
    let cannot_read =
        |error: String| NotSet::Failed(format!("The proxy settings cannot be read: {error}."));
    let services = ns.services().map_err(cannot_read)?;
    if services.is_empty() {
        return Err(NotSet::Failed(
            "The Mac has no enabled network service.".into(),
        ));
    }
    let mut earlier = Vec::new();
    let mut others = Vec::new();
    for service in &services {
        let now = ns.auto_proxy(service).map_err(cannot_read)?;
        let app = is_app_url(base, now.url.as_deref());
        if now.enabled && !app {
            others.push(format!("{service} (Automatic Proxy)"));
        }
        for other in ns.other_proxies(service).map_err(cannot_read)? {
            others.push(format!("{service} ({other})"));
        }
        earlier.push(Previous {
            service: service.clone(),
            // The app's own URL left behind counts as never set.
            url: if app { None } else { now.url },
            enabled: !app && now.enabled,
        });
    }
    if !others.is_empty() {
        return Err(NotSet::OtherProxy(format!(
            "This Mac already uses another proxy: {}. Multi ZT Client changed nothing, so \
             browsers do not use your connections. Turn that proxy off in System Settings to \
             let the app set the Automatic Proxy.",
            others.join(", ")
        )));
    }

    let _lock = backup
        .lock()
        .map_err(|error| NotSet::Failed(not_saved(error)))?;
    let saved = Saved {
        url: base.to_string(),
        services: earlier,
    };
    backup
        .write(&saved)
        .map_err(|error| NotSet::Failed(not_saved(error)))?;
    for service in &services {
        if let Err(error) = ns.set_url(service, url) {
            let mut message =
                format!("The Automatic Proxy of {service} could not be set: {error}.");
            if let Err(left) = restore_locked(ns, backup) {
                message = format!("{message} {left}");
            }
            return Err(NotSet::Failed(message));
        }
    }
    log::info!(
        "automatic proxy set on {} network service(s)",
        services.len()
    );
    Ok(services.len())
}

fn not_saved(error: io::Error) -> String {
    format!("The current proxy settings could not be saved, so nothing was changed: {error}.")
}

/// Points the services that still have the app's setting at a new `url`. A service the person
/// changed meanwhile is theirs again: it is dropped from the file and left alone. Returns how
/// many services still have the app's setting.
pub fn update(ns: &Networksetup, backup: &Backup, url: &str) -> Result<usize, String> {
    let _lock = backup.lock().map_err(|error| error.to_string())?;
    let Some(mut saved) = backup.read().map_err(|error| error.to_string())? else {
        return Ok(0);
    };
    let before = saved.services.len();
    let mut failed = None;
    saved
        .services
        .retain(|previous| match ns.auto_proxy(&previous.service) {
            Ok(now) if is_ours(&saved.url, &now) => {
                if let Err(error) = ns.set_url(&previous.service, url) {
                    failed.get_or_insert(error);
                }
                true
            }
            Ok(_) => {
                log::info!(
                    "{} has another Automatic Proxy now; leaving it as it is",
                    previous.service
                );
                false
            }
            Err(error) => {
                failed.get_or_insert(error);
                true
            }
        });
    if saved.services.is_empty() {
        backup.delete().map_err(|error| error.to_string())?;
    } else if saved.services.len() != before {
        backup.write(&saved).map_err(|error| error.to_string())?;
    }
    match failed {
        Some(error) => Err(error),
        None => Ok(saved.services.len()),
    }
}

/// Puts back what the file holds, if there is one, and deletes it after a full restore.
/// The error names the services that were not restored.
pub fn restore(ns: &Networksetup, backup: &Backup) -> Result<(), String> {
    let _lock = backup
        .lock()
        .map_err(|error| format!("The earlier proxy settings cannot be read: {error}."))?;
    restore_locked(ns, backup)
}

fn restore_locked(ns: &Networksetup, backup: &Backup) -> Result<(), String> {
    let saved = match backup.read() {
        Ok(Some(saved)) => saved,
        Ok(None) => return Ok(()),
        Err(error) => {
            return Err(format!(
                "The earlier proxy settings in {} cannot be read ({error}). Check the \
                 Automatic Proxy in System Settings > Network.",
                backup.path.display()
            ));
        }
    };
    let mut left = Vec::new();
    let mut reason = None;
    for previous in &saved.services {
        if let Err(error) = restore_one(ns, &saved.url, previous) {
            if still_listed(ns, &previous.service) {
                reason.get_or_insert(error);
                left.push(previous.clone());
            } else {
                log::info!("{} no longer exists; nothing to restore", previous.service);
            }
        }
    }
    if left.is_empty() {
        log::info!("automatic proxy restored");
        return backup.delete().map_err(|error| error.to_string());
    }
    let names: Vec<&str> = left.iter().map(|p| p.service.as_str()).collect();
    let message = format!(
        "The earlier Automatic Proxy of {} was not restored: {}. Check it in System Settings > \
         Network > Details > Proxies.",
        names.join(", "),
        reason.unwrap_or_default()
    );
    log::warn!("{message}");
    backup
        .write(&Saved {
            url: saved.url.clone(),
            services: left,
        })
        .map_err(|error| format!("{message} ({error})"))?;
    Err(message)
}

fn restore_one(ns: &Networksetup, base: &str, previous: &Previous) -> Result<(), String> {
    let now = ns.auto_proxy(&previous.service)?;
    if !is_ours(base, &now) {
        // The person changed it, or it was restored already.
        return Ok(());
    }
    match &previous.url {
        None => ns.turn_off(&previous.service),
        Some(url) => {
            ns.set_url(&previous.service, url)?;
            if previous.enabled {
                Ok(())
            } else {
                ns.turn_off(&previous.service)
            }
        }
    }
}

/// Whether the service still exists, enabled or not. Unknown counts as yes.
fn still_listed(ns: &Networksetup, service: &str) -> bool {
    ns.all_services()
        .map(|all| all.iter().any(|name| name == service))
        .unwrap_or(true)
}
