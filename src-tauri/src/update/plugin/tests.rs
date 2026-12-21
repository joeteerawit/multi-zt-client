//! The plugin source against a local HTTP server, with a package signed by a throwaway key
//! (`fixtures/`): what the app does with the answers it may get, good and bad.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tauri::test::{MockRuntime, mock_builder, mock_context, noop_assets};

use super::*;

const PUBKEY: &str = include_str!("../fixtures/test-key.pub");
const PACKAGE: &[u8] = include_bytes!("../fixtures/update.app.tar.gz");
/// The throwaway key's signature of `PACKAGE`, signed for version 0.2.0.
const SIGNATURE: &str = include_str!("../fixtures/update.app.tar.gz.sig");
/// Another key's signature of the same bytes.
const OTHER_KEY: &str = include_str!("../fixtures/other-key.sig");
/// The throwaway key's signature of the same bytes, made without naming a version.
const UNVERSIONED: &str = include_str!("../fixtures/unversioned.sig");
const PACKAGE_PATH: &str = "/Multi-ZT-Client_0.2.0_aarch64.app.tar.gz";

#[derive(Clone)]
enum Reply {
    Body(Vec<u8>),
    Status(&'static str),
    /// Accepts and never answers.
    Silent,
    /// Says how long the body is, then sends that much.
    Long(u64),
    /// Sends without saying how long, until the client goes.
    Endless,
}

struct Server {
    port: u16,
    requests: Arc<Mutex<Vec<String>>>,
    /// Bytes sent by [`Reply::Long`] and [`Reply::Endless`].
    sent: Arc<AtomicU64>,
}

impl Server {
    /// Serves the routes `routes` makes from the server's base URL.
    fn start(routes: impl FnOnce(&Url) -> Vec<(&'static str, Reply)>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
        let routes: Arc<HashMap<&str, Reply>> = Arc::new(routes(&base).into_iter().collect());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let sent = Arc::new(AtomicU64::new(0));
        let log = requests.clone();
        let count = sent.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let routes = routes.clone();
                let log = log.clone();
                let count = count.clone();
                thread::spawn(move || answer(stream, &routes, &log, &count));
            }
        });
        Server {
            port,
            requests,
            sent,
        }
    }

    fn url(&self, path: &str) -> Url {
        Url::parse(&format!("http://127.0.0.1:{}{path}", self.port)).unwrap()
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

fn answer(
    mut stream: TcpStream,
    routes: &HashMap<&str, Reply>,
    log: &Mutex<Vec<String>>,
    count: &AtomicU64,
) {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).unwrap_or(0) == 0 {
            return;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head);
    let path = head.split(' ').nth(1).unwrap_or_default().to_string();
    log.lock().unwrap().push(path.clone());
    let reply = routes
        .get(path.as_str())
        .cloned()
        .unwrap_or(Reply::Status("404 Not Found"));
    let chunk = vec![0u8; 64 * 1024];
    let _ = match reply {
        Reply::Body(body) => stream
            .write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            )
            .and_then(|()| stream.write_all(&body)),
        Reply::Status(status) => stream.write_all(
            format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        ),
        Reply::Silent => {
            thread::sleep(Duration::from_secs(20));
            Ok(())
        }
        Reply::Long(length) => {
            let mut sent = 0;
            let mut result = stream.write_all(
                format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n").as_bytes(),
            );
            while result.is_ok() && sent < length {
                result = stream.write_all(&chunk);
                sent += chunk.len() as u64;
                count.store(sent, Ordering::SeqCst);
            }
            result
        }
        Reply::Endless => {
            let mut result = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
            while result.is_ok() {
                result = stream.write_all(&chunk);
                count.fetch_add(chunk.len() as u64, Ordering::SeqCst);
            }
            result
        }
    };
}

fn manifest(version: &str, package: &Url, signature: &str) -> Reply {
    Reply::Body(
        serde_json::json!({
            "version": version,
            "notes": "- Something new.\n<b>not markup</b>",
            "pub_date": "2026-12-21T12:00:00Z",
            "platforms": {
                "darwin-aarch64": { "signature": signature.trim(), "url": package.as_str() }
            }
        })
        .to_string()
        .into_bytes(),
    )
}

