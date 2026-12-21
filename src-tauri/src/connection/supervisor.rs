//! One cloudflared process per Connection that is on: starts it, watches it, restarts it, and
//! stops it.
//!
//! A runner thread owns the process. It checks the port and the binary's checksum before every
//! start, reads cloudflared's output, and proves the path with a SOCKS5 handshake
//! (see [`probe`]). The person's switch decides whether a runner exists; the runner decides the
//! state in between:
//!
//! - Connecting until the first handshake passes, then On. Afterwards a handshake every
//!   `health_interval`; a failure means Reconnecting and retries with backoff up to
//!   `max_backoff`, forever, because cloudflared does not retry by itself after a network
//!   error.
//! - A process that exits is started again with backoff. After five exits in a row without
//!   reaching On, the runner gives up: Failed, with the reason.
//! - A sign-in link in the output means cloudflared wants a browser. Unless the person just
//!   clicked Sign In, the runner stops the process and reports that a sign-in is needed. During
//!   a sign-in it checks the link and opens it once in the default browser.

use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use url::Url;

use super::ConnectionState;
use super::cloudflared::Cloudflared;
use super::output::{self, Line, Reader};
use super::probe;
use super::watchdog::Watchdog;

/// What a runner needs to start cloudflared for one Connection.
#[derive(Debug, Clone)]
pub struct Spec {
    /// `Organization/Connection`, for the log.
    pub label: String,
    pub hostname: String,
    pub port: u16,
    /// The Organization's own `HOME`.
    pub home: PathBuf,
    pub cloudflared: Cloudflared,
}

#[derive(Debug, Clone)]
pub enum Mode {
    Normal,
    /// The person clicked Sign In. The sign-in link is opened with `open`, found through
    /// `opener_path`, and the sign-in must finish before `deadline`.
    SignIn {
        opener_path: OsString,
        deadline: Instant,
    },
}

#[derive(Debug, Clone)]
pub struct Timing {
    pub probe_timeout: Duration,
    pub health_interval: Duration,
    pub first_backoff: Duration,
    pub max_backoff: Duration,
    /// How long a stopped cloudflared gets between SIGTERM and SIGKILL.
    pub stop_grace: Duration,
    /// The wait between starting cloudflared and the first handshake.
    pub start_delay: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            probe_timeout: Duration::from_secs(20),
            health_interval: Duration::from_secs(30),
            first_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(30),
            stop_grace: Duration::from_secs(2),
            start_delay: Duration::from_millis(300),
        }
    }
}

/// Exits in a row without reaching On before the runner gives up.
pub const MAX_EXITS: u32 = 5;

/// What a runner reports. Every runner ends with exactly one `Stopped`, after any of the
/// final events (`NeedsSignIn`, `SignInFailed`, `Failed`, `PortInUse`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    State(ConnectionState),
    /// The sign-in page is open in the browser.
    SignInLinkOpened,
    /// The sign-in finished and the path works. The runner carries on as a normal one.
    SignedIn,
    /// cloudflared asked for a browser sign-in outside a sign-in. The process is stopped.
    NeedsSignIn,
    SignInFailed(String),
    Failed(String),
    PortInUse,
    Stopped,
}

/// Receives a runner's events, with the runner's number.
pub type Sink = Arc<dyn Fn(u64, Event) + Send + Sync>;

/// Owns a runner. Dropping it stops the runner without waiting.
pub struct Handle {
    run: u64,
    pid: Arc<AtomicU32>,
    messages: Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

impl Handle {
    /// The runner's number, which its events carry.
    pub fn run(&self) -> u64 {
        self.run
    }

    /// The pid of the current cloudflared process, if one runs.
    pub fn pid(&self) -> Option<u32> {
        Some(self.pid.load(Ordering::SeqCst)).filter(|pid| *pid != 0)
    }

