//! Putting the payload's entries in place of the old ones, whole or not at all.
//!
//! The new ones are unpacked into `.ytdlpd-new`; then, entry by entry, the live one moves into
//! `.ytdlpd-old` and the new one takes its name. `.ytdlpd-old\plan` lists the entries for as long
//! as that lasts: while it is there, the run is not done and is undone, here or by the next setup.
//! Nothing is deleted before the plan is gone, so every entry can go back.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::packed::{Packed, plain_name};
use crate::{Fault, guard, step};

const NEW: &str = ".ytdlpd-new";
const OLD: &str = ".ytdlpd-old";
const PLAN: &str = "plan";

/// Puts the payload into `dir`. `before`: the entries the version there brought; one that the
/// payload has no more goes too.
pub(crate) fn put(
    dir: &Path,
    packed: &Packed,
    before: &[String],
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), Fault> {
    guard(dir);
    recover(dir)?;
    let (new, old) = (dir.join(NEW), dir.join(OLD));
    packed.unpack(&new, &|_| true, progress)?;
    let coming = packed.top();
    let gone = before
        .iter()
        .filter(|name| plain_name(name) && !coming.iter().any(|c| c.eq_ignore_ascii_case(name)));
    let names: Vec<&String> = gone.chain(&coming).collect();
    let swapped = swap(dir, &names);
    if let Err(error) = swapped {
        // what cannot go back now is put back by the next setup
        let _ = recover(dir);
        return Err(error.into());
    }
    // the plan is gone: the new version is in, the rest is clearing away
    let _ = clear(&old);
    let _ = clear(&new);
    Ok(())
}

fn swap(dir: &Path, names: &[&String]) -> io::Result<()> {
    let (new, old) = (dir.join(NEW), dir.join(OLD));
    step()?;
    fs::create_dir(&old)?;
    let plan: String = names
        .iter()
        .map(|name| {
            let there = u8::from(fs::symlink_metadata(dir.join(name)).is_ok());
            format!("{there} {name}\n")
        })
        .collect();
    // under another name first: a plan is whole or not there
    let half = old.join("plan.half");
    step()?;
    let mut file = fs::File::create_new(&half)?;
    io::Write::write_all(&mut file, plan.as_bytes())?;
    file.sync_all()?;
    drop(file);
    rename(&half, &old.join(PLAN))?;
    for name in names {
        let live = dir.join(name);
        if fs::symlink_metadata(&live).is_ok() {
            rename(&live, &old.join(name))?;
        }
        if fs::symlink_metadata(new.join(name)).is_ok() {
            rename(&new.join(name), &live)?;
        }
    }
    step()?;
    fs::remove_file(old.join(PLAN))
}

/// Finishes or undoes a run that was cut off.
pub(crate) fn recover(dir: &Path) -> io::Result<()> {
    guard(dir);
    let (new, old) = (dir.join(NEW), dir.join(OLD));
    // a link under one of our names is not ours: nothing goes into it and nothing in it is read
    if is_link(&new) {
        clear(&new)?;
    }
    let plan = match is_link(&old) {
        true => Err(io::ErrorKind::NotFound.into()),
        false => fs::read_to_string(old.join(PLAN)),
    };
    match plan {
        Ok(plan) => {
            for line in plan.lines().rev() {
                let Some((there, name)) = line.split_once(' ') else {
                    continue;
                };
                if !plain_name(name) {
                    continue;
                }
                let (live, spare, coming) = (dir.join(name), old.join(name), new.join(name));
                let exists = |p: &Path| fs::symlink_metadata(p).is_ok();
                // ours to move out of the way: the one that took the name
                let back = match there {
                    "1" => exists(&spare),
                    _ => !exists(&coming),
                };
                if back && exists(&live) {
                    step()?;
                    fs::create_dir_all(&new)?;
                    rename(&live, &coming)?;
                }
                if back && there == "1" {
                    rename(&spare, &live)?;
                }
            }
            step()?;
            fs::remove_file(old.join(PLAN))?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    clear(&old)?;
    clear(&new)
}

pub(crate) fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// Deletes a file or a folder with all in it. A link or a junction goes alone, never what it
/// leads to. Fine if nothing is there.
pub(crate) fn clear(path: &Path) -> io::Result<()> {
    guard(path);
    let kind = match fs::symlink_metadata(path) {
        Ok(found) => found.file_type(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    step()?;
    if kind.is_symlink() {
        fs::remove_dir(path).or_else(|_| fs::remove_file(path))
    } else if kind.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// A rename, tried again for a while: a virus scanner holds what was just written.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    step()?;
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        match fs::rename(from, to) {
            // ERROR_ACCESS_DENIED and ERROR_SHARING_VIOLATION
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) && Instant::now() < end => {
                std::thread::sleep(Duration::from_millis(100));
            }
            done => return done,
        }
    }
}
