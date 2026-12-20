use serde::{Deserialize, Serialize};

/// The sign-in state of an Organization.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Session {
    #[default]
    SignedOut,
    SigningIn,
    Active,
    Ended,
}
