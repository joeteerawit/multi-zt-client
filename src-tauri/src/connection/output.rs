//! Reading cloudflared's output: finding the sign-in link, port and error lines, and redacting
//! every line before it is written anywhere.
//!
//! cloudflared 2026.12.2 logs to stderr in zerolog's console format:
//!
//! ```text
//! 2026-12-20T06:52:15Z ERR failed to connect to origin error="dial tcp: lookup connect.acme.example: no such host" originURL=https://connect.acme.example
//! ```
//!
//! Without a token it starts a browser sign-in and writes the link on its own line, after one
//! of the preambles below and an empty line.

use std::sync::LazyLock;

use regex::Regex;

/// The lines cloudflared writes before a sign-in link: when it opened a browser, when it could
/// not, and when another of its processes is already waiting for the same sign-in.
const LINK_PREAMBLES: [&str; 3] = [
    "A browser window should have opened at the following URL:",
    "Please open the following URL and log in with your Cloudflare account:",
    "If a browser window did not open, please visit the following URL:",
];

/// What a line of output means to the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// A sign-in link. It holds a one-time key, so it is never logged or shown.
    SignInLink(String),
    /// The local port was taken between the app's check and cloudflared's start.
    PortInUse,
    /// An error, already redacted.
    Error(String),
    Other,
}

/// Reads output line by line. It remembers a preamble, so the link after it is recognised
/// whatever it looks like.
#[derive(Debug, Default)]
pub struct Reader {
    after_preamble: bool,
}

impl Reader {
    /// Returns what the line means and the line as it may be logged.
    pub fn read(&mut self, line: &str) -> (Line, String) {
        let text = line.trim();
        if text.is_empty() {
            return (Line::Other, String::new());
        }
        if LINK_PREAMBLES
            .iter()
            .any(|preamble| text.contains(preamble))
        {
            self.after_preamble = true;
            return (Line::Other, redact(text));
        }
        let after_preamble = std::mem::take(&mut self.after_preamble);
        if let Some(found) = URL.find(text) {
            let url = found.as_str();
            if after_preamble || is_sign_in_link(url) {
                return (Line::SignInLink(url.to_string()), SIGN_IN_LINK.to_string());
            }
        }
        let redacted = redact(text);
        if text.contains("address already in use") {
            return (Line::PortInUse, redacted);
        }
        if let Some(error) = redacted.split_once(" ERR ").map(|(_, rest)| rest) {
            return (Line::Error(error.to_string()), redacted);
        }
        if redacted.starts_with("failed to ") {
            return (Line::Error(redacted.clone()), redacted);
        }
        (Line::Other, redacted)
    }
}

const SIGN_IN_LINK: &str = "<sign-in link>";

static URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"https?://[^\s"'<>\\]+"#).expect("URL pattern"));
static JWT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"eyJ[A-Za-z0-9_-]*\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]*").expect("JWT pattern")
});
static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\b(cf-access-token|cf_authorization|cf_appsession|authorization|cookie|token|secret)(["']?\s*[:=]\s*["']?)[^\s"',;]+"#,
    )
    .expect("secret pattern")
});

fn is_sign_in_link(url: &str) -> bool {
    url.contains("/cdn-cgi/access/")
}

/// Removes tokens, sign-in links and query strings from a line of output.
pub fn redact(line: &str) -> String {
    let line = URL.replace_all(line, |found: &regex::Captures| {
        let url = &found[0];
        if is_sign_in_link(url) {
            return SIGN_IN_LINK.to_string();
        }
        let end = url.find(['?', '#']).unwrap_or(url.len());
        let mut kept = url[..end].to_string();
        if end < url.len() {
            kept.push_str("?<redacted>");
        }
        kept
    });
    let line = JWT.replace_all(&line, "<token>");
    SECRET
        .replace_all(&line, |found: &regex::Captures| {
            format!("{}{}<redacted>", &found[1], &found[2])
        })
        .into_owned()
}

