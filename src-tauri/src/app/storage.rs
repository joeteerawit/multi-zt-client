//! The saved Organizations: one JSON file in the app data directory, readable by the person
//! only, written atomically. It holds no secrets; tokens stay in each Organization's home.
//!
//! A file that cannot be read is moved aside and reported, never overwritten.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::organization::Organization;

const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Saved {
    version: u32,
    organizations: Vec<Organization>,
}

pub struct Storage {
    path: PathBuf,
    /// Set when a damaged file could not be moved aside: saving would overwrite it.
    blocked: bool,
}

#[derive(Debug)]
pub enum Loaded {
    Saved(Vec<Organization>),
    /// The file did not parse. `kept_as` is where it is now, or `None` if it could not be
    /// moved, in which case nothing is saved until the person fixes it.
    Damaged {
        error: String,
        kept_as: Option<PathBuf>,
    },
}

impl Storage {
    pub fn new(dir: &Path) -> io::Result<Storage> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        Ok(Storage {
            path: dir.join("organizations.json"),
            blocked: false,
        })
    }

    pub fn load(&mut self) -> Loaded {
        let text = match fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Loaded::Saved(Vec::new());
            }
            Err(error) => {
                self.blocked = true;
                return Loaded::Damaged {
                    error: error.to_string(),
                    kept_as: None,
                };
            }
        };
        let error = match parse(&text) {
            Ok(organizations) => return Loaded::Saved(organizations),
            Err(error) => error,
        };
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        let aside = self
            .path
            .with_file_name(format!("organizations.damaged-{seconds}.json"));
        match fs::rename(&self.path, &aside) {
            Ok(()) => Loaded::Damaged {
                error,
                kept_as: Some(aside),
            },
            Err(_) => {
                self.blocked = true;
                Loaded::Damaged {
                    error,
                    kept_as: None,
                }
            }
        }
    }

    /// Writes the file atomically, see [`write_private`].
    pub fn save(&self, organizations: &[Organization]) -> io::Result<()> {
        if self.blocked {
            return Err(io::Error::other(format!(
                "{} could not be read, so it is not overwritten",
                self.path.display()
            )));
        }
        let mut json = serde_json::to_vec_pretty(&Saved {
            version: VERSION,
            organizations: organizations.to_vec(),
        })?;
        json.push(b'\n');
        write_private(&self.path, &json)
    }
}

/// Writes `bytes` to a temporary file readable by the person only, flushes it to disk and
/// renames it over `path`, so a crash leaves either the old or the new file, never half of
/// one. The temporary file is `path` with `.tmp` added to its extension.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let extension = match path.extension() {
        Some(extension) => format!("{}.tmp", extension.to_string_lossy()),
        None => "tmp".to_string(),
    };
    let temporary = path.with_extension(extension);
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temporary, path)?;
    if let Some(dir) = path.parent() {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

fn parse(text: &str) -> Result<Vec<Organization>, String> {
    let saved: Saved = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if saved.version != VERSION {
        return Err(format!("unknown version {}", saved.version));
    }
    let mut ids = std::collections::HashSet::new();
    for organization in &saved.organizations {
        if !ids.insert(organization.id.clone())
            || organization
                .connections
                .iter()
                .any(|connection| !ids.insert(connection.id.clone()))
        {
            return Err("an id appears twice".to_string());
        }
    }
    Ok(saved.organizations)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::{Connection, ConnectionDraft};

    fn acme() -> Organization {
        Organization {
            id: "o1".into(),
            name: "Acme".into(),
            connections: vec![Connection::new(
                "c1".into(),
                ConnectionDraft {
                    name: "Nonprod".into(),
                    hostname: "connect-nonprod.acme.example".into(),
                    local_port: 41001,
                    address_patterns: vec![],
                    services: vec![],
                },
                true,
            )],
        }
    }

    #[test]
    fn saves_atomically_and_privately() {
        let dir = tempfile::tempdir().unwrap();
        let mut storage = Storage::new(dir.path()).unwrap();
        storage.save(&[acme()]).unwrap();

        let path = dir.path().join("organizations.json");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(!path.with_extension("json.tmp").exists());
        let Loaded::Saved(loaded) = storage.load() else {
            panic!("loads")
        };
        assert_eq!(loaded, [acme()]);
    }

    #[test]
    fn a_failed_write_keeps_the_old_file() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::new(dir.path()).unwrap();
        storage.save(&[acme()]).unwrap();
        let before = fs::read(dir.path().join("organizations.json")).unwrap();
        // The temporary file cannot be created where a directory is.
        fs::create_dir(dir.path().join("organizations.json.tmp")).unwrap();

        assert!(storage.save(&[]).is_err());

        assert_eq!(
            fs::read(dir.path().join("organizations.json")).unwrap(),
            before
        );
    }

    #[test]
    fn a_damaged_file_is_kept_aside_and_reported() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("organizations.json");
        fs::write(&path, b"{\"version\": 1, \"organizations\": [").unwrap();
        let mut storage = Storage::new(dir.path()).unwrap();

        let Loaded::Damaged { error, kept_as } = storage.load() else {
            panic!("damaged")
        };
        let kept_as = kept_as.expect("moved aside");

        assert!(error.contains("EOF"), "{error}");
        assert_eq!(
            fs::read(&kept_as).unwrap(),
            b"{\"version\": 1, \"organizations\": ["
        );
        storage.save(&[acme()]).unwrap();
        assert_eq!(
            fs::read(&kept_as).unwrap(),
            b"{\"version\": 1, \"organizations\": [",
            "the damaged copy is never overwritten"
        );
    }

    #[test]
    fn duplicate_ids_and_unknown_versions_count_as_damaged() {
        for text in [
            r#"{"version": 2, "organizations": []}"#,
            r#"{"version": 1, "organizations": [], "extra": 1}"#,
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
        let mut twice = acme();
        twice.connections[0].id = "o1".into();
        let text = serde_json::to_string(&Saved {
            version: 1,
            organizations: vec![twice],
        })
        .unwrap();
        assert_eq!(parse(&text), Err("an id appears twice".into()));
    }
}
