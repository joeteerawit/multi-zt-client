//! The update checks against a fake source and a fake wall clock: when they run, what they
//! leave in Settings, and that nothing is installed before Restart to Update.

use std::time::Instant;

use super::fake::{Answer, Fake};
use super::*;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const HOUR: Duration = Duration::from_secs(60 * 60);

/// A wall clock the test moves.
#[derive(Clone)]
struct Wall(Arc<Mutex<SystemTime>>);

impl Wall {
    fn new() -> Wall {
        Wall(Arc::new(Mutex::new(
            UNIX_EPOCH + Duration::from_secs(1_800_000_000),
        )))
    }

    fn advance(&self, by: Duration) {
        *lock(&self.0) += by;
    }

    fn back(&self, by: Duration) {
        *lock(&self.0) -= by;
    }
}

struct Case {
    dir: tempfile::TempDir,
    fake: Arc<Fake>,
    wall: Wall,
}

impl Case {
    fn new(answers: Vec<Answer>) -> Case {
        Case {
            dir: tempfile::tempdir().unwrap(),
            fake: Fake::answering(answers),
            wall: Wall::new(),
        }
    }

    fn start(&self) -> Updates {
        let wall = self.wall.clone();
        let config = Config {
            source: Ok(self.fake.clone()),
            timing: Timing {
                first: Duration::from_secs(30),
                every: DAY,
                retry: HOUR,
                poll: Duration::from_millis(5),
            },
            clock: Arc::new(move || *lock(&wall.0)),
        };
        Updates::start(self.dir.path(), config, Arc::new(|| {}))
    }

    /// Waits until the fake has been asked `count` times and that check is over.
    fn checked(&self, updates: &Updates, count: usize) -> Status {
        wait(updates, &format!("check {count}"), |status| {
            self.fake.checks() == count
                && matches!(status.activity, Activity::Idle | Activity::Ready)
                && status.result.is_some()
        })
    }

    /// Lets the worker look at the clock many times, and checks the count did not move.
    fn still(&self, count: usize) {
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(self.fake.checks(), count);
    }
}

