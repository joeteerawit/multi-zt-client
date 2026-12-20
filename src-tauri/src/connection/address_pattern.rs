use serde::{Deserialize, Serialize};

/// A full name (`grafana.internal.acme.example`) or a wildcard (`*.internal.acme.example`)
/// that sends a destination through a Connection.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AddressPattern(pub String);
