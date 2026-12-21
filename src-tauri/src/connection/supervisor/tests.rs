//! The supervisor against the fake cloudflared in `connection::fake_cloudflared`.

use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::connection::fake_cloudflared::{Fixture, alive, capture_log, logged};

const HOST: &str = "connect-nonprod.acme.example";

fn timing() -> Timing {
    Timing {
        probe_timeout: Duration::from_secs(3),
        health_interval: Duration::from_millis(200),
        first_backoff: Duration::from_millis(50),
        max_backoff: Duration::from_millis(400),
        stop_grace: Duration::from_secs(1),
        start_delay: Duration::from_millis(100),
    }
}

/// The events of one runner, in order.
#[derive(Clone, Default)]
struct Events(Arc<(Mutex<Vec<Event>>, Condvar)>);

impl Events {
    fn sink(&self) -> Sink {
        let events = self.clone();
        Arc::new(move |_, event| {
            let (list, changed) = &*events.0;
            list.lock().unwrap().push(event);
            changed.notify_all();
        })
    }

    fn all(&self) -> Vec<Event> {
        self.0.0.lock().unwrap().clone()
    }

    /// Waits until `event` has been reported, at most `limit`.
    fn wait_for(&self, event: &Event, limit: Duration) -> bool {
        self.wait_until(limit, |events| events.contains(event))
    }

    fn wait_until(&self, limit: Duration, done: impl Fn(&[Event]) -> bool) -> bool {
        let (list, changed) = &*self.0;
        let deadline = Instant::now() + limit;
        let mut events = list.lock().unwrap();
        while !done(&events) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            events = changed.wait_timeout(events, left).unwrap().0;
        }
        true
    }
}

struct Case {
    fixture: Fixture,
    home: PathBuf,
    port: u16,
    label: String,
}

impl Case {
    fn new(label: &str) -> Case {
        capture_log();
        let fixture = Fixture::new();
        let home = fixture.home("acme");
        Case {
            fixture,
            home,
            port: Fixture::port(),
            label: format!("Acme/{label}"),
        }
    }

    fn spec(&self) -> Spec {
        Spec {
            label: self.label.clone(),
            hostname: HOST.into(),
            port: self.port,
            home: self.home.clone(),
            cloudflared: self.fixture.cloudflared.clone(),
        }
    }

    fn start(&self, mode: Mode) -> (Handle, Events) {
        let events = Events::default();
        let handle = start(self.spec(), mode, timing(), None, Vec::new(), events.sink());
        (handle, events)
    }

    fn sign_in_mode(&self, time: Duration) -> Mode {
        Mode::SignIn {
            opener_path: self.fixture.opener_path(),
            deadline: Instant::now() + time,
        }
    }
}

const LONG: Duration = Duration::from_secs(60);

#[test]
fn starts_and_reports_on_with_a_token() {
    let case = Case::new("start");
    Fixture::sign_in_before(&case.home, HOST, 3600);

    let (handle, events) = case.start(Mode::Normal);

    assert!(
        events.wait_for(&Event::State(ConnectionState::On), LONG),
        "{:?}",
        events.all()
    );
    assert_eq!(
        events.all()[..2],
        [
            Event::State(ConnectionState::Connecting),
            Event::State(ConnectionState::On)
        ]
    );
    assert!(case.fixture.opened().is_empty());
    handle.join();
}

#[test]
fn opens_the_sign_in_link_once_during_a_sign_in() {
    let case = Case::new("sign-in");

    let (handle, events) = case.start(case.sign_in_mode(LONG));

    assert!(
        events.wait_for(&Event::SignInLinkOpened, LONG),
        "{:?}",
        events.all()
    );
    let opened = case.fixture.opened();
    assert_eq!(opened.len(), 1, "{opened:?}");
    let (count, link) = opened[0].split_once(' ').unwrap();
    assert_eq!(count, "1", "the link is one argument");
    assert!(
        link.starts_with(&format!("https://{HOST}/cdn-cgi/access/cli?")),
        "{link}"
    );

    Fixture::approve(&case.home, "jwt");
    assert!(
        events.wait_for(&Event::SignedIn, LONG),
        "{:?}",
        events.all()
    );
    assert!(events.wait_for(&Event::State(ConnectionState::On), LONG));
    assert!(Fixture::app_token(&case.home, HOST).exists());
    assert_eq!(case.fixture.opened().len(), 1);
    assert!(!case.home.join("fake-found-open").exists());
    handle.join();
}

#[test]
fn never_opens_a_browser_outside_a_sign_in() {
    let case = Case::new("no-browser");

    let (handle, events) = case.start(Mode::Normal);

    assert!(events.wait_for(&Event::Stopped, LONG), "{:?}", events.all());
    assert!(events.all().contains(&Event::NeedsSignIn));
    assert!(case.fixture.opened().is_empty(), "the app opened a link");
    assert!(
        !case.home.join("fake-found-open").exists(),
        "cloudflared could find `open` on its PATH"
    );
    assert_eq!(handle.pid(), None);
    handle.join();
}

