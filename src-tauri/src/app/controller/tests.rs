//! The controller against the fake cloudflared: Sessions, sign-in and switches end to end.

use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::automatic_proxy::fake_networksetup::FakeNetworksetup;
use crate::connection::fake_cloudflared::{Fixture, alive, capture_log};
use crate::update::fake::{Answer, Fake};

pub(crate) const LONG: Duration = Duration::from_secs(60);

pub(crate) struct Case {
    pub(crate) fixture: Fixture,
    pub(crate) networksetup: FakeNetworksetup,
    notices: Arc<Mutex<Vec<Notice>>>,
}

impl Case {
    pub(crate) fn new() -> Case {
        capture_log();
        Case {
            fixture: Fixture::new(),
            networksetup: FakeNetworksetup::default(),
            notices: Arc::default(),
        }
    }

    pub(crate) fn data_dir(&self) -> PathBuf {
        self.fixture.dir.path().join("data")
    }

    fn controller(&self) -> Controller {
        self.controller_with(update::Config::blocked("Updates are not tested here."))
    }

    fn controller_with(&self, updates: update::Config) -> Controller {
        let notices = self.notices.clone();
        Controller::start(
            self.config(updates),
            Arc::new(move |notice| notices.lock().unwrap().push(notice)),
        )
        .unwrap()
    }

