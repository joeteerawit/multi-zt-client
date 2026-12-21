//! The commands as the window calls them (`src/app/backend.ts`): the app's own plugins,
//! command list and controller on Tauri's mock runtime, with the fake cloudflared and a fake
//! `networksetup`. The arguments are the JSON the window sends, so a renamed argument or field
//! fails here and not only in the window.

use std::fs;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{INVOKE_KEY, MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::webview::InvokeRequest;
use tauri::{Listener, WebviewWindow, WebviewWindowBuilder};

use super::*;
use crate::app::controller::tests::{Case, draft, updates_from, wait};
use crate::app::{MAIN, start_controller, with_app};
use crate::connection::fake_cloudflared::Fixture;
use crate::connection::probe;
use crate::update::fake::{Answer, Fake};
use crate::update::{self, Activity};

const PUBKEY: &str = include_str!("../../update/fixtures/test-key.pub");

/// The app's plugins and commands on the mock runtime, with the updater's test key.
fn mock_app() -> tauri::App<MockRuntime> {
    let mut context = mock_context(noop_assets());
    context.config_mut().plugins.0.insert(
        "updater".into(),
        json!({ "pubkey": PUBKEY.trim(), "requireSignedVersion": true }),
    );
    with_app(mock_builder()).build(context).expect("a mock app")
}

/// The app with its main window, as at a start, and every `view` event it sent.
struct App {
    case: Case,
    app: tauri::App<MockRuntime>,
    window: WebviewWindow<MockRuntime>,
    views: Arc<Mutex<Vec<Value>>>,
}

impl App {
    fn start() -> App {
        App::with_updates(update::Config::blocked("Updates are not tested here."))
    }

    fn with_updates(updates: update::Config) -> App {
        let case = Case::new();
        let app = mock_app();
        let views = Arc::new(Mutex::new(Vec::new()));
        let seen = views.clone();
        app.listen_any("view", move |event| {
            seen.lock()
                .unwrap()
                .push(serde_json::from_str(event.payload()).unwrap());
        });
        start_controller(app.handle(), case.config(updates)).unwrap();
        let window = WebviewWindowBuilder::new(&app, MAIN, Default::default())
            .build()
            .unwrap();
        App {
            case,
            app,
            window,
            views,
        }
    }

    /// Runs a command as the window's `invoke` does: its answer, or the error the window gets.
    fn invoke(&self, command: &str, arguments: Value) -> Result<Value, Value> {
        tauri::test::get_ipc_response(
            &self.window,
            InvokeRequest {
                cmd: command.into(),
                callback: CallbackFn(0),
                error: CallbackFn(1),
                url: "tauri://localhost".parse().unwrap(),
                body: InvokeBody::Json(arguments),
                headers: Default::default(),
                invoke_key: INVOKE_KEY.into(),
            },
        )
        .map(|body| body.deserialize::<Value>().unwrap())
    }

    fn controller(&self) -> Controller {
        self.app.state::<Controller>().inner().clone()
    }

    /// The newest `view` event, once it shows what `done` wants.
    fn view_event(&self, what: &str, done: impl Fn(&Value) -> bool) -> Value {
        wait(&self.controller(), what, |_| {
            self.views.lock().unwrap().last().is_some_and(&done)
        });
        self.views.lock().unwrap().last().cloned().unwrap()
    }

    /// Adds Acme as the Add sheet does and signs in with an organization token.
    fn add_and_sign_in(&self, names: &[&str]) -> (String, Value) {
        let id = self
            .invoke("add_organization", json!({ "organization": draft(names) }))
            .unwrap();
        let id = id.as_str().unwrap().to_string();
        self.view_event("sign-in page", |view| {
            view["organizations"][0]["signInLinkOpened"] == true
        });
        Fixture::approve(&self.case.home(&id), "jwt");
        let view = self.view_event("on", |view| {
            view["organizations"][0]["connections"][0]["state"] == "on"
        });
        (id, view)
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.controller().quit();
    }
}

fn refusal(message: &str) -> Value {
    json!({ "message": message, "problems": [] })
}

#[test]
fn the_window_gets_the_view_and_every_change() {
    let app = App::start();

    let first = app.invoke("get_view", json!({})).unwrap();
    assert_eq!(first["organizations"], json!([]));
    assert_eq!(first["storageProblem"], Value::Null);
    assert_eq!(
        first["automaticProxy"],
        json!({ "setting": null, "active": false, "problem": null, "ask": false })
    );
    assert_eq!(first["update"]["blocked"], "Updates are not tested here.");
    assert_eq!(
        app.views.lock().unwrap().first(),
        Some(&first),
        "the same view is sent at the start"
    );

    let id = app
        .invoke(
            "add_organization",
            json!({ "organization": draft(&["Nonprod"]) }),
        )
        .unwrap();
    let id = id.as_str().unwrap().to_string();
    let view = app.view_event("added", |view| {
        view["organizations"][0]["session"] == "signingIn"
    });
    let acme = &view["organizations"][0];
    assert_eq!(acme["id"], id.as_str());
    assert_eq!(acme["name"], "Acme");
    assert_eq!(acme["connections"][0]["on"], true);

    app.invoke(
        "rename_organization",
        json!({ "organizationId": id, "name": "Acme Labs" }),
    )
    .unwrap();
    app.view_event("renamed", |view| {
        view["organizations"][0]["name"] == "Acme Labs"
    });
    let saved = fs::read_to_string(app.case.data_dir().join("organizations.json")).unwrap();
    assert!(saved.contains("Acme Labs"), "{saved}");

    let refused = app
        .invoke(
            "rename_organization",
            json!({ "organizationId": id, "name": " " }),
        )
        .unwrap_err();
    assert_eq!(refused["message"], Value::Null);
    assert_eq!(refused["problems"][0]["field"], "organizationName");

    app.invoke("cancel_sign_in", json!({ "organizationId": id }))
        .unwrap();
    app.view_event("cancelled", |view| {
        view["organizations"][0]["session"] == "signedOut"
    });

    app.invoke("remove_organization", json!({ "organizationId": id }))
        .unwrap();
    assert_eq!(
        app.invoke("get_view", json!({})).unwrap()["organizations"],
        json!([])
    );
    assert!(!app.case.home(&id).join(".cloudflared").exists());
}

#[test]
fn connections_are_added_switched_edited_and_removed() {
    let app = App::start();
    let (id, view) = app.add_and_sign_in(&["Nonprod"]);
    let nonprod = view["organizations"][0]["connections"][0]["id"].clone();
    let port = Fixture::port();
    let prod_draft = json!({
        "name": "Prod",
        "hostname": "connect-prod.acme.example",
        "localPort": port,
        "addressPatterns": ["*.prod.acme.example"],
        "services": [],
    });

    let prod = app
        .invoke(
            "add_connection",
            json!({ "organizationId": id, "connection": prod_draft }),
        )
        .unwrap();
    let view = app.view_event("added", |view| {
        view["organizations"][0]["connections"][1]["id"] == prod
    });
    assert_eq!(view["organizations"][0]["connections"][1]["on"], false);
    assert!(!probe::port_in_use(port), "a new connection starts off");

    app.invoke(
        "set_connection_on",
        json!({ "connectionId": prod, "on": true }),
    )
    .unwrap();
    app.view_event("prod on", |view| {
        view["organizations"][0]["connections"][1]["state"] == "on"
    });
    assert!(probe::port_in_use(port));

    let mut renamed = prod_draft.clone();
    renamed["name"] = json!("Prod EU");
    app.invoke(
        "update_connection",
        json!({ "organizationId": id, "connectionId": prod, "connection": renamed }),
    )
    .unwrap();
    app.view_event("renamed", |view| {
        view["organizations"][0]["connections"][1]["name"] == "Prod EU"
    });

    app.invoke(
        "remove_connection",
        json!({ "organizationId": id, "connectionId": prod }),
    )
    .unwrap();
    assert!(!probe::port_in_use(port), "its cloudflared has stopped");
    assert_eq!(
        app.invoke(
            "remove_connection",
            json!({ "organizationId": id, "connectionId": nonprod }),
        ),
        Err(refusal(
            "An organization needs at least one connection. Remove the organization instead."
        ))
    );

    app.invoke("sign_out", json!({ "organizationId": id }))
        .unwrap();
    let view = app.view_event("signed out", |view| {
        view["organizations"][0]["session"] == "signedOut"
    });
    assert_eq!(
        view["organizations"][0]["connections"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let tokens = app.case.home(&id).join(".cloudflared");
    assert_eq!(fs::read_dir(tokens).unwrap().count(), 0);
}

#[test]
fn services_are_saved_and_refused_as_the_window_asks() {
    let app = App::start();
    let id = app
        .invoke(
            "add_organization",
            json!({ "organization": draft(&["Nonprod"]) }),
        )
        .unwrap();
    app.invoke("cancel_sign_in", json!({ "organizationId": id }))
        .unwrap();
    let nonprod = app.invoke("get_view", json!({})).unwrap()["organizations"][0]["connections"][0]
        ["id"]
        .clone();
    let grafana = |name: &str, url: &str| json!({ "kind": "webApp", "name": name, "url": url });

    app.invoke(
        "add_service",
        json!({
            "connectionId": nonprod,
            "service": grafana("Grafana", "https://grafana.nonprod.acme.example"),
        }),
    )
    .unwrap();
    app.invoke(
        "update_service",
        json!({
            "connectionId": nonprod,
            "index": 0,
            "name": "Grafana",
            "service": grafana("Grafana EU", "https://grafana-eu.nonprod.acme.example"),
        }),
    )
    .unwrap();
    let view = app.invoke("get_view", json!({})).unwrap();
    assert_eq!(
        view["organizations"][0]["connections"][0]["services"],
        json!([grafana(
            "Grafana EU",
            "https://grafana-eu.nonprod.acme.example"
        )])
    );

    let which = json!({ "connectionId": nonprod, "index": 0, "name": "Grafana EU" });
    assert_eq!(
        app.invoke("open_service", which.clone()),
        Err(refusal("Turn on Nonprod to open Grafana EU."))
    );
    assert_eq!(app.case.fixture.opened(), Vec::<String>::new());
    // A web app has nothing to copy, so the clipboard is never touched.
    assert_eq!(
        app.invoke("copy_service", which.clone()),
        Err(refusal("Grafana EU cannot be copied."))
    );
    let stale = json!({ "connectionId": nonprod, "index": 0, "name": "Grafana" });
    assert_eq!(
        app.invoke("remove_service", stale),
        Err(refusal("It was removed meanwhile."))
    );

    app.invoke("remove_service", which).unwrap();
    let view = app.invoke("get_view", json!({})).unwrap();
    assert_eq!(
        view["organizations"][0]["connections"][0]["services"],
        json!([])
    );
}

#[test]
fn a_connection_signs_in_on_its_own_when_the_window_names_it() {
    let app = App::start();
    let id = app
        .invoke(
            "add_organization",
            json!({ "organization": draft(&["Nonprod", "Prod"]) }),
        )
        .unwrap();
    app.invoke("cancel_sign_in", json!({ "organizationId": id }))
        .unwrap();
    let prod =
        app.invoke("get_view", json!({})).unwrap()["organizations"][0]["connections"][1]["id"]
            .clone();
    assert_eq!(
        app.invoke(
            "set_connection_on",
            json!({ "connectionId": prod, "on": true })
        ),
        Err(refusal("Sign in to Acme first."))
    );

    app.invoke(
        "sign_in",
        json!({ "organizationId": id, "connectionId": prod }),
    )
    .unwrap();

    let view = app.view_event("sign-in page", |view| {
        view["organizations"][0]["signInLinkOpened"] == true
    });
    assert_eq!(view["organizations"][0]["signInConnectionId"], prod);
    assert_eq!(app.case.fixture.opened().len(), 1);
    assert_eq!(
        app.invoke(
            "sign_in",
            json!({ "organizationId": id, "connectionId": null })
        ),
        Err(refusal("A sign-in to Acme is already in progress."))
    );
}

#[test]
fn the_automatic_proxy_answer_and_the_update_switch_are_kept() {
    let app = App::start();

    app.invoke("set_automatic_proxy", json!({ "enabled": false }))
        .unwrap();
    app.invoke("set_automatic_update_check", json!({ "enabled": false }))
        .unwrap();

    let view = app.view_event("both saved", |view| {
        view["automaticProxy"]["setting"] == false && view["update"]["automatic"] == false
    });
    assert_eq!(view["automaticProxy"]["ask"], false);
    assert!(app.case.data_dir().join("automatic-proxy.json").exists());
    assert!(app.case.data_dir().join("updates.json").exists());
    assert_eq!(app.case.networksetup.changes(), Vec::<String>::new());
    assert_eq!(
        app.invoke("check_for_updates", json!({})),
        Err(refusal("Updates are not tested here.")),
        "a copy that does not update itself says why"
    );
    let port = app.invoke("suggest_port", json!({})).unwrap();
    assert!(port.as_u64().is_some_and(|port| port >= 41001), "{port}");
}

#[test]
fn restart_to_update_keeps_the_app_running_when_the_install_fails() {
    let fake = Fake::answering(vec![Answer::Newer {
        download: Ok(()),
        install: Err("the disk is full".into()),
    }]);
    let app = App::with_updates(updates_from(fake.clone()));
    app.invoke("check_for_updates", json!({})).unwrap();
    app.view_event("ready", |view| view["update"]["activity"] == "ready");

    let refused = app.invoke("restart_to_update", json!({})).unwrap_err();

    let message = refused["message"].as_str().unwrap();
    assert!(message.contains("the disk is full"), "{message}");
    assert_eq!(fake.installs(), 1);
    assert_eq!(
        app.controller().view().update.activity,
        Activity::Ready,
        "it can be tried again"
    );
}

#[test]
fn review_update_shows_the_update_in_the_main_window_only() {
    let app = App::start();
    let menu =
        WebviewWindowBuilder::new(&app.app, super::super::menu_bar::LABEL, Default::default())
            .build()
            .unwrap();
    let heard = Arc::new(Mutex::new(Vec::new()));
    for window in [&app.window, &menu] {
        let heard = heard.clone();
        let label = window.label().to_string();
        window.listen("review-update", move |_| {
            heard.lock().unwrap().push(label.clone());
        });
    }

    app.invoke("review_update", json!({})).unwrap();

    assert_eq!(*heard.lock().unwrap(), [MAIN]);
}

/// A Profile of Organization `name` with one Connection, `connection`, on a free port.
fn profile(name: &str, connection: &str) -> String {
    let lower = connection.to_lowercase();
    json!({
        "version": 1,
        "organization": {
            "name": name,
            "connections": [{
                "name": connection,
                "hostname": format!("connect-{lower}.acme.example"),
                "localPort": Fixture::port(),
                "addressPatterns": [format!("*.{lower}.acme.example")],
                "services": [],
            }],
        },
    })
    .to_string()
}

fn problems(imported: &Imported) -> Vec<(String, String)> {
    serde_json::to_value(imported).unwrap()["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|problem| {
            (
                problem["field"].as_str().unwrap().to_string(),
                problem["message"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn an_imported_profile_is_checked_like_typed_input() {
    let app = App::start();
    let controller = app.controller();
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, contents: &[u8]| {
        let path = dir.path().join(name);
        fs::write(&path, contents).unwrap();
        path
    };

    let good = read_profile(
        &file("good.json", profile("Acme", "Nonprod").as_bytes()),
        &controller,
    );
    assert_eq!(problems(&good), []);
    let organization = good.organization.as_ref().expect("the draft for the sheet");
    assert_eq!(organization.name, "Acme");
    assert_eq!(organization.connections[0].name, "Nonprod");

    // The sheet shows the clash with what is saved, under its field.
    controller.add_organization(draft(&["Nonprod"])).unwrap();
    let taken = read_profile(
        &file("taken.json", profile("acme", "Labs").as_bytes()),
        &controller,
    );
    assert!(taken.organization.is_some());
    assert_eq!(
        problems(&taken)
            .into_iter()
            .map(|(field, _)| field)
            .collect::<Vec<_>>(),
        ["organizationName"]
    );

    let not_json = read_profile(&file("notes.json", b"{ not json"), &controller);
    assert!(not_json.organization.is_none());
    let [(field, message)] = problems(&not_json).try_into().unwrap();
    assert_eq!(field, "profile");
    assert!(
        message.starts_with("This file is not a profile: "),
        "{message}"
    );

    let mut big = profile("Acme", "Nonprod").into_bytes();
    big.resize(MAX_PROFILE_BYTES as usize + 1, b' ');
    assert_eq!(
        problems(&read_profile(&file("big.json", &big), &controller)),
        [(
            "profile".to_string(),
            "The file is too big to be a profile.".to_string()
        )]
    );

    let [(_, message)] = problems(&read_profile(&dir.path().join("gone.json"), &controller))
        .try_into()
        .unwrap();
    assert!(
        message.starts_with("The file cannot be read: "),
        "{message}"
    );
}

#[test]
fn input_the_commands_do_not_understand_is_refused_before_anything_changes() {
    let app = App::start();
    let id = app
        .invoke(
            "add_organization",
            json!({ "organization": draft(&["Nonprod"]) }),
        )
        .unwrap();
    app.invoke("cancel_sign_in", json!({ "organizationId": id }))
        .unwrap();
    let before = app.view_event("cancelled", |view| {
        view["organizations"][0]["session"] == "signedOut"
    });
    let connection = before["organizations"][0]["connections"][0]["id"].clone();
    let file = app.case.data_dir().join("organizations.json");
    let saved = fs::read(&file).unwrap();

    for (command, arguments) in [
        (
            "add_organization",
            json!({ "organization": { "name": "Labs" } }),
        ),
        (
            "rename_organization",
            json!({ "organization_id": id, "name": "Labs" }),
        ),
        ("remove_organization", json!({ "organizationId": 7 })),
        ("add_connection", json!({ "organizationId": id })),
        (
            "update_connection",
            json!({ "organizationId": id, "connectionId": connection, "connection": [] }),
        ),
        ("remove_connection", json!({ "organizationId": id })),
        (
            "set_connection_on",
            json!({ "connectionId": connection, "on": "yes" }),
        ),
        (
            "add_service",
            json!({ "connectionId": connection, "service": { "kind": "ftp" } }),
        ),
        (
            "update_service",
            json!({ "connectionId": connection, "index": -1 }),
        ),
        (
            "remove_service",
            json!({ "connectionId": connection, "name": "Grafana" }),
        ),
        (
            "open_service",
            json!({ "connectionId": connection, "index": 0 }),
        ),
        ("copy_service", json!({ "index": 0, "name": "Grafana" })),
        ("set_automatic_proxy", json!({ "enabled": 1 })),
        ("set_automatic_update_check", json!({})),
        ("sign_in", json!({ "connectionId": connection })),
        ("cancel_sign_in", json!({})),
        ("sign_out", json!({ "organizationId": null })),
    ] {
        let refused = app.invoke(command, arguments).unwrap_err();
        let message = refused.as_str().unwrap_or_default();
        assert!(
            message.starts_with("invalid args `") && message.contains(command),
            "{command}: {refused}"
        );
    }

    let after = app.invoke("get_view", json!({})).unwrap();
    assert_eq!(after["organizations"].as_array().unwrap().len(), 1);
    assert_eq!(after["organizations"][0]["name"], "Acme");
    assert_eq!(after["organizations"][0]["session"], "signedOut");
    assert_eq!(fs::read(&file).unwrap(), saved);
    assert_eq!(app.case.networksetup.changes(), Vec::<String>::new());
}

#[test]
fn closing_the_main_window_keeps_the_app_and_its_window() {
    let app = mock_app();
    WebviewWindowBuilder::new(&app, MAIN, Default::default())
        .build()
        .unwrap();
    WebviewWindowBuilder::new(&app, super::super::menu_bar::LABEL, Default::default())
        .build()
        .unwrap();
    // Whether the close was asked for, and whether the window was still there afterwards.
    let result = Arc::new(Mutex::new(None));
    let seen = result.clone();
    let (mut asked, mut rounds) = (false, 0);

    // The mock event loop handles one message a round, a second apart, and ends once no
    // window is left. Without a close request it ends after a minute instead of hanging.
    app.run(move |app, event| match event {
        tauri::RunEvent::Ready => app.get_webview_window(MAIN).unwrap().close().unwrap(),
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { .. },
            ..
        } if label == MAIN => asked = true,
        tauri::RunEvent::MainEventsCleared if seen.lock().unwrap().is_none() => {
            rounds += 1;
            if asked || rounds > 60 {
                *seen.lock().unwrap() = Some((asked, app.get_webview_window(MAIN).is_some()));
                for window in app.webview_windows().into_values() {
                    window.destroy().unwrap();
                }
            }
        }
        _ => {}
    });

    assert_eq!(*result.lock().unwrap(), Some((true, true)));
}
