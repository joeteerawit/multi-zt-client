//! Ties Organizations, their Sessions and their Connections' runners together, and keeps the
//! saved file in step. The window and the menu bar ask it for a [`View`]; it tells them when
//! that changes. It knows nothing of Tauri, so tests drive it with the fake cloudflared.
//!
//! Session rules (ADR 0004):
//!
//! - At launch, Connections that were on come back if their Organization has a valid token;
//!   otherwise the Organization shows Sign In and nothing opens a browser.
//! - The browser opens only right after the person clicks Sign In: only a sign-in runner may
//!   open a link. Placeholder organization tokens are deleted before every sign-in.
//! - After a sign-in, the Connections that were on come back. With an organization token one
//!   sign-in covers them all; without one, a Connection that asks for a browser needs its own
//!   Sign In.
//! - The Session ends when no valid token is left, or when the organization token stops
//!   working. Then its Connections stop, and the person gets one notification.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

use super::storage::{Loaded, Storage};
use crate::automatic_proxy::networksetup::Networksetup;
use crate::automatic_proxy::{self, AutomaticProxy, pac};
use crate::connection::cloudflared::Cloudflared;
use crate::connection::supervisor::{self, Event, Handle, Mode, Spec, Timing};
use crate::connection::watchdog::Watchdog;
use crate::connection::{AddressPattern, Connection, ConnectionDraft, ConnectionState, probe};
use crate::organization::claims::Claims;
use crate::organization::home::Home;
use crate::organization::session::{SIGN_IN_TIMEOUT, SessionInfo, SignIn};
use crate::organization::{
    Organization, OrganizationDraft, Session, check_connection, check_organization_name,
    check_service,
};
use crate::problem::{Field, Problem};
use crate::service::forward::{self, Forward};
use crate::service::{Service, kubernetes};
use crate::update::{self, Updates};

pub struct Config {
    pub data_dir: PathBuf,
    pub cloudflared: Cloudflared,
    /// `PATH` used to find `open` for the sign-in page and web apps.
    pub opener_path: OsString,
    /// The tool that reads and sets the Mac's proxy settings. Tests use a fake.
    pub networksetup: Networksetup,
    pub watchdog: Option<Arc<Watchdog>>,
    pub timing: Timing,
    pub sign_in_timeout: Duration,
    /// How long a database connection may take to get through its Connection.
    pub forward_timeout: Duration,
    /// How often expiry is checked. `None` leaves it to the caller.
    pub tick_interval: Option<Duration>,
    /// Where updates come from, or why this copy does not update itself.
    pub updates: update::Config,
}

