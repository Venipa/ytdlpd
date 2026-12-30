//! Taking ytdlpd off the PC: what the setup put there, and nothing more. The entry in the list of
//! programs goes last, so that a removal that was cut off can be done again.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::setup::{Busy, closed};
use crate::system::{EXE, Pc};
use crate::{Fault, guard, place, plain};

/// What every payload has, for an entry that does not list its own.
const ALWAYS: [&str; 4] = ["LICENSE", "THIRD-PARTY.md", "python", EXE];

/// Removes the install in `dir`. `data`: the user's config, data and cache folders when the user
/// asked for them to go; none go for an install for everyone, they are other people's. A data
/// folder that holds a folder of `keep` (the downloads) or the install folder stays whole.
/// Returns the data folders that stayed.
///
/// The running program must not be one in `dir`: `--uninstall` runs from a copy.
pub fn remove(
    pc: &Pc,
    dir: &Path,
    data: &[PathBuf],
    keep: &[PathBuf],
) -> Result<Vec<PathBuf>, Fault> {
    let installed = pc
        .at(dir)
        .ok_or(Fault::Folder("ytdlpd is not installed in this folder"))?;
    // as the entry writes it: the link scheme is compared as text
    let dir = installed.dir.as_path();
    let _busy = Busy::claim(pc)?;
    let all = installed.all;
    if !pc.may_register(all) {
        return Err(Fault::NotAllowed);
    }
    guard(dir);
    let mut files = match installed.files.is_empty() {
        true => ALWAYS.map(String::from).to_vec(),
        false => installed.files,
    };
    closed(dir, &files)?;
    place::recover(dir)?;

    let mut left = vec![];
    if !all {
        let keep: Vec<PathBuf> = keep
            .iter()
            .map(PathBuf::as_path)
            .chain([dir])
            .map(real)
            .collect();
        for folder in data {
            let holds = keep.iter().any(|k| k.starts_with(real(folder)));
            if place::is_link(folder) || holds || place::clear(folder).is_err() {
                left.push(folder.clone());
            }
        }
    }

    // the program last: as long as it is there, so is what to start
    files.sort_by_key(|name| name.eq_ignore_ascii_case(EXE));
    for name in &files {
        place::clear(&dir.join(name))?;
    }
    pc.unregister(all, dir)?;
    pc.unlist(all)?;
    // only when empty; what else is in it is not ours
    let _ = fs::remove_dir(dir);
    Ok(left)
}

/// The path as the disk has it, without links, in lower case; the part that is not there as named.
fn real(path: &Path) -> PathBuf {
    match fs::canonicalize(path) {
        Ok(found) => plain(&found),
        Err(e) if e.kind() == io::ErrorKind::NotFound => match (path.parent(), path.file_name()) {
            (Some(up), Some(name)) => real(up).join(name.to_string_lossy().to_lowercase()),
            _ => plain(path),
        },
        Err(_) => plain(path),
    }
}
