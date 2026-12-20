//! Organization: a Zero Trust organization the person signs in to.

pub mod session;

use serde::{Deserialize, Serialize};

use crate::connection::Connection;
pub use session::Session;

/// A Zero Trust organization the person signs in to. Has a name and one or more Connections.
///
/// The Session is runtime state: it is never read from a Profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Organization {
    pub name: String,
    #[serde(default, skip_deserializing)]
    pub session: Session,
    pub connections: Vec<Connection>,
}