#[test]
fn does_not_open_a_link_to_another_host() {
    let case = Case::new("other-host");
    fs::write(case.home.join("fake-link-host"), "login.globex.example").unwrap();

    let (handle, events) = case.start(case.sign_in_mode(LONG));

    assert!(events.wait_for(&Event::Stopped, LONG), "{:?}", events.all());
    assert!(
        events.all().contains(&Event::SignInFailed(format!(
            "The sign-in page is not on {HOST}, so it was not opened."
        ))),
        "{:?}",
        events.all()
    );
    assert!(case.fixture.opened().is_empty());
    handle.join();
}

#[test]
fn a_sign_in_times_out() {
    let case = Case::new("timeout");

    let (handle, events) = case.start(case.sign_in_mode(Duration::from_secs(2)));

    assert!(events.wait_for(&Event::Stopped, LONG), "{:?}", events.all());
    assert!(
        events.all().contains(&Event::SignInFailed(
            "The sign-in did not finish in time. Try again.".into()
        )),
        "{:?}",
        events.all()
    );
    handle.join();
}

#[test]
fn a_cloudflared_that_exits_during_a_sign_in_ends_it_with_why() {
    let case = Case::new("sign-in-exit");
    fs::write(case.home.join("fake-exit"), "").unwrap();

    let (handle, events) = case.start(case.sign_in_mode(LONG));

    assert!(events.wait_for(&Event::Stopped, LONG), "{:?}", events.all());
    let failed: Vec<Event> = events
        .all()
        .into_iter()
        .filter(|event| matches!(event, Event::SignInFailed(_)))
        .collect();
    let [Event::SignInFailed(reason)] = failed.as_slice() else {
        panic!("{:?}", events.all())
    };
    assert!(reason.contains("fake: cannot start"), "{reason}");
    assert_eq!(Fixture::starts(&case.home), 1, "not started again");
    handle.join();
}

#[test]
fn access_denied_after_the_browser_says_so() {
    let case = Case::new("denied");
    fs::write(case.home.join("fake-deny"), "").unwrap();

    let (handle, events) = case.start(case.sign_in_mode(LONG));
    assert!(events.wait_for(&Event::SignInLinkOpened, LONG));
    Fixture::approve(&case.home, "jwt");

    assert!(events.wait_for(&Event::Stopped, LONG), "{:?}", events.all());
    assert!(
        events.all().contains(&Event::SignInFailed(format!(
            "Access denied. Your account may not use {HOST}."
        ))),
        "{:?}",
        events.all()
    );
    handle.join();
}

#[test]
fn renews_the_connection_token_silently_with_an_organization_token() {
    let case = Case::new("renew");
    Fixture::put_organization_token(&case.home, &Fixture::valid_organization_token());

    let (handle, events) = case.start(Mode::Normal);

    assert!(
        events.wait_for(&Event::State(ConnectionState::On), LONG),
        "{:?}",
        events.all()
    );
    assert!(Fixture::app_token(&case.home, HOST).exists());
    assert!(!events.all().contains(&Event::NeedsSignIn));
    assert!(case.fixture.opened().is_empty());
    handle.join();
}

#[test]
fn a_session_that_ends_while_on_stops_the_process() {
    let case = Case::new("ends");
    Fixture::sign_in_before(&case.home, HOST, 3600);
    let (handle, events) = case.start(Mode::Normal);
    assert!(events.wait_for(&Event::State(ConnectionState::On), LONG));
    let pid = handle.pid().unwrap();

    // Access ended the session: cloudflared finds no valid token at the next connection.
    fs::remove_file(Fixture::app_token(&case.home, HOST)).unwrap();

    assert!(
        events.wait_for(&Event::NeedsSignIn, LONG),
        "{:?}",
        events.all()
    );
    assert!(events.wait_for(&Event::Stopped, LONG));
    assert!(!alive(pid));
    assert!(case.fixture.opened().is_empty());
    handle.join();
}

#[test]
fn a_port_in_use_is_found_before_the_start() {
    let mut case = Case::new("port");
    // Bound first, so no other test can take the port in between.
    let _taken = TcpListener::bind("127.0.0.1:0").unwrap();
    case.port = _taken.local_addr().unwrap().port();
    Fixture::sign_in_before(&case.home, HOST, 3600);

    let (handle, events) = case.start(Mode::Normal);

    assert!(events.wait_for(&Event::Stopped, LONG));
    assert_eq!(events.all(), [Event::PortInUse, Event::Stopped]);
    assert_eq!(Fixture::starts(&case.home), 0);
    handle.join();
}