    /// The fakes, short waits and no automatic expiry check.
    pub(crate) fn config(&self, updates: update::Config) -> Config {
        let mut config = Config::new(
            self.data_dir(),
            self.fixture.cloudflared.clone(),
            self.fixture.opener_path(),
            self.networksetup.networksetup(),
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
        config.forward_timeout = Duration::from_secs(2);
        config.tick_interval = None;
        config.updates = updates;
        config
    }

    pub(crate) fn home(&self, organization_id: &str) -> PathBuf {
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

pub(crate) fn draft(names: &[&str]) -> OrganizationDraft {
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

pub(crate) fn wait(controller: &Controller, what: &str, done: impl Fn(&View) -> bool) -> View {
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

pub(crate) fn state(view: &View, index: usize) -> ConnectionState {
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

pub(crate) fn web(name: &str, url: &str) -> Service {
    Service::WebApp {
        group: None,
        name: name.into(),
        url: url.into(),
    }
}

pub(crate) fn database(name: &str, local_port: u16) -> Service {
    Service::Database {
        name: name.into(),
        host: "orders-db.nonprod.acme.example".into(),
        port: 5432,
        local_port: u32::from(local_port),
    }
}

/// Adds Acme with the given Connections without signing in.
fn add_signed_out(controller: &Controller, names: &[&str]) -> View {
    let id = controller.add_organization(draft(names)).unwrap();
    controller.cancel_sign_in(&id);
    controller.view()
}

fn fields(refusal: &Refusal) -> Vec<Field> {
    refusal
        .problems
        .iter()
        .map(|problem| problem.field)
        .collect()
}

pub(crate) fn listening(port: u16) -> bool {
    std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()
}

#[test]
fn services_are_added_edited_and_removed() {
    let case = Case::new();
    let controller = case.controller();
    let view = add_signed_out(&controller, &["Nonprod"]);
    let nonprod = view.organizations[0].connections[0].id.clone();

    controller
        .add_service(
            &nonprod,
            web(" Grafana ", " https://grafana.nonprod.acme.example "),
        )
        .unwrap();
    let refusal = controller
        .add_service(
            &nonprod,
            web("grafana", "https://other.nonprod.acme.example"),
        )
        .unwrap_err();
    assert_eq!(fields(&refusal), [Field::ServiceName]);
    let refusal = controller
        .add_service(&nonprod, web("Wiki", "ftp://wiki.nonprod.acme.example"))
        .unwrap_err();
    assert_eq!(fields(&refusal), [Field::Url]);

    let services = &controller.view().organizations[0].connections[0].services;
    assert_eq!(
        services,
        &[web("Grafana", "https://grafana.nonprod.acme.example")]
    );

    controller
        .update_service(
            &nonprod,
            0,
            "Grafana",
            web("Grafana EU", "https://grafana-eu.nonprod.acme.example"),
        )
        .unwrap();
    let stale = controller
        .update_service(&nonprod, 0, "Grafana", web("X", "https://x.acme.example"))
        .unwrap_err();
    assert_eq!(stale.message.as_deref(), Some("It was removed meanwhile."));

    controller
        .remove_service(&nonprod, 0, "Grafana EU")
        .unwrap();
    assert!(
        controller.view().organizations[0].connections[0]
            .services
            .is_empty()
    );
    let saved = fs::read_to_string(case.data_dir().join("organizations.json")).unwrap();
    assert!(!saved.contains("grafana"), "{saved}");
    controller.stop_all();
}

#[test]
fn a_host_or_local_port_used_elsewhere_cannot_be_saved() {
    let case = Case::new();
    let controller = case.controller();
    let view = add_signed_out(&controller, &["Nonprod", "Prod"]);
    let organization = view.organizations[0].id.clone();
    let [nonprod, prod] = [0, 1].map(|i| view.organizations[0].connections[i].clone());

    // A full host beats the other Connection's wildcard, so it may sit under it.
    controller
        .add_service(
            &nonprod.id,
            web("Grafana", "https://grafana.prod.acme.example"),
        )
        .unwrap();
    let refusal = controller
        .add_service(
            &prod.id,
            web("Grafana", "https://GRAFANA.prod.acme.example/"),
        )
        .unwrap_err();
    assert_eq!(
        refusal.problems,
        [Problem::new(
            Field::Url,
            "grafana.prod.acme.example is used by Acme, Nonprod."
        )]
    );
    let mut prod_draft = ConnectionDraft {
        name: prod.name.clone(),
        hostname: prod.hostname.clone(),
        local_port: u32::from(prod.local_port),
        address_patterns: vec![AddressPattern("grafana.prod.acme.example".into())],
        services: vec![],
    };
    let refusal = controller
        .update_connection(&organization, &prod.id, prod_draft.clone())
        .unwrap_err();
    assert_eq!(fields(&refusal), [Field::AddressPatterns]);

    let refusal = controller
        .add_service(&prod.id, database("Orders", nonprod.local_port))
        .unwrap_err();
    assert_eq!(
        refusal.problems,
        [Problem::new(
            Field::LocalPort,
            format!("Port {} is used by Acme, Nonprod.", nonprod.local_port)
        )]
    );
    let free = Fixture::port();
    controller
        .add_service(&nonprod.id, database("Orders", free))
        .unwrap();
    let refusal = controller
        .add_service(&prod.id, database("Orders", free))
        .unwrap_err();
    assert_eq!(
        refusal.problems[0].message,
        format!("Port {free} is used by Acme, Nonprod, Orders.")
    );
    // A Connection cannot take a database's port either.
    prod_draft.address_patterns.clear();
    prod_draft.local_port = u32::from(free);
    let refusal = controller
        .update_connection(&organization, &prod.id, prod_draft)
        .unwrap_err();
    assert_eq!(fields(&refusal), [Field::LocalPort]);

    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let refusal = controller
        .add_service(
            &prod.id,
            database("Reports", taken.local_addr().unwrap().port()),
        )
        .unwrap_err();
    assert!(
        refusal.problems[0]
            .message
            .ends_with("is in use by another app."),
        "{refusal:?}"
    );
    controller.stop_all();
}

#[test]
fn an_older_file_with_clashes_loads_and_shows_them() {
    let case = Case::new();
    let [nonprod, prod, orders] = [Fixture::port(), Fixture::port(), Fixture::port()];
    fs::create_dir_all(case.data_dir()).unwrap();
    let older = format!(
        r#"{{"version": 1, "organizations": [{{"id": "o1", "name": "Acme", "connections": [
          {{"id": "c1", "name": "Nonprod", "hostname": "connect-nonprod.acme.example",
            "localPort": {nonprod}, "addressPatterns": ["*.internal.acme.example"], "on": false,
            "services": [
              {{"kind": "webApp", "name": "Grafana", "url": "https://grafana.internal.acme.example"}},
              {{"kind": "database", "name": "Orders", "host": "orders.internal.acme.example",
                "port": 5432, "localPort": {orders}}}]}},
          {{"id": "c2", "name": "Prod", "hostname": "connect-prod.acme.example",
            "localPort": {prod}, "addressPatterns": ["grafana.internal.acme.example"], "on": false,
            "services": [
              {{"kind": "database", "name": "Orders", "host": "orders.internal.acme.example",
                "port": 5432, "localPort": {orders}}}]}}]}}]}}"#
    );
    fs::write(case.data_dir().join("organizations.json"), &older).unwrap();

    let controller = case.controller();

    let view = controller.view();
    assert_eq!(view.storage_problem, None, "kept, not moved aside");
    let [first, second] = [0, 1].map(|i| view.organizations[0].connections[i].clone());
    assert_eq!(
        first.service_problems,
        [
            Some(
                "grafana.internal.acme.example is also used by Acme, Prod, which gets its \
                 traffic. Change or remove one of them."
                    .to_string()
            ),
            None
        ]
    );
    assert_eq!(
        second.service_problems,
        [Some(format!(
            "Port {orders} is also used by Acme, Nonprod, Orders. Change one of them."
        ))]
    );
    // Fixing it is an edit like any other.
    controller.remove_service("c2", 0, "Orders").unwrap();
    assert_eq!(
        controller.view().organizations[0].connections[1].services,
        []
    );
    controller.stop_all();
}

