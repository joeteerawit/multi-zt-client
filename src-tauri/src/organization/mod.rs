//! Organization: a Zero Trust organization the person signs in to.

pub mod claims;
pub mod home;
pub mod session;

use serde::{Deserialize, Serialize};

use crate::connection::{Connection, ConnectionDraft};
use crate::problem::{Field, Problem, check_name};
use crate::service::Service;
pub use session::Session;

/// An Organization as the person types it in the Add sheet or a Profile describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OrganizationDraft {
    pub name: String,
    pub connections: Vec<ConnectionDraft>,
}

/// A Zero Trust organization the person signs in to. Has a name and one or more Connections.
/// The id names its directory, so it never changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Organization {
    pub id: String,
    pub name: String,
    pub connections: Vec<Connection>,
}

impl Organization {
    pub fn connection(&self, id: &str) -> Option<&Connection> {
        self.connections
            .iter()
            .find(|connection| connection.id == id)
    }

    pub fn connection_mut(&mut self, id: &str) -> Option<&mut Connection> {
        self.connections
            .iter_mut()
            .find(|connection| connection.id == id)
    }
}

impl OrganizationDraft {
    /// Checks a new Organization against the ones already added and returns it as it will be
    /// saved. Problems of the first Connection keep their field, because the sheet shows its
    /// fields; problems of later Connections, which only a Profile brings, name the Connection.
    pub fn check(&self, existing: &[Organization]) -> Result<OrganizationDraft, Vec<Problem>> {
        let mut problems = Vec::new();
        let name = check_organization_name(existing, None, &self.name)
            .map_err(|problem| problems.push(problem))
            .unwrap_or_default();
        if self.connections.is_empty() {
            problems.push(Problem::new(
                Field::Profile,
                "An organization needs at least one connection.",
            ));
        }

        let mut checked: Vec<ConnectionDraft> = Vec::new();
        for (index, draft) in self.connections.iter().enumerate() {
            let mut found = Vec::new();
            match draft.check() {
                Ok(draft) => {
                    if checked
                        .iter()
                        .any(|other| other.name.eq_ignore_ascii_case(&draft.name))
                    {
                        found.push(Problem::new(
                            Field::ConnectionName,
                            format!("There are two connections called {}.", draft.name),
                        ));
                    }
                    let mine = checked
                        .iter()
                        .map(|other| (format!("{name}, {}", other.name), other));
                    found.extend(clashes(mine, &draft));
                    found.extend(clashes(others(existing, None), &draft));
                    checked.push(draft);
                }
                Err(mut list) => found.append(&mut list),
            }
            if index > 0 {
                let label = self.connections[index].name.trim();
                for problem in &mut found {
                    problem.message = format!("{label}: {}", problem.message);
                    problem.field = Field::Profile;
                }
            }
            problems.extend(found);
        }

        if problems.is_empty() {
            Ok(OrganizationDraft {
                name,
                connections: checked,
            })
        } else {
            Err(problems)
        }
    }
}

/// Checks an Organization name: present, one line, and not the name of another Organization.
pub fn check_organization_name(
    existing: &[Organization],
    skip: Option<&str>,
    name: &str,
) -> Result<String, Problem> {
    let name = check_name(Field::OrganizationName, "organization", name)?;
    if existing
        .iter()
        .any(|other| Some(other.id.as_str()) != skip && other.name.eq_ignore_ascii_case(&name))
    {
        return Err(Problem::new(
            Field::OrganizationName,
            format!("There is already an organization called {name}."),
        ));
    }
    Ok(name)
}

/// Checks a new or edited Connection of `organization` against every other Connection: the
/// name within its Organization, and the port and Address Patterns everywhere.
pub fn check_connection(
    existing: &[Organization],
    organization: &Organization,
    skip: Option<&str>,
    draft: &ConnectionDraft,
) -> Result<ConnectionDraft, Vec<Problem>> {
    let draft = draft.check()?;
    let mut problems = Vec::new();
    if organization.connections.iter().any(|other| {
        Some(other.id.as_str()) != skip && other.name.eq_ignore_ascii_case(&draft.name)
    }) {
        problems.push(Problem::new(
            Field::ConnectionName,
            format!(
                "{} already has a connection called {}.",
                organization.name, draft.name
            ),
        ));
    }
    problems.extend(clashes(others(existing, skip), &draft));
    if problems.is_empty() {
        Ok(draft)
    } else {
        Err(problems)
    }
}

/// Every saved Connection except `skip`, with the label the messages use: `Acme, Nonprod`.
fn others<'a>(
    existing: &'a [Organization],
    skip: Option<&'a str>,
) -> impl Iterator<Item = (String, ConnectionDraft)> + 'a {
    existing.iter().flat_map(move |organization| {
        organization
            .connections
            .iter()
            .filter(move |connection| Some(connection.id.as_str()) != skip)
            .map(move |connection| {
                (
                    format!("{}, {}", organization.name, connection.name),
                    connection.draft(),
                )
            })
    })
}

