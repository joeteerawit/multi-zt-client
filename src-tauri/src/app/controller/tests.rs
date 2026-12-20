//! The controller against the fake cloudflared: Sessions, sign-in and switches end to end.

use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::connection::fake_cloudflared::{Fixture, capture_log};

const LONG: Duration = Duration::from_secs(15);

struct Case {
    fixture: Fixture,
    notices: Arc<Mutex<Vec<Notice>>>,
}

impl Case {
    fn new() -> Case {
        capture_log();
        Case {
            fixture: Fixture::new(),
            notices: Arc::default(),
        }
    }

    fn data_dir(&self) -> PathBuf {
        self.fixture.dir.path().join("data")
    }

    fn controller(&self) -> Controller {
        let mut config = Config::new(
            self.data_dir(),
            self.fixture.cloudflared.clone(),
            self.fixture.opener_path(),
        );
        config.timing = Timing {
            probe_timeout: Duration::from_secs(3),
            health_interval: Duration::from_millis(200),
            first_backoff: Duration::from_millis(50),
            max_backoff: Duration::from_millis(400),
            stop_grace: Duration::from_secs(1),
            start_delay: Duration::from_millis(100),
        };
        config.sign_in_timeout = LONG;
        config.tick_interval = None;
        let notices = self.notices.clone();
        Controller::start(
            config,
            Arc::new(move |notice| notices.lock().unwrap().push(notice)),
        )
        .unwrap()
    }

    fn home(&self, organization_id: &str) -> PathBuf {
        self.data_dir().join("organizations").join(organization_id)
    }

    fn ended_notices(&self) -> usize {
        self.notices
            .lock()
            .unwrap()
            .iter()
            .filter(|n| matches!(n, Notice::SessionEnded { .. }))
            .count()
    }
}

fn draft(names: &[&str]) -> OrganizationDraft {
    OrganizationDraft {
        name: "Acme".into(),
        connections: names
            .iter()
            .map(|name| ConnectionDraft {
                name: name.to_string(),
                hostname: format!("connect-{}.acme.example", name.to_lowercase()),
                local_port: u32::from(Fixture::port()),
                address_patterns: vec![AddressPattern(format!(
                    "*.{}.acme.example",
                    name.to_lowercase()
                ))],
                services: vec![],
            })
            .collect(),
    }
}