#[test]
fn a_database_port_listens_while_its_connection_is_on() {
    let case = Case::new();
    let controller = case.controller();
    add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");
    let nonprod = controller.view().organizations[0].connections[0].id.clone();
    let [orders, reports] = [Fixture::port(), Fixture::port()];
    controller
        .add_service(&nonprod, database("Orders", orders))
        .unwrap();
    controller
        .add_service(&nonprod, database("Reports", reports))
        .unwrap();
    wait(&controller, "listening", |_| {
        listening(orders) && listening(reports)
    });

    controller.set_connection_on(&nonprod, false).unwrap();
    wait(&controller, "closed", |_| {
        !listening(orders) && !listening(reports)
    });

    // Another app takes one port: only that Service says so.
    let taken = TcpListener::bind(("127.0.0.1", reports)).unwrap();
    controller.set_connection_on(&nonprod, true).unwrap();
    let view = wait(&controller, "on again", |v| {
        state(v, 0) == ConnectionState::On && listening(orders)
    });
    assert_eq!(
        view.organizations[0].connections[0].service_problems,
        [
            None,
            Some(format!("Port {reports} is in use by another app."))
        ]
    );
    drop(taken);

    // A changed Service gets a new port; the old one closes.
    let moved = Fixture::port();
    controller
        .update_service(&nonprod, 0, "Orders", database("Orders", moved))
        .unwrap();
    wait(&controller, "moved", |_| {
        listening(moved) && !listening(orders)
    });
    controller.stop_all();
    assert!(!probe::port_in_use(moved));
}

#[test]
fn open_needs_its_connection_on_and_opens_only_the_saved_url() {
    let case = Case::new();
    let controller = case.controller();
    add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");
    let nonprod = controller.view().organizations[0].connections[0].id.clone();
    controller
        .add_service(
            &nonprod,
            web("Grafana", "https://grafana.nonprod.acme.example/d/1"),
        )
        .unwrap();
    controller
        .add_service(&nonprod, database("Orders", Fixture::port()))
        .unwrap();
    let before = case.fixture.opened().len();

    controller.open_service(&nonprod, 0, "Grafana").unwrap();

    let opened = case.fixture.opened();
    assert_eq!(opened.len(), before + 1);
    assert_eq!(
        opened.last().unwrap(),
        "1 https://grafana.nonprod.acme.example/d/1"
    );
    assert!(controller.open_service(&nonprod, 1, "Orders").is_err());
    assert!(controller.open_service(&nonprod, 0, "Wiki").is_err());

    controller.set_connection_on(&nonprod, false).unwrap();
    let refusal = controller.open_service(&nonprod, 0, "Grafana").unwrap_err();
    assert_eq!(
        refusal.message.as_deref(),
        Some("Turn on Nonprod to open Grafana.")
    );
    assert_eq!(case.fixture.opened().len(), before + 1);
    assert!(
        !controller.view().organizations[0].connections[0].on,
        "stays off"
    );
    controller.stop_all();
}

#[test]
fn copy_gives_the_local_address_or_the_kubectl_command() {
    let case = Case::new();
    let controller = case.controller();
    let view = add_signed_out(&controller, &["Nonprod"]);
    let connection = view.organizations[0].connections[0].clone();
    let orders = Fixture::port();
    controller
        .add_service(&connection.id, database("Orders", orders))
        .unwrap();
    controller
        .add_service(
            &connection.id,
            Service::KubernetesCluster {
                name: "Staging".into(),
                server: "https://k8s.nonprod.acme.example:6443".into(),
            },
        )
        .unwrap();

    assert_eq!(
        controller.copy_text(&connection.id, 0, "Orders").unwrap(),
        format!("127.0.0.1:{orders}")
    );
    let command = controller.copy_text(&connection.id, 1, "Staging").unwrap();
    assert!(
        command.starts_with(&format!(
            "server='https://k8s.nonprod.acme.example:6443' proxy='socks5://127.0.0.1:{}';",
            connection.local_port
        )),
        "{command}"
    );
    controller.stop_all();
}

