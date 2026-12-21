//! Setting and restoring the Automatic Proxy against the fake networksetup, and the helper
//! restoring it after the app is killed.

use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::fake_networksetup::FakeNetworksetup;
use super::previous::{self, Backup, NotSet};
use super::*;
use crate::connection::fake_cloudflared::test_program;
use crate::connection::watchdog::{self, Watchdog};

const BASE: &str = "http://127.0.0.1:45999/proxy.pac";
const OURS: &str = "http://127.0.0.1:45999/proxy.pac?v=1";
const WIFI: &str = "Wi-Fi";
const LAN: &str = "USB 10/100/1000 LAN";
const BRIDGE: &str = "Thunderbolt Bridge";
const THEIRS: &str = "http://wpad.acme.example/proxy.pac";

struct Case {
    fake: FakeNetworksetup,
    data: tempfile::TempDir,
}

impl Case {
    fn new() -> Case {
        crate::connection::fake_cloudflared::capture_log();
        Case {
            fake: FakeNetworksetup::default(),
            data: tempfile::tempdir().unwrap(),
        }
    }

    fn backup(&self) -> Backup {
        Backup::new(backup_path(self.data.path()))
    }

    fn apply(&self) -> Result<usize, NotSet> {
        previous::apply(&self.fake.networksetup(), &self.backup(), BASE, OURS)
    }

    fn restore(&self) -> Result<(), String> {
        previous::restore(&self.fake.networksetup(), &self.backup())
    }

