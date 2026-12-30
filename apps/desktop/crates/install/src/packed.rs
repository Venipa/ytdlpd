//! The program inside its setup: a resource of the exe holding every file of the stage.
//!
//! Magic, SHA-256, then what the hash covers: the version, the file table (relative path, size) and
//! the content of all files back to back. The content is stored in LZMS blocks (Windows' own
//! Compression API), each with its packed length before it.

use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::ptr::{null, null_mut};

use sha2::{Digest as _, Sha256};
use windows_sys::Win32::Storage::Compression::{
    COMPRESS_ALGORITHM_LZMS, COMPRESS_INFORMATION_CLASS_BLOCK_SIZE, CloseCompressor,
    CloseDecompressor, Compress, CreateCompressor, CreateDecompressor, Decompress,
    SetCompressorInformation,
};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::LibraryLoader::{
    BeginUpdateResourceW, EndUpdateResourceW, FindResourceW, GetModuleHandleW, LoadResource,
    LockResource, SizeofResource, UpdateResourceW,
};

use crate::{Fault, guard, step, wide};

const TYPE: &str = "YTDLPDPACK";
const NAME: &str = "PROGRAM";
const MAGIC: &[u8; 8] = b"YTDLPAK1";
/// Small enough that a progress bar has steps.
const BLOCK: usize = 32 << 20;
const LARGEST: u64 = 1 << 30;

/// A payload read from its bytes.
pub struct Packed<'a> {
    version: &'a str,
    files: Vec<(&'a str, u64)>,
    hash: &'a [u8],
    /// Version and file table, which the hash covers with the content.
    table: &'a [u8],
    blocks: &'a [u8],
    size: u64,
}

fn take<'a>(from: &mut &'a [u8], n: usize) -> Result<&'a [u8], Fault> {
    let (head, rest) = from.split_at_checked(n).ok_or(Fault::Damaged)?;
    *from = rest;
    Ok(head)
}

fn number(from: &mut &[u8], bytes: usize) -> Result<u64, Fault> {
    let mut all = [0; 8];
    all[..bytes].copy_from_slice(take(from, bytes)?);
    Ok(u64::from_le_bytes(all))
}

fn text<'a>(from: &mut &'a [u8], length: usize) -> Result<&'a str, Fault> {
    std::str::from_utf8(take(from, length)?).map_err(|_| Fault::Damaged)
}

/// One name in a folder, which can lead nowhere else: no separator, no drive, no stream, no dots.
pub(crate) fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && !name.contains(|c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c))
}

/// A relative path of plain names, with `/`, that is none of the setup's own.
fn safe(path: &str) -> bool {
    path.split('/').all(plain_name) && !path.to_ascii_lowercase().starts_with(".ytdlpd")
}

/// Digits, letters, dots, a hyphen or a plus, and a digit first.
fn is_version(version: &str) -> bool {
    version.starts_with(|c: char| c.is_ascii_digit())
        && version.len() <= 64
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
}

impl<'a> Packed<'a> {
    /// Checks the header, every path and the framing of `data`; the content is checked by
    /// [`Packed::unpack`].
    pub fn read(data: &'a [u8]) -> Result<Self, Fault> {
        let mut rest = data;
        if take(&mut rest, 8)? != MAGIC {
            return Err(Fault::Damaged);
        }
        let hash = take(&mut rest, 32)?;
        let table = rest;
        let length = number(&mut rest, 1)? as usize;
        let version = text(&mut rest, length)?;
        let mut files = vec![];
        let mut size = 0u64;
        for _ in 0..number(&mut rest, 4)? {
            let length = number(&mut rest, 2)? as usize;
            let path = text(&mut rest, length)?;
            let bytes = number(&mut rest, 8)?;
            size = size.saturating_add(bytes);
            if !safe(path) || size > LARGEST {
                return Err(Fault::Damaged);
            }
            files.push((path, bytes));
        }
        let table = &table[..table.len() - rest.len()];
        let blocks = rest;
        for _ in 0..size.div_ceil(BLOCK as u64) {
            let length = number(&mut rest, 4)? as usize;
            take(&mut rest, length)?;
        }
        if !rest.is_empty() || !is_version(version) {
            return Err(Fault::Damaged);
        }
        Ok(Packed {
            version,
            files,
            hash,
            table,
            blocks,
            size,
        })
    }

    /// The version of the program.
    pub fn version(&self) -> &str {
        self.version
    }

