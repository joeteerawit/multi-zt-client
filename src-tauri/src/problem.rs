//! What is wrong with something the person typed or imported, and which field it is in, so the
//! window can explain it under that field.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Field {
    OrganizationName,
    ConnectionName,
    Hostname,
    LocalPort,
    AddressPatterns,
    Services,
    Profile,
    /// The fields of the Service sheet. A database's local port uses `LocalPort`.
    ServiceName,
    ServiceGroup,
    Url,
    Host,
    Port,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub field: Field,
    pub message: String,
}

impl Problem {
    pub fn new(field: Field, message: impl Into<String>) -> Problem {
        Problem {
            field,
            message: message.into(),
        }
    }
}

/// Checks a name shown in the app: an Organization, a Connection or a Service.
pub fn check_name(field: Field, what: &str, name: &str) -> Result<String, Problem> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Problem::new(field, format!("Enter a name for the {what}.")));
    }
    if name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(Problem::new(
            field,
            format!("The {what} name must be at most 64 characters, on one line."),
        ));
    }
    Ok(name.to_string())
}