/// `latest.json` for `version` with `signature`, and the package it points to.
fn release(version: &'static str, signature: &'static str, package: Reply) -> Server {
    Server::start(|base| {
        let url = base.join(PACKAGE_PATH).unwrap();
        vec![
            ("/latest.json", manifest(version, &url, signature)),
            (PACKAGE_PATH, package),
        ]
    })
}

/// A Tauri app on the mock runtime, version 0.1.0, with the throwaway public key.
fn app() -> tauri::App<MockRuntime> {
    let mut context = mock_context(noop_assets());
    context.config_mut().plugins.0.insert(
        "updater".into(),
        serde_json::json!({ "pubkey": PUBKEY.trim(), "requireSignedVersion": true }),
    );
    mock_builder()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .build(context)
        .expect("a mock app")
}

/// An app 0.1.0 installed in a folder of its own.
struct Installed {
    dir: tempfile::TempDir,
}

impl Installed {
    fn new() -> Installed {
        let dir = tempfile::tempdir().unwrap();
        let macos = dir.path().join("Multi ZT Client.app/Contents/MacOS");
        fs::create_dir_all(&macos).unwrap();
        fs::write(macos.join("multi-zt-client"), "#!/bin/sh\necho 0.1.0\n").unwrap();
        Installed { dir }
    }

    fn binary(&self) -> PathBuf {
        self.dir
            .path()
            .join("Multi ZT Client.app/Contents/MacOS/multi-zt-client")
    }

    fn version(&self) -> String {
        fs::read_to_string(self.binary()).unwrap()
    }
}

/// Wide apart from the times the tests allow, because a CI machine can stall for seconds.
fn limits() -> Limits {
    Limits {
        check_time: Duration::from_secs(5),
        download_time: Duration::from_secs(60),
        package_bytes: 1024 * 1024,
    }
}

fn source(server: &Server, installed: &Installed) -> (tauri::App<MockRuntime>, PluginSource) {
    let app = app();
    let source = PluginSource::new(
        app.handle(),
        Some(server.url("/latest.json")),
        installed.binary(),
        limits(),
    )
    .unwrap();
    (app, source)
}

fn found(server: &Server, installed: &Installed) -> Box<dyn Release> {
    let (_app, source) = source(server, installed);
    source.check().unwrap().expect("a newer release")
}

fn failed<T>(result: Result<T, Failure>) -> Failure {
    match result {
        Ok(_) => panic!("expected a failure"),
        Err(failure) => failure,
    }
}

#[test]
fn a_newer_release_is_downloaded_checked_and_installed_in_place_of_the_app() {
    let server = release("0.2.0", SIGNATURE, Reply::Body(PACKAGE.to_vec()));
    let installed = Installed::new();

    let release = found(&server, &installed);
    assert_eq!(release.version(), "0.2.0");
    assert_eq!(release.notes(), "- Something new.\n<b>not markup</b>");
    let package = release.download().expect("downloads");
    assert_eq!(
        installed.version(),
        "#!/bin/sh\necho 0.1.0\n",
        "nothing installed yet"
    );

    package.install().expect("installs");

    assert_eq!(installed.version(), "#!/bin/sh\necho 0.2.0\n");
    assert_eq!(server.requests(), ["/latest.json", PACKAGE_PATH]);
}

#[test]
fn the_same_or_an_older_version_is_not_offered() {
    for version in ["0.1.0", "0.0.9", "v0.1.0"] {
        let server = release(version, SIGNATURE, Reply::Body(PACKAGE.to_vec()));
        let installed = Installed::new();
        let (_app, source) = source(&server, &installed);
        assert!(source.check().unwrap().is_none(), "{version}");
        assert_eq!(server.requests(), ["/latest.json"], "no download");
    }
}

