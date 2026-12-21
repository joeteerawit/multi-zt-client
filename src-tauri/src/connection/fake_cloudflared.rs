//! A fake `cloudflared access tcp` for tests, and a fixture that sets it up.
//!
//! The fake is this test binary started again through a small shell script, which the tests
//! hand to the supervisor as the cloudflared program. It behaves like cloudflared 2026.12.2
//! and writes the same output: it listens at once, and only when a client connects does it
//! look for a token. With a valid Connection token it serves the SOCKS5 handshake. With a
//! valid organization token it gets a Connection token silently. Otherwise it starts a browser
//! sign-in: it looks for `open` on `PATH`, writes the sign-in link after the real preamble,
//! and polls with `Waiting for login...` until the test approves.
//!
//! The fake never runs `open`, even if it finds one: it only records the find in
//! `fake-found-open`, so a broken test cannot open a real browser.
//!
//! Files in the fake's `HOME` steer it:
//!
//! - `fake-approve`: the person approved in the browser. Holds `<organization token>
//!   <seconds the Connection token lives>`, the organization token being `jwt`,
//!   `not-available` or `none`.
//! - `fake-deny`: Access denies the account after the sign-in.
//! - `fake-refuse-<hostname>`: Access gives no Connection token for an organization token.
//! - `fake-offline`: every connection fails with a DNS error, like a lost network.
//! - `fake-exit`: the process exits at once with an error.
//! - `fake-link-host`: the host the sign-in link points to, instead of the hostname.
//! - `fake-verbose`: also log a token and a query string, to test redaction.
//!
//! It writes `fake-started` (one line per start) and `fake-found-open`.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::cloudflared::{Cloudflared, sha256_hex};
use crate::app::log_file::timestamp;
use crate::organization::home::tests::jwt;

/// The Access application tag the fake uses in token file names.
pub const AUD: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
/// The fake's auth domain, for the organization token file.
pub const AUTH_DOMAIN: &str = "auth.acme.example";

/// The test the fake runs as. In a normal test run it has no `access` argument and returns.
#[test]
fn fake_cloudflared_main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(start) = args.iter().position(|arg| arg == "access") {
        run(&args[start..]);
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn say(level: &str, message: &str) {
    eprintln!("{} {level} {message}", timestamp(SystemTime::now()));
}

fn value<'a>(args: &'a [String], flag: &str) -> &'a str {
    let index = args.iter().position(|arg| arg == flag).expect("flag");
    &args[index + 1]
}

fn write_private(path: &Path, contents: &[u8]) {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .expect("write a token file");
    file.write_all(contents).expect("write a token file");
}

