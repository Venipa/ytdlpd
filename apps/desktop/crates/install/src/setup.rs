//! One setup run without a window.
use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::System::Threading::CreateMutexW;

use crate::packed::Packed;
use crate::system::{EXE, Pc};
use crate::{Fault, place, wide};

const DRIVE_REMOTE: u32 = 4;
/// How long a program that is just ending may still hold its file.
const ENDING: Duration = Duration::from_secs(5);

/// What to set up.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// For everyone or for this user; `None` keeps the mode of the install that is there.
    pub all: Option<bool>,
    /// The folder; `None` takes the one of the install that is there, else the default.
    pub dir: Option<PathBuf>,
    /// A desktop shortcut. One that is there stays without it.
    pub desktop: bool,
}

/// Whether `request` means everyone, and into which folder.
pub fn target(pc: &Pc, request: &Request) -> (bool, PathBuf) {
    let found = match &request.dir {
        Some(dir) => pc.at(dir),
        None => match request.all {
            Some(all) => pc.entry_of(all),
            None => pc.existing(),
        },
    };
    let all = request
        .all
        .or_else(|| found.as_ref().map(|f| f.all))
        .unwrap_or(false);
    let dir = request
        .dir
        .clone()
        .or_else(|| found.map(|f| f.dir))
        .unwrap_or_else(|| pc.default_dir(all));
    (all, dir)
}

/// A whole path on a drive of this PC.
fn local(dir: &Path) -> Result<(), Fault> {
    let mut parts = dir.components();
    let letter = match parts.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => letter,
            Prefix::UNC(..) | Prefix::VerbatimUNC(..) => {
                return Err(Fault::Folder(
                    "ytdlpd cannot be installed on a network drive",
                ));
            }
            _ => return Err(Fault::Folder("the folder is not a path on a drive")),
        },
        _ => return Err(Fault::Folder("the folder is not a whole path")),
    };
    if !dir.is_absolute() || parts.any(|p| p == Component::ParentDir) {
        return Err(Fault::Folder("the folder is not a whole path"));
    }
    let root = wide(format!("{}:\\", char::from(letter)));
    // SAFETY: the name ends with NUL.
    if unsafe { GetDriveTypeW(root.as_ptr()) } == DRIVE_REMOTE {
        return Err(Fault::Folder(
            "ytdlpd cannot be installed on a network drive",
        ));
    }
    Ok(())
}

/// Only one setup or removal of one kind of ytdlpd at a time, for as long as this lives.
pub(crate) struct Busy(HANDLE);

impl Busy {
    pub(crate) fn claim(pc: &Pc) -> Result<Busy, Fault> {
        // tests run side by side, each with a PC of its own
        let kind = match cfg!(test) {
            true => format!("{}.{:?}", pc.names.scheme, std::thread::current().id()),
            false => pc.names.scheme.to_owned(),
        };
        let name = wide(format!("Local\\{kind}.Setup"));
        // SAFETY: the name ends with NUL; the handle is closed once, on drop.
        let (mutex, there) = unsafe {
            let mutex = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            (mutex, GetLastError() == ERROR_ALREADY_EXISTS)
        };
        if mutex.is_null() {
            return Err(Fault::Busy);
        }
        let busy = Busy(mutex);
        match there {
            true => Err(Fault::Busy),
            false => Ok(busy),
        }
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        // SAFETY: made by `claim`.
        unsafe { CloseHandle(self.0) };
    }
}

/// Fails with [`Fault::Open`] while a program or library in `dir` is loaded: Windows lets nobody
/// write to its file then. Nobody is killed, downloads may run.
pub fn closed(dir: &Path, names: &[String]) -> Result<(), Fault> {
    let end = Instant::now() + ENDING;
    let loadable = |name: &&str| {
        let name = name.to_ascii_lowercase();
        name.ends_with(".exe") || name.ends_with(".dll")
    };
    let mut files: Vec<&str> = names.iter().map(String::as_str).filter(loadable).collect();
    files.push(EXE);
    for file in files {
        loop {
            match fs::OpenOptions::new().write(true).open(dir.join(file)) {
                // ERROR_SHARING_VIOLATION
                Err(e) if e.raw_os_error() == Some(32) => {
                    if Instant::now() >= end {
                        return Err(Fault::Open);
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                _ => break,
            }
        }
    }
    Ok(())
}

struct Made(PathBuf);

impl Drop for Made {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}

/// Puts `packed` on the PC and tells Windows. Returns the install folder. `progress` hears percent.
pub fn install(
    pc: &Pc,
    packed: &Packed,
    request: &Request,
    progress: &mut dyn FnMut(u8),
) -> Result<PathBuf, Fault> {
    let (all, dir) = target(pc, request);
    local(&dir)?;
    let dir: PathBuf = dir.components().collect();
    let _busy = Busy::claim(pc)?;
    if !pc.may_register(all) {
        return Err(Fault::NotAllowed);
    }
    crate::guard(&dir);
    crate::step()?;
    // a run that fails takes the folder it made with it; one with anything in it stays
    let _made = (!dir.exists()).then(|| Made(dir.clone()));
    fs::create_dir_all(&dir)?;
    place::recover(&dir)?;
    let coming = packed.top();
    // for everyone, what this user's registry says about the folder counts for nothing
    let found = match all {
        true => pc.entry_of(true).filter(|f| crate::same(&f.dir, &dir)),
        false => pc.at(&dir),
    };
    // a folder with other things in it is fine, one whose own `python` or LICENSE would be
    // replaced is not
    let theirs = |name: &String| fs::symlink_metadata(dir.join(name)).is_ok();
    if found.is_none() && !dir.join(EXE).is_file() && coming.iter().any(theirs) {
        return Err(Fault::Folder(
            "the folder already has files with the names of ytdlpd's",
        ));
    }
    let before = found.map(|f| f.files).unwrap_or_default();
    closed(&dir, &[before.as_slice(), &coming].concat())?;
    let mut last = 0;
    place::put(&dir, packed, &before, &mut |done, all| {
        let percent = (done * 99 / all.max(1)) as u8;
        if percent != last {
            last = percent;
            progress(percent);
        }
    })?;
    pc.register(
        all,
        &dir,
        packed.version(),
        packed.size(),
        &coming,
        request.desktop,
    )?;
    // the same folder was installed the other way before: one entry is left
    if pc.entry_of(!all).is_some_and(|f| crate::same(&f.dir, &dir)) && pc.may_register(!all) {
        pc.unregister(!all, &dir)?;
        pc.unlist(!all)?;
    }
    progress(100);
    Ok(dir)
}