#[test]
fn a_package_signed_with_another_key_is_never_installed() {
    let server = release("0.2.0", OTHER_KEY, Reply::Body(PACKAGE.to_vec()));
    let installed = Installed::new();

    let failure = failed(found(&server, &installed).download());

    assert!(
        failure.message.contains("signature does not match"),
        "{failure:?}"
    );
    assert!(!failure.unreachable);
    assert_eq!(installed.version(), "#!/bin/sh\necho 0.1.0\n");
}

#[test]
fn a_changed_package_is_never_installed() {
    let mut tampered = PACKAGE.to_vec();
    let middle = tampered.len() / 2;
    tampered[middle] ^= 0x01;
    let server = release("0.2.0", SIGNATURE, Reply::Body(tampered));
    let installed = Installed::new();

    let failure = failed(found(&server, &installed).download());

    assert!(
        failure.message.contains("signature does not match"),
        "{failure:?}"
    );
    assert_eq!(installed.version(), "#!/bin/sh\necho 0.1.0\n");
}

#[test]
fn a_package_signed_for_another_version_is_never_installed() {
    // A changed latest.json pairs a higher number with the package of 0.2.0.
    let server = release("0.3.0", SIGNATURE, Reply::Body(PACKAGE.to_vec()));
    let installed = Installed::new();

    let failure = failed(found(&server, &installed).download());

    assert!(
        failure.message.contains("signature does not match"),
        "{failure:?}"
    );
    assert_eq!(installed.version(), "#!/bin/sh\necho 0.1.0\n");
}

#[test]
fn a_package_signed_without_a_version_is_never_installed() {
    // Without `requireSignedVersion`, such a signature would let a changed latest.json offer an
    // older package under a newer number.
    let server = release("0.2.0", UNVERSIONED, Reply::Body(PACKAGE.to_vec()));
    let installed = Installed::new();

    let failure = failed(found(&server, &installed).download());

    assert!(
        failure.message.contains("signature does not match"),
        "{failure:?}"
    );
    assert_eq!(installed.version(), "#!/bin/sh\necho 0.1.0\n");
}

#[test]
fn a_package_bigger_than_the_limit_is_not_downloaded() {
    for reply in [Reply::Long(64 * 1024 * 1024), Reply::Endless] {
        let server = release("0.2.0", SIGNATURE, reply);
        let installed = Installed::new();

        let failure = failed(found(&server, &installed).download());

        assert_eq!(
            failure.message,
            "Version 0.2.0 was not downloaded: it is larger than 1 MB."
        );
        // The limit is 1 MB; what is on its way in the buffers comes on top.
        let sent = server.sent.load(Ordering::SeqCst);
        assert!(
            sent < 16 * 1024 * 1024,
            "stops at the limit, not after {sent} bytes"
        );
    }
}