fn run(args: &[String]) -> ! {
    let hostname = value(args, "--hostname").to_string();
    let url = value(args, "--url").to_string();
    let home = PathBuf::from(std::env::var_os("HOME").expect("HOME"));
    let mut started = OpenOptions::new()
        .append(true)
        .create(true)
        .open(home.join("fake-started"))
        .expect("fake-started");
    writeln!(started, "{}", std::process::id()).expect("fake-started");

    say("INF", &format!("Start Websocket listener host={url}"));
    if home.join("fake-exit").exists() {
        say(
            "ERR",
            r#"Error on Websocket listener error="fake: cannot start""#,
        );
        eprintln!("fake: cannot start");
        std::process::exit(1);
    }
    let listener = match TcpListener::bind(&url) {
        Ok(listener) => listener,
        Err(_) => {
            let message = format!(
                "failed to start forwarding server: listen tcp {url}: bind: address already in use"
            );
            say(
                "ERR",
                &format!(r#"Error on Websocket listener error="{message}""#),
            );
            eprintln!("{message}");
            std::process::exit(1);
        }
    };
    for stream in listener.incoming().flatten() {
        let home = home.clone();
        let hostname = hostname.clone();
        thread::spawn(move || serve(stream, &home, &hostname));
    }
    std::process::exit(0);
}

fn valid(path: &Path) -> bool {
    fs::read(path)
        .ok()
        .and_then(|jwt| crate::organization::home::read_claims(&jwt))
        .is_some_and(|claims| claims.exp > now())
}

fn serve(mut stream: TcpStream, home: &Path, hostname: &str) {
    let origin = format!("originURL=https://{hostname}");
    if home.join("fake-offline").exists() {
        say(
            "ERR",
            &format!(
                r#"failed to connect to origin error="dial tcp: lookup {hostname}: no such host" {origin}"#
            ),
        );
        return;
    }
    let tokens = home.join(".cloudflared");
    fs::create_dir_all(&tokens).expect("token dir");
    fs::set_permissions(&tokens, fs::Permissions::from_mode(0o700)).expect("token dir");
    let app = tokens.join(format!("{hostname}-{AUD}-token"));
    let organization = tokens.join(format!("{AUTH_DOMAIN}-org-token"));
    if !valid(&app) {
        let refused = home.join(format!("fake-refuse-{hostname}")).exists();
        if valid(&organization) && !refused {
            write_private(&app, jwt(now() + 3600, "sam@acme.example").as_bytes());
        } else if !transfer(home, hostname, &app, &organization) {
            return;
        }
    }
    if home.join("fake-deny").exists() {
        say(
            "ERR",
            &format!(r#"failed to connect to origin error="websocket: bad handshake" {origin}"#),
        );
        return;
    }
    if home.join("fake-verbose").exists() {
        let token = fs::read_to_string(&app).unwrap_or_default();
        say(
            "DBG",
            &format!(
                "Access Websocket request: GET /?token={token} HTTP/1.1 Cf-Access-Token: {token}"
            ),
        );
    }
    let mut request = [0u8; 3];
    if stream.read_exact(&mut request).is_ok() && request == [5, 1, 0] {
        let _ = stream.write_all(&[5, 0]);
        let mut rest = Vec::new();
        let _ = stream.read_to_end(&mut rest);
    }
}

/// cloudflared writes the sign-in link next to the token, for other waiting processes.
fn url_file(app: &Path) -> PathBuf {
    PathBuf::from(format!("{}.url", app.display()))
}

/// The browser sign-in, as `token.RunTransfer` does it.
fn transfer(home: &Path, hostname: &str, app: &Path, organization: &Path) -> bool {
    let key = format!("{:x}{:x}", std::process::id(), now());
    let host = fs::read_to_string(home.join("fake-link-host"))
        .map(|host| host.trim().to_string())
        .unwrap_or_else(|_| hostname.to_string());
    let link = format!(
        "https://{host}/cdn-cgi/access/cli?aud={AUD}&edge_token_transfer=true\
         &redirect_url=https%3A%2F%2F{hostname}%3Faud%3D{AUD}%26token%3D{key}\
         &send_org_token=true&token={key}"
    );
    write_private(&url_file(app), link.as_bytes());
    let open = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join("open"))
            .find(|candidate| candidate.is_file())
    });
    match open {
        Some(open) => {
            fs::write(
                home.join("fake-found-open"),
                open.to_string_lossy().as_bytes(),
            )
            .expect("fake-found-open");
            eprintln!(
                "A browser window should have opened at the following URL:\n\n{link}\n\n\
                 If the browser failed to open, please visit the URL above directly in your browser."
            );
        }
        None => eprintln!(
            "Please open the following URL and log in with your Cloudflare account:\n\n{link}\n\n\
             Leave cloudflared running to download the token automatically."
        ),
    }

    let approve = home.join("fake-approve");
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut said = Instant::now();
    while Instant::now() < deadline {
        if let Ok(answer) = fs::read_to_string(&approve) {
            let _ = fs::remove_file(&approve);
            let _ = fs::remove_file(url_file(app));
            let mut words = answer.split_whitespace();
            match words.next() {
                Some("jwt") => write_private(
                    organization,
                    jwt(now() + 3600, "sam@acme.example").as_bytes(),
                ),
                Some("not-available") => write_private(organization, b"not-available"),
                _ => {}
            }
            let lives: u64 = words.next().and_then(|s| s.parse().ok()).unwrap_or(3600);
            write_private(app, jwt(now() + lives, "sam@acme.example").as_bytes());
            return true;
        }
        if said.elapsed() >= Duration::from_secs(1) {
            say("INF", "Waiting for login...");
            said = Instant::now();
        }
        thread::sleep(Duration::from_millis(50));
    }
    say(
        "ERR",
        &format!(
            r#"failed to connect to origin error="failed to run transfer service: Failed to fetch resource" originURL=https://{hostname}"#
        ),
    );
    false
}

/// A directory with the fake as `bin/cloudflared`, a recording `open` in `opener/`, and
/// Organization homes.
pub struct Fixture {
    pub dir: tempfile::TempDir,
    pub cloudflared: Cloudflared,
}

impl Default for Fixture {
    fn default() -> Fixture {
        Fixture::new()
    }
}

impl Fixture {
    pub fn new() -> Fixture {
        let dir = tempfile::tempdir().expect("temp dir");
        let bin = dir.path().join("bin");
        let opener = dir.path().join("opener");
        fs::create_dir_all(&bin).unwrap();
        fs::create_dir_all(&opener).unwrap();

        let program = bin.join("cloudflared");
        test_program(
            &program,
            "connection::fake_cloudflared::fake_cloudflared_main",
        );

        let open = opener.join("open");
        fs::write(
            &open,
            format!(
                "#!/bin/sh\nprintf '%s %s\\n' \"$#\" \"$1\" >> '{}'\n",
                dir.path().join("opened").display()
            ),
        )
        .unwrap();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();

        let sha256 = sha256_hex(&program).unwrap();
        Fixture {
            dir,
            cloudflared: Cloudflared { program, sha256 },
        }
    }

    /// The watchdog helper for a [`Watchdog`](super::watchdog::Watchdog): this test binary
    /// as `automatic_proxy::tests::fake_watchdog_main`, which waits 200 ms before SIGKILL.
    pub fn watchdog_helper(&self) -> PathBuf {
        let helper = self.dir.path().join("bin").join("watchdog");
        test_program(&helper, "automatic_proxy::tests::fake_watchdog_main");
        helper
    }