#[test]
fn the_automatic_proxy_waits_for_an_answer_then_follows_the_connections() {
    let case = Case::new();
    let controller = case.controller();
    let organization = add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");
    let view = controller.view();
    let nonprod = view.organizations[0].connections[0].clone();
    assert!(view.automatic_proxy.ask);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(case.networksetup.changes(), Vec::<String>::new());

    controller.set_automatic_proxy(true).unwrap();
    let view = wait(&controller, "set", |v| v.automatic_proxy.status.active);
    assert!(!view.automatic_proxy.ask);
    let url = case.networksetup.auto("Wi-Fi").0.unwrap();
    assert!(pac_at(&url).contains("[\"nonprod.acme.example\""), "{url}");

    // An edit changes the file and the URL.
    let draft = ConnectionDraft {
        name: nonprod.name.clone(),
        hostname: nonprod.hostname.clone(),
        local_port: u32::from(nonprod.local_port),
        address_patterns: vec![AddressPattern("*.eu.acme.example".into())],
        services: vec![],
    };
    controller
        .update_connection(&organization, &nonprod.id, draft)
        .unwrap();
    wait(&controller, "new URL", |_| {
        case.networksetup.auto("Wi-Fi").0.as_deref() != Some(&url)
    });
    let url = case.networksetup.auto("Wi-Fi").0.unwrap();
    assert!(pac_at(&url).contains("[\"eu.acme.example\""));

    controller.set_connection_on(&nonprod.id, false).unwrap();
    wait(&controller, "restored", |v| {
        !v.automatic_proxy.status.active
    });
    assert!(!case.networksetup.auto("Wi-Fi").1);

    controller.set_connection_on(&nonprod.id, true).unwrap();
    wait(&controller, "set again", |v| {
        v.automatic_proxy.status.active
    });
    controller.quit();
    assert!(!case.networksetup.auto("Wi-Fi").1);
    assert!(!case.data_dir().join("previous-proxy.json").exists());
}

/// Fetches the PAC file the Mac was given, as macOS would.
fn pac_at(url: &str) -> String {
    use std::io::{Read, Write};
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut stream = std::net::TcpStream::connect(host).unwrap();
    write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
    answer
}

pub(crate) fn updates_from(fake: Arc<Fake>) -> update::Config {
    let mut config = update::Config::new(Ok(fake));
    config.timing.poll = Duration::from_millis(5);
    config
}

/// Acme with Nonprod on, the Automatic Proxy set, and an update downloaded that installs
/// with `install`.
fn ready_to_update(case: &Case, install: Result<(), String>) -> (Controller, Arc<Fake>, String) {
    let fake = Fake::answering(vec![Answer::Newer {
        download: Ok(()),
        install,
    }]);
    let controller = case.controller_with(updates_from(fake.clone()));
    let id = add_and_sign_in(case, &controller, &["Nonprod"], "jwt");
    controller.set_automatic_proxy(true).unwrap();
    wait(&controller, "proxy set", |v| {
        v.automatic_proxy.status.active
    });
    controller.check_for_updates().unwrap();
    wait(&controller, "update ready", |v| {
        v.update.activity == update::Activity::Ready
    });
    (controller, fake, id)
}

/// The fake cloudflared processes that ever started for an Organization and still run.
pub(crate) fn running_cloudflared(case: &Case, organization_id: &str) -> Vec<i32> {
    fs::read_to_string(case.home(organization_id).join("fake-started"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        // SAFETY: signal 0 only checks that the process exists.
        .filter(|pid| unsafe { libc::kill(*pid, 0) } == 0)
        .collect()
}

#[test]
fn a_failed_install_keeps_the_connections_and_the_proxy() {
    let case = Case::new();
    let (controller, fake, id) = ready_to_update(&case, Err("the disk is full".into()));
    let port = controller.view().organizations[0].connections[0].local_port;

    let refusal = controller.install_update_and_quit().unwrap_err();

    let message = refusal.message.unwrap();
    assert!(message.contains("the disk is full"), "{message}");
    assert!(message.contains("keeps running"), "{message}");
    assert_eq!(fake.installs(), 1);
    let view = controller.view();
    assert_eq!(state(&view, 0), ConnectionState::On);
    assert!(view.automatic_proxy.status.active);
    assert_eq!(view.update.activity, update::Activity::Ready);
    assert!(listening(port), "cloudflared still serves the local port");
    assert_eq!(running_cloudflared(&case, &id).len(), 1);
    assert!(
        case.networksetup.auto("Wi-Fi").1,
        "the Automatic Proxy stays"
    );
    controller.quit();
}

#[test]
fn an_installed_update_stops_everything_before_the_restart() {
    let case = Case::new();
    let (controller, fake, id) = ready_to_update(&case, Ok(()));
    let port = controller.view().organizations[0].connections[0].local_port;
    let pac_port: u16 = controller
        .shared
        .proxy
        .base_url()
        .trim_start_matches("http://127.0.0.1:")
        .trim_end_matches(automatic_proxy::server::PATH)
        .parse()
        .unwrap();

    controller.install_update_and_quit().unwrap();

    assert_eq!(fake.installs(), 1);
    let view = controller.view();
    assert_eq!(state(&view, 0), ConnectionState::Off);
    assert!(
        view.organizations[0].connections[0].on,
        "the switch stays on, so the new version turns it back on"
    );
    assert!(!probe::port_in_use(port));
    assert_eq!(running_cloudflared(&case, &id), Vec::<i32>::new());
    assert!(
        !case.networksetup.auto("Wi-Fi").1,
        "the earlier setting is back"
    );
    assert!(!case.data_dir().join("previous-proxy.json").exists());
    assert!(
        !probe::port_in_use(pac_port),
        "the PAC port is free for the new version"
    );
}

/// Makes a folder read-only until dropped, so nothing can be saved in it.
struct ReadOnly(PathBuf);

impl ReadOnly {
    fn new(dir: PathBuf) -> ReadOnly {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
        ReadOnly(dir)
    }
}

impl Drop for ReadOnly {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700));
    }
}

