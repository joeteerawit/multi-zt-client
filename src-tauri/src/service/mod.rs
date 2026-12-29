//! Service: a destination the person uses through a Connection.

pub mod forward;
pub mod kubernetes;

use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::connection::MIN_LOCAL_PORT;
use crate::connection::address_pattern::is_dns_name;
use crate::problem::{Field, Problem, check_name};

/// A destination the person uses through a Connection: a web app, a database or a
/// Kubernetes cluster.
///
/// Ports are wider than a port, as in `ConnectionDraft`, so 70000 gets a clear message instead
/// of a parse error. The saved file and the Profile hold the same numbers either way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Service {
    /// Opened in the browser. Its host goes through the Connection.
    WebApp {
        name: String,
        url: String,
        /// The heading it is listed under, such as Infra. Files from before 0.1.3 have none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
    /// Reached on `127.0.0.1:local_port`, which the app forwards to `host:port` through the
    /// Connection, for clients that cannot use a proxy.
    Database {
        name: String,
        host: String,
        port: u32,
        local_port: u32,
    },
    /// Reached through the Connection's local proxy. Its host goes through the Connection.
    KubernetesCluster { name: String, server: String },
}

/// Longer addresses are not addresses people type or administrators hand out.
const MAX_ADDRESS: usize = 2048;

impl Service {
    pub fn name(&self) -> &str {
        match self {
            Service::WebApp { name, .. }
            | Service::Database { name, .. }
            | Service::KubernetesCluster { name, .. } => name,
        }
    }

    /// Checks the fields of its kind and returns the Service as it will be saved: the name
    /// and addresses trimmed, a database host in lower case and an IPv6 address without
    /// brackets. Each problem names its field in the Service sheet.
    pub fn check(&self) -> Result<Service, Vec<Problem>> {
        let mut problems = Vec::new();
        let name = check_name(Field::ServiceName, "service", self.name())
            .map_err(|problem| problems.push(problem))
            .unwrap_or_default();
        let checked = match self {
            Service::WebApp { url, group, .. } => {
                let url = url.trim();
                if url.is_empty() {
                    problems.push(Problem::new(
                        Field::Url,
                        "Enter the address of the web app, like https://grafana.internal.acme.example.",
                    ));
                } else if url_host(url, &["https", "http"]).is_none() {
                    problems.push(Problem::new(
                        Field::Url,
                        format!("\"{url}\" is not an http or https address."),
                    ));
                }
                let group = group.as_deref().filter(|group| !group.trim().is_empty());
                let group = group.and_then(|group| {
                    check_name(Field::ServiceGroup, "group", group)
                        .map_err(|problem| problems.push(problem))
                        .ok()
                });
                Service::WebApp {
                    name,
                    url: url.to_string(),
                    group,
                }
            }
            Service::KubernetesCluster { server, .. } => {
                let server = server.trim();
                if server.is_empty() {
                    problems.push(Problem::new(
                        Field::Url,
                        "Enter the server of the cluster, like https://k8s.internal.acme.example:6443.",
                    ));
                } else if url_host(server, &["https"]).is_none() {
                    problems.push(Problem::new(
                        Field::Url,
                        format!("\"{server}\" is not an https address."),
                    ));
                }
                Service::KubernetesCluster {
                    name,
                    server: server.to_string(),
                }
            }
            Service::Database {
                host,
                port,
                local_port,
                ..
            } => {
                let normalized = parse_host(host);
                if host.trim().is_empty() {
                    problems.push(Problem::new(
                        Field::Host,
                        "Enter the host of the database, a name or an IP address.",
                    ));
                } else if normalized.is_none() {
                    problems.push(Problem::new(
                        Field::Host,
                        format!("\"{}\" is not a host name or an IP address.", host.trim()),
                    ));
                }
                if !(1..=u32::from(u16::MAX)).contains(port) {
                    problems.push(Problem::new(
                        Field::Port,
                        "Enter a port between 1 and 65535.",
                    ));
                }
                if !(MIN_LOCAL_PORT..=u32::from(u16::MAX)).contains(local_port) {
                    problems.push(Problem::new(
                        Field::LocalPort,
                        "Enter a local port between 1024 and 65535.",
                    ));
                }
                Service::Database {
                    name,
                    host: normalized.unwrap_or_default(),
                    port: *port,
                    local_port: *local_port,
                }
            }
        };
        if problems.is_empty() {
            Ok(checked)
        } else {
            Err(problems)
        }
    }