    /// Asks the runner to stop its process. Does not wait.
    pub fn stop(&self) {
        let _ = self.messages.send(Message::Stop);
    }

    /// Stops the runner and waits until its process is gone.
    pub fn join(mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.stop();
    }
}

static RUNS: AtomicU64 = AtomicU64::new(1);

/// Starts a runner. It first waits until the `previous` runners of the Connection are gone,
/// so a restart on the same port does not find the port taken by an old process.
pub fn start(
    spec: Spec,
    mode: Mode,
    timing: Timing,
    watchdog: Option<Arc<Watchdog>>,
    previous: Vec<Handle>,
    sink: Sink,
) -> Handle {
    let run = RUNS.fetch_add(1, Ordering::SeqCst);
    let pid = Arc::new(AtomicU32::new(0));
    let (messages, inbox) = mpsc::channel();
    let runner = Runner {
        run,
        spec,
        mode,
        timing,
        watchdog,
        sink,
        pid: pid.clone(),
        messages: messages.clone(),
        inbox,
        generation: 0,
    };
    let thread = thread::Builder::new()
        .name(format!("runner-{run}"))
        .spawn(move || {
            for handle in previous {
                handle.join();
            }
            runner.run();
        })
        .expect("start a runner thread");
    Handle {
        run,
        pid,
        messages,
        thread: Some(thread),
    }
}

enum Message {
    Stop,
    /// A line of output from the process of a generation.
    Line(u64, String),
    /// A handshake result for the process of a generation.
    Probe(u64, io::Result<()>),
}

/// Why the watch of one process ended.
enum Outcome {
    Stop,
    /// Stop the process and end the runner with this event.
    End(Event),
    Exited,
}

struct Runner {
    run: u64,
    spec: Spec,
    mode: Mode,
    timing: Timing,
    watchdog: Option<Arc<Watchdog>>,
    sink: Sink,
    pid: Arc<AtomicU32>,
    messages: Sender<Message>,
    inbox: Receiver<Message>,
    /// Counts processes, so late lines and results of an earlier one are ignored.
    generation: u64,
}

/// What the runner knows about the current process.
#[derive(Default)]
struct Watch {
    reader: Reader,
    on: bool,
    reached_on: bool,
    last_error: Option<String>,
    port_taken: bool,
    link_opened: bool,
    probing: bool,
    next_probe: Option<Instant>,
    /// Handshakes that failed in a row.
    failures: u32,
}

/// How often the runner looks at the process when nothing else happens.
const POLL: Duration = Duration::from_millis(100);

impl Runner {
    fn emit(&self, event: Event) {
        (self.sink)(self.run, event);
    }