/// Says in plain words why a Connection could not start or sign in, from cloudflared's last
/// error. `link_opened` tells whether the person already went through the browser.
pub fn reason(error: Option<&str>, hostname: &str, link_opened: bool) -> String {
    let error = error.unwrap_or_default();
    if error.contains("no such host") {
        format!("Cannot find {hostname}. Check the hostname and your network.")
    } else if error.contains("failed to find Access application") {
        format!("{hostname} has no Access application. Check the hostname.")
    } else if error.contains("bad handshake") && link_opened {
        format!("Access denied. Your account may not use {hostname}.")
    } else if error.contains("bad handshake") {
        format!("{hostname} did not accept the connection. Check the hostname.")
    } else if error.contains("connection refused")
        || error.contains("i/o timeout")
        || error.contains("network is unreachable")
    {
        format!("Cannot reach {hostname}. Check your network.")
    } else if error.contains("failed to run transfer service") {
        "The sign-in did not finish. Try again.".to_string()
    } else if error.is_empty() {
        "cloudflared stopped without saying why.".to_string()
    } else {
        format!("cloudflared: {error}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str = "https://connect.acme.example/cdn-cgi/access/cli?aud=0123abcd&edge_token_transfer=true&redirect_url=https%3A%2F%2Fconnect.acme.example%3Faud%3D0123abcd%26token%3DPUBKEY&send_org_token=true&token=PUBKEY";

    #[test]
    fn finds_the_link_after_each_preamble() {
        for preamble in LINK_PREAMBLES {
            let mut reader = Reader::default();
            assert_eq!(reader.read(preamble).0, Line::Other);
            assert_eq!(reader.read("").0, Line::Other);
            let (line, logged) = reader.read(LINK);
            assert_eq!(line, Line::SignInLink(LINK.into()), "{preamble}");
            assert_eq!(logged, SIGN_IN_LINK);
        }
    }

    #[test]
    fn a_link_after_a_preamble_is_a_link_whatever_its_path() {
        let mut reader = Reader::default();
        reader.read(LINK_PREAMBLES[1]);
        let (line, logged) = reader.read("https://login.acme.example/elsewhere?k=v");
        assert_eq!(
            line,
            Line::SignInLink("https://login.acme.example/elsewhere?k=v".into())
        );
        assert_eq!(logged, SIGN_IN_LINK);
    }

    #[test]
    fn redacts_tokens_links_and_query_strings() {
        let jwt = "eyJhbGciOiJSUzI1NiJ9.eyJleHAiOjF9.c2ln";
        let line = format!(
            "2026-12-20T06:52:15Z DBG Access Websocket request: GET / HTTP/1.1 Cf-Access-Token: {jwt} \
             cookie=CF_Authorization=abc originURL=https://connect.acme.example/x?token=abc#frag \
             see {LINK} jwt={jwt}"
        );

        let redacted = redact(&line);

        for secret in [jwt, "abc", "PUBKEY", "cdn-cgi", "token=abc", "frag"] {
            assert!(!redacted.contains(secret), "{secret} in {redacted}");
        }
        assert!(
            redacted.contains("originURL=https://connect.acme.example/x?<redacted>"),
            "{redacted}"
        );
        assert!(redacted.contains(SIGN_IN_LINK), "{redacted}");
    }

    #[test]
    fn classifies_errors_and_port_in_use() {
        let mut reader = Reader::default();
        let (line, _) = reader.read(
            r#"2026-12-20T06:52:15Z ERR failed to connect to origin error="dial tcp: lookup connect.acme.example: no such host" originURL=https://connect.acme.example"#,
        );
        let Line::Error(error) = line else {
            panic!("{line:?}")
        };
        assert_eq!(
            reason(Some(&error), "connect.acme.example", false),
            "Cannot find connect.acme.example. Check the hostname and your network."
        );

        let (line, _) = reader.read(
            "failed to start forwarding server: listen tcp 127.0.0.1:41001: bind: address already in use",
        );
        assert_eq!(line, Line::PortInUse);
    }

    #[test]
    fn explains_access_denied_and_wrong_hostnames() {
        let error = r#"failed to connect to origin error="websocket: bad handshake""#;
        assert!(reason(Some(error), "connect.acme.example", true).starts_with("Access denied"));
        assert!(reason(Some(error), "connect.acme.example", false).contains("Check the hostname"));
        assert!(
            reason(
                Some("failed to find Access application at https://connect.acme.example"),
                "connect.acme.example",
                false
            )
            .contains("no Access application")
        );
    }

    #[test]
    fn a_network_problem_or_an_unfinished_sign_in_is_said_plainly() {
        let mut reader = Reader::default();
        for (output, why) in [
            (
                r#"2026-12-20T06:52:15Z ERR failed to connect to origin error="dial tcp 104.16.0.1:443: i/o timeout""#,
                "Cannot reach connect.acme.example. Check your network.",
            ),
            (
                // A line without a time and a level counts too.
                r#"failed to connect to origin error="dial tcp: connect: network is unreachable""#,
                "Cannot reach connect.acme.example. Check your network.",
            ),
            (
                r#"2026-12-20T06:52:15Z ERR failed to connect to origin error="failed to run transfer service: Failed to fetch resource""#,
                "The sign-in did not finish. Try again.",
            ),
        ] {
            let (line, _) = reader.read(output);
            let Line::Error(error) = line else {
                panic!("{line:?}")
            };
            assert_eq!(reason(Some(&error), "connect.acme.example", true), why);
        }
        assert_eq!(
            reason(None, "connect.acme.example", false),
            "cloudflared stopped without saying why."
        );
    }
}
