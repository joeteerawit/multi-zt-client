//! Where the app runs, and whether it can put a new version in its own place.
//!
//! The updater swaps the `.app` folder for the new one, so it needs to change the bundle and the
//! folder around it. It cannot when macOS runs a translocated copy (an app opened right where it
//! was downloaded, still marked as downloaded), when the app runs from a disk image or another
//! read-only disk, or when this Mac user may not change the folder. Then the app does not try:
//! it asks the person to move it, and never moves itself.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::Blocked;

const MOVE: &str = "Move Multi ZT Client to the Applications folder to get updates.";

/// `Ok` with the `.app` folder if the app can replace itself, otherwise why not.
pub fn check(executable: &Path) -> Result<PathBuf, Blocked> {
    let Some(bundle) = bundle_of(executable) else {
        return Err(Blocked {
            reason: "This copy is not an app bundle, so it does not update itself.".to_string(),
            misplaced: false,
        });
    };
    if bundle
        .components()
        .any(|part| part.as_os_str() == "AppTranslocation")
    {
        return Err(misplaced(
            "macOS runs this copy from a temporary place, because it was opened where it was \
             downloaded, so it cannot update itself.",
        ));
    }
    if read_only(&bundle) {
        return Err(misplaced(
            "It runs from a disk image or another disk that cannot be changed, so it cannot \
             update itself.",
        ));
    }
    let folder = bundle.parent().unwrap_or(Path::new("/"));
    if !writable(&bundle) || !writable(folder) {
        return Err(misplaced(&format!(
            "This Mac user cannot change {}, so it cannot update itself.",
            folder.display()
        )));
    }
    Ok(bundle)
}

fn misplaced(why: &str) -> Blocked {
    Blocked {
        reason: format!("{MOVE} {why}"),
        misplaced: true,
    }
}

/// `X.app` for `X.app/Contents/MacOS/<binary>`.
fn bundle_of(executable: &Path) -> Option<PathBuf> {
    let macos = executable.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    (macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.extension()? == "app")
        .then(|| bundle.to_path_buf())
}

fn c_path(path: &Path) -> Option<CString> {
    CString::new(path.as_os_str().as_bytes()).ok()
}

fn read_only(path: &Path) -> bool {
    let Some(path) = c_path(path) else {
        return true;
    };
    // SAFETY: `statfs` writes into the zeroed struct it is given and reads the C string.
    let mut info: libc::statfs = unsafe { std::mem::zeroed() };
    let result = unsafe { libc::statfs(path.as_ptr(), &mut info) };
    result != 0 || info.f_flags & libc::MNT_RDONLY as u32 != 0
}

fn writable(path: &Path) -> bool {
    // SAFETY: `access` only reads the C string.
    c_path(path).is_some_and(|path| unsafe { libc::access(path.as_ptr(), libc::W_OK) } == 0)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn app_in(dir: &Path) -> PathBuf {
        let macos = dir.join("Multi ZT Client.app/Contents/MacOS");
        fs::create_dir_all(&macos).unwrap();
        let binary = macos.join("multi-zt-client");
        fs::write(&binary, "").unwrap();
        binary
    }

    #[test]
    fn a_bundle_in_a_folder_it_can_change_updates() {
        let dir = tempfile::tempdir().unwrap();
        let binary = app_in(dir.path());
        assert_eq!(check(&binary), Ok(dir.path().join("Multi ZT Client.app")));
    }

    #[test]
    fn a_binary_outside_a_bundle_does_not_update_and_is_not_asked_to_move() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = check(&dir.path().join("target/debug/multi-zt-client")).unwrap_err();
        assert!(!blocked.misplaced);
    }

    #[test]
    fn a_translocated_copy_asks_to_be_moved() {
        let blocked = check(Path::new(
            "/private/var/folders/xy/abc/T/AppTranslocation/0A1B2C3D/d/Multi ZT Client.app/\
             Contents/MacOS/multi-zt-client",
        ))
        .unwrap_err();
        assert!(blocked.misplaced);
        assert!(blocked.reason.starts_with(MOVE), "{}", blocked.reason);
        assert!(blocked.reason.contains("temporary place"));
    }

    #[test]
    fn a_read_only_disk_asks_to_be_moved() {
        // The system volume is mounted read-only, like a disk image.
        let blocked = check(Path::new(
            "/System/Applications/Calculator.app/Contents/MacOS/Calculator",
        ))
        .unwrap_err();
        assert!(blocked.misplaced);
        assert!(blocked.reason.contains("disk image"), "{}", blocked.reason);
    }

    #[test]
    fn a_folder_this_user_cannot_change_asks_to_be_moved() {
        let dir = tempfile::tempdir().unwrap();
        let binary = app_in(dir.path());
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();

        let blocked = check(&binary);

        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).unwrap();
        let blocked = blocked.unwrap_err();
        assert!(blocked.misplaced);
        assert!(
            blocked.reason.contains("cannot change"),
            "{}",
            blocked.reason
        );
    }
}
