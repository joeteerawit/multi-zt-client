//! Makes sure no cloudflared outlives the app, and no Automatic Proxy the app set stays behind,
//! even after `kill -9`.
//!
//! macOS has no parent-death signal. So the app starts one helper, its own binary with
//! `--watchdog`, and writes the pid of every cloudflared it starts and stops to the helper's
//! stdin. However the app ends, the kernel closes that pipe; the helper reads end of file,
//! terminates the cloudflared processes still listed, kills them after a short wait, then puts
//! back the earlier Automatic Proxy if the app left its file of earlier settings (see
//! `automatic_proxy::previous`), and exits.
//!
//! The helper runs with an empty environment, so the app tells it where that file is and which
//! `networksetup` to run. It only acts at end of file, when the app is gone; a normal quit
//! restores and deletes the file first, so the helper finds nothing to do. A lock on the file
//! keeps it and a new app start from working on it at the same time.

use std::collections::BTreeSet;
use std::io::{self, BufRead, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::automatic_proxy::networksetup::{self, Networksetup};
use crate::automatic_proxy::previous::{self, Backup};

/// The argument that makes the app binary run as the helper.
pub const ARG: &str = "--watchdog";

/// How long the helper waits after SIGTERM before SIGKILL.
pub const GRACE: Duration = Duration::from_secs(2);

/// The app's side of the helper.
pub struct Watchdog {
    program: PathBuf,
    state: Mutex<State>,
}

struct State {
    helper: Option<(Child, ChildStdin)>,
    pids: BTreeSet<u32>,
    /// The lines that tell the helper how to restore the Automatic Proxy.
    proxy: Vec<String>,
}

impl Watchdog {
    /// Starts the helper from `program`, the app's own binary.
    pub fn start(program: PathBuf) -> io::Result<Watchdog> {
        let helper = spawn(&program)?;
        Ok(Watchdog {
            program,
            state: Mutex::new(State {
                helper: Some(helper),
                pids: BTreeSet::new(),
                proxy: Vec::new(),
            }),
        })
    }

    /// Tells the helper to restore the Automatic Proxy from `backup` with `networksetup`
    /// once the app is gone.
    pub fn restore_proxy_on_exit(&self, networksetup: &Path, backup: &Path) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.proxy = vec![
            format!("networksetup {}\n", networksetup.display()),
            format!("restore {}\n", backup.display()),
        ];
        let lines = state.proxy.concat();
        let sent = state
            .helper
            .as_mut()
            .is_some_and(|(_, input)| input.write_all(lines.as_bytes()).is_ok());
        if !sent {
            log::warn!("the watchdog helper did not get the proxy file");
        }
    }

    /// Adds a cloudflared process to the list the helper ends when the app is gone.
    pub fn watch(&self, pid: u32) {
        self.send(pid, true);
    }

    /// Removes a process the app has stopped and reaped itself.
    pub fn forget(&self, pid: u32) {
        self.send(pid, false);
    }

    fn send(&self, pid: u32, add: bool) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if add {
            state.pids.insert(pid);
        } else {
            state.pids.remove(&pid);
        }
        let line = format!("{}{pid}\n", if add { '+' } else { '-' });
        let sent = state
            .helper
            .as_mut()
            .is_some_and(|(_, input)| input.write_all(line.as_bytes()).is_ok());
        if sent {
            return;
        }
        // The helper is gone, for example killed on its own: start a new one and tell it
        // every process that is still running.
        log::warn!("the watchdog helper stopped; starting it again");
        if let Some((mut child, _)) = state.helper.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        match spawn(&self.program) {
            Ok((child, mut input)) => {
                for pid in &state.pids {
                    let _ = writeln!(input, "+{pid}");
                }
                let _ = input.write_all(state.proxy.concat().as_bytes());
                state.helper = Some((child, input));
            }
            Err(error) => log::error!("cannot start the watchdog helper: {error}"),
        }
    }
}