    /// The host a browser or kubectl asks the Connection for: the host of a web app or a
    /// Kubernetes cluster, in lower case, an IPv6 address without brackets. It goes through
    /// the Connection like a full-name Address Pattern. Databases have none: they are reached
    /// through their local port.
    pub fn routed_host(&self) -> Option<String> {
        match self {
            Service::WebApp { url, .. } => url_host(url, &["https", "http"]),
            Service::KubernetesCluster { server, .. } => url_host(server, &["https"]),
            Service::Database { .. } => None,
        }
    }

    /// A database's local port, once `check` has passed.
    pub fn local_port(&self) -> Option<u16> {
        match self {
            Service::Database { local_port, .. } => u16::try_from(*local_port).ok(),
            _ => None,
        }
    }

    /// The URL to open, for a web app that passes `check`.
    pub fn web_url(&self) -> Option<&str> {
        match self {
            Service::WebApp { url, .. } if url_host(url, &["https", "http"]).is_some() => Some(url),
            _ => None,
        }
    }
}

/// The host of an address with one of `schemes`, without a user name or password, or `None`.
/// Spaces and control characters anywhere are refused: the URL parser would drop some of them,
/// and the address is used in a shell command and opened in the browser.
fn url_host(value: &str, schemes: &[&str]) -> Option<String> {
    if value.len() > MAX_ADDRESS || value.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let url = Url::parse(value).ok()?;
    if !schemes.contains(&url.scheme()) || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    match url.host()? {
        Host::Domain(name) if is_dns_name(name) => Some(name.to_string()),
        Host::Domain(_) => None,
        Host::Ipv4(address) => Some(address.to_string()),
        Host::Ipv6(address) => Some(address.to_string()),
    }
}