/// A saved Connection as the window shows it: name, local port, switch and Services.
type SavedConnection = (String, u16, bool, Vec<Service>);

/// What the person sees of the saved Organizations, without the running state.
fn saved_view(controller: &Controller) -> Vec<(String, Vec<SavedConnection>)> {
    controller
        .view()
        .organizations
        .into_iter()
        .map(|organization| {
            let connections = organization
                .connections
                .into_iter()
                .map(|c| (c.name, c.local_port, c.on, c.services))
                .collect();
            (organization.name, connections)
        })
        .collect()
}

fn could_not_save(result: Result<impl std::fmt::Debug, Refusal>) {
    let refusal = result.unwrap_err();
    let message = refusal.message.unwrap_or_default();
    assert!(message.starts_with("Could not save: "), "{message}");
}

#[test]
fn a_change_that_cannot_be_saved_is_not_kept() {
    let case = Case::new();
    let controller = case.controller();
    let id = add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");
    let nonprod = controller.view().organizations[0].connections[0].clone();
    let prod_draft = draft(&["Prod"]).connections.remove(0);
    let prod = controller.add_connection(&id, prod_draft.clone()).unwrap();
    controller
        .add_service(
            &nonprod.id,
            web("Grafana", "https://grafana.nonprod.acme.example"),
        )
        .unwrap();
    let file = case.data_dir().join("organizations.json");
    let (saved, shown) = (fs::read(&file).unwrap(), saved_view(&controller));

    let read_only = ReadOnly::new(case.data_dir());
    could_not_save(controller.rename_organization(&id, "Acme Labs"));
    could_not_save(controller.add_connection(&id, draft(&["Labs"]).connections.remove(0)));
    let mut renamed = prod_draft;
    renamed.name = "Prod EU".into();
    could_not_save(controller.update_connection(&id, &prod, renamed));
    could_not_save(controller.remove_connection(&id, &prod));
    could_not_save(controller.set_connection_on(&nonprod.id, false));
    could_not_save(controller.add_service(&nonprod.id, database("Orders", Fixture::port())));
    could_not_save(controller.update_service(
        &nonprod.id,
        0,
        "Grafana",
        web("Grafana EU", "https://grafana-eu.nonprod.acme.example"),
    ));
    could_not_save(controller.remove_service(&nonprod.id, 0, "Grafana"));
    could_not_save(controller.remove_organization(&id));
    let (proxy, automatic) = {
        let view = controller.view();
        (view.automatic_proxy.status.setting, view.update.automatic)
    };
    for refused in [
        controller.set_automatic_proxy(true),
        controller.set_automatic_update_check(!automatic),
    ] {
        let message = refused.unwrap_err().message.unwrap_or_default();
        assert!(
            message.starts_with("The setting was not saved: "),
            "{message}"
        );
    }
    let view = controller.view();
    assert_eq!(
        (view.automatic_proxy.status.setting, view.update.automatic),
        (proxy, automatic),
        "the switches show what is saved"
    );

    assert_eq!(
        saved_view(&controller),
        shown,
        "the window shows what is saved"
    );
    assert_eq!(fs::read(&file).unwrap(), saved);
    assert!(
        listening(nonprod.local_port),
        "the refused switch-off did nothing"
    );
    assert!(case.home(&id).exists());

    drop(read_only);
    controller.rename_organization(&id, "Acme Labs").unwrap();
    assert!(fs::read_to_string(&file).unwrap().contains("Acme Labs"));
    controller.stop_all();
}

#[test]
fn a_saved_file_that_cannot_be_read_is_never_overwritten() {
    use std::os::unix::fs::PermissionsExt;
    let case = Case::new();
    fs::create_dir_all(case.data_dir()).unwrap();
    let file = case.data_dir().join("organizations.json");
    let saved = r#"{"version": 1, "organizations": []}"#;
    fs::write(&file, saved).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();

    let controller = case.controller();

    let problem = controller.view().storage_problem.unwrap_or_default();
    assert!(
        problem.ends_with("Nothing is saved until the file is fixed or removed."),
        "{problem}"
    );
    let refusal = controller
        .add_organization(draft(&["Nonprod"]))
        .unwrap_err();
    let message = refusal.message.unwrap_or_default();
    assert!(message.contains("so it is not overwritten"), "{message}");
    assert!(controller.view().organizations.is_empty());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), saved);
    controller.stop_all();
}