impl Watchdog {
    /// Ends the helper and waits until it is gone. Called on quit, after every cloudflared
    /// stopped and the Automatic Proxy was put back, so it has nothing left to do; a new start
    /// after Restart to Update then never meets it. Should a cloudflared start after this, the
    /// helper is started again for it.
    pub fn finish(&self) {
        let helper = self
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .helper
            .take();
        if let Some((mut child, input)) = helper {
            drop(input);
            let _ = child.wait();
        }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        let state = self.state.get_mut().unwrap_or_else(PoisonError::into_inner);
        if let Some((mut child, input)) = state.helper.take() {
            drop(input);
            let _ = child.wait();
        }
    }
}

fn spawn(program: &PathBuf) -> io::Result<(Child, ChildStdin)> {
    let mut child = Command::new(program)
        .arg(ARG)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Its own process group, so Ctrl-C in a terminal does not stop it before it can
        // clean up.
        .process_group(0)
        .spawn()?;
    let input = child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    Ok((child, input))
}

/// The helper's main loop: reads `+pid` and `-pid` lines, and `networksetup <path>` and
/// `restore <path>`, until end of file. Then it ends the processes still listed and restores
/// the Automatic Proxy.
pub fn serve(input: impl BufRead, grace: Duration) {
    let mut pids = BTreeSet::new();
    let mut networksetup = None;
    let mut backup = None;
    for line in input.lines() {
        let Ok(line) = line else { break };
        if let Some(path) = line.strip_prefix("networksetup ") {
            networksetup = Some(PathBuf::from(path));
            continue;
        }
        if let Some(path) = line.strip_prefix("restore ") {
            backup = Some(PathBuf::from(path));
            continue;
        }
        let (add, number) = match line.split_at_checked(1) {
            Some(("+", number)) => (true, number),
            Some(("-", number)) => (false, number),
            _ => continue,
        };
        let Ok(pid) = number.trim().parse::<i32>() else {
            continue;
        };
        if pid <= 1 {
            continue;
        }
        if add {
            pids.insert(pid);
        } else {
            pids.remove(&pid);
        }
    }
    end(&pids, grace);
    if let (Some(program), Some(backup)) = (networksetup, backup) {
        let networksetup = Networksetup {
            program,
            timeout: networksetup::TIMEOUT,
        };
        let _ = previous::restore(&networksetup, &Backup::new(backup));
    }
}

