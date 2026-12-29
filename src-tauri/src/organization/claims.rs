//! Which Connection gets each name and each local port, worked out from the saved
//! Organizations as they are. New input cannot clash (see `check_connection` and
//! `check_service`), but a file saved by an earlier version, or edited by hand, can. Such a file
//! is kept: the first claim in saved order wins, Address Patterns before Service hosts, and the
//! Service that lost shows why and does nothing until it is fixed.
//!
//! Only what passes the checks is claimed, so the proxy auto-config file and the local ports
//! never see anything else.

use std::collections::HashMap;

use super::Organization;
use crate::connection::AddressPattern;

/// One name and the Connection it goes through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    /// A full name or IP address, or a wildcard `*.name`, in lower case.
    pub name: String,
    pub connection_id: String,
    /// The Connection's local port.
    pub port: u16,
}

/// What is wrong with a saved Service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceProblem {
    pub message: String,
    /// The Service does nothing until it is fixed: its host is not sent through its
    /// Connection and its local port does not open.
    pub blocks: bool,
}

#[derive(Debug, Default)]
pub struct Claims {
    /// In saved order. Each name appears once.
    pub names: Vec<Claim>,
    /// The Connections' own hostnames. The browser signs in there before the Connection works,
    /// so they are never sent through one, whatever the patterns say.
    pub entrances: Vec<String>,
    problems: HashMap<(String, usize), ServiceProblem>,
}

impl Claims {
    pub fn of(organizations: &[Organization]) -> Claims {
        let mut claims = Claims::default();
        // name -> (connection id, label)
        let mut owners: HashMap<String, (String, String)> = HashMap::new();
        // local port -> label
        let mut ports: HashMap<u16, String> = HashMap::new();
        let all = || {
            organizations.iter().flat_map(|organization| {
                organization.connections.iter().map(move |connection| {
                    (
                        format!("{}, {}", organization.name, connection.name),
                        connection,
                    )
                })
            })
        };

        for (label, connection) in all() {
            ports.entry(connection.local_port).or_insert(label.clone());
            claims
                .entrances
                .push(connection.hostname.to_ascii_lowercase());
            for pattern in &connection.address_patterns {
                let valid =
                    AddressPattern::parse(&pattern.0).is_ok_and(|parsed| parsed == *pattern);
                if !valid || owners.contains_key(&pattern.0) {
                    continue;
                }
                owners.insert(pattern.0.clone(), (connection.id.clone(), label.clone()));
                claims.names.push(Claim {
                    name: pattern.0.clone(),
                    connection_id: connection.id.clone(),
                    port: connection.local_port,
                });
            }
        }

        for (label, connection) in all() {
            for (index, service) in connection.services.iter().enumerate() {
                let key = (connection.id.clone(), index);
                let checked = match service.check() {
                    Ok(checked) => checked,
                    Err(problems) => {
                        let message = problems
                            .into_iter()
                            .map(|problem| problem.message)
                            .collect::<Vec<_>>()
                            .join(" ");
                        claims.problems.insert(
                            key,
                            ServiceProblem {
                                message,
                                blocks: true,
                            },
                        );
                        continue;
                    }
                };
                if let Some(host) = checked.routed_host() {
                    match owners.get(&host) {
                        Some((owner, _)) if *owner == connection.id => {}
                        Some((_, user)) => {
                            claims.problems.insert(
                                key,
                                ServiceProblem {
                                    message: format!(
                                        "{host} is also used by {user}, which gets its traffic. \
                                         Change or remove one of them."
                                    ),
                                    blocks: true,
                                },
                            );
                            continue;
                        }
                        None => {
                            owners.insert(host.clone(), (connection.id.clone(), label.clone()));
                            claims.names.push(Claim {
                                name: host,
                                connection_id: connection.id.clone(),
                                port: connection.local_port,
                            });
                        }
                    }
                }
                if let Some(port) = checked.local_port() {
                    if let Some(user) = ports.get(&port) {
                        claims.problems.insert(
                            key,
                            ServiceProblem {
                                message: format!(
                                    "Port {port} is also used by {user}. Change one of them."
                                ),
                                blocks: true,
                            },
                        );
                        continue;
                    }
                    ports.insert(port, format!("{label}, {}", checked.name()));
                }
                let twice = connection.services[..index]
                    .iter()
                    .any(|other| other.name().trim().eq_ignore_ascii_case(checked.name()));
                if twice {
                    claims.problems.insert(
                        key,
                        ServiceProblem {
                            message: format!(
                                "{} has another service called {}. Rename one of them.",
                                connection.name,
                                checked.name()
                            ),
                            blocks: false,
                        },
                    );
                }
            }
        }
        claims
    }

