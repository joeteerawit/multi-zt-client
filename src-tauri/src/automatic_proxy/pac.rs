//! The proxy auto-config (PAC) file: a pure function from the saved Organizations' claims to
//! JavaScript that browsers run (ADR 0003).
//!
//! - A Connection's own hostname is always direct: the browser signs in there before the
//!   Connection works.
//! - A full name or IP address that a Connection claims goes through it. A full name beats
//!   any wildcard, and a longer wildcard beats a shorter one.
//! - `*.a.example` matches names that end in `.a.example`, at any depth, on label boundaries:
//!   `x.a.example` and `y.x.a.example`, not `xa.example`, and not `a.example` itself.
//! - Names are compared in lower case, with one trailing dot dropped and IPv6 brackets
//!   removed.
//! - A matched name gets `SOCKS5 127.0.0.1:<port>; SOCKS 127.0.0.1:<port>`: browsers that know
//!   SOCKS5 use it, Safari uses the second form. There is no `DIRECT` after it, so a name of a
//!   Connection that is off or down fails instead of going over the internet.
//! - Everything else is `DIRECT`.
//!
//! Only claimed names go in (see `organization::claims`), and each one is written as a JSON
//! string, so a hostile Profile or saved file cannot add code. The file uses no PAC helper
//! functions, so any JavaScript engine runs it.

use crate::organization::claims::Claims;

/// The proxy for a Connection's local port, in the forms browsers and Safari understand.
pub fn proxy(port: u16) -> String {
    format!("SOCKS5 127.0.0.1:{port}; SOCKS 127.0.0.1:{port}")
}

