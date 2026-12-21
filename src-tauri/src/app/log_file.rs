//! The app's log: one file in the app log directory, readable by the person only, kept under
//! a size limit by moving it to `app.log.1` when it grows too big.
//!
//! Only the app's own records are written. cloudflared's output reaches it only after
//! `connection::output` has redacted it.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// A file is moved aside at this size, so the log takes at most twice as much.
pub const MAX_BYTES: u64 = 1024 * 1024;

pub struct FileLog {
    path: PathBuf,
    file: Mutex<Option<File>>,
}

impl FileLog {
    pub fn open(dir: &Path) -> io::Result<FileLog> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        let path = dir.join("app.log");
        let file = open_private(&path)?;
        Ok(FileLog {
            path,
            file: Mutex::new(Some(file)),
        })
    }

    /// Installs this log for the `log` macros, at info level.
    pub fn install(self) -> Result<(), log::SetLoggerError> {
        log::set_boxed_logger(Box::new(self))?;
        log::set_max_level(log::LevelFilter::Info);
        Ok(())
    }

    fn write(&self, line: &str) {
        let mut file = self
            .file
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let too_big = file
            .as_ref()
            .and_then(|f| f.metadata().ok())
            .is_some_and(|meta| meta.len() + line.len() as u64 > MAX_BYTES);
        if too_big {
            *file = None;
            let _ = fs::rename(&self.path, self.path.with_extension("log.1"));
        }
        if file.is_none() {
            *file = open_private(&self.path).ok();
        }
        if let Some(file) = file.as_mut() {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

fn open_private(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    Ok(file)
}

impl log::Log for FileLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
            && metadata.target().starts_with(env!("CARGO_CRATE_NAME"))
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            self.write(&format!(
                "{} {:<5} {}\n",
                timestamp(SystemTime::now()),
                record.level(),
                record.args()
            ));
        }
    }

    fn flush(&self) {}
}

/// `2026-12-20T06:52:15Z`, in UTC like cloudflared's own lines.
pub fn timestamp(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn formats_utc_timestamps() {
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01T00:00:00Z");
        assert_eq!(
            timestamp(UNIX_EPOCH + Duration::from_secs(1_797_749_535)),
            "2026-12-20T06:52:15Z"
        );
        assert_eq!(
            timestamp(UNIX_EPOCH + Duration::from_secs(951_782_400)),
            "2000-02-29T00:00:00Z"
        );
    }

    #[test]
    fn the_file_is_private_and_kept_under_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let log = FileLog::open(&dir.path().join("logs")).unwrap();
        let line = format!("{}\n", "x".repeat(1023));
        for _ in 0..(3 * MAX_BYTES / 1024) {
            log.write(&line);
        }

        let current = dir.path().join("logs/app.log");
        let previous = dir.path().join("logs/app.log.1");
        for path in [&current, &previous] {
            let meta = fs::metadata(path).unwrap();
            assert_eq!(
                meta.permissions().mode() & 0o777,
                0o600,
                "{}",
                path.display()
            );
            assert!(meta.len() <= MAX_BYTES, "{}", path.display());
        }
        let dir_mode = fs::metadata(dir.path().join("logs"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(dir_mode & 0o777, 0o700);
    }

    #[test]
    fn only_the_apps_own_records_from_info_up_are_written() {
        use log::Log;
        let dir = tempfile::tempdir().unwrap();
        let log = FileLog::open(dir.path()).unwrap();
        let app = concat!(env!("CARGO_CRATE_NAME"), "::connection::supervisor");
        for (target, level, text) in [
            (app, log::Level::Warn, "cloudflared exited"),
            (app, log::Level::Debug, "too detailed for the file"),
            // A dependency's lines may hold URLs with tokens.
            (
                "reqwest::connect",
                log::Level::Warn,
                "GET https://example.com/?token=x",
            ),
        ] {
            log.log(
                &log::Record::builder()
                    .target(target)
                    .level(level)
                    .args(format_args!("{text}"))
                    .build(),
            );
        }
        let written = fs::read_to_string(dir.path().join("app.log")).unwrap();
        let lines: Vec<&str> = written.lines().collect();
        let [line] = lines.as_slice() else {
            panic!("one line: {written}");
        };
        // `2026-12-20T06:52:15Z WARN  cloudflared exited`
        let (time, rest) = line.split_at(20);
        assert!(time.starts_with("20") && time.ends_with('Z'), "{line}");
        assert_eq!(rest, " WARN  cloudflared exited");
    }
}