    /// Bytes of the program once it is unpacked.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The names the payload puts into the install folder, the program last.
    pub fn top(&self) -> Vec<String> {
        let mut top: Vec<String> = self
            .files
            .iter()
            .map(|(path, _)| path.split('/').next().unwrap_or(path).to_owned())
            .collect();
        top.sort_by_key(|name| (name.eq_ignore_ascii_case(crate::system::EXE), name.clone()));
        top.dedup();
        top
    }

    /// Writes the files for which `keep` says yes under `to`, which is not there yet, waits until
    /// the disk has them and checks the hash. `progress` hears the bytes done and all of them.
    /// Whatever goes wrong, `to` is gone again.
    pub fn unpack(
        &self,
        to: &Path,
        keep: &dyn Fn(&str) -> bool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), Fault> {
        guard(to);
        if to
            .parent()
            .and_then(free)
            .is_some_and(|free| free < self.size + (4 << 20))
        {
            return Err(Fault::Room);
        }
        step()?;
        fs::create_dir(to)?;
        let done = self.write(to, keep, progress);
        if done.is_err() {
            let _ = fs::remove_dir_all(to);
        }
        done
    }

    fn write(
        &self,
        to: &Path,
        keep: &dyn Fn(&str) -> bool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), Fault> {
        let mut hash = Sha256::new();
        hash.update(self.table);
        let unpacker = Decompressor::new()?;
        let mut blocks = self.blocks;
        let mut block = vec![0; BLOCK.min(self.size as usize)];
        // what of the block is not written yet
        let (mut at, mut end, mut done) = (0, 0, 0u64);
        for &(path, size) in &self.files {
            let mut file = None;
            if keep(path) {
                let path = to.join(path);
                step()?;
                if let Some(folder) = path.parent() {
                    fs::create_dir_all(folder)?;
                }
                file = Some(fs::File::create_new(path)?);
            }
            let mut left = size;
            while left > 0 {
                if at == end {
                    let length = number(&mut blocks, 4)? as usize;
                    end = (self.size - done).min(BLOCK as u64) as usize;
                    unpacker.block(take(&mut blocks, length)?, &mut block[..end])?;
                    hash.update(&block[..end]);
                    at = 0;
                }
                let n = left.min((end - at) as u64) as usize;
                if let Some(file) = &mut file {
                    file.write_all(&block[at..at + n])?;
                }
                (at, left, done) = (at + n, left - n as u64, done + n as u64);
                progress(done, self.size);
            }
            if let Some(file) = file {
                file.sync_all()?;
            }
        }
        match hash.finalize()[..] == *self.hash {
            true => Ok(()),
            false => Err(Fault::Damaged),
        }
    }
}

impl Packed<'static> {
    /// The payload of the running setup.
    pub fn mine() -> Result<Self, Fault> {
        // SAFETY: the names end with NUL; the resource of the running module is never unloaded.
        unsafe {
            let module = GetModuleHandleW(null());
            let found = FindResourceW(module, wide(NAME).as_ptr(), wide(TYPE).as_ptr());
            if found.is_null() {
                return Err(Fault::Damaged);
            }
            let size = SizeofResource(module, found) as usize;
            let data = LockResource(LoadResource(module, found)).cast::<u8>();
            if data.is_null() {
                return Err(Fault::Damaged);
            }
            Packed::read(std::slice::from_raw_parts(data, size))
        }
    }
}

/// Every file below `folder`, as paths with `/` from `stage`.
fn walk(folder: &Path, under: &str, out: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            return Err(io::Error::other("a name that is not text"));
        };
        let path = format!("{under}{name}");
        let kind = entry.file_type()?;
        if kind.is_dir() {
            walk(&entry.path(), &format!("{path}/"), out)?;
        } else if kind.is_file() && safe(&path) {
            out.push(path);
        } else {
            return Err(io::Error::other(format!("{path} cannot go into a setup")));
        }
    }
    Ok(())
}

