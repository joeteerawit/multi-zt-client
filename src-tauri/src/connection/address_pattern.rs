use serde::{Deserialize, Serialize};

/// A full name (`grafana.internal.acme.example`) or a wildcard (`*.internal.acme.example`)
/// that sends a destination through a Connection.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AddressPattern(pub String);

impl AddressPattern {
    /// Reads a pattern as the person typed it: surrounding space is dropped and letters are
    /// made lower case. Only a leading `*.` may be a wildcard.
    pub fn parse(text: &str) -> Result<AddressPattern, String> {
        let pattern = text.trim().to_ascii_lowercase();
        let name = pattern.strip_prefix("*.").unwrap_or(&pattern);
        if is_dns_name(name) {
            Ok(AddressPattern(pattern))
        } else {
            Err(format!(
                "\"{}\" is not a name or a wildcard like *.internal.acme.example.",
                text.trim()
            ))
        }
    }
}

/// A DNS name with at least two labels, written in lower-case ASCII, without a trailing dot.
pub fn is_dns_name(name: &str) -> bool {
    let labels: Vec<&str> = name.split('.').collect();
    name.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && !labels
            .last()
            .is_some_and(|top| top.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_full_names_and_wildcards() {
        assert_eq!(
            AddressPattern::parse("  Grafana.Internal.Acme.Example "),
            Ok(AddressPattern("grafana.internal.acme.example".into()))
        );
        assert_eq!(
            AddressPattern::parse("*.internal.acme.example"),
            Ok(AddressPattern("*.internal.acme.example".into()))
        );
    }

    #[test]
    fn rejects_other_syntax() {
        for text in [
            "",
            "*",
            "*.example",
            "grafana",
            "graf*na.acme.example",
            "a.*.acme.example",
            "**.acme.example",
            "grafana.acme.example.",
            "-grafana.acme.example",
            "grafana_1.acme.example",
            "https://grafana.acme.example",
            "10.0.0.1",
            "grafana acme.example",
        ] {
            assert!(AddressPattern::parse(text).is_err(), "{text:?}");
        }
    }
}
