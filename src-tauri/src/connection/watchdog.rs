//! Makes sure no cloudflared outlives the app, even after `kill -9`.
//!
//! macOS has no parent-death signal. So the app starts one helper, its own binary with
//! `--watchdog`, and writes the pid of every cloudflared it starts and stops to the helper's
//! stdin. However the app ends, the kernel closes that pipe; the helper reads end of file,
//! terminates the cloudflared processes still listed, kills them after a short wait, and exits.

use std::collections::BTreeSet;
use std::io::{self, BufRead, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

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
            }),
        })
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
                state.helper = Some((child, input));
            }
            Err(error) => log::error!("cannot start the watchdog helper: {error}"),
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

/// The helper's main loop: reads `+pid` and `-pid` lines until end of file, then ends the
/// processes still listed.
pub fn serve(input: impl BufRead, grace: Duration) {
    let mut pids = BTreeSet::new();
    for line in input.lines() {
        let Ok(line) = line else { break };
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
}