/// The same local port, Address Pattern or Service host in two Connections cannot be saved:
/// the port would be taken twice, and the way a name goes would depend on order (ADR 0003).
/// A Service host counts as a full name, so it may sit under another Connection's wildcard.
fn clashes<D: std::borrow::Borrow<ConnectionDraft>>(
    others: impl Iterator<Item = (String, D)>,
    draft: &ConnectionDraft,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    for (label, other) in others {
        let other = other.borrow();
        let names = other.names();
        let ports = other.database_ports();
        let port_user = |port: u32| {
            if other.local_port == port {
                Some(label.clone())
            } else {
                ports
                    .iter()
                    .find(|(used, _)| u32::from(*used) == port)
                    .map(|(_, service)| format!("{label}, {service}"))
            }
        };
        if let Some(user) = port_user(draft.local_port) {
            problems.push(Problem::new(
                Field::LocalPort,
                format!("Port {} is used by {user}.", draft.local_port),
            ));
        }
        for pattern in &draft.address_patterns {
            if names.contains(&pattern.0) {
                problems.push(Problem::new(
                    Field::AddressPatterns,
                    format!("{} is used by {label}.", pattern.0),
                ));
            }
        }
        for service in &draft.services {
            if let Some(host) = service.routed_host()
                && names.contains(&host)
            {
                problems.push(Problem::new(
                    Field::Services,
                    format!("{}: {host} is used by {label}.", service.name()),
                ));
            }
            if let Some(port) = service.local_port()
                && let Some(user) = port_user(u32::from(port))
            {
                problems.push(Problem::new(
                    Field::Services,
                    format!("{}: Port {port} is used by {user}.", service.name()),
                ));
            }
        }
    }
    problems
}