    fn saved(&self) -> Option<previous::Saved> {
        self.backup().read().unwrap()
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn sets_every_enabled_service_after_saving_the_earlier_settings() {
    let case = Case::new();
    case.fake.set_auto(WIFI, THEIRS, false);

    assert_eq!(case.apply(), Ok(2));

    assert_eq!(case.fake.auto(WIFI), (Some(OURS.into()), true));
    assert_eq!(case.fake.auto(LAN), (Some(OURS.into()), true));
    assert_eq!(
        case.fake.auto(BRIDGE),
        (None, false),
        "disabled: left alone"
    );
    let saved = case.saved().expect("saved before the change");
    assert_eq!(saved.url, BASE);
    assert_eq!(
        saved.services,
        [
            previous::Previous {
                service: WIFI.into(),
                url: Some(THEIRS.into()),
                enabled: false
            },
            previous::Previous {
                service: LAN.into(),
                url: None,
                enabled: false
            },
        ]
    );
    let mode = fs::metadata(backup_path(case.data.path()))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn restores_an_earlier_url_and_its_state_exactly() {
    let case = Case::new();
    case.fake.set_auto(WIFI, THEIRS, false);
    case.apply().unwrap();

    assert_eq!(case.restore(), Ok(()));

    assert_eq!(case.fake.auto(WIFI), (Some(THEIRS.into()), false));
    // Never set: it cannot be `(null)` again, so it is off.
    assert_eq!(case.fake.auto(LAN), (Some(OURS.into()), false));
    assert!(case.saved().is_none(), "deleted after a full restore");

    // The app's URL left off counts as never set the next time.
    case.apply().unwrap();
    assert_eq!(case.saved().unwrap().services[1].url, None);
    case.restore().unwrap();
    assert_eq!(case.fake.auto(LAN), (Some(OURS.into()), false));
}

#[test]
fn another_proxy_is_left_alone() {
    let others: [&dyn Fn(&FakeNetworksetup); 5] = [
        &|fake| fake.set_auto(LAN, THEIRS, true),
        &|fake| fake.set_other("discovery", LAN, "On"),
        &|fake| fake.set_other("webproxy", LAN, "Yes"),
        &|fake| fake.set_other("securewebproxy", LAN, "Yes"),
        &|fake| fake.set_other("socksfirewallproxy", LAN, "Yes"),
    ];
    for (index, other) in others.iter().enumerate() {
        let case = Case::new();
        other(&case.fake);

        let refused = case.apply();

        let Err(NotSet::OtherProxy(message)) = refused else {
            panic!("{index}: {refused:?}");
        };
        assert!(message.contains(LAN), "{message}");
        assert_eq!(case.fake.changes(), Vec::<String>::new(), "{index}");
        assert!(case.saved().is_none(), "{index}");
    }
}

#[test]
fn another_proxy_on_a_disabled_service_does_not_count() {
    let case = Case::new();
    case.fake.set_other("webproxy", BRIDGE, "Yes");

    assert_eq!(case.apply(), Ok(2));
}

#[test]
fn a_change_by_the_person_is_kept() {
    let case = Case::new();
    case.apply().unwrap();
    case.fake.set_auto(WIFI, THEIRS, true);

    // A new PAC file only changes the services that are still the app's.
    let newer = "http://127.0.0.1:45999/proxy.pac?v=2";
    assert_eq!(
        previous::update(&case.fake.networksetup(), &case.backup(), newer),
        Ok(1)
    );
    assert_eq!(case.fake.auto(WIFI), (Some(THEIRS.into()), true));
    assert_eq!(case.fake.auto(LAN), (Some(newer.into()), true));
    assert_eq!(case.saved().unwrap().services.len(), 1);

    case.restore().unwrap();
    assert_eq!(case.fake.auto(WIFI), (Some(THEIRS.into()), true));
    assert!(!case.fake.auto(LAN).1);
}

#[test]
fn a_failure_while_setting_puts_back_what_was_set() {
    let case = Case::new();
    case.fake.set_auto(WIFI, THEIRS, false);
    case.fake.fail(LAN);

    let refused = case.apply();

    let Err(NotSet::Failed(message)) = refused else {
        panic!("{refused:?}")
    };
    assert!(
        message.starts_with("The Automatic Proxy of USB 10/100/1000 LAN could not be set"),
        "{message}"
    );
    assert_eq!(case.fake.auto(WIFI), (Some(THEIRS.into()), false));
    assert!(case.saved().is_none());
}

#[test]
fn a_partial_restore_names_what_was_not_restored_and_keeps_it() {
    let case = Case::new();
    case.fake.set_auto(WIFI, THEIRS, false);
    case.apply().unwrap();
    case.fake.fail(WIFI);

    let message = case.restore().expect_err("Wi-Fi fails");

    assert!(
        message.starts_with("The earlier Automatic Proxy of Wi-Fi was not restored"),
        "{message}"
    );
    assert!(!case.fake.auto(LAN).1, "the other one is restored");
    let left = case.saved().expect("kept for the next try");
    assert_eq!(left.services.len(), 1);
    assert_eq!(left.services[0].service, WIFI);

    fs::remove_file(case.fake.path().join(format!(
        "fail-{}",
        WIFI.bytes().map(|b| format!("{b:02x}")).collect::<String>()
    )))
    .unwrap();
    assert_eq!(case.restore(), Ok(()));
    assert_eq!(case.fake.auto(WIFI), (Some(THEIRS.into()), false));
    assert!(case.saved().is_none());
}

#[test]
fn a_refusal_or_a_password_prompt_is_reported() {
    for (flag, contents, expected) in [
        (
            "deny",
            "** Error: Command requires admin privileges.\n",
            "networksetup said \"** Error: Command requires admin privileges.\"",
        ),
        ("password", "", "networksetup said \"Password:\""),
        ("ignore", "", "networksetup changed nothing"),
    ] {
        let case = Case::new();
        case.fake.flag(flag, contents);

        let refused = case.apply();

        let Err(NotSet::Failed(message)) = refused else {
            panic!("{flag}: {refused:?}")
        };
        assert!(message.contains(expected), "{flag}: {message}");
        assert!(case.saved().is_none(), "{flag}");
    }
}

#[test]
fn a_networksetup_that_hangs_is_given_up_on() {
    let case = Case::new();
    case.fake.flag("hang", "");
    let started = Instant::now();

    let networksetup = Networksetup {
        timeout: Duration::from_secs(2),
        ..case.fake.networksetup()
    };
    let refused = previous::apply(&networksetup, &case.backup(), BASE, OURS);

    let Err(NotSet::Failed(message)) = refused else {
        panic!("{refused:?}")
    };
    assert!(
        message.contains("did not answer within 2 seconds"),
        "{message}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "{:?}",
        started.elapsed()
    );
    // The killed change changed nothing, so there was nothing to put back.
    assert_eq!(case.fake.auto(WIFI), (None, false));
    assert!(case.saved().is_none());
}

/// The worker, against the fake.
fn worker(case: &Case, pac: &str) -> AutomaticProxy {
    AutomaticProxy::start(
        case.data.path(),
        case.fake.networksetup(),
        pac.into(),
        Arc::new(|| {}),
    )
    .unwrap()
}

#[test]
fn nothing_changes_until_the_person_answers() {
    let case = Case::new();
    let proxy = worker(&case, "one");

    proxy.want(true, "one".into());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(case.fake.changes(), Vec::<String>::new());
    assert_eq!(proxy.status().setting, None);

    proxy.set_setting(true).unwrap();
    wait_until("set", || proxy.status().active);
    let url = case.fake.auto(WIFI).0.unwrap();
    assert!(url.starts_with(&proxy.base_url()), "{url}");

    // An edit changes the URL, so macOS and browsers load the file again.
    proxy.want(true, "two".into());
    wait_until("new URL", || {
        case.fake.auto(WIFI).0.as_deref() != Some(&url)
    });

    proxy.want(false, "two".into());
    wait_until("restored", || !proxy.status().active);
    assert!(!case.fake.auto(WIFI).1);
    assert!(case.saved().is_none());

    // The Settings switch turns it off while a Connection stays on.
    proxy.want(true, "two".into());
    wait_until("set again", || proxy.status().active);
    proxy.set_setting(false).unwrap();
    wait_until("off", || !proxy.status().active);
    assert!(!case.fake.auto(WIFI).1);

    // The answer is kept between starts.
    drop(proxy);
    let proxy = worker(&case, "two");
    assert_eq!(proxy.status().setting, Some(false));
}

#[test]
fn a_failure_is_shown_once_and_not_retried_in_a_loop() {
    let case = Case::new();
    case.fake
        .flag("deny", "** Error: Command requires admin privileges.\n");
    let proxy = worker(&case, "one");
    proxy.set_setting(true).unwrap();

    proxy.want(true, "one".into());
    wait_until("problem", || proxy.status().problem.is_some());
    let tries = case.fake.changes().len();
    proxy.want(true, "two".into());
    proxy.want(true, "three".into());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        case.fake.changes().len(),
        tries,
        "no retry without the person"
    );
    assert!(!proxy.status().active);

    // Turning a Connection on again is a new try.
    case.fake.unflag("deny");
    proxy.want(false, "three".into());
    proxy.want(true, "three".into());
    wait_until("set", || proxy.status().active);
    assert_eq!(proxy.status().problem, None);
}

#[test]
fn quitting_restores() {
    let case = Case::new();
    case.fake.set_auto(WIFI, THEIRS, false);
    let proxy = worker(&case, "one");
    proxy.set_setting(true).unwrap();
    proxy.want(true, "one".into());
    wait_until("set", || proxy.status().active);

    proxy.shut_down();

    assert_eq!(case.fake.auto(WIFI), (Some(THEIRS.into()), false));
    assert!(case.saved().is_none());
}

#[test]
fn the_next_start_repairs_what_a_crash_left() {
    let case = Case::new();
    case.fake.set_auto(WIFI, THEIRS, false);
    case.apply().unwrap();
    // The app died here without restoring, and no helper ran.

    let proxy = worker(&case, "one");

    wait_until("repaired", || case.saved().is_none());
    assert_eq!(case.fake.auto(WIFI), (Some(THEIRS.into()), false));
    assert!(!case.fake.auto(LAN).1);
    assert_eq!(proxy.status().problem, None);
}

#[test]
fn a_repair_that_fails_is_shown() {
    let case = Case::new();
    case.apply().unwrap();
    case.fake.fail(WIFI);

    let proxy = worker(&case, "one");

    wait_until("problem", || proxy.status().problem.is_some());
    let problem = proxy.status().problem.unwrap();
    assert!(problem.contains("Wi-Fi was not restored"), "{problem}");
}

/// The watchdog helper, run as this test binary by the fake app below.
#[test]
fn fake_watchdog_main() {
    if std::env::args().any(|arg| arg == watchdog::ARG) {
        watchdog::serve(std::io::stdin().lock(), Duration::from_millis(200));
        std::process::exit(0);
    }
}

/// An app that starts the helper, sets the Automatic Proxy and waits to be killed.
#[test]
fn fake_app_main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(start) = args.iter().position(|arg| arg == "fake-app") else {
        return;
    };
    let [helper, program, backup] = [&args[start + 1], &args[start + 2], &args[start + 3]];
    let watchdog = Watchdog::start(PathBuf::from(helper)).unwrap();
    watchdog.restore_proxy_on_exit(Path::new(program), Path::new(backup));
    let networksetup = Networksetup {
        program: PathBuf::from(program),
        timeout: Duration::from_secs(5),
    };
    previous::apply(&networksetup, &Backup::new(backup.into()), BASE, OURS).unwrap();
    println!("ready");
    std::thread::sleep(Duration::from_secs(60));
    std::process::exit(0);
}

#[test]
fn the_watchdog_restores_after_the_app_is_killed() {
    let case = Case::new();
    case.fake.set_auto(WIFI, THEIRS, false);
    let exe = std::env::current_exe().unwrap();
    let helper = case.data.path().join("helper");
    test_program(&helper, "automatic_proxy::tests::fake_watchdog_main");
    let backup = backup_path(case.data.path());

    let mut app = Command::new(&exe)
        .args([
            "--exact",
            "automatic_proxy::tests::fake_app_main",
            "--nocapture",
            "--test-threads=1",
            "--",
            "fake-app",
        ])
        .arg(&helper)
        .arg(case.fake.program())
        .arg(&backup)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let (ready, said) = mpsc::channel();
    let stdout = app.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            // The test harness writes its own text before it on the same line.
            if line.ends_with("ready") {
                let _ = ready.send(());
            }
        }
    });
    said.recv_timeout(Duration::from_secs(20))
        .expect("the app set it");
    assert_eq!(case.fake.auto(WIFI), (Some(OURS.into()), true));

    app.kill().unwrap(); // SIGKILL
    app.wait().unwrap();

    wait_until("restored by the helper", || {
        case.fake.auto(WIFI) == (Some(THEIRS.into()), false) && !backup.exists()
    });
    assert!(!case.fake.auto(LAN).1);
}

