//! Releases through Tauri's updater plugin: the `latest.json` of the newest GitHub release, set
//! in `tauri.conf.json` with the public key that every package must be signed with.
//!
//! The plugin checks the signature of the downloaded bytes and, because `requireSignedVersion`
//! is on, that it was signed for the announced version; it installs nothing else. The requests
//! go straight to the internet: the plugin is built without the system proxy and told to use no
//! proxy at all, so neither the Automatic Proxy nor a proxy variable sends them through a
//! Connection. Check and download have time limits, and the download a size limit.
//!
//! A release build always uses the endpoint in `tauri.conf.json`. A debug build checks only
//! where `MZTC_UPDATE_ENDPOINT` points, so it never contacts GitHub by itself, and tests can
//! use a local server.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Runtime};
use tauri_plugin_updater::{Error, Update, Updater, UpdaterExt};
use url::Url;

use super::{Blocked, Failure, Package, Release, Source, location};

/// Debug builds only: the endpoint to check instead of GitHub.
pub const ENDPOINT_VARIABLE: &str = "MZTC_UPDATE_ENDPOINT";

/// Notes longer than this are cut; the release page has the rest.
const MAX_NOTES: usize = 4000;

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub check_time: Duration,
    pub download_time: Duration,
    pub package_bytes: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            check_time: Duration::from_secs(30),
            download_time: Duration::from_secs(10 * 60),
            // The app with cloudflared is about 25 MB packed.
            package_bytes: 200 * 1024 * 1024,
        }
    }
}

/// The source for the running app, or why it does not update itself.
pub fn source<R: Runtime>(app: &AppHandle<R>) -> Result<Arc<dyn Source>, Blocked> {
    let endpoint = endpoint()?;
    let executable = tauri::utils::platform::current_exe().map_err(|error| Blocked {
        reason: format!(
            "The app cannot tell where it runs ({error}), so it does not update itself."
        ),
        misplaced: false,
    })?;
    location::check(&executable)?;
    PluginSource::new(app, endpoint, executable, Limits::default())
        .map(|source| Arc::new(source) as Arc<dyn Source>)
}

#[cfg(debug_assertions)]
fn endpoint() -> Result<Option<Url>, Blocked> {
    debug_endpoint(std::env::var_os(ENDPOINT_VARIABLE).as_deref()).map(Some)
}

#[cfg(not(debug_assertions))]
fn endpoint() -> Result<Option<Url>, Blocked> {
    Ok(None)
}

#[cfg(any(debug_assertions, test))]
fn debug_endpoint(value: Option<&std::ffi::OsStr>) -> Result<Url, Blocked> {
    let blocked = |reason: String| Blocked {
        reason,
        misplaced: false,
    };
    let Some(value) = value else {
        return Err(blocked(format!(
            "This development build checks for updates only where {ENDPOINT_VARIABLE} points."
        )));
    };
    value
        .to_str()
        .and_then(|value| Url::parse(value).ok())
        .ok_or_else(|| blocked(format!("{ENDPOINT_VARIABLE} is not a URL.")))
}

pub struct PluginSource {
    updater: Updater,
    limits: Limits,
}

impl PluginSource {
    /// `endpoint` replaces the one in `tauri.conf.json`; `executable` is the binary inside the
    /// bundle the update replaces.
    pub fn new<R: Runtime>(
        app: &AppHandle<R>,
        endpoint: Option<Url>,
        executable: PathBuf,
        limits: Limits,
    ) -> Result<PluginSource, Blocked> {
        let blocked = |error: Error| Blocked {
            reason: format!("Updates cannot be checked: {error}."),
            misplaced: false,
        };
        let mut builder = app
            .updater_builder()
            .executable_path(executable)
            .timeout(limits.check_time)
            .no_proxy()
            // Never a downgrade, and not the same version again.
            .version_comparator(|current, release| release.version > current);
        if let Some(endpoint) = endpoint {
            builder = builder.endpoints(vec![endpoint]).map_err(blocked)?;
        }
        Ok(PluginSource {
            updater: builder.build().map_err(blocked)?,
            limits,
        })
    }
}

impl Source for PluginSource {
    fn check(&self) -> Result<Option<Box<dyn Release>>, Failure> {
        match tauri::async_runtime::block_on(self.updater.check()) {
            Ok(Some(update)) => Ok(Some(Box::new(Found {
                update,
                limits: self.limits,
            }))),
            Ok(None) => Ok(None),
            Err(error) => {
                log::warn!("update check: {error}");
                Err(check_failure(&error))
            }
        }
    }
}

