//! A fake `networksetup` for tests: a shell script that keeps the proxy settings of made-up
//! network services in files, and prints what macOS 27's `networksetup` prints. No test ever
//! runs the real one.
//!
//! Files in its directory steer it:
//!
//! - `services`: one service per line, a disabled one starting with `*`.
//! - `deny`: every change prints this file and exits 14, like a user who may not change it.
//! - `ignore`: every change prints nothing, exits 0 and changes nothing.
//! - `password`: every change asks for a password on stdin.
//! - `hang`: every change waits for a minute.
//! - `fail-<service>`: changes of this service fail.
//!
//! It appends each change to `changes`, one line per call.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::networksetup::Networksetup;

const SCRIPT: &str = r#"#!/bin/sh
state='STATE'
key() { printf '%s' "$1" | od -An -tx1 | tr -d ' \n'; }
value() { f="$state/$1-$(key "$2")"; if [ -f "$f" ]; then cat "$f"; else printf '%s' "$3"; fi; }
put() { f="$state/$1-$(key "$2")"; printf '%s' "$3" > "$f.tmp"; mv "$f.tmp" "$f"; }
known() { grep -qxF -e "$1" -e "*$1" "$state/services"; }
invalid() { echo '** Error: The parameters were not valid.'; exit 4; }
case "$1" in
  -listallnetworkservices)
    echo 'An asterisk (*) denotes that a network service is disabled.'
    cat "$state/services" ;;
  -getautoproxyurl)
    known "$2" || invalid
    echo "URL: $(value url "$2" '(null)')"
    echo "Enabled: $(value auto "$2" No)" ;;
  -getproxyautodiscovery)
    known "$2" || invalid
    echo "Auto Proxy Discovery: $(value discovery "$2" Off)" ;;
  -getwebproxy|-getsecurewebproxy|-getsocksfirewallproxy)
    known "$2" || invalid
    echo "Enabled: $(value "${1#-get}" "$2" No)"
    echo 'Server: '
    echo 'Port: 0'
    echo 'Authenticated Proxy Enabled: 0' ;;
  -setautoproxyurl|-setautoproxystate)
    printf '%s %s %s\n' "$1" "$2" "$3" >> "$state/changes"
    if [ -f "$state/hang" ]; then exec sleep 60; fi
    if [ -f "$state/deny" ]; then cat "$state/deny"; exit 14; fi
    if [ -f "$state/ignore" ]; then exit 0; fi
    if [ -f "$state/password" ]; then printf 'Password:'; read -r answer || exit 1; fi
    if [ -f "$state/fail-$(key "$2")" ]; then invalid; fi
    known "$2" || invalid
    if [ "$1" = -setautoproxyurl ]; then
      [ -n "$3" ] || invalid
      put url "$2" "$3"
      put auto "$2" Yes
    else
      case "$3" in
        on) put auto "$2" Yes ;;
        off) put auto "$2" No ;;
        *) invalid ;;
      esac
    fi ;;
  *) invalid ;;
esac
"#;

pub struct FakeNetworksetup {
    pub dir: tempfile::TempDir,
}

impl Default for FakeNetworksetup {
    fn default() -> FakeNetworksetup {
        FakeNetworksetup::new(&["Wi-Fi", "USB 10/100/1000 LAN", "*Thunderbolt Bridge"])
    }
}

impl FakeNetworksetup {
    pub fn new(services: &[&str]) -> FakeNetworksetup {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("networksetup");
        fs::write(
            &program,
            SCRIPT.replace("STATE", &dir.path().display().to_string()),
        )
        .unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let fake = FakeNetworksetup { dir };
        fake.services(services);
        fake
    }

    pub fn program(&self) -> PathBuf {
        self.dir.path().join("networksetup")
    }

    pub fn networksetup(&self) -> Networksetup {
        Networksetup {
            program: self.program(),
            // Longer than the app's own limit: a loaded test machine can stall for seconds.
            timeout: Duration::from_secs(60),
        }
    }

    pub fn services(&self, services: &[&str]) {
        fs::write(self.dir.path().join("services"), services.join("\n") + "\n").unwrap();
    }

    fn file(&self, kind: &str, service: &str) -> PathBuf {
        let key: String = service.bytes().map(|b| format!("{b:02x}")).collect();
        self.dir.path().join(format!("{kind}-{key}"))
    }

    /// Sets a service's Automatic Proxy as the person would.
    pub fn set_auto(&self, service: &str, url: &str, enabled: bool) {
        fs::write(self.file("url", service), url).unwrap();
        fs::write(
            self.file("auto", service),
            if enabled { "Yes" } else { "No" },
        )
        .unwrap();
    }

    /// `kind` is `discovery` (On/Off), `webproxy`, `securewebproxy` or `socksfirewallproxy`
    /// (Yes/No).
    pub fn set_other(&self, kind: &str, service: &str, value: &str) {
        fs::write(self.file(kind, service), value).unwrap();
    }

    /// The URL (`None` if never set) and whether it is on.
    pub fn auto(&self, service: &str) -> (Option<String>, bool) {
        let url = fs::read_to_string(self.file("url", service)).ok();
        let enabled = fs::read_to_string(self.file("auto", service)).is_ok_and(|v| v == "Yes");
        (url, enabled)
    }

    pub fn flag(&self, name: &str, contents: &str) {
        fs::write(self.dir.path().join(name), contents).unwrap();
    }

    pub fn unflag(&self, name: &str) {
        let _ = fs::remove_file(self.dir.path().join(name));
    }

    pub fn fail(&self, service: &str) {
        fs::write(self.file("fail", service), "").unwrap();
    }

    pub fn changes(&self) -> Vec<String> {
        fs::read_to_string(self.dir.path().join("changes"))
            .map(|text| text.lines().map(String::from).collect())
            .unwrap_or_default()
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }
}