#[test]
fn a_damaged_saved_file_is_kept_aside_and_named() {
    let case = Case::new();
    fs::create_dir_all(case.data_dir()).unwrap();
    fs::write(case.data_dir().join("organizations.json"), "{ not json").unwrap();

    let controller = case.controller();

    let problem = controller.view().storage_problem.unwrap_or_default();
    let kept = fs::read_dir(case.data_dir())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.to_string_lossy().contains("organizations.damaged-"))
        .expect("kept aside");
    assert!(
        problem.contains(&format!("The file was kept as {}.", kept.display())),
        "{problem}"
    );
    assert_eq!(fs::read_to_string(kept).unwrap(), "{ not json");
    // The next change saves a new file and leaves the damaged one alone.
    controller.add_organization(draft(&["Nonprod"])).unwrap();
    assert!(case.data_dir().join("organizations.json").exists());
    controller.stop_all();
}

#[test]
fn a_browser_that_does_not_open_ends_the_sign_in_with_why() {
    let case = Case::new();
    case.fixture.break_open();
    let controller = case.controller();

    controller.add_organization(draft(&["Nonprod"])).unwrap();

    let view = wait(&controller, "sign-in failed", |v| {
        v.organizations[0].sign_in_error.is_some()
    });
    let acme = &view.organizations[0];
    assert_eq!(
        acme.sign_in_error.as_deref(),
        Some("The browser did not open: open exited with exit status: 1.")
    );
    assert_eq!(acme.session, Session::SignedOut);
    assert_eq!(state(&view, 0), ConnectionState::Off);
    controller.stop_all();
}

#[test]
fn open_says_when_the_browser_does_not_open() {
    let case = Case::new();
    let controller = case.controller();
    add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");
    let nonprod = controller.view().organizations[0].connections[0].id.clone();
    controller
        .add_service(
            &nonprod,
            web("Grafana", "https://grafana.nonprod.acme.example"),
        )
        .unwrap();
    case.fixture.break_open();

    let refusal = controller.open_service(&nonprod, 0, "Grafana").unwrap_err();

    assert_eq!(
        refusal.message.as_deref(),
        Some("The browser did not open: open exited with exit status: 1.")
    );
    controller.stop_all();
}

#[test]
fn a_sign_in_nobody_finishes_gives_up() {
    let case = Case::new();
    let mut config = case.config(update::Config::blocked("Updates are not tested here."));
    // The fake waits for an approval that never comes.
    config.sign_in_timeout = Duration::from_secs(1);
    let controller = Controller::start(config, Arc::new(|_| {})).unwrap();

    controller.add_organization(draft(&["Nonprod"])).unwrap();

    let view = wait(&controller, "gave up", |v| {
        v.organizations[0].sign_in_error.is_some()
    });
    assert_eq!(
        view.organizations[0].sign_in_error.as_deref(),
        Some("The sign-in did not finish in time. Try again.")
    );
    assert_eq!(view.organizations[0].session, Session::SignedOut);
    // A busy machine may reach the time limit before the page opens; it never opens twice.
    assert!(case.fixture.opened().len() <= 1, "opened again");
    controller.stop_all();
}

