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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::{AddressPattern, ConnectionState};
    use crate::organization::Session;
    use crate::service::Service;

    const SAMPLE: &str = include_str!("sample-v1.json");
    const FORMAT_DOC: &str = include_str!("../../../docs/profile-format.md");

    /// Replaces the first occurrence of `from` in the sample, failing if it is missing.
    fn sample_with(from: &str, to: &str) -> String {
        assert!(SAMPLE.contains(from), "sample has no {from}");
        SAMPLE.replacen(from, to, 1)
    }

    #[test]
    fn parses_the_version_1_sample() {
        let profile = Profile::from_json(SAMPLE).expect("sample parses");

        assert_eq!(profile.version, Version::V1);
        let organization = &profile.organization;
        assert_eq!(organization.name, "Acme");
        assert_eq!(organization.session, Session::SignedOut);
        assert_eq!(organization.connections.len(), 2);

        let nonprod = &organization.connections[0];
        assert_eq!(nonprod.name, "Nonprod");
        assert_eq!(nonprod.hostname, "connect-nonprod.acme.example");
        assert_eq!(nonprod.local_port, 41001);
        assert_eq!(
            nonprod.address_patterns,
            [AddressPattern("*.internal.acme.example".into())]
        );
        assert_eq!(nonprod.state, ConnectionState::Off);
        assert_eq!(
            nonprod.services[1],
            Service::Database {
                name: "Orders database".into(),
                host: "orders-db-nonprod.internal.acme.example".into(),
                port: 5432,
                local_port: 15432,
            }
        );
    }

    #[test]
    fn the_format_doc_shows_the_sample() {
        let start = FORMAT_DOC
            .find("```json\n")
            .expect("docs/profile-format.md has a json block")
            + "```json\n".len();
        let length = FORMAT_DOC[start..]
            .find("```")
            .expect("the json block is closed");
        let documented: serde_json::Value =
            serde_json::from_str(&FORMAT_DOC[start..start + length]).expect("doc sample is JSON");
        let sample: serde_json::Value = serde_json::from_str(SAMPLE).unwrap();

        assert_eq!(documented, sample);
    }

    #[test]
    fn rejects_an_unknown_version() {
        let error = Profile::from_json(&sample_with(r#""version": 1"#, r#""version": 2"#))
            .expect_err("version 2 is rejected");

        assert!(
            error.to_string().contains("unsupported profile version 2"),
            "{error}"
        );
    }

    #[test]
    fn reports_the_version_before_unknown_fields() {
        let newer = sample_with(r#""version": 1"#, r#""comment": "newer", "version": 2"#);
        let error = Profile::from_json(&newer).expect_err("version 2 is rejected");

        assert!(
            error.to_string().contains("unsupported profile version 2"),
            "{error}"
        );
    }

    #[test]
    fn rejects_a_missing_version() {
        let error = Profile::from_json(&sample_with(r#""version": 1,"#, ""))
            .expect_err("a profile without a version is rejected");

        assert!(
            error.to_string().contains("missing field `version`"),
            "{error}"
        );
    }

    #[test]
    fn rejects_an_unknown_field() {
        let cases = [
            (r#""version": 1"#, r#""version": 1, "token": "x""#, "token"),
            (
                r#""name": "Acme""#,
                r#""name": "Acme", "token": "x""#,
                "token",
            ),
            (
                r#""localPort": 41001"#,
                r#""localPort": 41001, "password": "x""#,
                "password",
            ),
            (
                r#""url": "https://grafana-nonprod.internal.acme.example""#,
                r#""url": "https://grafana-nonprod.internal.acme.example", "secret": "x""#,
                "secret",
            ),
        ];

        for (from, to, field) in cases {
            let error = Profile::from_json(&sample_with(from, to))
                .expect_err("an unknown field is rejected");

            assert!(
                error
                    .to_string()
                    .contains(&format!("unknown field `{field}`")),
                "{field}: {error}"
            );
        }
    }

    #[test]
    fn rejects_runtime_state() {
        let with_session = sample_with(
            r#""name": "Acme""#,
            r#""name": "Acme", "session": "active""#,
        );
        let with_state = sample_with(
            r#""localPort": 41001"#,
            r#""localPort": 41001, "state": "on""#,
        );

        for json in [with_session, with_state] {
            let error = Profile::from_json(&json).expect_err("runtime state is rejected");
            assert!(error.to_string().contains("unknown field"), "{error}");
        }
    }

    #[test]
    fn rejects_an_unknown_service_kind() {
        let error = Profile::from_json(&sample_with(r#""kind": "webApp""#, r#""kind": "ftp""#))
            .expect_err("an unknown service kind is rejected");

        assert!(
            error.to_string().contains("unknown variant `ftp`"),
            "{error}"
        );
    }
}
