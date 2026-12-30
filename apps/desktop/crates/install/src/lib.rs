//! Puts ytdlpd on a Windows PC, replaces it and takes it off. Used by the setup exe, the app and
//! the update check, so it knows nothing of gpui, of texts for the user or of the data folders:
//! those are handed in. Empty on every other system.
#![cfg(windows)]

pub mod command;
mod names;
pub mod packed;
mod place;
mod reg;
pub mod remove;
pub mod rights;
pub mod setup;
mod shortcut;
pub mod system;
#[cfg(test)]
mod tests;

pub use names::{APP, Names, RELEASE, SCHEME, TEST};

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::{fmt, io};

use windows_sys::Win32::Storage::FileSystem::GetLongPathNameW;

/// Why ytdlpd did not get on, or off, the PC.
#[derive(Debug)]
pub enum Fault {
    /// The payload is cut off, changed or not one of ours.
    Damaged,
    /// Not enough room on the disk.
    Room,
    /// ytdlpd runs from that folder.
    Open,
    /// Windows was not allowed to go on as administrator.
    NotAllowed,
    /// Another setup or removal is at work.
    Busy,
    /// The folder cannot take ytdlpd, and why.
    Folder(&'static str),
    Io(io::Error),
}

impl Fault {
    /// The exit code of the setup. 0 is only ever "everything is in place".
    pub fn code(&self) -> i32 {
        match self {
            Fault::Io(_) | Fault::Folder(_) => 1,
            Fault::Open => 2,
            Fault::Busy => 3,
            Fault::NotAllowed => 4,
            Fault::Damaged => 5,
            Fault::Room => 6,
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Damaged => f.write_str("the setup is damaged"),
            Fault::Room => f.write_str("there is not enough room on the disk"),
            Fault::Open => f.write_str("ytdlpd is still open"),
            Fault::NotAllowed => f.write_str("Windows did not allow it"),
            Fault::Busy => f.write_str("another setup is at work"),
            Fault::Folder(why) => f.write_str(why),
            Fault::Io(e) => write!(f, "{e}"),
        }
    }
}

impl From<io::Error> for Fault {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::StorageFull => Fault::Room,
            _ => Fault::Io(e),
        }
    }
}

/// The text as Windows takes it: UTF-16 with a NUL at its end.
fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// Windows paths care neither about case nor about a backslash at the end, and a folder can go by a
/// short name too (`C:\PROGRA~1`): a shortcut gives the long one back.
fn same(a: &Path, b: &Path) -> bool {
    plain(&long(a)) == plain(&long(b))
}

/// The path with its long names. What is not there keeps the name it was given.
fn long(path: &Path) -> PathBuf {
    let named = path.ancestors().find_map(|up| {
        let (from, mut to) = (wide(up), [0; 1024]);
        // SAFETY: `from` ends with NUL, and the length of `to` goes with it.
        let len = unsafe { GetLongPathNameW(from.as_ptr(), to.as_mut_ptr(), to.len() as u32) };
        let found = to.get(..len as usize).filter(|found| !found.is_empty())?;
        Some(PathBuf::from(OsString::from_wide(found)).join(path.strip_prefix(up).ok()?))
    });
    named.unwrap_or_else(|| path.to_path_buf())
}

fn plain(path: &Path) -> PathBuf {
    let path: PathBuf = path.components().collect();
    path.to_string_lossy().to_lowercase().into()
}

/// Stands before every change to the disk or the registry, so a test can fail or cut off each one.
fn step() -> io::Result<()> {
    #[cfg(test)]
    tests::fault::step()?;
    Ok(())
}

/// In the test build nothing outside the temp folder is changed, whatever a test gets wrong.
fn guard(path: &Path) {
    #[cfg(test)]
    assert!(
        plain(path).starts_with(plain(&std::env::temp_dir())),
        "a test may not touch {}",
        path.display()
    );
    let _ = path;
}