#[test]
fn a_taken_port_or_a_cloudflared_that_keeps_exiting_is_shown() {
    let case = Case::new();
    let controller = case.controller();
    let id = add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");
    let connection = controller.view().organizations[0].connections[0].clone();
    let port = connection.local_port;
    controller.set_connection_on(&connection.id, false).unwrap();
    wait(&controller, "stopped", |_| !listening(port));

    let taken = TcpListener::bind(("127.0.0.1", port)).unwrap();
    controller.set_connection_on(&connection.id, true).unwrap();
    let view = wait(&controller, "port in use", |v| {
        state(v, 0) == ConnectionState::PortInUse
    });
    assert_eq!(
        view.organizations[0].connections[0].reason,
        Some(format!("Port {port} is in use by another app."))
    );
    drop(taken);

    fs::write(case.home(&id).join("fake-exit"), "").unwrap();
    controller.set_connection_on(&connection.id, false).unwrap();
    controller.set_connection_on(&connection.id, true).unwrap();
    let view = wait(&controller, "failed", |v| {
        state(v, 0) == ConnectionState::Failed
    });
    assert_eq!(
        view.organizations[0].connections[0].reason.as_deref(),
        Some(r#"cloudflared: Error on Websocket listener error="fake: cannot start""#)
    );
    assert_eq!(view.organizations[0].session, Session::Active);
    controller.stop_all();
}

#[test]
fn the_session_follows_its_tokens_without_a_click() {
    let case = Case::new();
    let mut config = case.config(update::Config::blocked("Updates are not tested here."));
    config.tick_interval = Some(Duration::from_millis(100));
    let notices = case.notices.clone();
    let controller = Controller::start(
        config,
        Arc::new(move |notice| notices.lock().unwrap().push(notice)),
    )
    .unwrap();
    let id = add_and_sign_in(&case, &controller, &["Nonprod"], "none");
    let expires_at = controller.view().organizations[0].expires_at.unwrap();
    let token = Fixture::app_token(&case.home(&id), "connect-nonprod.acme.example");
    let write_token = |exp: u64| {
        let draft = token.with_extension("tmp");
        fs::write(
            &draft,
            crate::organization::home::tests::jwt(exp, "sam@acme.example"),
        )
        .unwrap();
        fs::rename(&draft, &token).unwrap();
    };

    // cloudflared renewed the token: the window shows the new end.
    write_token(expires_at + 3600);
    wait(&controller, "renewed", |v| {
        v.organizations[0].expires_at == Some(expires_at + 3600)
    });
    assert_eq!(controller.view().organizations[0].session, Session::Active);

    write_token(1);
    let view = wait(&controller, "ended", |v| {
        v.organizations[0].session == Session::Ended
    });
    assert_eq!(state(&view, 0), ConnectionState::Off);
    assert_eq!(case.ended_notices(), 1);
    controller.stop_all();
}

#[test]
fn a_saved_file_with_used_ports_is_never_suggested_again() {
    let case = Case::new();
    fs::create_dir_all(case.data_dir()).unwrap();
    // Written as an earlier start saved it: 41001 is the first port the Add sheet offers.
    let saved = r#"{"version": 1, "organizations": [{"id": "o1", "name": "Acme", "connections": [
      {"id": "c1", "name": "Nonprod", "hostname": "connect-nonprod.acme.example",
       "localPort": 41001, "addressPatterns": ["*.nonprod.acme.example"], "on": false,
       "services": [{"kind": "database", "name": "Orders", "host": "orders.nonprod.acme.example",
                     "port": 5432, "localPort": 41002}]}]}]}"#;
    fs::write(case.data_dir().join("organizations.json"), saved).unwrap();
    let controller = case.controller();

    let port = controller.suggest_port();

    assert!(port > 41002, "{port}");
}

#[test]
fn a_sign_in_keeps_its_connection_until_it_ends() {
    let case = Case::new();
    let controller = case.controller();
    let id = controller
        .add_organization(draft(&["Nonprod", "Prod"]))
        .unwrap();
    wait(&controller, "sign-in page", |v| {
        v.organizations[0].sign_in_link_opened
    });
    let nonprod = controller.view().organizations[0].connections[0].clone();
    let edit = ConnectionDraft {
        name: "Nonprod EU".into(),
        hostname: nonprod.hostname.clone(),
        local_port: u32::from(nonprod.local_port),
        address_patterns: nonprod.address_patterns.clone(),
        services: vec![],
    };

    for refusal in [
        controller
            .update_connection(&id, &nonprod.id, edit)
            .unwrap_err(),
        controller.remove_connection(&id, &nonprod.id).unwrap_err(),
    ] {
        assert_eq!(
            refusal.message.as_deref(),
            Some("Finish or cancel the sign-in first.")
        );
    }

    // Switching it off is the other way to cancel.
    controller.set_connection_on(&nonprod.id, false).unwrap();
    let view = wait(&controller, "cancelled", |v| {
        state(v, 0) == ConnectionState::Off
    });
    assert_eq!(view.organizations[0].session, Session::SignedOut);
    assert_eq!(view.organizations[0].sign_in_connection_id, None);
    controller.stop_all();
}

#[test]
fn the_watchdog_helper_ends_cloudflared_and_restores_the_proxy_if_the_app_cannot() {
    let case = Case::new();
    let watchdog = Arc::new(Watchdog::start(case.fixture.watchdog_helper()).unwrap());
    let mut config = case.config(update::Config::blocked("Updates are not tested here."));
    config.watchdog = Some(watchdog.clone());
    let controller = Controller::start(config, Arc::new(|_| {})).unwrap();
    let id = add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");
    controller.set_automatic_proxy(true).unwrap();
    wait(&controller, "proxy set", |v| {
        v.automatic_proxy.status.active
    });
    let first = running_cloudflared(&case, &id);
    assert_eq!(first.len(), 1);

    // As when the app is gone: the helper's input closes before the app stopped anything.
    watchdog.finish();

    assert!(
        !case.networksetup.auto("Wi-Fi").1,
        "the helper put the earlier setting back"
    );
    // Gone once the supervisor has reaped it; until then it is a zombie that still counts.
    wait(&controller, "ended by the helper", |_| {
        first.iter().all(|pid| !alive(*pid as u32))
    });

    // The app is still here: its Connection comes back, watched by a new helper.
    wait(&controller, "on again", |v| {
        state(v, 0) == ConnectionState::On && Fixture::starts(&case.home(&id)) >= 2
    });
    let second = running_cloudflared(&case, &id);
    assert_eq!(second.len(), 1);
    controller.quit();
    assert!(second.iter().all(|pid| !alive(*pid as u32)));
}