#[test]
fn fails_after_five_exits_in_a_row() {
    let case = Case::new("exits");
    fs::write(case.home.join("fake-exit"), "").unwrap();

    let (handle, events) = case.start(Mode::Normal);

    assert!(events.wait_for(&Event::Stopped, LONG), "{:?}", events.all());
    assert_eq!(Fixture::starts(&case.home), MAX_EXITS as usize);
    assert!(
        events.all().contains(&Event::Failed(
            "cloudflared: Error on Websocket listener error=\"fake: cannot start\"".into()
        )),
        "{:?}",
        events.all()
    );
    handle.join();
}

#[test]
fn reconnects_after_a_network_loss() {
    let case = Case::new("network");
    Fixture::sign_in_before(&case.home, HOST, 3600);
    let (handle, events) = case.start(Mode::Normal);
    assert!(events.wait_for(&Event::State(ConnectionState::On), LONG));

    fs::write(case.home.join("fake-offline"), "").unwrap();
    assert!(events.wait_for(&Event::State(ConnectionState::Reconnecting), LONG));
    // Several retries fail, with backoff, and the runner keeps going.
    std::thread::sleep(Duration::from_millis(1500));
    assert!(!events.all().contains(&Event::Stopped));
    fs::remove_file(case.home.join("fake-offline")).unwrap();

    assert!(
        events.wait_until(LONG, |events| events
            .ends_with(&[Event::State(ConnectionState::On)])),
        "{:?}",
        events.all()
    );
    assert_eq!(Fixture::starts(&case.home), 1, "the same process recovers");
    handle.join();
}

#[test]
fn stop_ends_the_process() {
    let case = Case::new("stop");
    Fixture::sign_in_before(&case.home, HOST, 3600);
    let (handle, events) = case.start(Mode::Normal);
    assert!(events.wait_for(&Event::State(ConnectionState::On), LONG));
    let pid = handle.pid().unwrap();
    assert!(alive(pid));

    handle.join();

    assert!(!alive(pid));
    assert_eq!(events.all().last(), Some(&Event::Stopped));
    assert!(!crate::connection::probe::port_in_use(case.port));
}

#[test]
fn refuses_a_binary_with_another_checksum() {
    let case = Case::new("checksum");
    let mut spec = case.spec();
    let script = fs::read_to_string(&spec.cloudflared.program).unwrap();
    fs::write(&spec.cloudflared.program, format!("{script}# changed\n")).unwrap();

    let events = Events::default();
    let handle = start(
        spec.clone(),
        Mode::Normal,
        timing(),
        None,
        Vec::new(),
        events.sink(),
    );

    assert!(events.wait_for(&Event::Stopped, LONG));
    let [Event::Failed(reason), Event::Stopped] = &events.all()[..] else {
        panic!("{:?}", events.all())
    };
    assert!(reason.contains("checksum differs"), "{reason}");
    assert_eq!(
        Fixture::starts(&case.home),
        0,
        "the changed binary never ran"
    );
    handle.join();

    spec.cloudflared.sha256 =
        crate::connection::cloudflared::sha256_hex(&spec.cloudflared.program).unwrap();
    assert_eq!(spec.cloudflared.verify(), Ok(()));
}

#[test]
fn logs_cloudflared_output_without_tokens_or_links() {
    let case = Case::new("redaction");
    fs::write(case.home.join("fake-verbose"), "").unwrap();

    let (handle, events) = case.start(case.sign_in_mode(LONG));
    assert!(events.wait_for(&Event::SignInLinkOpened, LONG));
    Fixture::approve(&case.home, "jwt");
    assert!(events.wait_for(&Event::State(ConnectionState::On), LONG));
    let deadline = Instant::now() + LONG;
    let joined = loop {
        let joined = logged(&case.label).join("\n");
        if joined.contains("Access Websocket request") {
            break joined;
        }
        assert!(Instant::now() < deadline, "{joined}");
        std::thread::sleep(Duration::from_millis(20));
    };
    handle.join();
    assert!(joined.contains("<sign-in link>"), "{joined}");
    let token = fs::read_to_string(Fixture::app_token(&case.home, HOST)).unwrap();
    for secret in [token.as_str(), "eyJ", "cdn-cgi"] {
        assert!(!joined.contains(secret), "{secret} was logged:\n{joined}");
    }
}

#[test]
fn only_https_links_on_the_hostname_are_opened() {
    assert!(link_is_for(
        "https://connect.acme.example/cdn-cgi/access/cli?x=1",
        "connect.acme.example"
    ));
    assert!(link_is_for(
        "https://CONNECT.acme.example/",
        "connect.acme.example"
    ));
    for link in [
        "http://connect.acme.example/cdn-cgi/access/cli",
        "https://connect.acme.example.globex.example/",
        "https://user@connect.acme.example/",
        "https://connect.acme.example:8443/",
        "file:///etc/passwd",
        "not a link",
    ] {
        assert!(!link_is_for(link, "connect.acme.example"), "{link}");
    }
}
