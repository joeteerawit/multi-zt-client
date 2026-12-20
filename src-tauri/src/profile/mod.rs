//! Profile: the importable file describing an Organization, its Connections and Services,
//! without secrets. The format is documented in `docs/profile-format.md`.

use serde::{Deserialize, Serialize};

use crate::organization::Organization;

/// The importable file describing an Organization, its Connections and Services, without
/// secrets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Profile {
    pub version: Version,
    pub organization: Organization,
}

/// The Profile format versions this build reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u64", into = "u64")]
pub enum Version {
    V1,
}

impl TryFrom<u64> for Version {
    type Error = String;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Version::V1),
            other => Err(format!(
                "unsupported profile version {other}, this app reads version 1"
            )),
        }
    }
}

impl From<Version> for u64 {
    fn from(version: Version) -> Self {
        match version {
            Version::V1 => 1,
        }
    }
}

impl Profile {
    /// Parses a Profile. The version is checked first, so a file from a newer app reports
    /// its version instead of the first field this build does not know.
    pub fn from_json(json: &str) -> Result<Profile, serde_json::Error> {
        #[derive(Deserialize)]
        struct Header {
            version: Version,
        }
        let _ = serde_json::from_str::<Header>(json)?.version;
        serde_json::from_str(json)
    }
}