#[test]
fn settings_files_that_cannot_be_used_fall_back_to_asking_and_checking() {
    use std::os::unix::fs::PermissionsExt;
    let case = Case::new();
    fs::create_dir_all(case.data_dir()).unwrap();
    fs::write(case.data_dir().join("automatic-proxy.json"), "{ not json").unwrap();
    let updates = case.data_dir().join("updates.json");
    fs::write(&updates, r#"{"automaticCheck": false}"#).unwrap();
    fs::set_permissions(&updates, fs::Permissions::from_mode(0o000)).unwrap();

    let controller = case.controller();
    add_and_sign_in(&case, &controller, &["Nonprod"], "jwt");

    // The question shows again once a Connection is on.
    let view = wait(&controller, "asked", |v| v.automatic_proxy.ask);
    fs::set_permissions(&updates, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(view.automatic_proxy.status.setting, None);
    assert_eq!(case.networksetup.changes(), Vec::<String>::new());
    assert!(view.update.automatic, "the default applies");
    controller.stop_all();
}

#[test]
fn sign_in_without_a_connection_named_goes_through_one_that_is_on() {
    let case = Case::new();
    let controller = case.controller();
    let id = add_and_sign_in(&case, &controller, &["Nonprod", "Prod"], "jwt");
    let connections = controller.view().organizations[0].connections.clone();
    let (nonprod, prod) = (&connections[0].id, &connections[1].id);
    controller.set_connection_on(prod, true).unwrap();
    controller.set_connection_on(nonprod, false).unwrap();
    controller.sign_out(&id).unwrap();

    controller.sign_in(&id, None).unwrap();

    let view = wait(&controller, "sign-in page", |v| {
        v.organizations[0].sign_in_link_opened
    });
    assert_eq!(
        view.organizations[0].sign_in_connection_id.as_ref(),
        Some(prod)
    );
    assert_eq!(case.fixture.opened().len(), 2);
    controller.stop_all();
}

#[test]
fn a_profile_with_the_same_name_replaces_the_organization_and_keeps_its_session() {
    let case = Case::new();
    let controller = case.controller();
    let id = add_and_sign_in(&case, &controller, &["Nonprod", "Prod"], "jwt");
    let before = controller.view().organizations[0].clone();
    let home = case.home(&id);

    // Nonprod gets a grouped web app, Prod is gone and Staging is new. The case may differ.
    let mut profile = draft(&["Nonprod", "Staging"]);
    profile.name = "ACME".into();
    profile.connections[0].local_port = before.connections[0].local_port.into();
    profile.connections[0].services = vec![Service::WebApp {
        name: "Grafana".into(),
        url: "https://grafana.acme.example".into(),
        group: Some("Infra".into()),
    }];
    assert_eq!(
        controller.check_profile(&profile),
        (Some(id.clone()), vec![])
    );
    controller
        .replace_organization(&id, profile.clone())
        .unwrap();

    let view = controller.view();
    assert_eq!(view.organizations.len(), 1);
    let after = &view.organizations[0];
    assert_eq!((&after.id, after.name.as_str()), (&id, "ACME"));
    assert_eq!(after.session, Session::Active);
    let names: Vec<_> = after.connections.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Nonprod", "Staging"]);
    assert_eq!(after.connections[0].id, before.connections[0].id);
    assert_eq!(
        after.connections[0].services,
        profile.connections[0].services
    );
    assert_eq!(state(&view, 0), ConnectionState::On);
    assert!(!after.connections[1].on);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(Fixture::starts(&home), 1, "it did not restart");

    // A new port restarts it, and it stays the same Connection.
    profile.connections[0].local_port = u32::from(Fixture::port());
    controller
        .replace_organization(&id, profile.clone())
        .unwrap();
    wait(&controller, "restarted", |v| {
        state(v, 0) == ConnectionState::On && Fixture::starts(&home) == 2
    });

    // An address of another Organization is still refused.
    let mut other = draft(&["Elsewhere"]);
    other.name = "Globex".into();
    let globex = controller.add_organization(other.clone()).unwrap();
    other.connections[0].address_patterns = profile.connections[0].address_patterns.clone();
    let refusal = controller.replace_organization(&globex, other).unwrap_err();
    assert_eq!(refusal.problems[0].field, Field::AddressPatterns);
    controller.stop_all();
}