/// A host name or an IPv4 or IPv6 address as typed: trimmed, in lower case, an IPv6 address
/// in brackets or not. Returns it as it is saved, or `None`.
pub fn parse_host(text: &str) -> Option<String> {
    let host = text.trim().to_ascii_lowercase();
    let bare = host
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(&host);
    if let Ok(address) = bare.parse::<IpAddr>() {
        return Some(address.to_string());
    }
    is_dns_name(&host).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database(host: &str, port: u32, local_port: u32) -> Service {
        Service::Database {
            name: "Orders".into(),
            host: host.into(),
            port,
            local_port,
        }
    }

    #[test]
    fn checks_the_fields_of_each_kind() {
        let good = [
            Service::WebApp {
                group: None,
                name: " Grafana ".into(),
                url: "https://grafana.internal.acme.example".into(),
            },
            Service::WebApp {
                group: None,
                name: "Wiki".into(),
                url: "http://10.0.10.5:8080/start".into(),
            },
            database("orders-db.internal.acme.example", 5432, 15432),
            Service::KubernetesCluster {
                name: "Staging".into(),
                server: "https://k8s.internal.acme.example:6443".into(),
            },
        ];
        for service in good {
            assert!(service.check().is_ok(), "{service:?}");
        }

        let bad: [(Service, Field); 13] = [
            (
                Service::WebApp {
                    group: None,
                    name: " ".into(),
                    url: "https://grafana.internal.acme.example".into(),
                },
                Field::ServiceName,
            ),
            (
                Service::WebApp {
                    group: None,
                    name: "Grafana".into(),
                    url: " ".into(),
                },
                Field::Url,
            ),
            (
                Service::KubernetesCluster {
                    name: "Staging".into(),
                    server: "".into(),
                },
                Field::Url,
            ),
            (database(" ", 5432, 15432), Field::Host),
            (
                Service::WebApp {
                    group: None,
                    name: "Grafana".into(),
                    url: "ftp://grafana.internal.acme.example".into(),
                },
                Field::Url,
            ),
            (
                Service::WebApp {
                    group: None,
                    name: "Grafana".into(),
                    url: "https://user:pass@grafana.internal.acme.example".into(),
                },
                Field::Url,
            ),
            (
                Service::WebApp {
                    group: None,
                    name: "Grafana".into(),
                    url: "https://grafana.internal.acme.example/\n$(touch x)".into(),
                },
                Field::Url,
            ),
            (
                Service::KubernetesCluster {
                    name: "Staging".into(),
                    server: "http://k8s.internal.acme.example".into(),
                },
                Field::Url,
            ),
            (
                Service::KubernetesCluster {
                    name: "Staging".into(),
                    server: "https://k8s".into(),
                },
                Field::Url,
            ),
            (database("not a host", 5432, 15432), Field::Host),
            (
                database("orders-db.internal.acme.example", 0, 15432),
                Field::Port,
            ),
            (
                database("orders-db.internal.acme.example", 70000, 15432),
                Field::Port,
            ),
            (
                database("orders-db.internal.acme.example", 5432, 80),
                Field::LocalPort,
            ),
        ];
        for (service, field) in bad {
            let problems = service.check().expect_err("invalid");
            assert_eq!(problems.len(), 1, "{service:?}: {problems:?}");
            assert_eq!(problems[0].field, field, "{service:?}");
        }
    }

    #[test]
    fn a_database_host_is_a_name_or_an_ip_address() {
        let host = |text: &str| match database(text, 5432, 15432).check() {
            Ok(Service::Database { host, .. }) => Some(host),
            _ => None,
        };
        assert_eq!(
            host(" Orders-DB.Internal.Acme.Example "),
            Some("orders-db.internal.acme.example".into())
        );
        assert_eq!(host("10.0.20.5"), Some("10.0.20.5".into()));
        assert_eq!(host("FD00:0::5"), Some("fd00::5".into()));
        assert_eq!(host("[fd00::5]"), Some("fd00::5".into()));
        for text in [
            "",
            "orders",
            "10.0.20.256",
            "[orders.acme.example]",
            "a b.example",
        ] {
            assert_eq!(host(text), None, "{text:?}");
        }
    }

    #[test]
    fn the_routed_host_comes_from_the_address() {
        let web = Service::WebApp {
            group: None,
            name: "Grafana".into(),
            url: "https://Grafana.Internal.Acme.Example/d/1".into(),
        };
        assert_eq!(
            web.routed_host().as_deref(),
            Some("grafana.internal.acme.example")
        );
        let cluster = Service::KubernetesCluster {
            name: "Staging".into(),
            server: "https://[fd00::6]:6443".into(),
        };
        assert_eq!(cluster.routed_host().as_deref(), Some("fd00::6"));
        assert_eq!(
            database("orders.internal.acme.example", 5432, 15432).routed_host(),
            None
        );
    }

    #[test]
    fn a_web_app_group_is_optional_trimmed_and_one_short_line() {
        let app = |group: Option<&str>| Service::WebApp {
            name: "Grafana".into(),
            url: "https://grafana.internal.acme.example".into(),
            group: group.map(Into::into),
        };
        assert_eq!(app(Some(" Infra ")).check(), Ok(app(Some("Infra"))));
        assert_eq!(app(Some("  ")).check(), Ok(app(None)));
        for bad in ["a\nb".to_string(), "x".repeat(65)] {
            let problems = app(Some(&bad)).check().unwrap_err();
            assert_eq!(problems[0].field, Field::ServiceGroup);
        }

        // A file from before groups still reads, and one without a group is written as before.
        let old =
            r#"{"kind":"webApp","name":"Grafana","url":"https://grafana.internal.acme.example"}"#;
        assert_eq!(serde_json::from_str::<Service>(old).unwrap(), app(None));
        assert_eq!(serde_json::to_string(&app(None)).unwrap(), old);
    }
}