/// Checks a new or edited Service of the Connection `connection_id` against everything saved
/// and returns it as it will be saved. `skip` is the index of the Service being edited. Each
/// problem names its field in the Service sheet.
pub fn check_service(
    existing: &[Organization],
    connection_id: &str,
    skip: Option<usize>,
    service: &Service,
) -> Result<Service, Vec<Problem>> {
    let service = service.check()?;
    let mut problems = Vec::new();
    let Some(connection) = existing
        .iter()
        .find_map(|organization| organization.connection(connection_id))
    else {
        return Err(vec![Problem::new(
            Field::ServiceName,
            "Its connection was removed meanwhile.",
        )]);
    };
    let label = |organization: &Organization, connection: &Connection| {
        format!("{}, {}", organization.name, connection.name)
    };
    let mine = connection
        .services
        .iter()
        .enumerate()
        .filter(|(index, _)| Some(*index) != skip)
        .map(|(_, other)| other);
    if mine
        .clone()
        .any(|other| other.name().trim().eq_ignore_ascii_case(service.name()))
    {
        problems.push(Problem::new(
            Field::ServiceName,
            format!(
                "{} already has a service called {}.",
                connection.name,
                service.name()
            ),
        ));
    }
    if let Some(host) = service.routed_host()
        && let Some((user, _)) =
            others(existing, Some(connection_id)).find(|(_, other)| other.names().contains(&host))
    {
        problems.push(Problem::new(
            Field::Url,
            format!("{host} is used by {user}."),
        ));
    }
    if let Some(port) = service.local_port() {
        let user = existing.iter().find_map(|organization| {
            organization.connections.iter().find_map(|other| {
                if other.local_port == port {
                    return Some(label(organization, other));
                }
                other
                    .services
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| other.id != connection_id || Some(*index) != skip)
                    .find(|(_, s)| s.local_port() == Some(port))
                    .map(|(_, s)| format!("{}, {}", label(organization, other), s.name()))
            })
        });
        if let Some(user) = user {
            problems.push(Problem::new(
                Field::LocalPort,
                format!("Port {port} is used by {user}."),
            ));
        }
    }
    if problems.is_empty() {
        Ok(service)
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::AddressPattern;

    fn draft(name: &str, port: u32, pattern: &str) -> ConnectionDraft {
        ConnectionDraft {
            name: name.into(),
            hostname: format!("connect-{}.acme.example", name.to_lowercase()),
            local_port: port,
            address_patterns: vec![AddressPattern(pattern.into())],
            services: vec![],
        }
    }

    fn acme() -> Organization {
        Organization {
            id: "acme".into(),
            name: "Acme".into(),
            connections: vec![
                Connection::new(
                    "nonprod".into(),
                    draft("Nonprod", 41001, "*.internal.acme.example"),
                    true,
                ),
                Connection::new(
                    "prod".into(),
                    draft("Prod", 41002, "grafana.internal.acme.example"),
                    false,
                ),
            ],
        }
    }

    #[test]
    fn a_port_or_pattern_clash_names_the_other_connection() {
        let existing = [acme()];
        let globex = OrganizationDraft {
            name: "Globex".into(),
            connections: vec![draft("Nonprod", 41002, "*.Internal.Acme.Example")],
        };

        let problems = globex.check(&existing).expect_err("clashes");

        assert_eq!(
            problems,
            [
                Problem::new(
                    Field::AddressPatterns,
                    "*.internal.acme.example is used by Acme, Nonprod."
                ),
                Problem::new(Field::LocalPort, "Port 41002 is used by Acme, Prod."),
            ]
        );
    }

    #[test]
    fn a_profile_service_that_clashes_names_the_other_connection() {
        let existing = [acme()];
        let mut connection = draft("Nonprod", 42001, "*.globex.example");
        connection.services = vec![
            // Acme Prod has this full name.
            Service::WebApp {
                group: None,
                name: "Grafana".into(),
                url: "https://grafana.internal.acme.example".into(),
            },
            // Under Acme Nonprod's wildcard: a full host beats it, so this is fine.
            Service::KubernetesCluster {
                name: "Staging".into(),
                server: "https://k8s.internal.acme.example:6443".into(),
            },
            Service::Database {
                name: "Orders".into(),
                host: "10.0.20.5".into(),
                port: 5432,
                local_port: 41002,
            },
        ];
        let check = |connection: &ConnectionDraft| {
            let globex = OrganizationDraft {
                name: "Globex".into(),
                connections: vec![connection.clone()],
            };
            let problems = globex.check(&existing).expect_err("clashes");
            assert!(problems.iter().all(|p| p.field == Field::Services));
            problems.into_iter().map(|p| p.message).collect::<Vec<_>>()
        };

        assert_eq!(
            check(&connection),
            [
                "Grafana: grafana.internal.acme.example is used by Acme, Prod.",
                "Orders: Port 41002 is used by Acme, Prod.",
            ]
        );

        // Within the Connection itself.
        connection.services.push(Service::Database {
            name: "orders".into(),
            host: "10.0.20.6".into(),
            port: 5432,
            local_port: 42001,
        });
        assert_eq!(
            check(&connection),
            [
                "There are two services called orders.",
                "orders: Port 42001 is the local proxy of this connection.",
            ]
        );
    }

    #[test]
    fn problems_of_later_connections_name_them() {
        let draft = OrganizationDraft {
            name: "Globex".into(),
            connections: vec![
                draft("Nonprod", 42001, "*.internal.globex.example"),
                draft("Prod", 42001, "*.prod.globex.example"),
            ],
        };

        let problems = draft.check(&[]).expect_err("the two ports clash");

        assert_eq!(
            problems,
            [Problem::new(
                Field::Profile,
                "Prod: Port 42001 is used by Globex, Nonprod."
            )]
        );
    }

    #[test]
    fn a_profile_needs_connections_with_names_of_their_own() {
        let empty = OrganizationDraft {
            name: "Globex".into(),
            connections: vec![],
        };
        assert_eq!(
            empty.check(&[]),
            Err(vec![Problem::new(
                Field::Profile,
                "An organization needs at least one connection."
            )])
        );

        let twice = OrganizationDraft {
            name: "Globex".into(),
            connections: vec![
                draft("Nonprod", 42001, "*.internal.globex.example"),
                draft("nonprod", 42002, "*.prod.globex.example"),
            ],
        };
        assert_eq!(
            twice.check(&[]),
            Err(vec![Problem::new(
                Field::Profile,
                "nonprod: There are two connections called nonprod."
            )])
        );
    }

    #[test]
    fn organization_names_are_unique() {
        let problem = check_organization_name(&[acme()], None, " acme ").expect_err("taken");
        assert_eq!(problem.field, Field::OrganizationName);

        assert_eq!(
            check_organization_name(&[acme()], Some("acme"), "ACME"),
            Ok("ACME".into())
        );
    }

    #[test]
    fn an_edited_connection_does_not_clash_with_itself() {
        let existing = [acme()];
        let mut nonprod = existing[0].connections[0].draft();
        nonprod.services.clear();

        assert!(check_connection(&existing, &existing[0], Some("nonprod"), &nonprod).is_ok());

        let problems = check_connection(&existing, &existing[0], None, &nonprod)
            .expect_err("a second Nonprod clashes");
        let fields: Vec<Field> = problems.iter().map(|problem| problem.field).collect();
        assert_eq!(
            fields,
            [
                Field::ConnectionName,
                Field::LocalPort,
                Field::AddressPatterns
            ]
        );
    }
}