    /// Makes `open` fail from now on, as when no browser can be started.
    pub fn break_open(&self) {
        let open = self.dir.path().join("opener").join("open");
        let draft = open.with_extension("tmp");
        fs::write(&draft, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&draft, fs::Permissions::from_mode(0o755)).unwrap();
        fs::rename(&draft, open).unwrap();
    }

    /// `PATH` for the app's `open`: finds the recording one.
    pub fn opener_path(&self) -> std::ffi::OsString {
        self.dir.path().join("opener").into_os_string()
    }

    /// Links the app opened, each as `<argument count> <first argument>`.
    pub fn opened(&self) -> Vec<String> {
        fs::read_to_string(self.dir.path().join("opened"))
            .map(|text| text.lines().map(String::from).collect())
            .unwrap_or_default()
    }

    /// A fresh Organization home in the fixture.
    pub fn home(&self, name: &str) -> PathBuf {
        let home = self.dir.path().join("homes").join(name);
        crate::organization::home::Home::create(home.clone()).unwrap();
        home
    }

    /// A free loopback port, given out once. It is below 49152, where macOS takes ports for
    /// outgoing connections: one of those could be taken again before the test uses it. Each
    /// test process has its own 1000 ports, so two runs at once do not meet.
    pub fn port() -> u16 {
        static NEXT: AtomicU16 = AtomicU16::new(0);
        let first = 20_000 + (std::process::id() % 29) as u16 * 1000;
        loop {
            let port = first + NEXT.fetch_add(1, Ordering::Relaxed);
            // Not by listening: a program starting right then would hold the port for a moment.
            if TcpStream::connect(("127.0.0.1", port)).is_err() {
                return port;
            }
        }
    }

    pub fn app_token(home: &Path, hostname: &str) -> PathBuf {
        home.join(".cloudflared")
            .join(format!("{hostname}-{AUD}-token"))
    }

    pub fn organization_token(home: &Path) -> PathBuf {
        home.join(".cloudflared")
            .join(format!("{AUTH_DOMAIN}-org-token"))
    }

    /// Puts a valid Connection token in place, as after an earlier sign-in.
    pub fn sign_in_before(home: &Path, hostname: &str, lives: u64) {
        write_private(
            &Fixture::app_token(home, hostname),
            jwt(now() + lives, "sam@acme.example").as_bytes(),
        );
    }

    pub fn put_organization_token(home: &Path, contents: &[u8]) {
        write_private(&Fixture::organization_token(home), contents);
    }

    pub fn valid_organization_token() -> Vec<u8> {
        jwt(now() + 3600, "sam@acme.example").into_bytes()
    }

    /// Approves the sign-in in the fake browser. The file appears with its contents, so the
    /// fake never reads it half written.
    pub fn approve(home: &Path, organization_token: &str) {
        let draft = home.join("fake-approve.tmp");
        fs::write(&draft, format!("{organization_token} 3600")).unwrap();
        fs::rename(&draft, home.join("fake-approve")).unwrap();
    }

    pub fn starts(home: &Path) -> usize {
        fs::read_to_string(home.join("fake-started"))
            .map(|text| text.lines().count())
            .unwrap_or(0)
    }
}

/// Writes an executable script at `path` that runs only the test `test` of this test binary,
/// with the script's arguments after `--`.
///
/// The app starts its programs with a cleared environment. Under a coverage run the script
/// keeps `LLVM_PROFILE_FILE`, so the profile of a test that exits normally lands next to the
/// others instead of in the current folder.
pub fn test_program(path: &Path, test: &str) {
    let exe = std::env::current_exe().expect("test binary");
    let profile = std::env::var("LLVM_PROFILE_FILE")
        .map(|file| format!("LLVM_PROFILE_FILE='{file}' "))
        .unwrap_or_default();
    fs::write(
        path,
        format!(
            "#!/bin/sh\n{profile}exec '{}' --exact {test} --nocapture --test-threads=1 -- \"$@\"\n",
            exe.display()
        ),
    )
    .unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Whether a process with this pid exists.
pub fn alive(pid: u32) -> bool {
    // SAFETY: signal 0 only checks that the process exists.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

/// Captures the app's log records in tests, so a test can check what would be written.
struct CaptureLog(std::sync::Mutex<Vec<String>>);

static CAPTURE: std::sync::OnceLock<&'static CaptureLog> = std::sync::OnceLock::new();

impl log::Log for CaptureLog {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        self.0
            .lock()
            .unwrap()
            .push(format!("{} {}", record.level(), record.args()));
    }
    fn flush(&self) {}
}

/// Starts capturing; later calls do nothing.
pub fn capture_log() {
    CAPTURE.get_or_init(|| {
        let capture: &'static CaptureLog = Box::leak(Box::new(CaptureLog(Default::default())));
        let _ = log::set_logger(capture);
        log::set_max_level(log::LevelFilter::Trace);
        capture
    });
}

/// The captured lines that contain `label`.
pub fn logged(label: &str) -> Vec<String> {
    CAPTURE.get().map_or_else(Vec::new, |capture| {
        capture
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.contains(label))
            .cloned()
            .collect()
    })
}