#[test]
fn a_damaged_file_of_earlier_settings_is_kept_and_nothing_is_changed() {
    let case = Case::new();
    case.fake.set_auto(WIFI, THEIRS, false);
    let path = backup_path(case.data.path());
    fs::write(&path, "{ not json").unwrap();

    let refused = case.apply();

    let Err(NotSet::Failed(message)) = refused else {
        panic!("{refused:?}")
    };
    let start = format!(
        "The earlier proxy settings in {} cannot be read",
        path.display()
    );
    assert!(message.starts_with(&start), "{message}");
    assert!(
        message.ends_with("Check the Automatic Proxy in System Settings > Network."),
        "{message}"
    );
    assert_eq!(case.fake.changes(), Vec::<String>::new());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{ not json",
        "kept for the person to check"
    );
}

#[test]
fn a_mac_without_an_enabled_network_service_is_told_so() {
    let case = Case::new();
    case.fake.services(&["*Thunderbolt Bridge"]);

    assert_eq!(
        case.apply(),
        Err(NotSet::Failed(
            "The Mac has no enabled network service.".into()
        ))
    );
    assert!(case.saved().is_none());
}

#[test]
fn settings_that_cannot_be_written_down_first_are_not_changed() {
    let case = Case::new();
    case.fake.set_auto(WIFI, THEIRS, false);
    let read_only = |read_only: bool| {
        let mode = if read_only { 0o500 } else { 0o700 };
        fs::set_permissions(case.data.path(), fs::Permissions::from_mode(mode)).unwrap();
    };

    // Not even the lock file can be made.
    read_only(true);
    let first = case.apply();
    read_only(false);
    // The lock file is left from an earlier run; the settings still cannot be saved.
    case.restore().unwrap();
    read_only(true);
    let second = case.apply();
    read_only(false);

    for (refused, start) in [
        (first, "The earlier proxy settings cannot be read: "),
        (
            second,
            "The current proxy settings could not be saved, so nothing was changed: ",
        ),
    ] {
        let Err(NotSet::Failed(message)) = refused else {
            panic!("{refused:?}")
        };
        assert!(message.starts_with(start), "{message}");
    }
    assert_eq!(case.fake.changes(), Vec::<String>::new());
    assert_eq!(case.fake.auto(WIFI), (Some(THEIRS.into()), false));
}