    fn run(mut self) {
        let label = self.spec.label.clone();
        let mut ever_on = false;
        let mut exits = 0;
        let mut backoff = self.timing.first_backoff;
        let mut state = ConnectionState::Off;
        let mut set_state = |runner: &Runner, new: ConnectionState| {
            if state != new {
                state = new;
                runner.emit(Event::State(new));
            }
        };

        loop {
            if probe::port_in_use(self.spec.port) {
                log::warn!("[{label}] port {} is in use; not starting", self.spec.port);
                self.emit(Event::PortInUse);
                break;
            }
            if let Err(reason) = self.spec.cloudflared.verify() {
                log::error!("[{label}] {reason}");
                self.emit(Event::Failed(reason));
                break;
            }
            let mut child = match self.spawn() {
                Ok(child) => child,
                Err(error) => {
                    log::error!("[{label}] cloudflared did not start: {error}");
                    self.emit(Event::Failed(format!(
                        "cloudflared did not start: {error}."
                    )));
                    break;
                }
            };
            set_state(
                &self,
                if ever_on {
                    ConnectionState::Reconnecting
                } else {
                    ConnectionState::Connecting
                },
            );

            let mut watch = Watch {
                next_probe: Some(Instant::now() + self.timing.start_delay),
                ..Watch::default()
            };
            let outcome = self.watch(&mut child, &mut watch, &mut set_state);
            if watch.reached_on {
                ever_on = true;
                exits = 0;
                backoff = self.timing.first_backoff;
            }
            match outcome {
                Outcome::Stop => {
                    self.stop_process(&mut child);
                    break;
                }
                Outcome::End(event) => {
                    self.stop_process(&mut child);
                    self.emit(event);
                    break;
                }
                Outcome::Exited => {
                    self.forget(&child);
                    if let Some(Outcome::Stop) = self.drain(&mut watch, Duration::from_millis(200))
                    {
                        break;
                    }
                    log::warn!("[{label}] cloudflared exited");
                    if watch.port_taken {
                        self.emit(Event::PortInUse);
                        break;
                    }
                    let reason = output::reason(
                        watch.last_error.as_deref(),
                        &self.spec.hostname,
                        watch.link_opened,
                    );
                    if matches!(self.mode, Mode::SignIn { .. }) {
                        self.emit(Event::SignInFailed(reason));
                        break;
                    }
                    if !watch.reached_on {
                        exits += 1;
                    }
                    if exits >= MAX_EXITS {
                        log::error!("[{label}] cloudflared exited {exits} times in a row");
                        self.emit(Event::Failed(reason));
                        break;
                    }
                    set_state(
                        &self,
                        if ever_on {
                            ConnectionState::Reconnecting
                        } else {
                            ConnectionState::Connecting
                        },
                    );
                    if self.wait(backoff) {
                        break;
                    }
                    backoff = (backoff * 2).min(self.timing.max_backoff);
                }
            }
        }
        self.emit(Event::Stopped);
    }

    fn spawn(&mut self) -> io::Result<Child> {
        let mut child = self
            .spec
            .cloudflared
            .access_tcp(&self.spec.home, &self.spec.hostname, self.spec.port)
            .spawn()?;
        self.generation += 1;
        let pid = child.id();
        self.pid.store(pid, Ordering::SeqCst);
        if let Some(watchdog) = &self.watchdog {
            watchdog.watch(pid);
        }
        log::info!(
            "[{}] cloudflared started, pid {pid}, port {}",
            self.spec.label,
            self.spec.port
        );
        let out: [Option<Box<dyn Read + Send>>; 2] = [
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
        ];
        for stream in out.into_iter().flatten() {
            let messages = self.messages.clone();
            let generation = self.generation;
            thread::spawn(move || {
                for line in BufReader::new(stream).lines() {
                    let Ok(line) = line else { break };
                    if messages.send(Message::Line(generation, line)).is_err() {
                        break;
                    }
                }
            });
        }
        Ok(child)
    }

