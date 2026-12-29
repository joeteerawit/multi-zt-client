//! Connection: a named way into an Organization, and the cloudflared process behind it.

pub mod address_pattern;
pub mod cloudflared;
#[cfg(test)]
pub mod fake_cloudflared;
pub mod output;
pub mod probe;
pub mod supervisor;
pub mod watchdog;

use serde::{Deserialize, Serialize};

use crate::problem::{Field, Problem, check_name};
use crate::service::Service;
pub use address_pattern::AddressPattern;
use address_pattern::is_dns_name;

/// The lowest local port a Connection may use. Lower ports need administrator rights.
pub const MIN_LOCAL_PORT: u32 = 1024;

/// A Connection as the person types it in the sheet or a Profile describes it: everything
/// except what the app adds (its id and whether it is switched on).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectionDraft {
    pub name: String,
    pub hostname: String,
    /// Wider than a port, so 70000 gets a clear message instead of a parse error.
    pub local_port: u32,
    pub address_patterns: Vec<AddressPattern>,
    pub services: Vec<Service>,
}

/// A named way into an Organization, for example Nonprod. Has a hostname, a local port,
/// Address Patterns and Services. `on` is the person's switch: it survives a restart and an
/// ended Session, so the Connection comes back when it can.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Connection {
    pub id: String,
    pub name: String,
    pub hostname: String,
    pub local_port: u16,
    pub address_patterns: Vec<AddressPattern>,
    pub services: Vec<Service>,
    pub on: bool,
}

/// The state of a Connection.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionState {
    #[default]
    Off,
    Connecting,
    On,
    Reconnecting,
    Failed,
    PortInUse,
}

impl ConnectionDraft {
    /// Checks every field on its own and returns the draft as it will be saved: names
    /// trimmed, hostname and Address Patterns in lower case. Clashes with other Connections
    /// are checked by the Organization, which knows them.
    pub fn check(&self) -> Result<ConnectionDraft, Vec<Problem>> {
        let mut problems = Vec::new();

        let name = check_name(Field::ConnectionName, "connection", &self.name)
            .map_err(|problem| problems.push(problem))
            .unwrap_or_default();

        let hostname = self.hostname.trim().to_ascii_lowercase();
        if hostname.is_empty() {
            problems.push(Problem::new(
                Field::Hostname,
                "Enter the hostname your administrator gave you.",
            ));
        } else if !is_dns_name(&hostname) {
            problems.push(Problem::new(
                Field::Hostname,
                format!(
                    "\"{}\" is not a hostname like connect.acme.example.",
                    self.hostname.trim()
                ),
            ));
        }

        if !(MIN_LOCAL_PORT..=u32::from(u16::MAX)).contains(&self.local_port) {
            problems.push(Problem::new(
                Field::LocalPort,
                "Enter a local port between 1024 and 65535.",
            ));
        }

        let mut address_patterns: Vec<AddressPattern> = Vec::new();
        for text in &self.address_patterns {
            if text.0.trim().is_empty() {
                continue;
            }
            match AddressPattern::parse(&text.0) {
                Ok(pattern) if address_patterns.contains(&pattern) => problems.push(Problem::new(
                    Field::AddressPatterns,
                    format!("{} is listed twice.", pattern.0),
                )),
                Ok(pattern) => address_patterns.push(pattern),
                Err(message) => problems.push(Problem::new(Field::AddressPatterns, message)),
            }
        }

        let mut services: Vec<Service> = Vec::new();
        for service in &self.services {
            match service.check() {
                Ok(service) => {
                    problems.extend(service_clash(&services, self.local_port, &service));
                    services.push(service);
                }
                Err(found) => {
                    let label = match service.name().trim() {
                        "" => "A service",
                        name => name,
                    };
                    problems.extend(found.into_iter().map(|problem| {
                        Problem::new(Field::Services, format!("{label}: {}", problem.message))
                    }));
                }
            }
        }

        if problems.is_empty() {
            Ok(ConnectionDraft {
                name,
                hostname,
                local_port: self.local_port,
                address_patterns,
                services,
            })
        } else {
            Err(problems)
        }
    }

    /// The port, once `check` has passed.
    pub fn port(&self) -> u16 {
        u16::try_from(self.local_port).unwrap_or_default()
    }

    /// The names that go through this Connection: its Address Patterns and the hosts of its
    /// web apps and Kubernetes clusters, which count as full names.
    pub fn names(&self) -> Vec<String> {
        self.address_patterns
            .iter()
            .map(|pattern| pattern.0.clone())
            .chain(self.services.iter().filter_map(Service::routed_host))
            .collect()
    }

    /// The local ports of its databases.
    pub fn database_ports(&self) -> Vec<(u16, &str)> {
        self.services
            .iter()
            .filter_map(|service| Some((service.local_port()?, service.name())))
            .collect()
    }
}

