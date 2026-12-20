use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::home::Tokens;

/// The sign-in state of an Organization.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Session {
    #[default]
    SignedOut,
    SigningIn,
    Active,
    Ended,
}

/// How long the person has to finish a sign-in in the browser before the app gives up.
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// What the app knows about an Organization's Session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionInfo {
    pub state: Session,
    /// When the Session ends, in seconds since 1970. With an organization token that is the
    /// token's end; without one it is the end of the last Connection token.
    pub expires_at: Option<u64>,
    pub email: Option<String>,
    /// Whether Access gave an organization token, so one sign-in covers every Connection.
    /// Without one each Connection signs in on its own.
    pub organization_token: bool,
}

impl SessionInfo {
    /// The Session the token files describe: active while a token is valid, ended when only
    /// expired ones are left, signed out when there are none.
    pub fn from_tokens(tokens: &Tokens) -> SessionInfo {
        let email = tokens
            .organization
            .iter()
            .chain(&tokens.connections)
            .find_map(|claims| claims.email.clone());
        if let Some(organization) = &tokens.organization {
            return SessionInfo {
                state: Session::Active,
                expires_at: Some(organization.exp),
                email,
                organization_token: true,
            };
        }
        if let Some(last) = tokens.connections.iter().map(|claims| claims.exp).max() {
            return SessionInfo {
                state: Session::Active,
                expires_at: Some(last),
                email,
                organization_token: false,
            };
        }
        SessionInfo {
            state: if tokens.any {
                Session::Ended
            } else {
                Session::SignedOut
            },
            ..SessionInfo::default()
        }
    }
}

/// A sign-in the person started. An Organization has at most one at a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    /// The Connection whose cloudflared asks for the sign-in.
    pub connection_id: String,
    /// Whether the browser was opened at the sign-in page.
    pub link_opened: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::organization::home::Claims;

    fn claims(exp: u64) -> Claims {
        Claims {
            exp,
            email: Some("sam@acme.example".into()),
        }
    }

    #[test]
    fn an_organization_token_sets_the_end() {
        let info = SessionInfo::from_tokens(&Tokens {
            organization: Some(claims(9_000)),
            connections: vec![claims(5_000)],
            any: true,
        });

        assert_eq!(info.state, Session::Active);
        assert_eq!(info.expires_at, Some(9_000));
        assert!(info.organization_token);
        assert_eq!(info.email.as_deref(), Some("sam@acme.example"));
    }

    #[test]
    fn without_one_the_last_connection_token_sets_the_end() {
        let info = SessionInfo::from_tokens(&Tokens {
            organization: None,
            connections: vec![claims(5_000), claims(7_000)],
            any: true,
        });

        assert_eq!(info.state, Session::Active);
        assert_eq!(info.expires_at, Some(7_000));
        assert!(!info.organization_token);
    }

    #[test]
    fn expired_tokens_mean_ended_and_none_mean_signed_out() {
        let ended = Tokens {
            any: true,
            ..Tokens::default()
        };
        assert_eq!(SessionInfo::from_tokens(&ended).state, Session::Ended);
        assert_eq!(
            SessionInfo::from_tokens(&Tokens::default()).state,
            Session::SignedOut
        );
    }
}
