//! The cloudflared and `networksetup` the app runs. A debug build runs the programs that
//! `MZTC_CLOUDFLARED` and `MZTC_NETWORKSETUP` name instead, so the whole-app tests (`make e2e`)
//! run it with fakes. A release build ignores both variables, like `MZTC_UPDATE_ENDPOINT`:
//! the names are not even in its binary (`e2e/release-check.sh`).

use std::path::PathBuf;

use crate::automatic_proxy::networksetup::Networksetup;
use crate::connection::cloudflared::Cloudflared;

/// The bundled, pinned cloudflared, or a debug build's fake.
pub fn cloudflared(bundled: PathBuf) -> Cloudflared {
    #[cfg(debug_assertions)]
    if let Some(fake) = debug::cloudflared(std::env::var_os(debug::CLOUDFLARED).as_deref()) {
        return fake;
    }
    Cloudflared::pinned(bundled)
}

/// `/usr/sbin/networksetup`, or a debug build's fake.
pub fn networksetup() -> Networksetup {
    #[cfg(debug_assertions)]
    if let Some(fake) = debug::networksetup(std::env::var_os(debug::NETWORKSETUP).as_deref()) {
        return fake;
    }
    Networksetup::system()
}

#[cfg(any(debug_assertions, test))]
mod debug {
    use std::ffi::OsStr;
    use std::path::PathBuf;

    use crate::automatic_proxy::networksetup::Networksetup;
    use crate::connection::cloudflared::{Cloudflared, sha256_hex};

    pub const CLOUDFLARED: &str = "MZTC_CLOUDFLARED";
    pub const NETWORKSETUP: &str = "MZTC_NETWORKSETUP";

    /// The fake is checked against its checksum as of now, like the pinned binary before
    /// every start. One that cannot be read gets no checksum, so it never starts, and the
    /// app never falls back to the real cloudflared.
    pub fn cloudflared(value: Option<&OsStr>) -> Option<Cloudflared> {
        let program = PathBuf::from(value?);
        let sha256 = sha256_hex(&program).unwrap_or_default();
        log::warn!("debug build: cloudflared is {}", program.display());
        Some(Cloudflared { program, sha256 })
    }

    pub fn networksetup(value: Option<&OsStr>) -> Option<Networksetup> {
        let program = PathBuf::from(value?);
        log::warn!("debug build: networksetup is {}", program.display());
        Some(Networksetup {
            program,
            ..Networksetup::system()
        })
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs;

    use super::debug;
    use crate::automatic_proxy::networksetup::Networksetup;
    use crate::connection::cloudflared::sha256_hex;

    #[test]
    fn without_the_variables_nothing_is_replaced() {
        assert_eq!(debug::cloudflared(None), None);
        assert_eq!(debug::networksetup(None), None);
    }

    #[test]
    fn a_fake_cloudflared_is_pinned_to_its_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("cloudflared");
        fs::write(&fake, "#!/bin/sh\n").unwrap();
        let cloudflared = debug::cloudflared(Some(fake.as_os_str())).unwrap();
        assert_eq!(cloudflared.program, fake);
        assert_eq!(cloudflared.sha256, sha256_hex(&fake).unwrap());
        assert_eq!(cloudflared.verify(), Ok(()));

        fs::write(&fake, "#!/bin/sh\necho changed\n").unwrap();
        assert!(
            cloudflared.verify().is_err(),
            "a changed fake does not start"
        );
    }

    #[test]
    fn a_missing_fake_cloudflared_never_starts() {
        let missing = OsStr::new("/nonexistent/cloudflared");
        let cloudflared = debug::cloudflared(Some(missing)).unwrap();
        assert_eq!(cloudflared.program.as_os_str(), missing);
        assert!(cloudflared.verify().is_err());
    }

    #[test]
    fn a_fake_networksetup_keeps_the_time_limit() {
        let fake = debug::networksetup(Some(OsStr::new("/tmp/fake/networksetup"))).unwrap();
        assert_eq!(fake.program.as_os_str(), "/tmp/fake/networksetup");
        assert_eq!(fake.timeout, Networksetup::system().timeout);
    }
}