    pub fn problem(&self, connection_id: &str, index: usize) -> Option<&ServiceProblem> {
        self.problems.get(&(connection_id.to_string(), index))
    }

    /// Whether the Service works: it has no problem that stops it.
    pub fn works(&self, connection_id: &str, index: usize) -> bool {
        self.problem(connection_id, index)
            .is_none_or(|problem| !problem.blocks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::{Connection, ConnectionDraft};
    use crate::service::Service;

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

    fn web(name: &str, url: &str) -> Service {
        Service::WebApp {
            group: None,
            name: name.into(),
            url: url.into(),
        }
    }

    fn database(name: &str, local_port: u32) -> Service {
        Service::Database {
            name: name.into(),
            host: "orders-db.internal.acme.example".into(),
            port: 5432,
            local_port,
        }
    }

    #[test]
    fn a_file_from_before_with_clashes_keeps_the_first_claim() {
        let organizations = [
            Organization {
                id: "acme".into(),
                name: "Acme".into(),
                connections: vec![connection(
                    "nonprod",
                    41001,
                    &["*.internal.acme.example"],
                    vec![
                        web("Grafana", "https://grafana.internal.acme.example"),
                        database("Orders", 15432),
                        database("Orders", 41002),
                    ],
                )],
            },
            Organization {
                id: "globex".into(),
                name: "Globex".into(),
                connections: vec![connection(
                    "prod",
                    41002,
                    &["grafana.internal.acme.example"],
                    vec![
                        web("Wiki", "https://wiki.globex.example"),
                        database("Reports", 15432),
                    ],
                )],
            },
        ];

        let claims = Claims::of(&organizations);

        let names: Vec<(&str, &str)> = claims
            .names
            .iter()
            .map(|c| (c.name.as_str(), c.connection_id.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("*.internal.acme.example", "nonprod"),
                ("grafana.internal.acme.example", "prod"),
                ("wiki.globex.example", "prod"),
            ]
        );
        let grafana = claims
            .problem("nonprod", 0)
            .expect("loses to the full name");
        assert!(grafana.blocks);
        assert_eq!(
            grafana.message,
            "grafana.internal.acme.example is also used by Globex, prod, which gets its \
             traffic. Change or remove one of them."
        );
        assert!(claims.works("nonprod", 1));
        let twice = claims.problem("nonprod", 2).expect("port of a connection");
        assert_eq!(
            twice.message,
            "Port 41002 is also used by Globex, prod. Change one of them."
        );
        assert!(!claims.works("prod", 1), "15432 is taken by Acme");
        assert!(claims.works("prod", 0));
    }

    #[test]
    fn hand_edited_entries_that_fail_the_checks_are_not_claimed() {
        let organizations = [Organization {
            id: "acme".into(),
            name: "Acme".into(),
            connections: vec![connection(
                "nonprod",
                41001,
                &[
                    "\"; return \"DIRECT",
                    "*.Internal.acme.example",
                    "ok.acme.example",
                ],
                vec![
                    web("Bad", "javascript:alert(1)"),
                    web("Same", "https://ok.acme.example"),
                ],
            )],
        }];

        let claims = Claims::of(&organizations);

        let names: Vec<&str> = claims.names.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["ok.acme.example"]);
        assert!(!claims.works("nonprod", 0));
        assert_eq!(claims.problem("nonprod", 1), None, "its own full name");
    }

    #[test]
    fn a_duplicate_name_is_shown_but_works() {
        let organizations = [Organization {
            id: "acme".into(),
            name: "Acme".into(),
            connections: vec![connection(
                "nonprod",
                41001,
                &[],
                vec![database("Orders", 15432), database("orders", 15433)],
            )],
        }];

        let claims = Claims::of(&organizations);

        let problem = claims.problem("nonprod", 1).expect("shown");
        assert!(!problem.blocks);
        assert!(claims.works("nonprod", 1));
    }
}
