//! Files holding secrets (cookies, pairing keys): readable by the owner only, where the drive can do that.
use std::fs::File;
use std::io::{Result, Write as _};
use std::path::Path;

/// Writes `text` readable by the owner only: mode 0600 on unix, an owner-only ACL on Windows. The
/// file is restricted before the text goes in; when that fails nothing is left behind. A drive
/// without permissions (exFAT, FAT32: most USB sticks) gets the file as it is (owner decision
/// D-265: where the data lies is the user's choice).
pub fn write_private(path: &Path, text: &str) -> Result<()> {
    #[cfg(windows)]
    return write_with(path, text, keeps_permissions, restrict_acl);
    #[cfg(not(windows))]
    write_with(path, text, |_| true, |_| Ok(()))
}

fn write_with(
    path: &Path,
    text: &str,
    keeps: impl Fn(&File) -> bool,
    restrict: impl Fn(&Path) -> Result<()>,
) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut file = o.open(path)?;
    let restricted = match keeps(&file) {
        true => restrict(path),
        false => {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                log::info!("bridge: this drive has no file permissions, secrets are saved unlocked")
            });
            Ok(())
        }
    };
    let done = restricted.and_then(|()| file.write_all(text.as_bytes()));
    if done.is_err() {
        drop(file);
        std::fs::remove_file(path).ok();
    }
    done
}

/// Whether the drive `file` lies on keeps file permissions. No answer counts as yes: then the lock
/// has to hold.
#[cfg(windows)]
fn keeps_permissions(file: &File) -> bool {
    use std::os::windows::io::AsRawHandle as _;
    use std::ptr::null_mut;
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationByHandleW;
    use windows_sys::Win32::System::SystemServices::FILE_PERSISTENT_ACLS;
    let mut flags = 0;
    // SAFETY: the handle is open for the whole call, `flags` outlives it, and every buffer left
    // out is optional
    let answered = unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        )
    } != 0;
    !answered || flags & FILE_PERSISTENT_ACLS != 0
}

#[cfg(windows)]
fn restrict_acl(path: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let user = std::env::var("USERNAME").map_err(std::io::Error::other)?;
    let grant = format!("{user}:(R,W,D)");
    // `/inheritance:r` takes only inherited rights away: `/reset` first drops those set on the file
    // itself, which an earlier file can have and an administrator's new files do have
    for args in [&["/reset"][..], &["/inheritance:r", "/grant:r", &grant]] {
        let st = std::process::Command::new("icacls")
            .arg(path)
            .args(args)
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()?;
        if !st.status.success() {
            return Err(std::io::Error::other(
                "cannot restrict the file permissions",
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io::Error;

    use super::*;

    #[test]
    fn a_drive_without_permissions_gets_the_file_unlocked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sets").join("a.txt");
        let tried = Cell::new(false);
        let lock = |_: &Path| {
            tried.set(true);
            Err(Error::other("no permissions here"))
        };
        write_with(&path, "secret", |_| false, lock).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "secret");
        assert!(!tried.get());
    }

    #[test]
    fn a_lock_that_fails_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        let lock = |path: &Path| {
            assert_eq!(std::fs::read_to_string(path).unwrap(), "", "locked first");
            Err(Error::other("no"))
        };
        assert!(write_with(&path, "secret", |_| true, lock).is_err());
        assert!(!path.exists());
    }

    #[cfg(windows)]
    #[test]
    fn this_drive_is_asked_and_the_file_locked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        write_private(&path, "secret").unwrap();
        // builds and tests run on NTFS
        assert!(keeps_permissions(&File::open(&path).unwrap()));
        let acl = icacls(&path, &[]);
        assert!(acl.contains(":(R,W,D)") && !acl.contains("(I)"), "{acl}");
    }

    #[cfg(windows)]
    fn icacls(path: &Path, args: &[&str]) -> String {
        use std::os::windows::process::CommandExt as _;
        let out = std::process::Command::new("icacls")
            .arg(path)
            .args(args)
            .creation_flags(0x0800_0000)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    #[cfg(windows)]
    #[test]
    fn rights_set_on_an_earlier_file_go_too() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        std::fs::write(&path, "old").unwrap();
        // everyone, and the administrators as an administrator's new files have them
        icacls(&path, &["/grant", "*S-1-1-0:(R)", "*S-1-5-32-544:(F)"]);
        assert!(icacls(&path, &[]).matches(":(").count() > 2);
        write_private(&path, "secret").unwrap();
        let acl = icacls(&path, &[]);
        assert_eq!(acl.matches(":(").count(), 1, "one account: {acl}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "secret");
    }
}
