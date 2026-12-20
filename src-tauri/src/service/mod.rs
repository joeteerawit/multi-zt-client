//! Service: a destination the person uses through a Connection.

use serde::{Deserialize, Serialize};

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
