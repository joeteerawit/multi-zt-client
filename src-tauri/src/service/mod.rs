//! Service: a destination the person uses through a Connection.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::connection::address_pattern::is_dns_name;

/// A destination the person uses through a Connection: a web app, a database or a
/// Kubernetes cluster.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Service {
    /// Opened in the browser.
    WebApp { name: String, url: String },
    /// Reached on `127.0.0.1:local_port`, for clients that cannot use a proxy.
    Database {
        name: String,
        host: String,
        port: u16,
        local_port: u16,
    },
    /// Reached through the Connection's local proxy.
    KubernetesCluster { name: String, server: String },
}

impl Service {
    pub fn name(&self) -> &str {
        match self {
            Service::WebApp { name, .. }
            | Service::Database { name, .. }
            | Service::KubernetesCluster { name, .. } => name,
        }
    }

    /// Checks the fields of its kind. The message names the Service.
    pub fn validate(&self) -> Result<(), String> {
        let name = self.name().trim();
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err("Each service needs a name of up to 64 characters.".into());
        }
        match self {
            Service::WebApp { url, .. } => check_url(name, url, &["https", "http"]),
            Service::KubernetesCluster { server, .. } => check_url(name, server, &["https"]),
            Service::Database {
                host,
                port,
                local_port,
                ..
            } => {
                if !is_dns_name(host) {
                    return Err(format!("{name}: \"{host}\" is not a host name."));
                }
                if *port == 0 {
                    return Err(format!("{name}: the port must be between 1 and 65535."));
                }
                if *local_port < 1024 {
                    return Err(format!(
                        "{name}: the local port must be between 1024 and 65535."
                    ));
                }
                Ok(())
            }
        }
    }
}

fn check_url(name: &str, value: &str, schemes: &[&str]) -> Result<(), String> {
    match Url::parse(value) {
        Ok(url)
            if schemes.contains(&url.scheme())
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none() =>
        {
            Ok(())
        }
        _ => Err(format!(
            "{name}: \"{value}\" is not an {} address.",
            schemes[0]
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_the_fields_of_each_kind() {
        let good = [
            Service::WebApp {
                name: "Grafana".into(),
                url: "https://grafana.internal.acme.example".into(),
            },
            Service::Database {
                name: "Orders".into(),
                host: "orders-db.internal.acme.example".into(),
                port: 5432,
                local_port: 15432,
            },
            Service::KubernetesCluster {
                name: "Staging".into(),
                server: "https://k8s.internal.acme.example:6443".into(),
            },
        ];
        for service in good {
            assert_eq!(service.validate(), Ok(()), "{service:?}");
        }

        let bad = [
            Service::WebApp {
                name: " ".into(),
                url: "https://grafana.internal.acme.example".into(),
            },
            Service::WebApp {
                name: "Grafana".into(),
                url: "ftp://grafana.internal.acme.example".into(),
            },
            Service::WebApp {
                name: "Grafana".into(),
                url: "https://user:pass@grafana.internal.acme.example".into(),
            },
            Service::Database {
                name: "Orders".into(),
                host: "not a host".into(),
                port: 5432,
                local_port: 15432,
            },
            Service::Database {
                name: "Orders".into(),
                host: "orders-db.internal.acme.example".into(),
                port: 5432,
                local_port: 80,
            },
        ];
        for service in bad {
            assert!(service.validate().is_err(), "{service:?}");
        }
    }
}
