//! The one way the app reads and changes the Mac's proxy settings: the `networksetup` tool.
//! Tests hand it a fake program instead.
//!
//! `networksetup` can wait for an administrator password, so it runs with stdin closed, in its
//! own process group, and is killed after a timeout. It sometimes reports an error and exits
//! 0, so every change is read back.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const PROGRAM: &str = "/usr/sbin/networksetup";
/// How long one run may take before it is killed.
pub const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Networksetup {
    pub program: PathBuf,
    pub timeout: Duration,
}

/// A network service's Automatic Proxy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoProxy {
    /// `None` if it was never set (`URL: (null)`).
    pub url: Option<String>,
    pub enabled: bool,
}

impl Networksetup {
    pub fn system() -> Networksetup {
        Networksetup {
            program: PathBuf::from(PROGRAM),
            timeout: TIMEOUT,
        }
    }

    /// Runs it and returns what it printed. The error is a sentence for the window.
    fn run(&self, args: &[&str]) -> Result<String, String> {
        let mut child = Command::new(&self.program)
            .args(args)
            .env_clear()
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .map_err(|error| format!("networksetup did not start: {error}"))?;
        let readers: Vec<_> = [
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn Read + Send>),
        ]
        .into_iter()
        .flatten()
        .map(|mut stream| {
            thread::spawn(move || {
                let mut text = String::new();
                let _ = stream.read_to_string(&mut text);
                text
            })
        })
        .collect();
        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(20)),
                _ => {
                    // SAFETY: kill only sends a signal, to the group the child leads.
                    unsafe { libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL) };
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "networksetup did not answer within {} seconds; it may be waiting for \
                         an administrator password",
                        self.timeout.as_secs()
                    ));
                }
            }
        };
        let output: String = readers
            .into_iter()
            .filter_map(|reader| reader.join().ok())
            .collect();
        if status.success() {
            Ok(output)
        } else {
            Err(match first_line(&output) {
                Some(line) => format!("networksetup said \"{line}\""),
                None => format!("networksetup ended with {status}"),
            })
        }
    }

    /// Every network service with whether it is enabled, in the order the Mac lists them.
    /// After a header line, disabled services start with `*`.
    fn list(&self) -> Result<Vec<(String, bool)>, String> {
        let output = self.run(&["-listallnetworkservices"])?;
        let mut lines = output.lines();
        match lines.next() {
            Some(header) if header.starts_with("An asterisk") => {}
            _ => return Err(unexpected(&output)),
        }
        Ok(lines
            .filter(|line| !line.is_empty())
            .map(|line| match line.strip_prefix('*') {
                Some(name) => (name.to_string(), false),
                None => (line.to_string(), true),
            })
            .collect())
    }

    /// The enabled network services.
    pub fn services(&self) -> Result<Vec<String>, String> {
        Ok(self
            .list()?
            .into_iter()
            .filter(|(_, enabled)| *enabled)
            .map(|(name, _)| name)
            .collect())
    }

    /// Every network service, enabled or not.
    pub fn all_services(&self) -> Result<Vec<String>, String> {
        Ok(self.list()?.into_iter().map(|(name, _)| name).collect())
    }

    pub fn auto_proxy(&self, service: &str) -> Result<AutoProxy, String> {
        let output = self.run(&["-getautoproxyurl", service])?;
        let url = field(&output, "URL:").ok_or_else(|| unexpected(&output))?;
        let enabled = field(&output, "Enabled:").ok_or_else(|| unexpected(&output))?;
        Ok(AutoProxy {
            url: (url != "(null)" && !url.is_empty()).then(|| url.to_string()),
            enabled: enabled == "Yes",
        })
    }

    /// The other proxies that are on for a service: proxy auto-discovery and the manual web,
    /// secure web and SOCKS proxies.
    pub fn other_proxies(&self, service: &str) -> Result<Vec<&'static str>, String> {
        let mut on = Vec::new();
        let output = self.run(&["-getproxyautodiscovery", service])?;
        match field(&output, "Auto Proxy Discovery:") {
            Some("On") => on.push("proxy auto-discovery"),
            Some(_) => {}
            None => return Err(unexpected(&output)),
        }
        for (flag, name) in [
            ("-getwebproxy", "web proxy"),
            ("-getsecurewebproxy", "secure web proxy"),
            ("-getsocksfirewallproxy", "SOCKS proxy"),
        ] {
            let output = self.run(&[flag, service])?;
            match field(&output, "Enabled:") {
                Some("Yes") => on.push(name),
                Some(_) => {}
                None => return Err(unexpected(&output)),
            }
        }
        Ok(on)
    }

    /// Sets the Automatic Proxy URL, which also turns it on, and checks that it took.
    pub fn set_url(&self, service: &str, url: &str) -> Result<(), String> {
        let said = self.run(&["-setautoproxyurl", service, url])?;
        let now = self.auto_proxy(service)?;
        if now.url.as_deref() == Some(url) && now.enabled {
            Ok(())
        } else {
            Err(did_not_change(&said))
        }
    }

    /// Turns the Automatic Proxy off and checks that it took. The URL stays.
    pub fn turn_off(&self, service: &str) -> Result<(), String> {
        let said = self.run(&["-setautoproxystate", service, "off"])?;
        if self.auto_proxy(service)?.enabled {
            Err(did_not_change(&said))
        } else {
            Ok(())
        }
    }
}

fn first_line(output: &str) -> Option<&str> {
    output.lines().map(str::trim).find(|line| !line.is_empty())
}

fn field<'a>(output: &'a str, name: &str) -> Option<&'a str> {
    output
        .lines()
        .find_map(|line| line.strip_prefix(name))
        .map(str::trim)
}

fn unexpected(output: &str) -> String {
    match first_line(output) {
        Some(line) => format!("networksetup said \"{line}\""),
        None => "networksetup said nothing".to_string(),
    }
}

fn did_not_change(said: &str) -> String {
    match first_line(said) {
        Some(line) => format!("networksetup said \"{line}\" and nothing changed"),
        None => "networksetup changed nothing".to_string(),
    }
}