#[test]
fn no_release_yet_bad_json_and_a_missing_platform_are_explained() {
    let installed = Installed::new();
    let cases = [
        (Reply::Status("404 Not Found"), "No published release was found.", true),
        (
            Reply::Body(b"<html>not json</html>".to_vec()),
            "Could not check for updates: the release information is damaged.",
            false,
        ),
        (
            Reply::Body(br#"{"version": "0.2.0"}"#.to_vec()),
            "Could not check for updates: the release information is damaged.",
            false,
        ),
        (
            Reply::Body(
                br#"{"version": "0.2.0", "platforms": {"windows-x86_64": {"signature": "x", "url": "https://example.com/a"}}}"#
                    .to_vec(),
            ),
            "The newest release has no download for this Mac.",
            false,
        ),
    ];
    for (reply, message, unreachable) in cases {
        let server = Server::start(|_| vec![("/latest.json", reply)]);
        let (_app, source) = source(&server, &installed);
        let failure = failed(source.check());
        assert_eq!(failure.message, message);
        assert_eq!(failure.unreachable, unreachable, "{message}");
    }
}

#[test]
fn offline_and_a_server_that_does_not_answer_are_tried_again_later() {
    let installed = Installed::new();
    // Nothing listens on a port that was just closed.
    let closed = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let app = app();
    let offline = PluginSource::new(
        app.handle(),
        Some(Url::parse(&format!("http://127.0.0.1:{closed}/latest.json")).unwrap()),
        installed.binary(),
        limits(),
    )
    .unwrap();
    let failure = failed(offline.check());
    assert_eq!(
        failure.message,
        "Could not check for updates: GitHub could not be reached. Is the Mac online?"
    );
    assert!(failure.unreachable);

    let silent = Server::start(|_| vec![("/latest.json", Reply::Silent)]);
    let (_app, source) = source(&silent, &installed);
    let started = Instant::now();
    let failure = failed(source.check());
    assert_eq!(
        failure.message,
        "Could not check for updates: GitHub did not answer in time."
    );
    assert!(failure.unreachable);
    assert!(started.elapsed() < Duration::from_secs(15));
}

#[test]
fn a_debug_build_checks_only_where_the_variable_points() {
    let blocked = debug_endpoint(None).unwrap_err();
    assert!(!blocked.misplaced);
    assert!(
        blocked.reason.contains(ENDPOINT_VARIABLE),
        "{}",
        blocked.reason
    );
    assert!(debug_endpoint(Some("not a url".as_ref())).is_err());
    assert_eq!(
        debug_endpoint(Some("http://127.0.0.1:8123/latest.json".as_ref()))
            .unwrap()
            .as_str(),
        "http://127.0.0.1:8123/latest.json"
    );
}

#[test]
fn a_package_that_cannot_be_fetched_is_tried_again_later() {
    let installed = Installed::new();
    // Nothing listens on a port that was just closed.
    let closed = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let missing = Server::start(|base| {
        let url = base.join(PACKAGE_PATH).unwrap();
        vec![("/latest.json", manifest("0.2.0", &url, SIGNATURE))]
    });
    let offline = Server::start(|_| {
        let url = Url::parse(&format!("http://127.0.0.1:{closed}{PACKAGE_PATH}")).unwrap();
        vec![("/latest.json", manifest("0.2.0", &url, SIGNATURE))]
    });

    let failure = failed(found(&missing, &installed).download());
    assert!(
        failure
            .message
            .starts_with("Version 0.2.0 could not be downloaded (")
            && failure.message.contains("404"),
        "{failure:?}"
    );
    assert!(failure.unreachable);

    let failure = failed(found(&offline, &installed).download());
    assert_eq!(
        failure.message,
        "Version 0.2.0 could not be downloaded: GitHub could not be reached."
    );
    assert!(failure.unreachable);
    assert_eq!(installed.version(), "#!/bin/sh\necho 0.1.0\n");
}

#[test]
fn a_download_that_stalls_is_given_up_and_tried_again_later() {
    let server = release("0.2.0", SIGNATURE, Reply::Silent);
    let installed = Installed::new();
    let app = app();
    // The server never answers, so any limit is reached; a short one keeps the test short.
    let limits = Limits {
        download_time: Duration::from_secs(1),
        ..limits()
    };
    let source = PluginSource::new(
        app.handle(),
        Some(server.url("/latest.json")),
        installed.binary(),
        limits,
    )
    .unwrap();
    let release = source.check().unwrap().expect("a newer release");

    let failure = failed(release.download());

    assert_eq!(
        failure.message,
        "Version 0.2.0 could not be downloaded in time."
    );
    assert!(failure.unreachable);
}

#[test]
fn long_notes_are_cut_and_the_release_page_has_the_rest() {
    // Three bytes a character, so a cut by bytes would split one.
    let notes = "€".repeat(MAX_NOTES + 10);
    let server = Server::start(|base| {
        let url = base.join(PACKAGE_PATH).unwrap();
        let manifest = serde_json::json!({
            "version": "0.2.0",
            "notes": notes,
            "platforms": {
                "darwin-aarch64": { "signature": SIGNATURE.trim(), "url": url.as_str() }
            }
        });
        vec![(
            "/latest.json",
            Reply::Body(manifest.to_string().into_bytes()),
        )]
    });
    let installed = Installed::new();

    let shown = found(&server, &installed).notes();

    assert_eq!(shown.chars().count(), MAX_NOTES + 1);
    assert!(shown.ends_with("€…"), "{}", &shown[shown.len() - 12..]);
}