struct Found {
    update: Update,
    limits: Limits,
}

impl Release for Found {
    fn version(&self) -> String {
        self.update.version.clone()
    }

    fn notes(&self) -> String {
        let notes = self.update.body.as_deref().unwrap_or_default().trim();
        match notes.char_indices().nth(MAX_NOTES) {
            Some((end, _)) => format!("{}…", &notes[..end]),
            None => notes.to_string(),
        }
    }

    fn download(self: Box<Self>) -> Result<Box<dyn Package>, Failure> {
        let Found { update, limits } = *self;
        let version = update.version.clone();
        let downloaded = tauri::async_runtime::block_on(fetch(&update.download_url, limits))
            .and_then(|bytes| match bytes {
                Some(bytes) => update.verify(&bytes).map(|()| Some(bytes)),
                None => Ok(None),
            });
        match downloaded {
            Ok(Some(bytes)) => Ok(Box::new(Downloaded { update, bytes })),
            Ok(None) => Err(other(format!(
                "Version {version} was not downloaded: it is larger than {} MB.",
                limits.package_bytes / (1024 * 1024)
            ))),
            Err(error) => {
                log::warn!("update download: {error}");
                Err(download_failure(&version, &error))
            }
        }
    }
}

/// The package, not yet verified, or `None` once it passes the limit. The plugin's own
/// download cannot be stopped while data keeps coming, so it would take any amount.
/// The plugin's check, which always comes first, also sets up TLS for this client.
async fn fetch(url: &Url, limits: Limits) -> Result<Option<Vec<u8>>, Error> {
    let mut response = reqwest::Client::builder()
        .user_agent(concat!("multi-zt-client/", env!("CARGO_PKG_VERSION")))
        .timeout(limits.download_time)
        .no_proxy()
        .build()?
        .get(url.clone())
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(Error::Network(format!("status {}", response.status())));
    }
    if response.content_length() > Some(limits.package_bytes) {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if (bytes.len() + chunk.len()) as u64 > limits.package_bytes {
            return Ok(None);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(Some(bytes))
}

struct Downloaded {
    update: Update,
    bytes: Vec<u8>,
}

impl Package for Downloaded {
    fn install(&self) -> Result<(), String> {
        // `install` checks the signature again before it changes anything.
        self.update
            .install(&self.bytes)
            .map_err(|error| error.to_string())
    }
}

fn offline(message: &str) -> Failure {
    Failure {
        message: message.to_string(),
        unreachable: true,
    }
}

fn other(message: String) -> Failure {
    Failure {
        message,
        unreachable: false,
    }
}

fn check_failure(error: &Error) -> Failure {
    match error {
        Error::Reqwest(error) if error.is_timeout() => {
            offline("Could not check for updates: GitHub did not answer in time.")
        }
        Error::Reqwest(error) if error.is_decode() => damaged(),
        Error::Reqwest(_) => {
            offline("Could not check for updates: GitHub could not be reached. Is the Mac online?")
        }
        // Any status but success: 404 before the first release, or a problem at GitHub.
        Error::ReleaseNotFound => offline("No published release was found."),
        Error::Serialization(_) | Error::Semver(_) | Error::UrlParse(_) => damaged(),
        Error::TargetNotFound(_) | Error::TargetsNotFound(_) => {
            other("The newest release has no download for this Mac.".to_string())
        }
        error => other(format!("Could not check for updates: {error}.")),
    }
}

fn damaged() -> Failure {
    other("Could not check for updates: the release information is damaged.".to_string())
}

fn download_failure(version: &str, error: &Error) -> Failure {
    match error {
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::SignedVersionMismatch { .. }
        | Error::MissingSignedVersion => other(format!(
            "Version {version} was not installed: its signature does not match, so it may not \
             come from this project."
        )),
        Error::Reqwest(error) if error.is_timeout() => Failure {
            message: format!("Version {version} could not be downloaded in time."),
            unreachable: true,
        },
        Error::Reqwest(_) => Failure {
            message: format!(
                "Version {version} could not be downloaded: GitHub could not be reached."
            ),
            unreachable: true,
        },
        // A status other than success.
        Error::Network(status) => Failure {
            message: format!("Version {version} could not be downloaded ({status})."),
            unreachable: true,
        },
        error => other(format!(
            "Version {version} could not be downloaded: {error}."
        )),
    }
}

#[cfg(test)]
mod tests;
