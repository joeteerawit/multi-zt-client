//! The official cloudflared binary the app ships, and how it is started (ADR 0001).

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

/// The pinned release, from `cloudflared.env`.
pub const VERSION: &str = env!("CLOUDFLARED_VERSION");
/// SHA-256 of the pinned binary, from `cloudflared.env`.
pub const SHA256: &str = env!("CLOUDFLARED_SHA256");

/// A `PATH` without `open`, so cloudflared can never open a browser by itself. macOS keeps
/// `/var/empty` empty and owned by root.
pub const PATH_WITHOUT_OPEN: &str = "/var/empty";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cloudflared {
    pub program: PathBuf,
    pub sha256: String,
}

impl Cloudflared {
    /// The pinned binary at `program`.
    pub fn pinned(program: PathBuf) -> Cloudflared {
        Cloudflared {
            program,
            sha256: SHA256.to_string(),
        }
    }

    /// Checks the binary's checksum. Runs before every start, so a swapped or updated binary
    /// never runs.
    pub fn verify(&self) -> Result<(), String> {
        match sha256_hex(&self.program) {
            Ok(actual) if actual == self.sha256 => Ok(()),
            Ok(_) => Err(format!(
                "The bundled cloudflared is not the expected {VERSION} build (its checksum \
                 differs), so it was not started. Reinstall Multi ZT Client."
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Err("The bundled cloudflared is missing. Reinstall Multi ZT Client.".to_string())
            }
            Err(error) => Err(format!("The bundled cloudflared cannot be read: {error}.")),
        }
    }

    /// `cloudflared access tcp` for one Connection, on loopback only, with the Organization's
    /// own `HOME` and a clean environment: no inherited `TUNNEL_*` settings, proxies or `PATH`.
    pub fn access_tcp(&self, home: &Path, hostname: &str, port: u16) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(["access", "tcp", "--hostname", hostname, "--url"])
            .arg(format!("127.0.0.1:{port}"))
            .env_clear()
            .env("HOME", home)
            .env("PATH", PATH_WITHOUT_OPEN)
            .current_dir(home)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }
}

pub fn sha256_hex(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_is_a_version_and_a_sha256() {
        assert!(VERSION.split('.').count() == 3, "{VERSION}");
        assert_eq!(SHA256.len(), 64);
        assert!(SHA256.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn verify_accepts_only_the_expected_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("cloudflared");
        std::fs::write(&program, b"#!/bin/sh\n").unwrap();
        let sha256 = sha256_hex(&program).unwrap();
        let cloudflared = Cloudflared {
            program: program.clone(),
            sha256,
        };
        assert_eq!(cloudflared.verify(), Ok(()));

        std::fs::write(&program, b"#!/bin/sh\necho swapped\n").unwrap();
        let error = cloudflared
            .verify()
            .expect_err("a changed binary is refused");
        assert!(error.contains("checksum differs"), "{error}");

        std::fs::remove_file(&program).unwrap();
        let error = cloudflared
            .verify()
            .expect_err("a missing binary is refused");
        assert!(error.contains("missing"), "{error}");
    }

    #[test]
    fn the_environment_is_clean() {
        let cloudflared = Cloudflared::pinned(PathBuf::from("/x/cloudflared"));
        let command = cloudflared.access_tcp(Path::new("/h"), "connect.acme.example", 41001);

        let envs: Vec<(String, Option<String>)> = command
            .get_envs()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert_eq!(
            envs,
            [
                ("HOME".to_string(), Some("/h".to_string())),
                ("PATH".to_string(), Some(PATH_WITHOUT_OPEN.to_string())),
            ]
        );
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(
            args,
            [
                "access",
                "tcp",
                "--hostname",
                "connect.acme.example",
                "--url",
                "127.0.0.1:41001"
            ]
        );
    }
}