    /// Watches one process until it exits, is stopped, or the runner must end.
    fn watch(
        &mut self,
        child: &mut Child,
        watch: &mut Watch,
        set_state: &mut impl FnMut(&Runner, ConnectionState),
    ) -> Outcome {
        loop {
            if !matches!(child.try_wait(), Ok(None)) {
                return Outcome::Exited;
            }
            let now = Instant::now();
            if let Mode::SignIn { deadline, .. } = self.mode
                && now >= deadline
                && !watch.probing
            {
                return Outcome::End(Event::SignInFailed(
                    "The sign-in did not finish in time. Try again.".to_string(),
                ));
            }
            if !watch.probing && watch.next_probe.is_some_and(|at| at <= now) {
                self.start_probe(watch);
            }
            let wait = watch
                .next_probe
                .filter(|_| !watch.probing)
                .map_or(POLL, |at| at.saturating_duration_since(now).min(POLL));
            match self.inbox.recv_timeout(wait) {
                Ok(Message::Stop) => return Outcome::Stop,
                Ok(Message::Line(generation, line)) if generation == self.generation => {
                    if let Some(outcome) = self.read_line(watch, &line) {
                        return outcome;
                    }
                }
                Ok(Message::Probe(generation, result)) if generation == self.generation => {
                    watch.probing = false;
                    match result {
                        Ok(()) => {
                            if let Mode::SignIn { .. } = self.mode {
                                log::info!("[{}] signed in", self.spec.label);
                                self.mode = Mode::Normal;
                                self.emit(Event::SignedIn);
                            }
                            if !watch.on {
                                log::info!("[{}] on", self.spec.label);
                            }
                            watch.on = true;
                            watch.reached_on = true;
                            watch.failures = 0;
                            set_state(self, ConnectionState::On);
                            watch.next_probe = Some(Instant::now() + self.timing.health_interval);
                        }
                        Err(error) => {
                            // Refused means cloudflared does not listen yet: not a failure of
                            // the sign-in, only of the timing.
                            let not_listening = error.kind() == io::ErrorKind::ConnectionRefused;
                            if let (Mode::SignIn { deadline, .. }, false) =
                                (&self.mode, not_listening)
                            {
                                let deadline = *deadline;
                                if let Some(Outcome::Stop) =
                                    self.drain(watch, Duration::from_millis(300))
                                {
                                    return Outcome::Stop;
                                }
                                let reason = if Instant::now() >= deadline {
                                    "The sign-in did not finish in time. Try again.".to_string()
                                } else {
                                    output::reason(
                                        watch.last_error.as_deref(),
                                        &self.spec.hostname,
                                        watch.link_opened,
                                    )
                                };
                                log::warn!("[{}] sign-in failed: {reason}", self.spec.label);
                                return Outcome::End(Event::SignInFailed(reason));
                            }
                            log::info!("[{}] handshake failed: {error}", self.spec.label);
                            if watch.on {
                                watch.on = false;
                                set_state(self, ConnectionState::Reconnecting);
                            }
                            watch.failures += 1;
                            let delay = self.next_delay(watch.failures);
                            watch.next_probe = Some(Instant::now() + delay);
                        }
                    }
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Outcome::Stop,
            }
        }
    }

    /// The handshake backoff: doubles from `first_backoff` up to `max_backoff` with each
    /// failure in a row, and starts over once a handshake passes.
    fn next_delay(&self, failures: u32) -> Duration {
        let factor = 2u32.saturating_pow(failures.saturating_sub(1).min(16));
        (self.timing.first_backoff * factor).min(self.timing.max_backoff)
    }

    fn start_probe(&mut self, watch: &mut Watch) {
        watch.probing = true;
        watch.next_probe = None;
        let timeout = match self.mode {
            Mode::SignIn { deadline, .. } => deadline.saturating_duration_since(Instant::now()),
            Mode::Normal => self.timing.probe_timeout,
        };
        let messages = self.messages.clone();
        let generation = self.generation;
        let port = self.spec.port;
        thread::spawn(move || {
            let result = probe::socks_handshake(port, timeout);
            let _ = messages.send(Message::Probe(generation, result));
        });
    }

    /// Handles a line of output. Returns an outcome if the runner must stop the process.
    fn read_line(&mut self, watch: &mut Watch, line: &str) -> Option<Outcome> {
        let (kind, logged) = watch.reader.read(line);
        if !logged.is_empty() {
            log::info!("[{}] {logged}", self.spec.label);
        }
        match kind {
            Line::SignInLink(link) => match &self.mode {
                Mode::Normal => {
                    log::warn!(
                        "[{}] cloudflared asks for a browser sign-in; stopped it",
                        self.spec.label
                    );
                    Some(Outcome::End(Event::NeedsSignIn))
                }
                Mode::SignIn { .. } if watch.link_opened => {
                    log::info!("[{}] new sign-in link; not opened again", self.spec.label);
                    None
                }
                Mode::SignIn { opener_path, .. } => {
                    if !link_is_for(&link, &self.spec.hostname) {
                        let reason = format!(
                            "The sign-in page is not on {}, so it was not opened.",
                            self.spec.hostname
                        );
                        log::warn!("[{}] {reason}", self.spec.label);
                        return Some(Outcome::End(Event::SignInFailed(reason)));
                    }
                    match open_in_browser(&link, opener_path) {
                        Ok(()) => {
                            log::info!("[{}] opened the sign-in page", self.spec.label);
                            watch.link_opened = true;
                            self.emit(Event::SignInLinkOpened);
                            None
                        }
                        Err(error) => {
                            log::error!("[{}] cannot open the browser: {error}", self.spec.label);
                            Some(Outcome::End(Event::SignInFailed(format!(
                                "The browser did not open: {error}."
                            ))))
                        }
                    }
                }
            },
            Line::PortInUse => {
                watch.port_taken = true;
                None
            }
            Line::Error(error) => {
                watch.last_error = Some(error);
                None
            }
            Line::Other => None,
        }
    }

    /// Reads the lines that are still coming for `time`, so the reason for a failure is known.
    fn drain(&mut self, watch: &mut Watch, time: Duration) -> Option<Outcome> {
        let deadline = Instant::now() + time;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.inbox.recv_timeout(left) {
                Ok(Message::Stop) => return Some(Outcome::Stop),
                Ok(Message::Line(generation, line)) if generation == self.generation => {
                    // A link while draining changes nothing: the process is already done.
                    let _ = self.read_line_quietly(watch, &line);
                }
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    }

    fn read_line_quietly(&mut self, watch: &mut Watch, line: &str) -> Line {
        let (kind, logged) = watch.reader.read(line);
        if !logged.is_empty() {
            log::info!("[{}] {logged}", self.spec.label);
        }
        match &kind {
            Line::PortInUse => watch.port_taken = true,
            Line::Error(error) => watch.last_error = Some(error.clone()),
            _ => {}
        }
        kind
    }

    /// Waits before the next start. Returns true if the runner was stopped meanwhile.
    fn wait(&self, time: Duration) -> bool {
        let deadline = Instant::now() + time;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.inbox.recv_timeout(left) {
                Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => return true,
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => return false,
            }
        }
    }

    /// SIGTERM, then SIGKILL after `stop_grace`.
    fn stop_process(&self, child: &mut Child) {
        let pid = child.id();
        if matches!(child.try_wait(), Ok(None)) {
            // SAFETY: kill only sends a signal to our own child, which has not been reaped.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
            let deadline = Instant::now() + self.timing.stop_grace;
            while Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
                thread::sleep(Duration::from_millis(20));
            }
            if matches!(child.try_wait(), Ok(None)) {
                log::warn!(
                    "[{}] cloudflared ignored SIGTERM; killing it",
                    self.spec.label
                );
                let _ = child.kill();
            }
        }
        let _ = child.wait();
        self.forget(child);
        log::info!("[{}] cloudflared stopped, pid {pid}", self.spec.label);
    }

    fn forget(&self, child: &Child) {
        self.pid.store(0, Ordering::SeqCst);
        if let Some(watchdog) = &self.watchdog {
            watchdog.forget(child.id());
        }
    }
}

/// A sign-in link is opened only if it is an https page on the Connection's own hostname.
pub fn link_is_for(link: &str, hostname: &str) -> bool {
    Url::parse(link).is_ok_and(|url| {
        url.scheme() == "https"
            && url
                .host_str()
                .is_some_and(|host| host.eq_ignore_ascii_case(hostname))
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
    })
}

/// Opens the link in the default browser with `open`, found through `path`. The link is one
/// argument and is never logged. Also opens web apps.
pub(crate) fn open_in_browser(link: &str, path: &OsStr) -> io::Result<()> {
    let status = Command::new("open")
        .arg(link)
        .env("PATH", path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("open exited with {status}")))
    }
}

#[cfg(test)]
mod tests;