#[test]
fn a_service_removed_meanwhile_does_not_keep_the_file() {
    let case = Case::new();
    case.apply().unwrap();
    // The person deleted the USB adapter's service in System Settings.
    case.fake.services(&[WIFI, "*Thunderbolt Bridge"]);

    assert_eq!(case.restore(), Ok(()));

    assert!(!case.fake.auto(WIFI).1);
    assert!(case.saved().is_none(), "nothing is left to restore");
}

#[test]
fn a_new_port_that_cannot_be_set_everywhere_keeps_every_service_to_restore() {
    let case = Case::new();
    case.apply().unwrap();
    case.fake.fail(WIFI);
    let newer = "http://127.0.0.1:45999/proxy.pac?v=2";

    let refused = previous::update(&case.fake.networksetup(), &case.backup(), newer);

    let message = refused.expect_err("Wi-Fi fails");
    assert!(
        message.contains("The parameters were not valid."),
        "{message}"
    );
    assert_eq!(case.fake.auto(LAN), (Some(newer.into()), true));
    let services: Vec<String> = case
        .saved()
        .unwrap()
        .services
        .into_iter()
        .map(|previous| previous.service)
        .collect();
    assert_eq!(services, [WIFI, LAN]);
}

#[test]
fn a_new_port_with_nothing_set_changes_nothing() {
    let case = Case::new();

    let set = previous::update(
        &case.fake.networksetup(),
        &case.backup(),
        "http://127.0.0.1:45999/proxy.pac?v=2",
    );

    assert_eq!(set, Ok(0));
    assert_eq!(case.fake.changes(), Vec::<String>::new());
}

