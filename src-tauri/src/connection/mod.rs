//! Connection: a named way into an Organization.

pub mod address_pattern;

use serde::{Deserialize, Serialize};

use crate::service::Service;
pub use address_pattern::AddressPattern;

/// A named way into an Organization, for example Nonprod. Has a hostname, a local port,
/// Address Patterns, Services, and a state.
///
/// The state is runtime state: it is never read from a Profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Connection {
    pub name: String,
    pub hostname: String,
    pub local_port: u16,
    pub address_patterns: Vec<AddressPattern>,
    pub services: Vec<Service>,
    #[serde(default, skip_deserializing)]
    pub state: ConnectionState,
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