/// The payload of every file below `stage`.
pub fn bundle(stage: &Path, version: &str) -> io::Result<Vec<u8>> {
    let mut paths = vec![];
    walk(stage, "", &mut paths)?;
    // files of one kind side by side compress better
    paths.sort_by_cached_key(|p| (p.rsplit('.').next().map(str::to_owned), p.clone()));
    let mut table = vec![version.len() as u8];
    table.extend(version.as_bytes());
    table.extend((paths.len() as u32).to_le_bytes());
    let mut content = vec![];
    for path in &paths {
        let bytes = fs::read(stage.join(path))?;
        table.extend((path.len() as u16).to_le_bytes());
        table.extend(path.as_bytes());
        table.extend((bytes.len() as u64).to_le_bytes());
        content.extend(bytes);
    }
    if content.is_empty() || content.len() as u64 > LARGEST || !is_version(version) {
        return Err(io::Error::other(
            "an empty or too large stage, or a version that is none",
        ));
    }
    let parts: Vec<&[u8]> = content.chunks(BLOCK).collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    let mut data = MAGIC.to_vec();
    let mut hash = Sha256::new();
    hash.update(&table);
    hash.update(&content);
    data.extend(hash.finalize());
    data.extend(table);
    for group in parts.chunks(threads) {
        std::thread::scope(|s| -> io::Result<()> {
            // every thread is running before the first is waited for
            let mut running = Vec::with_capacity(group.len());
            running.extend(group.iter().map(|part| s.spawn(|| compress(part))));
            for thread in running {
                let block = thread.join().expect("the packing thread ends")?;
                data.extend((block.len() as u32).to_le_bytes());
                data.extend(block);
            }
            Ok(())
        })?;
    }
    Ok(data)
}

/// For the packaging: `stub` with the files of `stage` inside, as `setup`.
pub fn pack(stub: &Path, stage: &Path, version: &str, setup: &Path) -> io::Result<()> {
    let data = bundle(stage, version)?;
    let size = u32::try_from(data.len()).map_err(|_| io::Error::other("too large"))?;
    fs::copy(stub, setup)?;
    let file = wide(setup);
    // SAFETY: the names end with NUL, the data with its true length; a begun update is ended.
    let written = unsafe {
        let update = BeginUpdateResourceW(file.as_ptr(), 0);
        if update.is_null() {
            Err(io::Error::last_os_error())
        } else {
            let (kind, name) = (wide(TYPE), wide(NAME));
            let added = UpdateResourceW(
                update,
                kind.as_ptr(),
                name.as_ptr(),
                0,
                data.as_ptr().cast(),
                size,
            ) != 0;
            let error = io::Error::last_os_error();
            match EndUpdateResourceW(update, i32::from(!added)) {
                0 => Err(io::Error::last_os_error()),
                _ if !added => Err(error),
                _ => Ok(()),
            }
        }
    };
    if written.is_err() {
        let _ = fs::remove_file(setup);
    }
    written
}

/// Bytes free for this user in `folder`, if Windows says.
fn free(folder: &Path) -> Option<u64> {
    let mut free = 0;
    let folder = wide(folder);
    // SAFETY: the path ends with NUL; only the first number is asked for.
    let said = unsafe { GetDiskFreeSpaceExW(folder.as_ptr(), &mut free, null_mut(), null_mut()) };
    (said != 0).then_some(free)
}

struct Decompressor(*mut core::ffi::c_void);

impl Decompressor {
    fn new() -> io::Result<Self> {
        let mut handle = null_mut();
        // SAFETY: the handle is closed once, on drop.
        if unsafe { CreateDecompressor(COMPRESS_ALGORITHM_LZMS, null(), &mut handle) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    fn block(&self, from: &[u8], to: &mut [u8]) -> Result<(), Fault> {
        let mut got = 0;
        // SAFETY: both buffers with their true lengths.
        let said = unsafe {
            Decompress(
                self.0,
                from.as_ptr().cast(),
                from.len(),
                to.as_mut_ptr().cast(),
                to.len(),
                &mut got,
            )
        };
        (said != 0 && got == to.len())
            .then_some(())
            .ok_or(Fault::Damaged)
    }
}

impl Drop for Decompressor {
    fn drop(&mut self) {
        // SAFETY: made by `new`.
        unsafe { CloseDecompressor(self.0) };
    }
}

fn compress(part: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = vec![0; part.len() + part.len() / 8 + 4096];
    let block = BLOCK as u32;
    let (mut handle, mut got) = (null_mut(), 0);
    // SAFETY: every buffer with its true length, the handle closed once.
    unsafe {
        if CreateCompressor(COMPRESS_ALGORITHM_LZMS, null(), &mut handle) == 0 {
            return Err(io::Error::last_os_error());
        }
        let class = COMPRESS_INFORMATION_CLASS_BLOCK_SIZE;
        let done = SetCompressorInformation(handle, class, (&raw const block).cast(), 4) != 0
            && Compress(
                handle,
                part.as_ptr().cast(),
                part.len(),
                out.as_mut_ptr().cast(),
                out.len(),
                &mut got,
            ) != 0;
        let error = io::Error::last_os_error();
        CloseCompressor(handle);
        if !done {
            return Err(error);
        }
    }
    out.truncate(got);
    Ok(out)
}
