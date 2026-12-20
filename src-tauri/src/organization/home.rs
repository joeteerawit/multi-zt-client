//! The Organization's own `HOME` for cloudflared. All its Connections share it, so one
//! organization token covers them all, and no two Organizations share one (ADR 0001).
//!
//! cloudflared keeps its files in `HOME/.cloudflared`: `<auth domain>-org-token`,
//! `<app hostname>-<aud>-token`, and `.lock`, `.url` and `-jwks` files next to them. Tokens
//! are JWTs. The app reads only their `exp` and `email` claims, and never logs or shows a
//! token.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;

/// What Access stores in place of an organization token when the approve page did not follow a
/// fresh login (ADR 0004).
pub const PLACEHOLDER_TOKEN: &[u8] = b"not-available";

#[derive(Debug, Clone)]
pub struct Home {
    path: PathBuf,
}

/// What the token files say, without the tokens themselves.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tokens {
    /// The organization token, if it is a JWT that has not expired. The placeholder text
    /// counts as no organization token.
    pub organization: Option<Claims>,
    /// Connection tokens that have not expired.
    pub connections: Vec<Claims>,
    /// Whether any token file is there, expired or not: a Session that existed and ended.
    pub any: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Claims {
    /// Seconds since 1970.
    pub exp: u64,
    #[serde(default)]
    pub email: Option<String>,
}

impl Home {
    /// Creates the directory and its `.cloudflared`, both readable by the person only.
    pub fn create(path: PathBuf) -> io::Result<Home> {
        let home = Home { path };
        let mut builder = DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(home.tokens_dir())?;
        for dir in [&home.path, &home.tokens_dir()] {
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        }
        Ok(home)
    }

    /// The home at `path`, without creating it.
    pub fn at(path: PathBuf) -> Home {
        Home { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn tokens_dir(&self) -> PathBuf {
        self.path.join(".cloudflared")
    }

    /// Reads the token files' claims as of `now` (seconds since 1970).
    pub fn tokens(&self, now: u64) -> Tokens {
        let mut tokens = Tokens::default();
        for (name, path) in self.files() {
            let organization = name.ends_with("-org-token");
            if !organization && !name.ends_with("-token") {
                continue;
            }
            tokens.any = true;
            let Some(claims) = fs::read(&path).ok().and_then(|jwt| read_claims(&jwt)) else {
                continue;
            };
            if claims.exp <= now {
                continue;
            }
            if organization {
                if tokens
                    .organization
                    .as_ref()
                    .is_none_or(|known| known.exp < claims.exp)
                {
                    tokens.organization = Some(claims);
                }
            } else {
                tokens.connections.push(claims);
            }
        }
        tokens
    }

    /// Deletes organization token files that hold the placeholder text. cloudflared would keep
    /// such a file forever, so this runs before every sign-in. Returns how many it deleted.
    pub fn remove_placeholder_tokens(&self) -> io::Result<usize> {
        let mut removed = 0;
        for (name, path) in self.files() {
            if name.ends_with("-org-token") && fs::read(&path)?.trim_ascii() == PLACEHOLDER_TOKEN {
                fs::remove_file(&path)?;
                removed += 1;
            }
        }
        Ok(removed)
    }

    /// Deletes every file cloudflared keeps: tokens, locks, sign-in links and keys.
    pub fn delete_tokens(&self) -> io::Result<()> {
        match fs::remove_dir_all(self.tokens_dir()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        Home::create(self.path.clone()).map(|_| ())
    }

    /// Deletes the whole directory, for a removed Organization.
    pub fn remove(&self) -> io::Result<()> {
        match fs::remove_dir_all(&self.path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    fn files(&self) -> Vec<(String, PathBuf)> {
        let Ok(entries) = fs::read_dir(self.tokens_dir()) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
            .collect()
    }
}

/// Reads the payload of a JWT without checking its signature: the app only needs to know
/// when it ends and for whom. cloudflared and Access do the checking.
pub fn read_claims(jwt: &[u8]) -> Option<Claims> {
    let text = std::str::from_utf8(jwt).ok()?.trim();
    let mut parts = text.split('.');
    let (_header, payload, _signature) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let json = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&json).ok()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A JWT-shaped token with the given claims and a dummy signature.
    pub(crate) fn jwt(exp: u64, email: &str) -> String {
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(
            serde_json::json!({ "aud": ["0123abcd"], "email": email, "exp": exp }).to_string(),
        );
        format!("{header}.{payload}.c2lnbmF0dXJl")
    }

    #[test]
    fn reads_claims_and_skips_expired_and_placeholder_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::create(dir.path().join("org")).unwrap();
        let tokens_dir = home.tokens_dir();
        fs::write(
            tokens_dir.join("auth.acme.example-org-token"),
            PLACEHOLDER_TOKEN,
        )
        .unwrap();
        fs::write(
            tokens_dir.join("connect.acme.example-0123abcd-token"),
            jwt(2_000, "sam@acme.example"),
        )
        .unwrap();
        fs::write(
            tokens_dir.join("connect-prod.acme.example-4567ef01-token"),
            jwt(500, "sam@acme.example"),
        )
        .unwrap();
        fs::write(
            tokens_dir.join("connect.acme.example-0123abcd-token.lock"),
            "{}",
        )
        .unwrap();

        let tokens = home.tokens(1_000);

        assert_eq!(tokens.organization, None);
        assert_eq!(
            tokens.connections,
            [Claims {
                exp: 2_000,
                email: Some("sam@acme.example".into())
            }]
        );
        assert!(tokens.any);
    }

    #[test]
    fn removes_only_placeholder_organization_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::create(dir.path().join("org")).unwrap();
        let placeholder = home.tokens_dir().join("auth.acme.example-org-token");
        let real = home.tokens_dir().join("auth.globex.example-org-token");
        fs::write(&placeholder, "not-available\n").unwrap();
        fs::write(&real, jwt(2_000, "sam@globex.example")).unwrap();

        assert_eq!(home.remove_placeholder_tokens().unwrap(), 1);

        assert!(!placeholder.exists());
        assert!(real.exists());
    }

    #[test]
    fn directories_are_private_and_sign_out_empties_them() {
        let dir = tempfile::tempdir().unwrap();
        let home = Home::create(dir.path().join("org")).unwrap();
        fs::write(home.tokens_dir().join("auth.acme.example-org-token"), "x").unwrap();

        home.delete_tokens().unwrap();

        for path in [home.path().to_path_buf(), home.tokens_dir()] {
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{}", path.display());
        }
        assert_eq!(fs::read_dir(home.tokens_dir()).unwrap().count(), 0);
        assert_eq!(home.tokens(0), Tokens::default());
    }
}