fn wait(updates: &Updates, what: &str, done: impl Fn(&Status) -> bool) -> Status {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = updates.status();
        if done(&status) {
            return status;
        }
        assert!(Instant::now() < deadline, "{what}: {status:#?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn offline() -> Failure {
    Failure {
        message: "Could not check for updates: GitHub could not be reached.".into(),
        unreachable: true,
    }
}

#[test]
fn checks_shortly_after_start_and_then_once_a_day() {
    let case = Case::new(vec![]);
    let updates = case.start();
    case.still(0);

    case.wall.advance(Duration::from_secs(31));
    let status = case.checked(&updates, 1);
    let result = status.result.unwrap();
    assert_eq!(result.message, NEWEST);
    assert!(!result.failed);

    case.wall.advance(DAY - Duration::from_secs(60));
    case.still(1);
    case.wall.advance(Duration::from_secs(120));
    case.checked(&updates, 2);
}

#[test]
fn after_a_long_sleep_one_check_comes_right_away() {
    let case = Case::new(vec![]);
    let updates = case.start();
    case.wall.advance(Duration::from_secs(31));
    case.checked(&updates, 1);

    // Asleep for three days: the monotonic clock stood still, the wall clock did not.
    case.wall.advance(3 * DAY);

    case.checked(&updates, 2);
    case.still(2);
}

#[test]
fn a_clock_set_back_counts_as_due() {
    let case = Case::new(vec![]);
    let updates = case.start();
    case.wall.advance(Duration::from_secs(31));
    case.checked(&updates, 1);

    case.wall.back(2 * DAY);

    case.checked(&updates, 2);
}

#[test]
fn with_the_setting_off_only_check_now_checks() {
    let case = Case::new(vec![]);
    let updates = case.start();
    updates.set_automatic(false).unwrap();
    assert!(!updates.status().automatic);

    case.wall.advance(3 * DAY);
    case.still(0);

    updates.check_now().unwrap();
    case.checked(&updates, 1);
    case.wall.advance(3 * DAY);
    case.still(1);
}

#[test]
fn an_unreachable_server_is_tried_again_after_an_hour_not_before() {
    let case = Case::new(vec![Answer::Fails(offline()), Answer::Fails(offline())]);
    let updates = case.start();
    case.wall.advance(Duration::from_secs(31));

    let status = case.checked(&updates, 1);
    assert_eq!(status.result.unwrap().message, offline().message);
    assert!(status.ready.is_none());
    case.wall.advance(HOUR - Duration::from_secs(60));
    case.still(1);

    case.wall.advance(Duration::from_secs(120));
    case.checked(&updates, 2);
    case.still(2);
}

#[test]
fn other_failures_wait_for_the_next_day() {
    let damaged = Failure {
        message: "Could not check for updates: the release information is damaged.".into(),
        unreachable: false,
    };
    let case = Case::new(vec![Answer::Fails(damaged.clone())]);
    let updates = case.start();
    case.wall.advance(Duration::from_secs(31));
    let status = case.checked(&updates, 1);
    let result = status.result.unwrap();
    assert_eq!(result.message, damaged.message);
    assert!(result.failed);

    case.wall.advance(2 * HOUR);
    case.still(1);
    case.wall.advance(DAY);
    case.checked(&updates, 2);
}

#[test]
fn a_newer_release_is_downloaded_and_waits_for_restart_to_update() {
    let case = Case::new(vec![Answer::Newer {
        download: Ok(()),
        install: Ok(()),
    }]);
    let updates = case.start();
    updates.check_now().unwrap();

    let status = wait(&updates, "ready", |s| s.activity == Activity::Ready);
    assert_eq!(
        status.ready,
        Some(Ready {
            version: "0.2.0".into(),
            notes: "- Something new.".into()
        })
    );
    assert_eq!(
        status.result.unwrap().message,
        "Version 0.2.0 is ready. It is installed when you choose Restart to Update."
    );
    // Nothing is installed, and no further checks, until the person chooses.
    case.wall.advance(3 * DAY);
    case.still(1);
    updates.check_now().unwrap();
    case.still(1);
    assert_eq!(case.fake.installs(), 0);

    updates.install().unwrap();

    assert_eq!(case.fake.installs(), 1);
    assert_eq!(updates.status().activity, Activity::Installing);
    assert!(updates.install().is_err(), "installed once");
}

#[test]
fn a_refused_download_is_never_ready() {
    let refused = Failure {
        message: "Version 0.2.0 was not installed: its signature does not match, so it may \
                  not come from this project."
            .into(),
        unreachable: false,
    };
    let case = Case::new(vec![Answer::Newer {
        download: Err(refused.clone()),
        install: Ok(()),
    }]);
    let updates = case.start();
    updates.check_now().unwrap();

    let status = case.checked(&updates, 1);

    assert_eq!(status.activity, Activity::Idle);
    assert_eq!(status.ready, None);
    assert_eq!(status.result.unwrap().message, refused.message);
    assert_eq!(
        updates.install(),
        Err("No update is ready to install.".into())
    );
    assert_eq!(case.fake.installs(), 0);
}

#[test]
fn a_failed_install_keeps_the_update_ready_and_says_why() {
    let case = Case::new(vec![Answer::Newer {
        download: Ok(()),
        install: Err("the disk is full".into()),
    }]);
    let updates = case.start();
    updates.check_now().unwrap();
    wait(&updates, "ready", |s| s.activity == Activity::Ready);

    let message = updates.install().unwrap_err();

    assert_eq!(
        message,
        "Version 0.2.0 could not be installed: the disk is full. Multi ZT Client keeps running \
         as it is."
    );
    let status = updates.status();
    assert_eq!(status.activity, Activity::Ready);
    assert_eq!(status.result.unwrap().message, message);
    assert!(updates.install().is_err());
    assert_eq!(case.fake.installs(), 2, "can be tried again");
}

#[test]
fn a_copy_that_cannot_update_never_checks() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::answering(vec![]);
    let mut config = Config::new(Err(Blocked {
        reason: "Move Multi ZT Client to the Applications folder to get updates.".into(),
        misplaced: true,
    }));
    config.timing.first = Duration::ZERO;
    config.timing.poll = Duration::from_millis(5);
    let updates = Updates::start(dir.path(), config, Arc::new(|| {}));

    let status = updates.status();
    assert!(status.misplaced);
    assert_eq!(status.blocked.as_deref(), Some(MOVE_TEXT));
    assert_eq!(updates.check_now(), Err(MOVE_TEXT.to_string()));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fake.checks(), 0);
}

const MOVE_TEXT: &str = "Move Multi ZT Client to the Applications folder to get updates.";

#[test]
fn the_setting_is_saved_and_older_data_loads() {
    let dir = tempfile::tempdir().unwrap();
    let start = || Updates::start(dir.path(), Config::blocked("test"), Arc::new(|| {}));
    // Data from before updates existed has no file: the check is on.
    fs::write(dir.path().join("organizations.json"), "{}").unwrap();
    assert!(start().status().automatic);

    start().set_automatic(false).unwrap();

    let path = settings_path(dir.path());
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "{\n  \"automaticCheck\": false\n}\n"
    );
    assert!(!start().status().automatic);
    for damaged in ["{", r#"{"automaticCheck": false, "other": 1}"#] {
        fs::write(&path, damaged).unwrap();
        assert!(start().status().automatic, "{damaged}");
    }
}