/// A `networksetup` that prints `output` to every question and exits with `code`.
fn saying(dir: &Path, output: &str, code: i32) -> networksetup::Networksetup {
    let program = dir.join(format!("networksetup-{code}-{}", output.len()));
    fs::write(
        &program,
        format!("#!/bin/sh\nprintf '%s' '{output}'\nexit {code}\n"),
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    networksetup::Networksetup {
        program,
        timeout: Duration::from_secs(60),
    }
}

#[test]
fn output_networksetup_is_not_known_to_print_is_named_not_guessed() {
    let dir = tempfile::tempdir().unwrap();
    let changed = saying(dir.path(), "Proxies moved to System Settings.\n", 0);
    let silent = saying(dir.path(), "", 0);
    let failing = saying(dir.path(), "", 3);
    let missing = networksetup::Networksetup {
        program: dir.path().join("gone"),
        timeout: Duration::from_secs(60),
    };

    let said = "networksetup said \"Proxies moved to System Settings.\"";
    assert_eq!(changed.services(), Err(said.to_string()));
    assert_eq!(changed.auto_proxy(WIFI), Err(said.to_string()));
    assert_eq!(changed.other_proxies(WIFI), Err(said.to_string()));
    assert_eq!(
        silent.all_services(),
        Err("networksetup said nothing".into())
    );
    assert_eq!(
        failing.services(),
        Err("networksetup ended with exit status: 3".into())
    );
    let not_started = missing.services().unwrap_err();
    assert!(
        not_started.starts_with("networksetup did not start: "),
        "{not_started}"
    );
}

#[test]
fn a_service_that_cannot_be_read_during_a_new_port_stays_to_be_restored() {
    let case = Case::new();
    case.fake.set_auto(WIFI, THEIRS, false);
    case.apply().unwrap();
    // Wi-Fi is gone from the list for a moment, so its setting cannot be read.
    case.fake.services(&[LAN]);
    let newer = "http://127.0.0.1:45999/proxy.pac?v=2";

    let refused = previous::update(&case.fake.networksetup(), &case.backup(), newer);

    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(case.fake.auto(LAN), (Some(newer.into()), true));
    case.fake.services(&[WIFI, LAN]);
    case.restore().unwrap();
    assert_eq!(case.fake.auto(WIFI), (Some(THEIRS.into()), false));
    assert!(!case.fake.auto(LAN).1);
}