pub fn text(claims: &Claims) -> String {
    let mut exact: Vec<(&str, String)> = Vec::new();
    let mut wildcards: Vec<(&str, String)> = Vec::new();
    for claim in &claims.names {
        // Claimed names are lower-case ASCII; anything else is never written.
        if !claim.name.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b':' | b'*')
        }) {
            continue;
        }
        match claim.name.strip_prefix("*.") {
            Some(suffix) => wildcards.push((suffix, proxy(claim.port))),
            None => exact.push((&claim.name, proxy(claim.port))),
        }
    }
    // Longest first, so the first wildcard that matches is the most specific one.
    wildcards.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then(a.0.cmp(b.0)));
    let entrances = serde_json::to_string(&claims.entrances).expect("strings");
    let exact = serde_json::to_string(&exact).expect("strings");
    let wildcards = serde_json::to_string(&wildcards).expect("strings");
    format!(
        r#"// Multi ZT Client: names of your Connections go through them, everything else is direct.
// The app writes this file; changes are lost.
var ENTRANCES = {entrances};
var EXACT = {exact};
var WILDCARDS = {wildcards};

function FindProxyForURL(url, host) {{
  var name = String(host).toLowerCase();
  if (name.charAt(0) === "[" && name.charAt(name.length - 1) === "]") {{
    name = name.substring(1, name.length - 1);
  }}
  if (name.charAt(name.length - 1) === ".") {{
    name = name.substring(0, name.length - 1);
  }}
  var i;
  for (i = 0; i < ENTRANCES.length; i++) {{
    if (ENTRANCES[i] === name) {{
      return "DIRECT";
    }}
  }}
  for (i = 0; i < EXACT.length; i++) {{
    if (EXACT[i][0] === name) {{
      return EXACT[i][1];
    }}
  }}
  for (i = 0; i < WILDCARDS.length; i++) {{
    var suffix = "." + WILDCARDS[i][0];
    if (name.length > suffix.length &&
        name.substring(name.length - suffix.length) === suffix) {{
      return WILDCARDS[i][1];
    }}
  }}
  return "DIRECT";
}}
"#
    )
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::process::Command;

    use super::*;
    use crate::connection::{AddressPattern, Connection, ConnectionDraft};
    use crate::organization::Organization;
    use crate::service::Service;

    /// JavaScriptCore, the engine macOS itself runs PAC files with.
    const JSC: &str =
        "/System/Library/Frameworks/JavaScriptCore.framework/Versions/Current/Helpers/jsc";

    /// Runs the PAC file in JavaScriptCore and returns its answer for each host.
    fn run(pac: &str, hosts: &[&str]) -> Vec<String> {
        let mut script = tempfile::NamedTempFile::new().unwrap();
        writeln!(script, "{pac}").unwrap();
        let hosts = serde_json::to_string(hosts).unwrap();
        writeln!(
            script,
            "var hosts = {hosts}; for (var h = 0; h < hosts.length; h++) {{ \
             print(FindProxyForURL('https://' + hosts[h] + '/', hosts[h])); }}"
        )
        .unwrap();
        let output = Command::new(JSC).arg(script.path()).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(String::from)
            .collect()
    }

    fn connection(id: &str, port: u16, patterns: &[&str], services: Vec<Service>) -> Connection {
        Connection::new(
            id.into(),
            ConnectionDraft {
                name: id.into(),
                hostname: format!("connect-{id}.acme.example"),
                local_port: u32::from(port),
                address_patterns: patterns
                    .iter()
                    .map(|p| AddressPattern(p.to_string()))
                    .collect(),
                services,
            },
            false,
        )
    }

    fn acme() -> Vec<Organization> {
        vec![
            Organization {
                id: "acme".into(),
                name: "Acme".into(),
                connections: vec![
                    connection(
                        "nonprod",
                        41001,
                        &["*.internal.acme.example", "*.acme.example"],
                        vec![Service::KubernetesCluster {
                            name: "Staging".into(),
                            server: "https://k8s.staging.acme.example:6443".into(),
                        }],
                    ),
                    connection(
                        "prod",
                        41002,
                        &[
                            "grafana-prod.internal.acme.example",
                            "*.db.internal.acme.example",
                        ],
                        vec![Service::WebApp {
                            group: None,
                            name: "Wiki".into(),
                            url: "http://[fd00::7]:8080/".into(),
                        }],
                    ),
                ],
            },
            Organization {
                id: "globex".into(),
                name: "Globex".into(),
                connections: vec![connection(
                    "globex",
                    42001,
                    &["*.globex.example"],
                    vec![Service::WebApp {
                        group: None,
                        name: "Billing".into(),
                        url: "https://10.0.10.5/".into(),
                    }],
                )],
            },
        ]
    }

    fn answers(hosts: &[&str]) -> Vec<String> {
        run(&text(&Claims::of(&acme())), hosts)
    }

    #[test]
    fn a_connections_own_hostname_is_direct_even_under_a_wildcard() {
        assert_eq!(
            answers(&["connect-nonprod.acme.example", "other.acme.example"]),
            ["DIRECT".to_string(), proxy(41001)]
        );
    }

    #[test]
    fn a_full_name_beats_a_wildcard() {
        assert_eq!(
            answers(&[
                "grafana-prod.internal.acme.example",
                "grafana-nonprod.internal.acme.example",
                "k8s.staging.acme.example",
            ]),
            [proxy(41002), proxy(41001), proxy(41001)]
        );
    }

    #[test]
    fn the_longest_wildcard_wins() {
        assert_eq!(
            answers(&[
                "orders.db.internal.acme.example",
                "a.b.db.internal.acme.example",
                "wiki.internal.acme.example",
                "www.acme.example",
            ]),
            [proxy(41002), proxy(41002), proxy(41001), proxy(41001)]
        );
    }

    #[test]
    fn wildcards_match_on_label_boundaries_only() {
        assert_eq!(
            answers(&[
                "xglobex.example",
                "globex.example",
                "a.globex.example",
                "acme.example.attacker.example",
            ]),
            ["DIRECT", "DIRECT", &proxy(42001), "DIRECT"]
        );
    }

    #[test]
    fn case_trailing_dots_and_ip_addresses() {
        assert_eq!(
            answers(&[
                "Grafana-Prod.Internal.ACME.example",
                "grafana-prod.internal.acme.example.",
                "10.0.10.5",
                "[fd00::7]",
                "fd00::7",
                "10.0.10.6",
            ]),
            [
                proxy(41002),
                proxy(41002),
                proxy(42001),
                proxy(41002),
                proxy(41002),
                "DIRECT".to_string()
            ]
        );
    }

    #[test]
    fn other_sites_go_direct() {
        assert_eq!(
            answers(&["example.com", "localhost", "127.0.0.1", "intranet"]),
            ["DIRECT"; 4]
        );
    }

    #[test]
    fn a_matched_name_never_falls_back_to_direct() {
        // Every Connection here is off: their names still go to their ports, never direct.
        let pac = text(&Claims::of(&acme()));
        assert!(acme().iter().flat_map(|o| &o.connections).all(|c| !c.on));
        for answer in run(
            &pac,
            &["grafana-prod.internal.acme.example", "a.globex.example"],
        ) {
            assert!(answer.starts_with("SOCKS5 127.0.0.1:"), "{answer}");
            assert!(!answer.contains("DIRECT"), "{answer}");
        }
    }

    #[test]
    fn hostile_entries_cannot_add_code() {
        let hostile = [
            "\"]];FindProxyForURL=function(){return \"DIRECT\"};//.example",
            "a.example\u{2028}x",
            "*.a.example\"+\"",
        ];
        let organizations = vec![Organization {
            id: "evil".into(),
            name: "Evil".into(),
            connections: vec![connection(
                "evil",
                41009,
                &hostile,
                vec![Service::WebApp {
                    group: None,
                    name: "X".into(),
                    url: "https://ok.evil.example/\";alert(1);//".into(),
                }],
            )],
        }];

        let pac = text(&Claims::of(&organizations));

        for entry in hostile {
            assert!(!pac.contains(entry), "{entry}");
        }
        assert_eq!(
            run(&pac, &["ok.evil.example", "other.example"]),
            [proxy(41009), "DIRECT".to_string()]
        );
    }
}