fn wait(controller: &Controller, what: &str, done: impl Fn(&View) -> bool) -> View {
    let deadline = Instant::now() + LONG;
    loop {
        let view = controller.view();
        if done(&view) {
            return view;
        }
        assert!(Instant::now() < deadline, "{what}: {view:#?}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn state(view: &View, index: usize) -> ConnectionState {
    view.organizations[0].connections[index].state
}

/// Adds Acme, waits for the browser, and approves with the given organization token.
fn add_and_sign_in(case: &Case, controller: &Controller, names: &[&str], token: &str) -> String {
    let id = controller.add_organization(draft(names)).unwrap();
    wait(controller, "sign-in page", |v| {
        v.organizations[0].sign_in_link_opened
    });
    Fixture::approve(&case.home(&id), token);
    wait(controller, "first on", |v| {
        state(v, 0) == ConnectionState::On
    });
    id
}

#[test]
fn add_and_sign_in_turns_on_only_the_first_connection() {
    let case = Case::new();
    let controller = case.controller();

    let id = controller
        .add_organization(draft(&["Nonprod", "Prod"]))
        .unwrap();
    let view = controller.view();
    assert_eq!(view.organizations[0].session, Session::SigningIn);

    wait(&controller, "sign-in page", |v| {
        v.organizations[0].sign_in_link_opened
    });
    assert_eq!(case.fixture.opened().len(), 1);
    Fixture::approve(&case.home(&id), "jwt");

    let view = wait(&controller, "on", |v| state(v, 0) == ConnectionState::On);
    let acme = &view.organizations[0];
    assert_eq!(acme.session, Session::Active);
    assert!(acme.organization_token);
    assert_eq!(acme.email.as_deref(), Some("sam@acme.example"));
    assert!(acme.expires_at.is_some());
    assert!(!acme.connections[1].on);
    assert_eq!(state(&view, 1), ConnectionState::Off);
    controller.stop_all();
}

#[test]
fn one_sign_in_covers_every_connection_with_an_organization_token() {
    let case = Case::new();
    let controller = case.controller();
    add_and_sign_in(&case, &controller, &["Nonprod", "Prod"], "jwt");
    let prod = controller.view().organizations[0].connections[1].id.clone();

    controller.set_connection_on(&prod, true).unwrap();

    wait(&controller, "prod on", |v| {
        state(v, 1) == ConnectionState::On
    });
    assert_eq!(case.fixture.opened().len(), 1, "no second browser sign-in");
    controller.stop_all();
}

#[test]
fn without_an_organization_token_each_connection_signs_in_on_its_own() {
    let case = Case::new();
    let controller = case.controller();
    let id = add_and_sign_in(&case, &controller, &["Nonprod", "Prod"], "not-available");
    let organization_token = Fixture::organization_token(&case.home(&id));
    assert_eq!(fs::read(&organization_token).unwrap(), b"not-available");
    assert!(!controller.view().organizations[0].organization_token);
    let prod = controller.view().organizations[0].connections[1].id.clone();

    controller.set_connection_on(&prod, true).unwrap();
    let view = wait(&controller, "prod needs a sign-in", |v| {
        v.organizations[0].connections[1].needs_sign_in
    });
    assert_eq!(view.organizations[0].session, Session::Active);
    assert_eq!(
        state(&view, 0),
        ConnectionState::On,
        "Nonprod keeps working"
    );
    assert_eq!(case.fixture.opened().len(), 1, "no browser without a click");

    controller.sign_in(&id, Some(&prod)).unwrap();
    assert!(
        !organization_token.exists(),
        "the placeholder is deleted before the sign-in"
    );
    wait(&controller, "second sign-in page", |v| {
        v.organizations[0].sign_in_link_opened
    });
    assert_eq!(case.fixture.opened().len(), 2);
    Fixture::approve(&case.home(&id), "jwt");
    wait(&controller, "prod on", |v| {
        state(v, 1) == ConnectionState::On
    });
    controller.stop_all();
}

#[test]
fn a_connection_access_refuses_does_not_end_the_session_of_the_others() {
    let case = Case::new();
    let controller = case.controller();
    let id = add_and_sign_in(&case, &controller, &["Nonprod", "Prod"], "jwt");
    fs::write(
        case.home(&id).join("fake-refuse-connect-prod.acme.example"),
        "",
    )
    .unwrap();
    let prod = controller.view().organizations[0].connections[1].id.clone();

    controller.set_connection_on(&prod, true).unwrap();

    let view = wait(&controller, "prod needs a sign-in", |v| {
        v.organizations[0].connections[1].needs_sign_in
    });
    assert_eq!(view.organizations[0].session, Session::Active);
    assert_eq!(state(&view, 0), ConnectionState::On);
    assert_eq!(case.ended_notices(), 0);
    assert_eq!(case.fixture.opened().len(), 1, "no browser without a click");
    controller.stop_all();
}

#[test]
fn only_one_sign_in_at_a_time_and_it_can_be_cancelled() {
    let case = Case::new();
    let controller = case.controller();
    let id = controller.add_organization(draft(&["Nonprod"])).unwrap();

    let refusal = controller.sign_in(&id, None).unwrap_err();
    assert_eq!(
        refusal.message.as_deref(),
        Some("A sign-in to Acme is already in progress.")
    );

    wait(&controller, "sign-in page", |v| {
        v.organizations[0].sign_in_link_opened
    });
    controller.cancel_sign_in(&id);
    let view = wait(&controller, "cancelled", |v| {
        state(v, 0) == ConnectionState::Off
    });
    assert_eq!(view.organizations[0].session, Session::SignedOut);
    assert_eq!(view.organizations[0].sign_in_error, None);
    controller.stop_all();
}

#[test]
fn at_launch_connections_come_back_only_if_the_session_renews_silently() {
    let case = Case::new();
    let id = {
        let controller = case.controller();
        let id = add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");
        controller.stop_all();
        id
    };

    let controller = case.controller();
    wait(&controller, "back on", |v| {
        state(v, 0) == ConnectionState::On
    });
    assert_eq!(case.fixture.opened().len(), 1);
    controller.stop_all();
    drop(controller);

    // Tokens gone, as after the Session ended while the app was closed.
    let tokens = case.home(&id).join(".cloudflared");
    for entry in fs::read_dir(&tokens).unwrap() {
        let path = entry.unwrap().path();
        fs::write(
            &path,
            crate::organization::home::tests::jwt(1, "sam@acme.example"),
        )
        .unwrap();
    }
    let starts = Fixture::starts(&case.home(&id));
    let controller = case.controller();
    let view = controller.view();
    assert_eq!(view.organizations[0].session, Session::Ended);
    assert_eq!(case.ended_notices(), 1);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(Fixture::starts(&case.home(&id)), starts, "nothing started");
    assert_eq!(case.fixture.opened().len(), 1, "no browser at launch");
}

#[test]
fn a_session_that_ends_stops_its_connections_and_notifies_once() {
    let case = Case::new();
    let controller = case.controller();
    let id = add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");

    // Access ends the session: the tokens stop working and cloudflared drops them.
    for entry in fs::read_dir(case.home(&id).join(".cloudflared")).unwrap() {
        fs::remove_file(entry.unwrap().path()).unwrap();
    }

    let view = wait(&controller, "ended", |v| {
        v.organizations[0].session == Session::Ended
    });
    assert_eq!(state(&view, 0), ConnectionState::Off);
    assert!(
        view.organizations[0].connections[0].on,
        "the switch is kept for the next sign-in"
    );
    controller.tick();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(case.ended_notices(), 1);
    assert_eq!(
        case.fixture.opened().len(),
        1,
        "no browser when the session ends"
    );
    controller.stop_all();
}

#[test]
fn expiry_ends_the_session_on_the_next_tick() {
    let case = Case::new();
    let controller = case.controller();
    let id = add_and_sign_in(&case, &controller, &["Nonprod"], "none");
    let token = Fixture::app_token(&case.home(&id), "connect-nonprod.acme.example");
    fs::write(
        &token,
        crate::organization::home::tests::jwt(1, "sam@acme.example"),
    )
    .unwrap();

    controller.tick();

    let view = controller.view();
    assert_eq!(view.organizations[0].session, Session::Ended);
    assert_eq!(case.ended_notices(), 1);
    controller.stop_all();
}

#[test]
fn sign_out_stops_connections_and_deletes_the_tokens() {
    let case = Case::new();
    let controller = case.controller();
    let id = add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");

    controller.sign_out(&id).unwrap();

    let view = controller.view();
    assert_eq!(view.organizations[0].session, Session::SignedOut);
    assert_eq!(state(&view, 0), ConnectionState::Off);
    let tokens = case.home(&id).join(".cloudflared");
    assert_eq!(fs::read_dir(tokens).unwrap().count(), 0);
}

#[test]
fn remove_organization_deletes_its_home() {
    let case = Case::new();
    let controller = case.controller();
    let id = add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");

    controller.remove_organization(&id).unwrap();

    assert!(controller.view().organizations.is_empty());
    assert!(!case.home(&id).exists());
    let saved = fs::read_to_string(case.data_dir().join("organizations.json")).unwrap();
    assert!(!saved.contains(&id));
}

#[test]
fn an_edit_restarts_only_for_a_new_hostname_or_port() {
    let case = Case::new();
    let controller = case.controller();
    let id = add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");
    let home = case.home(&id);
    let connection = controller.view().organizations[0].connections[0].clone();
    let mut draft = ConnectionDraft {
        name: "Nonprod EU".into(),
        hostname: connection.hostname.clone(),
        local_port: u32::from(connection.local_port),
        address_patterns: vec![AddressPattern("*.eu.acme.example".into())],
        services: vec![],
    };

    controller
        .update_connection(&id, &connection.id, draft.clone())
        .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(Fixture::starts(&home), 1);

    draft.local_port = u32::from(Fixture::port());
    controller
        .update_connection(&id, &connection.id, draft)
        .unwrap();
    wait(&controller, "restarted", |v| {
        state(v, 0) == ConnectionState::On && Fixture::starts(&home) == 2
    });
    controller.stop_all();
}

#[test]
fn a_port_another_app_uses_cannot_be_saved() {
    let case = Case::new();
    let controller = case.controller();
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut draft = draft(&["Nonprod"]);
    draft.connections[0].local_port = u32::from(taken.local_addr().unwrap().port());

    let refusal = controller.add_organization(draft).unwrap_err();

    assert_eq!(refusal.problems.len(), 1);
    assert_eq!(refusal.problems[0].field, Field::LocalPort);
    assert!(controller.view().organizations.is_empty());
    assert_ne!(
        controller.suggest_port(),
        taken.local_addr().unwrap().port()
    );
}

#[test]
fn switching_on_needs_an_active_session() {
    let case = Case::new();
    let controller = case.controller();
    let id = controller
        .add_organization(draft(&["Nonprod", "Prod"]))
        .unwrap();
    controller.cancel_sign_in(&id);
    let prod = controller.view().organizations[0].connections[1].id.clone();

    let refusal = controller.set_connection_on(&prod, true).unwrap_err();

    assert_eq!(refusal.message.as_deref(), Some("Sign in to Acme first."));
    controller.stop_all();
}