fn end(pids: &BTreeSet<i32>, grace: Duration) {
    for &pid in pids {
        // SAFETY: kill only sends a signal; the pid came from the app.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    let deadline = Instant::now() + grace;
    // SAFETY: signal 0 only checks that the process exists.
    let alive = |pid: &&i32| unsafe { libc::kill(**pid, 0) } == 0;
    while Instant::now() < deadline && pids.iter().any(|pid| alive(&pid)) {
        thread::sleep(Duration::from_millis(50));
    }
    for pid in pids.iter().filter(alive) {
        // SAFETY: as above.
        unsafe { libc::kill(*pid, libc::SIGKILL) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automatic_proxy::fake_networksetup::FakeNetworksetup;
    use crate::connection::fake_cloudflared::Fixture;

    const LONG: Duration = Duration::from_secs(60);

    fn sleeper() -> Child {
        Command::new("/bin/sleep").arg("60").spawn().unwrap()
    }

    fn exits_within(child: &mut Child, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if child.try_wait().unwrap().is_some() {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn ends_the_listed_processes_at_end_of_file() {
        let mut listed = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let mut forgotten = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let input = format!(
            "+{}\n+{}\n-{}\n",
            listed.id(),
            forgotten.id(),
            forgotten.id()
        );

        serve(input.as_bytes(), Duration::from_millis(500));

        assert!(exits_within(&mut listed, Duration::from_secs(2)));
        assert!(!exits_within(&mut forgotten, Duration::from_millis(300)));
        forgotten.kill().unwrap();
        forgotten.wait().unwrap();
    }

    #[test]
    fn kills_a_process_that_ignores_sigterm() {
        let mut stubborn = Command::new("/bin/sh")
            .args(["-c", "trap '' TERM; while :; do sleep 0.1; done"])
            .spawn()
            .unwrap();
        thread::sleep(Duration::from_millis(200));

        serve(
            format!("+{}\n", stubborn.id()).as_bytes(),
            Duration::from_millis(300),
        );

        assert!(exits_within(&mut stubborn, Duration::from_secs(2)));
    }

    #[test]
    fn skips_lines_it_does_not_understand() {
        let mut listed = sleeper();

        serve(
            format!("hello\n+\n+x\n*{}\n+{}\n", listed.id(), listed.id()).as_bytes(),
            Duration::from_millis(300),
        );

        assert!(exits_within(&mut listed, LONG));
    }

    #[test]
    fn the_app_side_tells_the_helper_what_to_end() {
        let fixture = Fixture::new();
        let watchdog = Watchdog::start(fixture.watchdog_helper()).unwrap();
        let mut watched = sleeper();
        let mut forgotten = sleeper();
        watchdog.watch(watched.id());
        watchdog.watch(forgotten.id());
        watchdog.forget(forgotten.id());

        watchdog.finish();

        assert!(exits_within(&mut watched, LONG));
        assert!(!exits_within(&mut forgotten, Duration::from_millis(300)));
        forgotten.kill().unwrap();
        forgotten.wait().unwrap();
    }

    #[test]
    fn a_helper_that_died_is_started_again_and_told_every_process() {
        let fixture = Fixture::new();
        let watchdog = Watchdog::start(fixture.watchdog_helper()).unwrap();
        let mut early = sleeper();
        watchdog.watch(early.id());
        // Killed on its own, for example in Activity Monitor: it ends nothing.
        {
            let mut state = watchdog.state.lock().unwrap();
            let (helper, _) = state.helper.as_mut().unwrap();
            helper.kill().unwrap();
            helper.wait().unwrap();
        }
        assert!(!exits_within(&mut early, Duration::from_millis(300)));

        let mut late = sleeper();
        watchdog.watch(late.id());
        // Dropping the app's side closes the new helper's input, as the app's end does.
        drop(watchdog);

        assert!(exits_within(&mut early, LONG), "told again");
        assert!(exits_within(&mut late, LONG));
    }

    #[test]
    fn restores_the_automatic_proxy_it_was_told_about_at_end_of_file() {
        const THEIRS: &str = "http://wpad.acme.example/proxy.pac";
        const OURS: &str = "http://127.0.0.1:45999/proxy.pac?v=1";
        let fake = FakeNetworksetup::default();
        fake.set_auto("Wi-Fi", THEIRS, false);
        let data = tempfile::tempdir().unwrap();
        let backup = data.path().join("previous-proxy.json");
        previous::apply(
            &fake.networksetup(),
            &Backup::new(backup.clone()),
            "http://127.0.0.1:45999/proxy.pac",
            OURS,
        )
        .unwrap();
        assert_eq!(fake.auto("Wi-Fi"), (Some(OURS.into()), true));

        serve(
            format!(
                "networksetup {}\nrestore {}\n",
                fake.program().display(),
                backup.display()
            )
            .as_bytes(),
            Duration::from_millis(300),
        );

        assert_eq!(fake.auto("Wi-Fi"), (Some(THEIRS.into()), false));
        assert!(!backup.exists());
    }

    #[test]
    fn without_the_file_of_earlier_settings_nothing_is_changed() {
        let fake = FakeNetworksetup::default();
        let data = tempfile::tempdir().unwrap();

        serve(
            format!(
                "networksetup {}\nrestore {}\n",
                fake.program().display(),
                data.path().join("previous-proxy.json").display()
            )
            .as_bytes(),
            Duration::from_millis(300),
        );

        assert_eq!(fake.changes(), Vec::<String>::new());
    }
}