impl Config {
    pub fn new(
        data_dir: PathBuf,
        cloudflared: Cloudflared,
        opener_path: OsString,
        networksetup: Networksetup,
    ) -> Config {
        Config {
            data_dir,
            cloudflared,
            opener_path,
            networksetup,
            watchdog: None,
            timing: Timing::default(),
            sign_in_timeout: SIGN_IN_TIMEOUT,
            forward_timeout: forward::CONNECT_TIMEOUT,
            tick_interval: Some(Duration::from_secs(15)),
            updates: update::Config::blocked("Updates are not set up."),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// The [`View`] changed.
    Changed,
    /// An Organization's Session ended. Sent once per end.
    SessionEnded { organization: String },
}

pub type Notify = Arc<dyn Fn(Notice) + Send + Sync>;

/// An error for the window: one message, or problems under their fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Refusal {
    pub message: Option<String>,
    pub problems: Vec<Problem>,
}

impl Refusal {
    fn message(message: impl Into<String>) -> Refusal {
        Refusal {
            message: Some(message.into()),
            problems: Vec::new(),
        }
    }
}

impl From<Vec<Problem>> for Refusal {
    fn from(problems: Vec<Problem>) -> Refusal {
        Refusal {
            message: None,
            problems,
        }
    }
}

/// What the window and the menu bar show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub organizations: Vec<OrganizationView>,
    /// A problem with the saved file, explained.
    pub storage_problem: Option<String>,
    pub automatic_proxy: AutomaticProxyView,
    pub update: update::Status,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomaticProxyView {
    #[serde(flatten)]
    pub status: automatic_proxy::Status,
    /// The person has not answered yet and a Connection is on: the window asks.
    pub ask: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrganizationView {
    pub id: String,
    pub name: String,
    pub session: Session,
    pub expires_at: Option<u64>,
    pub email: Option<String>,
    pub organization_token: bool,
    /// The Connection a running sign-in goes through, and whether the browser is open.
    pub sign_in_connection_id: Option<String>,
    pub sign_in_link_opened: bool,
    pub sign_in_error: Option<String>,
    pub connections: Vec<ConnectionView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionView {
    pub id: String,
    pub name: String,
    pub hostname: String,
    pub local_port: u16,
    pub address_patterns: Vec<AddressPattern>,
    pub services: Vec<Service>,
    /// What is wrong with each Service, by index: a clash from an older saved file, or a
    /// database's local port another app holds.
    pub service_problems: Vec<Option<String>>,
    pub on: bool,
    pub state: ConnectionState,
    pub reason: Option<String>,
    /// The Session is active, but this Connection has no token and the organization token, if
    /// there is one, did not get it one: it needs its own Sign In.
    pub needs_sign_in: bool,
}

#[derive(Clone)]
pub struct Controller {
    shared: Arc<Shared>,
}

struct Shared {
    config: Config,
    storage: Storage,
    notify: Notify,
    proxy: AutomaticProxy,
    updates: Updates,
    inner: Mutex<Inner>,
}

/// A Connection's database local ports: open, or why not.
type Forwards = Vec<(forward::Spec, Result<Forward, String>)>;

#[derive(Default)]
struct Inner {
    organizations: Vec<Organization>,
    sessions: HashMap<String, OrganizationRuntime>,
    connections: HashMap<String, ConnectionRuntime>,
    /// The databases' local ports, by Connection id: open, or why not.
    forwards: HashMap<String, Forwards>,
    storage_problem: Option<String>,
}

#[derive(Default)]
struct OrganizationRuntime {
    /// The Session as the tokens say; a running sign-in is kept apart in `sign_in`.
    session: SessionInfo,
    sign_in: Option<SignIn>,
    sign_in_error: Option<String>,
    end_notified: bool,
}

#[derive(Default)]
struct ConnectionRuntime {
    runner: Option<Handle>,
    /// Runners asked to stop that may still hold the port. The next runner waits for them.
    stopping: Vec<Handle>,
    state: ConnectionState,
    reason: Option<String>,
    needs_sign_in: bool,
}

impl ConnectionRuntime {
    fn stop(&mut self) {
        if let Some(runner) = self.runner.take() {
            runner.stop();
            self.stopping.push(runner);
        }
        self.state = ConnectionState::Off;
        self.reason = None;
    }

    fn take_handles(&mut self) -> Vec<Handle> {
        self.state = ConnectionState::Off;
        self.reason = None;
        let mut handles = std::mem::take(&mut self.stopping);
        handles.extend(self.runner.take());
        handles
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Collects what to tell the window once the lock is released.
#[derive(Default)]
struct Notices(Vec<Notice>);

impl Notices {
    fn changed(&mut self) {
        if !self.0.contains(&Notice::Changed) {
            self.0.push(Notice::Changed);
        }
    }
}

impl Controller {
    /// Loads the saved Organizations and brings back the Connections that were on.
    pub fn start(config: Config, notify: Notify) -> std::io::Result<Controller> {
        let mut storage = Storage::new(&config.data_dir)?;
        let mut inner = Inner::default();
        match storage.load() {
            Loaded::Saved(organizations) => inner.organizations = organizations,
            Loaded::Damaged { error, kept_as } => {
                log::error!("the saved organizations do not parse: {error}");
                inner.storage_problem = Some(match kept_as {
                    Some(path) => format!(
                        "The saved organizations could not be read ({error}). The file was \
                         kept as {}.",
                        path.display()
                    ),
                    None => format!(
                        "The saved organizations could not be read ({error}). Nothing is saved \
                         until the file is fixed or removed."
                    ),
                });
            }
        }
        let tick_interval = config.tick_interval;
        let proxy = {
            let notify = notify.clone();
            AutomaticProxy::start(
                &config.data_dir,
                config.networksetup.clone(),
                pac::text(&Claims::of(&inner.organizations)),
                Arc::new(move || notify(Notice::Changed)),
            )?
        };
        if let Some(watchdog) = &config.watchdog {
            watchdog.restore_proxy_on_exit(&config.networksetup.program, proxy.backup().path());
        }
        let updates = {
            let notify = notify.clone();
            Updates::start(
                &config.data_dir,
                config.updates.clone(),
                Arc::new(move || notify(Notice::Changed)),
            )
        };
        let controller = Controller {
            shared: Arc::new(Shared {
                config,
                storage,
                notify,
                proxy,
                updates,
                inner: Mutex::new(inner),
            }),
        };
        controller.update(|inner, shared, notices| {
            let ids: Vec<String> = inner.organizations.iter().map(|o| o.id.clone()).collect();
            for id in ids {
                let info = SessionInfo::from_tokens(&home(shared, &id).tokens(now()));
                let organization = inner.organization(&id).expect("listed").clone();
                let was_on = organization.connections.iter().any(|c| c.on);
                log::info!("{}: session {:?}", organization.name, info.state);
                let runtime = inner.sessions.entry(id.clone()).or_default();
                runtime.session = info.clone();
                if info.state == Session::Ended && was_on {
                    runtime.end_notified = true;
                    notices.0.push(Notice::SessionEnded {
                        organization: organization.name.clone(),
                    });
                }
                if info.state == Session::Active {
                    start_switched_on(inner, shared, &id);
                }
            }
            notices.changed();
        });
        if let Some(interval) = tick_interval {
            let weak = Arc::downgrade(&controller.shared);
            thread::spawn(move || {
                loop {
                    thread::sleep(interval);
                    match weak.upgrade() {
                        Some(shared) => Controller { shared }.tick(),
                        None => break,
                    }
                }
            });
        }
        Ok(controller)
    }

    /// Runs `change` under the lock, brings the local ports and the Automatic Proxy in line
    /// with the result, then sends the notices it collected.
    fn update<R>(&self, change: impl FnOnce(&mut Inner, &Arc<Shared>, &mut Notices) -> R) -> R {
        let mut notices = Notices::default();
        let result = {
            let mut inner = self.lock();
            let result = change(&mut inner, &self.shared, &mut notices);
            reconcile(&mut inner, &self.shared, &mut notices);
            result
        };
        for notice in notices.0 {
            (self.shared.notify)(notice);
        }
        result
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.shared
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn view(&self) -> View {
        let inner = self.lock();
        let claims = Claims::of(&inner.organizations);
        let status = self.shared.proxy.status();
        View {
            automatic_proxy: AutomaticProxyView {
                ask: status.setting.is_none() && any_on(&inner),
                status,
            },
            organizations: inner
                .organizations
                .iter()
                .map(|organization| {
                    let runtime = inner.sessions.get(&organization.id);
                    let session = runtime.map(|r| r.session.clone()).unwrap_or_default();
                    let sign_in = runtime.and_then(|r| r.sign_in.clone());
                    OrganizationView {
                        id: organization.id.clone(),
                        name: organization.name.clone(),
                        // A Connection that signs in on its own does not change an active
                        // Session; the others keep their switches.
                        session: if sign_in.is_some() && session.state != Session::Active {
                            Session::SigningIn
                        } else {
                            session.state
                        },
                        expires_at: session.expires_at,
                        email: session.email,
                        organization_token: session.organization_token,
                        sign_in_connection_id: sign_in.as_ref().map(|s| s.connection_id.clone()),
                        sign_in_link_opened: sign_in.is_some_and(|s| s.link_opened),
                        sign_in_error: runtime.and_then(|r| r.sign_in_error.clone()),
                        connections: organization
                            .connections
                            .iter()
                            .map(|connection| {
                                let runtime = inner.connections.get(&connection.id);
                                ConnectionView {
                                    id: connection.id.clone(),
                                    name: connection.name.clone(),
                                    hostname: connection.hostname.clone(),
                                    local_port: connection.local_port,
                                    address_patterns: connection.address_patterns.clone(),
                                    services: connection.services.clone(),
                                    service_problems: service_problems(&inner, &claims, connection),
                                    on: connection.on,
                                    state: runtime.map(|r| r.state).unwrap_or_default(),
                                    reason: runtime.and_then(|r| r.reason.clone()),
                                    needs_sign_in: runtime.is_some_and(|r| r.needs_sign_in),
                                }
                            })
                            .collect(),
                    }
                })
                .collect(),
            storage_problem: inner.storage_problem.clone(),
            update: self.shared.updates.status(),
        }
    }

    /// A free loopback port no Connection uses, for the Add sheet.
    pub fn suggest_port(&self) -> u16 {
        let inner = self.lock();
        let used: Vec<u16> = inner
            .organizations
            .iter()
            .flat_map(|o| &o.connections)
            .flat_map(|c| {
                std::iter::once(c.local_port)
                    .chain(c.services.iter().filter_map(Service::local_port))
            })
            .collect();
        (41001..=u16::MAX)
            .find(|port| !used.contains(port) && !probe::port_in_use(*port))
            .unwrap_or(41001)
    }

    /// Checks an imported Profile without saving it. Returns the id of the Organization with
    /// its name, which it would replace, and its problems.
    pub fn check_profile(&self, draft: &OrganizationDraft) -> (Option<String>, Vec<Problem>) {
        let inner = self.lock();
        let name = draft.name.trim();
        let same = inner
            .organizations
            .iter()
            .find(|o| o.name.eq_ignore_ascii_case(name));
        if let Some(old) = same {
            let problems = check_replacement(&inner.organizations, old, draft).err();
            return (Some(old.id.clone()), problems.unwrap_or_default());
        }
        let problems = match draft.check(&inner.organizations) {
            Ok(draft) => port_problems(draft.connections.first(), None),
            Err(problems) => problems,
        };
        (None, problems)
    }

    /// Adds an Organization with its first Connection switched on, and signs in.
    pub fn add_organization(&self, draft: OrganizationDraft) -> Result<String, Refusal> {
        self.update(|inner, shared, notices| {
            let draft = draft.check(&inner.organizations)?;
            let problems = port_problems(draft.connections.first(), None);
            if !problems.is_empty() {
                return Err(problems.into());
            }
            let organization = Organization {
                id: new_id(),
                name: draft.name,
                connections: draft
                    .connections
                    .into_iter()
                    .enumerate()
                    .map(|(index, draft)| Connection::new(new_id(), draft, index == 0))
                    .collect(),
            };
            let id = organization.id.clone();
            let first = organization.connections[0].id.clone();
            Home::create(home_path(shared, &id))
                .map_err(|error| Refusal::message(format!("Cannot create its folder: {error}.")))?;
            inner.organizations.push(organization);
            if let Err(refusal) = save(inner, shared) {
                inner.organizations.pop();
                return Err(refusal);
            }
            log::info!("added organization {id}");
            inner
                .sessions
                .insert(id.clone(), OrganizationRuntime::default());
            notices.changed();
            begin_sign_in(inner, shared, notices, &id, Some(&first))?;
            Ok(id)
        })
    }

    pub fn rename_organization(&self, id: &str, name: &str) -> Result<(), Refusal> {
        self.update(|inner, shared, notices| {
            let name = check_organization_name(&inner.organizations, Some(id), name)
                .map_err(|problem| Refusal::from(vec![problem]))?;
            let organization = inner.organization_mut(id).ok_or_else(gone)?;
            let old = std::mem::replace(&mut organization.name, name);
            if let Err(refusal) = save(inner, shared) {
                inner.organization_mut(id).expect("listed").name = old;
                return Err(refusal);
            }
            notices.changed();
            Ok(())
        })
    }

    /// Makes an Organization what an imported Profile says and keeps its Session. A Connection
    /// with the same name or hostname stays the same one, with its switch; it restarts only if
    /// its hostname or port changed. The others are removed, and new ones start switched off.
    pub fn replace_organization(&self, id: &str, draft: OrganizationDraft) -> Result<(), Refusal> {
        let handles = self.update(|inner, shared, notices| {
            let old = inner.organization(id).ok_or_else(gone)?.clone();
            let draft = check_replacement(&inner.organizations, &old, &draft)?;
            if old
                .connections
                .iter()
                .any(|c| signing_in_through(inner, id, &c.id))
            {
                return Err(Refusal::message("Finish or cancel the sign-in first."));
            }
            let mut left = old.connections.clone();
            let mut restart = Vec::new();
            let mut connections = Vec::new();
            for draft in draft.connections {
                let index = left
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case(&draft.name))
                    .or_else(|| left.iter().position(|c| c.hostname == draft.hostname));
                connections.push(match index.map(|index| left.remove(index)) {
                    Some(old) => {
                        if draft.hostname != old.hostname || draft.port() != old.local_port {
                            restart.push(old.id.clone());
                        }
                        Connection::new(old.id, draft, old.on)
                    }
                    None => Connection::new(new_id(), draft, false),
                });
            }
            *inner.organization_mut(id).expect("listed") = Organization {
                id: old.id.clone(),
                name: draft.name,
                connections,
            };
            if let Err(refusal) = save(inner, shared) {
                *inner.organization_mut(id).expect("listed") = old;
                return Err(refusal);
            }
            let handles: Vec<Handle> = left
                .iter()
                .filter_map(|c| inner.connections.remove(&c.id))
                .flat_map(|mut runtime| runtime.take_handles())
                .collect();
            for connection_id in restart {
                let running = inner
                    .connections
                    .get(&connection_id)
                    .is_some_and(|r| r.runner.is_some());
                if running {
                    start_runner(inner, shared, id, &connection_id, Mode::Normal);
                }
            }
            log::info!("replaced organization {id} from a profile");
            notices.changed();
            Ok(handles)
        })?;
        join_all(handles);
        Ok(())
    }

    /// Stops the Organization's Connections, forgets it and deletes its home with its tokens.
    pub fn remove_organization(&self, id: &str) -> Result<(), Refusal> {
        let handles = self.update(|inner, shared, notices| {
            let index = inner
                .organizations
                .iter()
                .position(|o| o.id == id)
                .ok_or_else(gone)?;
            let removed = inner.organizations.remove(index);
            if let Err(refusal) = save(inner, shared) {
                inner.organizations.insert(index, removed);
                return Err(refusal);
            }
            inner.sessions.remove(id);
            let handles: Vec<Handle> = removed
                .connections
                .iter()
                .filter_map(|c| inner.connections.remove(&c.id))
                .flat_map(|mut runtime| runtime.take_handles())
                .collect();
            log::info!("removed organization {id}");
            notices.changed();
            Ok(handles)
        })?;
        join_all(handles);
        home(&self.shared, id)
            .remove()
            .map_err(|error| Refusal::message(format!("Its folder was not deleted: {error}.")))
    }

    pub fn add_connection(
        &self,
        organization_id: &str,
        draft: ConnectionDraft,
    ) -> Result<String, Refusal> {
        self.update(|inner, shared, notices| {
            let organization = inner.organization(organization_id).ok_or_else(gone)?;
            let draft = check_connection(&inner.organizations, organization, None, &draft)?;
            let problems = port_problems(Some(&draft), None);
            if !problems.is_empty() {
                return Err(problems.into());
            }
            let connection = Connection::new(new_id(), draft, false);
            let id = connection.id.clone();
            inner
                .organization_mut(organization_id)
                .expect("listed")
                .connections
                .push(connection);
            if let Err(refusal) = save(inner, shared) {
                inner
                    .organization_mut(organization_id)
                    .expect("listed")
                    .connections
                    .pop();
                return Err(refusal);
            }
            notices.changed();
            Ok(id)
        })
    }

    /// Saves an edited Connection. It restarts only if its hostname or port changed. Its
    /// Services stay as they are saved: they are added, edited and removed one at a time.
    pub fn update_connection(
        &self,
        organization_id: &str,
        connection_id: &str,
        mut draft: ConnectionDraft,
    ) -> Result<(), Refusal> {
        self.update(|inner, shared, notices| {
            let organization = inner.organization(organization_id).ok_or_else(gone)?;
            let old = organization
                .connection(connection_id)
                .ok_or_else(gone)?
                .clone();
            draft.services = old.services.clone();
            let draft = check_connection(
                &inner.organizations,
                organization,
                Some(connection_id),
                &draft,
            )?;
            let problems = port_problems(Some(&draft), Some(old.local_port));
            if !problems.is_empty() {
                return Err(problems.into());
            }
            if signing_in_through(inner, organization_id, connection_id) {
                return Err(Refusal::message("Finish or cancel the sign-in first."));
            }
            let restart = draft.hostname != old.hostname || draft.port() != old.local_port;
            let connection = inner
                .organization_mut(organization_id)
                .expect("listed")
                .connection_mut(connection_id)
                .expect("listed");
            *connection = Connection::new(old.id.clone(), draft, old.on);
            if let Err(refusal) = save(inner, shared) {
                *inner
                    .organization_mut(organization_id)
                    .expect("listed")
                    .connection_mut(connection_id)
                    .expect("listed") = old;
                return Err(refusal);
            }
            let running = inner
                .connections
                .get(connection_id)
                .is_some_and(|r| r.runner.is_some());
            if restart && running {
                log::info!("connection {connection_id} changed hostname or port; restarting");
                start_runner(inner, shared, organization_id, connection_id, Mode::Normal);
            }
            notices.changed();
            Ok(())
        })
    }

    pub fn remove_connection(
        &self,
        organization_id: &str,
        connection_id: &str,
    ) -> Result<(), Refusal> {
        let handles = self.update(|inner, shared, notices| {
            let organization = inner.organization(organization_id).ok_or_else(gone)?;
            if organization.connections.len() == 1 {
                return Err(Refusal::message(
                    "An organization needs at least one connection. Remove the organization instead.",
                ));
            }
            if signing_in_through(inner, organization_id, connection_id) {
                return Err(Refusal::message("Finish or cancel the sign-in first."));
            }
            let organization = inner.organization_mut(organization_id).expect("listed");
            let index = organization
                .connections
                .iter()
                .position(|c| c.id == connection_id)
                .ok_or_else(gone)?;
            let removed = organization.connections.remove(index);
            if let Err(refusal) = save(inner, shared) {
                inner
                    .organization_mut(organization_id)
                    .expect("listed")
                    .connections
                    .insert(index, removed);
                return Err(refusal);
            }
            notices.changed();
            Ok(inner
                .connections
                .remove(connection_id)
                .map(|mut runtime| runtime.take_handles())
                .unwrap_or_default())
        })?;
        join_all(handles);
        Ok(())
    }

    /// The person's switch. On needs an active Session; it also retries a Connection that
    /// failed or found its port in use.
    pub fn set_connection_on(&self, connection_id: &str, on: bool) -> Result<(), Refusal> {
        self.update(|inner, shared, notices| {
            let organization = inner
                .organizations
                .iter()
                .find(|o| o.connection(connection_id).is_some())
                .ok_or_else(gone)?;
            let organization_id = organization.id.clone();
            let name = organization.name.clone();
            if on {
                let active = inner
                    .sessions
                    .get(&organization_id)
                    .is_some_and(|r| r.session.state == Session::Active);
                let needs = inner
                    .connections
                    .get(connection_id)
                    .is_some_and(|r| r.needs_sign_in);
                if !active || needs {
                    return Err(Refusal::message(format!("Sign in to {name} first.")));
                }
            } else if signing_in_through(inner, &organization_id, connection_id) {
                cancel(inner, shared, &organization_id);
            }
            let connection = inner
                .organization_mut(&organization_id)
                .expect("listed")
                .connection_mut(connection_id)
                .expect("listed");
            let was = connection.on;
            connection.on = on;
            if let Err(refusal) = save(inner, shared) {
                inner
                    .organization_mut(&organization_id)
                    .expect("listed")
                    .connection_mut(connection_id)
                    .expect("listed")
                    .on = was;
                return Err(refusal);
            }
            let runtime = inner
                .connections
                .entry(connection_id.to_string())
                .or_default();
            if !on {
                runtime.stop();
            } else if runtime.runner.is_none() {
                start_runner(inner, shared, &organization_id, connection_id, Mode::Normal);
            }
            notices.changed();
            Ok(())
        })
    }

    /// Adds a Service to a Connection.
    pub fn add_service(&self, connection_id: &str, service: Service) -> Result<(), Refusal> {
        self.update(|inner, shared, notices| {
            let service = check_service(&inner.organizations, connection_id, None, &service)?;
            local_port_free(&service, None)?;
            let connection = inner.connection_mut(connection_id).ok_or_else(gone)?;
            connection.services.push(service);
            if let Err(refusal) = save(inner, shared) {
                inner
                    .connection_mut(connection_id)
                    .expect("listed")
                    .services
                    .pop();
                return Err(refusal);
            }
            notices.changed();
            Ok(())
        })
    }

    /// Saves an edited Service. `index` and `name` say which one, so a Service that changed
    /// meanwhile is not overwritten.
    pub fn update_service(
        &self,
        connection_id: &str,
        index: usize,
        name: &str,
        service: Service,
    ) -> Result<(), Refusal> {
        self.update(|inner, shared, notices| {
            let old = service_at(inner, connection_id, index, name)?.2.clone();
            let service =
                check_service(&inner.organizations, connection_id, Some(index), &service)?;
            local_port_free(&service, old.local_port())?;
            let services = &mut inner
                .connection_mut(connection_id)
                .expect("listed")
                .services;
            services[index] = service;
            if let Err(refusal) = save(inner, shared) {
                inner
                    .connection_mut(connection_id)
                    .expect("listed")
                    .services[index] = old;
                return Err(refusal);
            }
            notices.changed();
            Ok(())
        })
    }

    pub fn remove_service(
        &self,
        connection_id: &str,
        index: usize,
        name: &str,
    ) -> Result<(), Refusal> {
        self.update(|inner, shared, notices| {
            service_at(inner, connection_id, index, name)?;
            let removed = inner
                .connection_mut(connection_id)
                .expect("listed")
                .services
                .remove(index);
            if let Err(refusal) = save(inner, shared) {
                inner
                    .connection_mut(connection_id)
                    .expect("listed")
                    .services
                    .insert(index, removed);
                return Err(refusal);
            }
            notices.changed();
            Ok(())
        })
    }

    /// Opens a saved web app in the default browser, while its Connection is on. Only the
    /// saved URL of a checked web app is ever opened; the window only says which Service.
    pub fn open_service(
        &self,
        connection_id: &str,
        index: usize,
        name: &str,
    ) -> Result<(), Refusal> {
        let url = {
            let inner = self.lock();
            let (_, connection, service) = service_at(&inner, connection_id, index, name)?;
            let url = service
                .web_url()
                .filter(|_| Claims::of(&inner.organizations).works(connection_id, index))
                .ok_or_else(|| Refusal::message(format!("{name} cannot be opened.")))?
                .to_string();
            let on = inner
                .connections
                .get(connection_id)
                .is_some_and(|runtime| runtime.state == ConnectionState::On);
            if !on {
                return Err(Refusal::message(format!(
                    "Turn on {} to open {name}.",
                    connection.name
                )));
            }
            url
        };
        log::info!("opening a web app in the browser");
        supervisor::open_in_browser(&url, &self.shared.config.opener_path)
            .map_err(|error| Refusal::message(format!("The browser did not open: {error}.")))
    }

    /// What Copy puts on the clipboard: `127.0.0.1:<local port>` for a database, the kubectl
    /// command for a Kubernetes cluster. It works whether the Connection is on or not.
    pub fn copy_text(
        &self,
        connection_id: &str,
        index: usize,
        name: &str,
    ) -> Result<String, Refusal> {
        let inner = self.lock();
        let (_, connection, service) = service_at(&inner, connection_id, index, name)?;
        let cannot = || Refusal::message(format!("{name} cannot be copied."));
        match service.check().map_err(|_| cannot())? {
            Service::Database { .. } => Ok(format!(
                "127.0.0.1:{}",
                service.local_port().ok_or_else(cannot)?
            )),
            Service::KubernetesCluster { server, .. } => {
                Ok(kubernetes::proxy_command(&server, connection.local_port))
            }
            Service::WebApp { .. } => Err(cannot()),
        }
    }

    /// The person's answer to the first-time question, or the Settings switch.
    pub fn set_automatic_proxy(&self, enabled: bool) -> Result<(), Refusal> {
        self.update(|_, shared, notices| {
            shared.proxy.set_setting(enabled).map_err(|error| {
                Refusal::message(format!("The setting was not saved: {error}."))
            })?;
            notices.changed();
            Ok(())
        })
    }

    /// Quit: stops every Connection, puts the earlier Automatic Proxy back and ends the
    /// watchdog helper, which then has nothing left to do.
    pub fn quit(&self) {
        self.stop_all();
        self.shared.proxy.shut_down();
        if let Some(watchdog) = &self.shared.config.watchdog {
            watchdog.finish();
        }
    }

    /// The Settings switch for the automatic update check.
    pub fn set_automatic_update_check(&self, enabled: bool) -> Result<(), Refusal> {
        self.update(|_, shared, notices| {
            shared.updates.set_automatic(enabled).map_err(|error| {
                Refusal::message(format!("The setting was not saved: {error}."))
            })?;
            notices.changed();
            Ok(())
        })
    }

    /// Check Now, whether the automatic check is on or off.
    pub fn check_for_updates(&self) -> Result<(), Refusal> {
        self.shared.updates.check_now().map_err(Refusal::message)
    }

    /// Restart to Update, up to the restart: installs the downloaded update and, only if that
    /// worked, quits (every Connection stops and the earlier Automatic Proxy comes back). The
    /// caller then starts the new version. If the install fails, nothing else changes: the
    /// Connections keep running and the refusal says why.
    pub fn install_update_and_quit(&self) -> Result<(), Refusal> {
        self.shared.updates.install().map_err(Refusal::message)?;
        log::info!("update installed: stopping every connection before the restart");
        self.quit();
        Ok(())
    }

    /// Starts a sign-in through `connection_id`, or through the first Connection that was on.
    pub fn sign_in(
        &self,
        organization_id: &str,
        connection_id: Option<&str>,
    ) -> Result<(), Refusal> {
        self.update(|inner, shared, notices| {
            begin_sign_in(inner, shared, notices, organization_id, connection_id)
        })
    }

    pub fn cancel_sign_in(&self, organization_id: &str) {
        self.update(|inner, shared, notices| {
            cancel(inner, shared, organization_id);
            notices.changed();
        });
    }

    /// Stops the Organization's Connections and deletes its tokens. The switches stay as they
    /// were, so the next sign-in brings the same Connections back.
    pub fn sign_out(&self, organization_id: &str) -> Result<(), Refusal> {
        let handles = self.update(|inner, _, notices| {
            let organization = inner
                .organization(organization_id)
                .ok_or_else(gone)?
                .clone();
            let runtime = inner
                .sessions
                .entry(organization_id.to_string())
                .or_default();
            runtime.sign_in = None;
            runtime.sign_in_error = None;
            runtime.session = SessionInfo::default();
            runtime.end_notified = false;
            let mut handles = Vec::new();
            for connection in &organization.connections {
                let runtime = inner.connections.entry(connection.id.clone()).or_default();
                runtime.needs_sign_in = false;
                handles.extend(runtime.take_handles());
            }
            log::info!("{}: signed out", organization.name);
            notices.changed();
            Ok::<_, Refusal>(handles)
        })?;
        join_all(handles);
        home(&self.shared, organization_id)
            .delete_tokens()
            .map_err(|error| Refusal::message(format!("The sign-in was not deleted: {error}.")))
    }

    /// Stops every Connection and waits until all cloudflared processes are gone.
    pub fn stop_all(&self) {
        let handles = self.update(|inner, _, notices| {
            notices.changed();
            inner
                .connections
                .values_mut()
                .flat_map(|runtime| runtime.take_handles())
                .collect::<Vec<_>>()
        });
        join_all(handles);
    }

    /// Checks token expiry: an Organization whose tokens all ended has an ended Session.
    pub fn tick(&self) {
        self.update(|inner, shared, notices| {
            let active: Vec<String> = inner
                .sessions
                .iter()
                .filter(|(_, r)| r.session.state == Session::Active)
                .map(|(id, _)| id.clone())
                .collect();
            for id in active {
                let info = SessionInfo::from_tokens(&home(shared, &id).tokens(now()));
                if info.state == Session::Active {
                    let runtime = inner.sessions.get_mut(&id).expect("listed");
                    if runtime.session != info {
                        runtime.session = info;
                        notices.changed();
                    }
                } else {
                    end_session(inner, notices, &id);
                }
            }
        });
    }

    fn on_event(&self, connection_id: &str, run: u64, event: Event) {
        self.update(|inner, shared, notices| {
            let Some(organization) = inner
                .organizations
                .iter()
                .find(|o| o.connection(connection_id).is_some())
            else {
                return;
            };
            let organization_id = organization.id.clone();
            let name = organization.name.clone();
            let port = organization
                .connection(connection_id)
                .expect("listed")
                .local_port;
            let Some(runtime) = inner.connections.get_mut(connection_id) else {
                return;
            };
            if event == Event::Stopped {
                runtime.stopping.retain(|handle| handle.run() != run);
                if runtime.runner.as_ref().is_some_and(|h| h.run() == run) {
                    runtime.runner = None;
                    if matches!(
                        runtime.state,
                        ConnectionState::Connecting
                            | ConnectionState::On
                            | ConnectionState::Reconnecting
                    ) {
                        runtime.state = ConnectionState::Off;
                    }
                    notices.changed();
                }
                return;
            }
            if runtime.runner.as_ref().is_none_or(|h| h.run() != run) {
                return;
            }
            notices.changed();
            match event {
                Event::State(state) => {
                    runtime.state = state;
                    runtime.reason = None;
                }
                Event::Failed(reason) => {
                    runtime.state = ConnectionState::Failed;
                    runtime.reason = Some(reason);
                }
                Event::PortInUse => {
                    runtime.state = ConnectionState::PortInUse;
                    runtime.reason = Some(format!("Port {port} is in use by another app."));
                }
                Event::SignInLinkOpened => {
                    if let Some(sign_in) = inner
                        .sessions
                        .get_mut(&organization_id)
                        .and_then(|r| r.sign_in.as_mut())
                    {
                        sign_in.link_opened = true;
                    }
                }
                Event::SignedIn => {
                    log::info!("{name}: signed in");
                    signed_in(inner, shared, &organization_id, connection_id);
                }
                Event::SignInFailed(reason) => {
                    runtime.state = ConnectionState::Off;
                    let info =
                        SessionInfo::from_tokens(&home(shared, &organization_id).tokens(now()));
                    let session = inner.sessions.entry(organization_id).or_default();
                    session.sign_in = None;
                    session.sign_in_error = Some(reason);
                    session.session = info;
                }
                Event::NeedsSignIn => {
                    runtime.state = ConnectionState::Off;
                    let info =
                        SessionInfo::from_tokens(&home(shared, &organization_id).tokens(now()));
                    // cloudflared also asks when Access refuses this one hostname, so a valid
                    // organization token has only stopped working if nothing else runs on it.
                    let alone = !others_run(inner, &organization_id, connection_id);
                    if info.state == Session::Active && !(info.organization_token && alone) {
                        log::info!("{name}: a connection needs its own sign-in");
                        inner
                            .connections
                            .entry(connection_id.to_string())
                            .or_default()
                            .needs_sign_in = true;
                        inner.sessions.entry(organization_id).or_default().session = info;
                    } else {
                        end_session(inner, notices, &organization_id);
                    }
                }
                Event::Stopped => {}
            }
        });
    }
}

impl Inner {
    fn organization(&self, id: &str) -> Option<&Organization> {
        self.organizations.iter().find(|o| o.id == id)
    }

    fn organization_mut(&mut self, id: &str) -> Option<&mut Organization> {
        self.organizations.iter_mut().find(|o| o.id == id)
    }

    fn connection_mut(&mut self, id: &str) -> Option<&mut Connection> {
        self.organizations
            .iter_mut()
            .find_map(|organization| organization.connection_mut(id))
    }
}

/// The Service at `index` of a Connection, if it is still called `name`.
fn service_at<'a>(
    inner: &'a Inner,
    connection_id: &str,
    index: usize,
    name: &str,
) -> Result<(&'a Organization, &'a Connection, &'a Service), Refusal> {
    inner
        .organizations
        .iter()
        .find_map(|organization| {
            let connection = organization.connection(connection_id)?;
            let service = connection.services.get(index)?;
            (service.name() == name).then_some((organization, connection, service))
        })
        .ok_or_else(gone)
}

/// A database's local port another program holds cannot be saved. `current` is the port it
/// has now, which its own forward may hold.
fn local_port_free(service: &Service, current: Option<u16>) -> Result<(), Refusal> {
    match service.local_port() {
        Some(port) if Some(port) != current && probe::port_in_use(port) => {
            Err(Refusal::from(vec![Problem::new(
                Field::LocalPort,
                format!("Port {port} is in use by another app."),
            )]))
        }
        _ => Ok(()),
    }
}

/// Whether a Connection is on or on its way: then the Automatic Proxy is wanted.
fn any_on(inner: &Inner) -> bool {
    inner
        .connections
        .values()
        .any(|runtime| runtime.runner.is_some())
}

/// Each Service's problem for the view: a clash from an older saved file first, then a local
/// port that did not open.
fn service_problems(
    inner: &Inner,
    claims: &Claims,
    connection: &Connection,
) -> Vec<Option<String>> {
    let forwards = inner.forwards.get(&connection.id);
    connection
        .services
        .iter()
        .enumerate()
        .map(|(index, service)| {
            if let Some(problem) = claims.problem(&connection.id, index) {
                return Some(problem.message.clone());
            }
            let port = service.local_port()?;
            forwards?
                .iter()
                .find(|(spec, _)| spec.local_port == port)
                .and_then(|(_, open)| open.as_ref().err().cloned())
        })
        .collect()
}

/// Opens the local port of every database whose Connection is on (or reconnecting) and closes
/// the others, then tells the Automatic Proxy whether a Connection is on and what the PAC file
/// says now. Runs after every change.
fn reconcile(inner: &mut Inner, shared: &Shared, notices: &mut Notices) {
    let claims = Claims::of(&inner.organizations);
    let mut wanted: HashMap<String, Vec<forward::Spec>> = HashMap::new();
    for organization in &inner.organizations {
        for connection in &organization.connections {
            let up = inner
                .connections
                .get(&connection.id)
                .is_some_and(|runtime| {
                    runtime.runner.is_some()
                        && matches!(
                            runtime.state,
                            ConnectionState::On | ConnectionState::Reconnecting
                        )
                });
            if !up {
                continue;
            }
            let specs = connection
                .services
                .iter()
                .enumerate()
                .filter(|(index, _)| claims.works(&connection.id, *index))
                .filter_map(|(_, service)| match service.check().ok()? {
                    Service::Database {
                        name, host, port, ..
                    } => Some(forward::Spec {
                        label: format!("{}/{}: {name}", organization.name, connection.name),
                        host,
                        port: u16::try_from(port).ok()?,
                        local_port: service.local_port()?,
                        socks_port: connection.local_port,
                    }),
                    _ => None,
                })
                .collect();
            wanted.insert(connection.id.clone(), specs);
        }
    }

    let mut changed = false;
    let mut kept: HashMap<String, Forwards> = HashMap::new();
    for (connection_id, list) in std::mem::take(&mut inner.forwards) {
        let specs = wanted.get(&connection_id);
        for (spec, open) in list {
            if specs.is_some_and(|specs| specs.contains(&spec)) {
                kept.entry(connection_id.clone())
                    .or_default()
                    .push((spec, open));
            } else {
                changed = true;
                if let Ok(forward) = open {
                    forward.close();
                }
            }
        }
    }
    for (connection_id, specs) in wanted {
        for spec in specs {
            let list = kept.entry(connection_id.clone()).or_default();
            if list.iter().any(|(open, _)| *open == spec) {
                continue;
            }
            changed = true;
            let label = spec.label.clone();
            let open = forward::open(spec.clone(), shared.config.forward_timeout);
            if let Err(reason) = &open {
                log::warn!("[{label}] {reason}");
            }
            list.push((spec, open));
        }
    }
    inner.forwards = kept;
    if changed {
        notices.changed();
    }

    shared.proxy.want(any_on(inner), pac::text(&claims));
}

fn gone() -> Refusal {
    Refusal::message("It was removed meanwhile.")
}

fn home_path(shared: &Shared, organization_id: &str) -> PathBuf {
    shared
        .config
        .data_dir
        .join("organizations")
        .join(organization_id)
}

fn home(shared: &Shared, organization_id: &str) -> Home {
    match Home::create(home_path(shared, organization_id)) {
        Ok(home) => home,
        Err(error) => {
            log::error!("cannot create the home of {organization_id}: {error}");
            Home::at(home_path(shared, organization_id))
        }
    }
}

fn save(inner: &Inner, shared: &Shared) -> Result<(), Refusal> {
    shared.storage.save(&inner.organizations).map_err(|error| {
        log::error!("cannot save: {error}");
        Refusal::message(format!("Could not save: {error}."))
    })
}

/// Checks a Profile that replaces `old` against the other Organizations. A local port `old` has
/// already may be in use: by its own cloudflared.
fn check_replacement(
    existing: &[Organization],
    old: &Organization,
    draft: &OrganizationDraft,
) -> Result<OrganizationDraft, Vec<Problem>> {
    let others: Vec<Organization> = existing
        .iter()
        .filter(|o| o.id != old.id)
        .cloned()
        .collect();
    let draft = draft.check(&others)?;
    let problems: Vec<Problem> = draft
        .connections
        .iter()
        .flat_map(|new| {
            let mine = old.connections.iter().any(|c| c.local_port == new.port());
            port_problems(Some(new), mine.then_some(new.port()))
        })
        .collect();
    if problems.is_empty() {
        Ok(draft)
    } else {
        Err(problems)
    }
}

/// A port taken by another program cannot be saved. `current` is the Connection's own port,
/// which its own cloudflared may hold.
fn port_problems(draft: Option<&ConnectionDraft>, current: Option<u16>) -> Vec<Problem> {
    match draft {
        Some(draft) if Some(draft.port()) != current && probe::port_in_use(draft.port()) => {
            vec![Problem::new(
                Field::LocalPort,
                format!("Port {} is in use by another app.", draft.port()),
            )]
        }
        _ => Vec::new(),
    }
}

fn signing_in_through(inner: &Inner, organization_id: &str, connection_id: &str) -> bool {
    inner
        .sessions
        .get(organization_id)
        .and_then(|r| r.sign_in.as_ref())
        .is_some_and(|s| s.connection_id == connection_id)
}

/// Whether another Connection of the Organization is on or on its way.
fn others_run(inner: &Inner, organization_id: &str, connection_id: &str) -> bool {
    inner.organization(organization_id).is_some_and(|o| {
        o.connections
            .iter()
            .filter(|c| c.id != connection_id)
            .filter_map(|c| inner.connections.get(&c.id))
            .any(|runtime| runtime.runner.is_some())
    })
}

fn join_all(handles: Vec<Handle>) {
    for handle in &handles {
        handle.stop();
    }
    for handle in handles {
        handle.join();
    }
}

fn sink(shared: &Arc<Shared>, connection_id: &str) -> supervisor::Sink {
    let weak: Weak<Shared> = Arc::downgrade(shared);
    let connection_id = connection_id.to_string();
    Arc::new(move |run, event| {
        if let Some(shared) = weak.upgrade() {
            Controller { shared }.on_event(&connection_id, run, event);
        }
    })
}

fn start_runner(
    inner: &mut Inner,
    shared: &Arc<Shared>,
    organization_id: &str,
    connection_id: &str,
    mode: Mode,
) {
    let organization = inner.organization(organization_id).expect("listed");
    let connection = organization.connection(connection_id).expect("listed");
    let spec = Spec {
        label: format!("{}/{}", organization.name, connection.name),
        hostname: connection.hostname.clone(),
        port: connection.local_port,
        home: home(shared, organization_id).path().to_path_buf(),
        cloudflared: shared.config.cloudflared.clone(),
    };
    let runtime = inner
        .connections
        .entry(connection_id.to_string())
        .or_default();
    let previous = runtime.take_handles();
    runtime.state = ConnectionState::Connecting;
    runtime.reason = None;
    runtime.runner = Some(supervisor::start(
        spec,
        mode,
        shared.config.timing.clone(),
        shared.config.watchdog.clone(),
        previous,
        sink(shared, connection_id),
    ));
}

/// Starts the Connections of an Organization that are switched on and not running.
fn start_switched_on(inner: &mut Inner, shared: &Arc<Shared>, organization_id: &str) {
    let ids: Vec<String> = inner
        .organization(organization_id)
        .map(|o| {
            o.connections
                .iter()
                .filter(|c| c.on)
                .map(|c| c.id.clone())
                .collect()
        })
        .unwrap_or_default();
    for id in ids {
        let runtime = inner.connections.entry(id.clone()).or_default();
        if runtime.runner.is_none() && !runtime.needs_sign_in {
            start_runner(inner, shared, organization_id, &id, Mode::Normal);
        }
    }
}

fn begin_sign_in(
    inner: &mut Inner,
    shared: &Arc<Shared>,
    notices: &mut Notices,
    organization_id: &str,
    connection_id: Option<&str>,
) -> Result<(), Refusal> {
    let organization = inner
        .organization(organization_id)
        .ok_or_else(gone)?
        .clone();
    let runtime = inner
        .sessions
        .entry(organization_id.to_string())
        .or_default();
    if runtime.sign_in.is_some() {
        return Err(Refusal::message(format!(
            "A sign-in to {} is already in progress.",
            organization.name
        )));
    }
    let target = match connection_id {
        Some(id) => organization.connection(id).ok_or_else(gone)?,
        None => organization
            .connections
            .iter()
            .find(|c| c.on)
            .unwrap_or(&organization.connections[0]),
    }
    .id
    .clone();

    let home = home(shared, organization_id);
    match home.remove_placeholder_tokens() {
        Ok(0) => {}
        Ok(count) => log::info!(
            "{}: deleted {count} placeholder organization token",
            organization.name
        ),
        Err(error) => log::warn!(
            "{}: cannot check the organization token: {error}",
            organization.name
        ),
    }

    let connection = inner
        .organization_mut(organization_id)
        .expect("listed")
        .connection_mut(&target)
        .expect("listed");
    if !connection.on {
        connection.on = true;
        save(inner, shared)?;
    }
    let runtime = inner.sessions.get_mut(organization_id).expect("listed");
    runtime.sign_in = Some(SignIn {
        connection_id: target.clone(),
        link_opened: false,
    });
    runtime.sign_in_error = None;
    inner
        .connections
        .entry(target.clone())
        .or_default()
        .needs_sign_in = false;
    log::info!("{}: sign-in started", organization.name);
    start_runner(
        inner,
        shared,
        organization_id,
        &target,
        Mode::SignIn {
            opener_path: shared.config.opener_path.clone(),
            deadline: Instant::now() + shared.config.sign_in_timeout,
        },
    );
    notices.changed();
    Ok(())
}

fn cancel(inner: &mut Inner, shared: &Arc<Shared>, organization_id: &str) {
    let Some(runtime) = inner.sessions.get_mut(organization_id) else {
        return;
    };
    let Some(sign_in) = runtime.sign_in.take() else {
        return;
    };
    runtime.session = SessionInfo::from_tokens(&home(shared, organization_id).tokens(now()));
    log::info!("sign-in cancelled");
    if let Some(connection) = inner.connections.get_mut(&sign_in.connection_id) {
        connection.stop();
    }
}

fn signed_in(inner: &mut Inner, shared: &Arc<Shared>, organization_id: &str, connection_id: &str) {
    let mut info = SessionInfo::from_tokens(&home(shared, organization_id).tokens(now()));
    if info.state != Session::Active {
        // The path works, so the Session is active even if the token file is unusual.
        info.state = Session::Active;
    }
    let organization_token = info.organization_token;
    let runtime = inner
        .sessions
        .entry(organization_id.to_string())
        .or_default();
    runtime.session = info;
    runtime.sign_in = None;
    runtime.sign_in_error = None;
    runtime.end_notified = false;
    let ids: Vec<String> = inner
        .organization(organization_id)
        .map(|o| o.connections.iter().map(|c| c.id.clone()).collect())
        .unwrap_or_default();
    for id in &ids {
        let runtime = inner.connections.entry(id.clone()).or_default();
        if id == connection_id || organization_token {
            runtime.needs_sign_in = false;
        }
    }
    start_switched_on(inner, shared, organization_id);
}

/// The Session ended: its Connections stop and wait for the person to sign in again.
fn end_session(inner: &mut Inner, notices: &mut Notices, organization_id: &str) {
    let Some(organization) = inner.organization(organization_id).cloned() else {
        return;
    };
    for connection in &organization.connections {
        let runtime = inner.connections.entry(connection.id.clone()).or_default();
        runtime.stop();
        runtime.needs_sign_in = false;
    }
    let runtime = inner
        .sessions
        .entry(organization_id.to_string())
        .or_default();
    runtime.session = SessionInfo {
        state: Session::Ended,
        ..SessionInfo::default()
    };
    runtime.sign_in = None;
    log::info!("{}: session ended", organization.name);
    if !runtime.end_notified {
        runtime.end_notified = true;
        notices.0.push(Notice::SessionEnded {
            organization: organization.name.clone(),
        });
    }
    notices.changed();
}

#[cfg(test)]
pub(crate) mod tests;