/// What is wrong with adding `service` next to the checked `others` of one Connection whose
/// own port is `connection_port`: a name used twice, or a local port used twice.
pub fn service_clash(others: &[Service], connection_port: u32, service: &Service) -> Vec<Problem> {
    let mut problems = Vec::new();
    if others
        .iter()
        .any(|other| other.name().eq_ignore_ascii_case(service.name()))
    {
        problems.push(Problem::new(
            Field::Services,
            format!("There are two services called {}.", service.name()),
        ));
    }
    if let Some(port) = service.local_port() {
        if u32::from(port) == connection_port {
            problems.push(Problem::new(
                Field::Services,
                format!(
                    "{}: Port {port} is the local proxy of this connection.",
                    service.name()
                ),
            ));
        } else if let Some(other) = others.iter().find(|o| o.local_port() == Some(port)) {
            problems.push(Problem::new(
                Field::Services,
                format!(
                    "{}: Port {port} is used by {}.",
                    service.name(),
                    other.name()
                ),
            ));
        }
    }
    problems
}

impl Connection {
    pub fn new(id: String, draft: ConnectionDraft, on: bool) -> Connection {
        Connection {
            id,
            local_port: draft.port(),
            name: draft.name,
            hostname: draft.hostname,
            address_patterns: draft.address_patterns,
            services: draft.services,
            on,
        }
    }

    pub fn draft(&self) -> ConnectionDraft {
        ConnectionDraft {
            name: self.name.clone(),
            hostname: self.hostname.clone(),
            local_port: u32::from(self.local_port),
            address_patterns: self.address_patterns.clone(),
            services: self.services.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> ConnectionDraft {
        ConnectionDraft {
            name: " Nonprod ".into(),
            hostname: "Connect-Nonprod.Acme.Example".into(),
            local_port: 41001,
            address_patterns: vec![
                AddressPattern("*.Internal.acme.example".into()),
                AddressPattern("".into()),
            ],
            services: vec![],
        }
    }

    #[test]
    fn normalizes_a_valid_draft() {
        let checked = draft().check().expect("valid");

        assert_eq!(checked.name, "Nonprod");
        assert_eq!(checked.hostname, "connect-nonprod.acme.example");
        assert_eq!(
            checked.address_patterns,
            [AddressPattern("*.internal.acme.example".into())]
        );
    }

    #[test]
    fn names_the_field_of_each_problem() {
        type Change = fn(&mut ConnectionDraft);
        let cases: [(Change, Field); 7] = [
            (|d| d.name = "  ".into(), Field::ConnectionName),
            (|d| d.name = "a\nb".into(), Field::ConnectionName),
            (|d| d.hostname = "".into(), Field::Hostname),
            (
                |d| d.hostname = "https://connect.acme.example".into(),
                Field::Hostname,
            ),
            (|d| d.local_port = 1023, Field::LocalPort),
            (|d| d.local_port = 65536, Field::LocalPort),
            (
                |d| {
                    d.address_patterns
                        .push(AddressPattern("*.INTERNAL.acme.example".into()))
                },
                Field::AddressPatterns,
            ),
        ];
        for (change, field) in cases {
            let mut draft = draft();
            change(&mut draft);
            let problems = draft.check().expect_err("invalid");
            assert_eq!(problems.len(), 1, "{problems:?}");
            assert_eq!(problems[0].field, field, "{problems:?}");
        }
    }

    #[test]
    fn problems_of_a_pattern_or_a_service_say_which_one() {
        let mut draft = draft();
        draft
            .address_patterns
            .push(AddressPattern("grafana internal".into()));
        draft.services = vec![
            Service::WebApp {
                group: None,
                name: "Grafana".into(),
                url: "ftp://grafana.internal.acme.example".into(),
            },
            Service::Database {
                name: " ".into(),
                host: "10.0.20.5".into(),
                port: 5432,
                local_port: 42001,
            },
            Service::Database {
                name: "Orders".into(),
                host: "10.0.20.5".into(),
                port: 5432,
                local_port: 42002,
            },
            Service::Database {
                name: "Billing".into(),
                host: "10.0.20.6".into(),
                port: 5432,
                local_port: 42002,
            },
        ];

        let problems = draft.check().expect_err("invalid");

        let fields: Vec<Field> = problems.iter().map(|problem| problem.field).collect();
        assert_eq!(
            fields,
            [
                Field::AddressPatterns,
                Field::Services,
                Field::Services,
                Field::Services
            ],
            "{problems:?}"
        );
        let messages: Vec<&str> = problems[1..]
            .iter()
            .map(|problem| problem.message.as_str())
            .collect();
        assert_eq!(
            messages,
            [
                "Grafana: \"ftp://grafana.internal.acme.example\" is not an http or https address.",
                "A service: Enter a name for the service.",
                "Billing: Port 42002 is used by Orders.",
            ]
        );
    }

    #[test]
    fn accepts_the_port_range_ends() {
        for port in [1024, 65535] {
            let mut draft = draft();
            draft.local_port = port;
            assert!(draft.check().is_ok(), "{port}");
        }
    }
}
