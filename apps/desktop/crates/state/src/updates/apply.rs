//! The update card's work: waits for the app to exit, checks the download again and puts it in
//! place. Windows runs the setup from a copy of the exe outside the install folder and reports its
//! progress; macOS and Linux copy the new app beside the old one and swap them.
#[cfg(windows)]
use std::ffi::OsStr;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_CANCELLED, GetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
#[cfg(windows)]
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
};
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// The flag (followed by a JSON [`Plan`]) that starts the update card instead of the app.
pub const FLAG: &str = "--apply-update";
/// Where the copy runs from, beside the downloads.
#[cfg(windows)]
pub(super) const RUN_DIR: &str = "run";
#[cfg(windows)]
const EXE: &str = "ytdlpd.exe";
/// How long the app may take to exit.
const EXIT_WAIT: Duration = Duration::from_secs(60);
const TICK: Duration = Duration::from_millis(100);

/// What the card installs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    /// The verified download: the setup, the dmg or the new AppImage.
    pub installer: PathBuf,
    /// What gets replaced: the install folder (Windows), the app bundle (macOS) or the AppImage.
    pub target: PathBuf,
    /// The app to wait for.
    pub pid: u32,
    /// The version that was running.
    pub from: String,
    /// The version the download brings.
    pub to: String,
    /// The sha256 the download was verified with; the card hashes it again right before using it.
    pub sha256: String,
    /// Opens the app again afterwards.
    pub relaunch: bool,
}

/// Why the update did not go in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The Windows permission prompt was declined.
    Declined,
    /// The app did not exit.
    StillRunning,
    /// The installer did not start.
    Start,
    /// The installer is not the file that was verified.
    Changed,
    /// The installer ended with this code.
    Exit(u32),
    /// The new copy could not be put in place; the old one is where it was.
    Copy,
    /// It could not, and the old one could not be moved back either: it is at this path.
    Moved(PathBuf),
}

/// Where the old app bundle waits while the new one moves in. Still named `.app`, so it can be
/// opened when it cannot be moved back.
#[cfg(any(unix, test))]
fn aside(target: &Path) -> PathBuf {
    target.with_extension("before-update.app")
}

#[cfg(any(unix, test))]
type Rename<'a> = &'a dyn Fn(&Path, &Path) -> std::io::Result<()>;

#[cfg(unix)]
fn on_disk(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

/// Puts `new` in place of `target`. A file goes over it in one rename; a folder cannot, so the old
/// one steps aside first, comes back when the new one does not move in and is removed last.
#[cfg(any(unix, test))]
fn swap(new: &Path, target: &Path, rename: Rename<'_>) -> std::io::Result<()> {
    if !new.is_dir() {
        return rename(new, target);
    }
    let old = aside(target);
    // false after a way back failed: the old one already stands aside
    let there = target.exists();
    if there {
        rename(target, &old)?;
    }
    if let Err(error) = rename(new, target) {
        if there && let Err(back) = rename(&old, target) {
            log::warn!("updates: cannot move the old version back: {back}");
        }
        return Err(error);
    }
    std::fs::remove_dir_all(&old).ok();
    Ok(())
}

#[cfg(any(unix, test))]
fn remove(path: &Path) {
    std::fs::remove_file(path)
        .or_else(|_| std::fs::remove_dir_all(path))
        .ok();
}

/// Clears what a cut-off run left beside `target`, lets `fetch` put the new copy there under
/// `staged` and swaps it in.
#[cfg(any(unix, test))]
fn replace(
    target: &Path,
    staged: &str,
    fetch: impl FnOnce(&Path) -> Result<()>,
    rename: Rename<'_>,
) -> Result<(), Failure> {
    let staged = target.with_file_name(staged);
    remove(&staged);
    // without a target, what stands aside is the only copy
    if target.exists() {
        remove(&aside(target));
    }
    let done = fetch(&staged).and_then(|()| {
        swap(&staged, target, rename).context("cannot move the new version into place")
    });
    done.map_err(|error| {
        log::warn!("updates: {error:#}");
        remove(&staged);
        match !target.exists() && aside(target).exists() {
            true => Failure::Moved(aside(target)),
            false => Failure::Copy,
        }
    })
}

impl Plan {
    /// What the card is to do with the verified `download`, for this process to hand over.
    pub(super) fn new(download: &Path, target: &Path, relaunch: bool, sha256: &str) -> Self {
        Self {
            installer: download.to_path_buf(),
            target: target.to_path_buf(),
            pid: std::process::id(),
            from: super::current_version().into(),
            // the asset is named `ytdlpd-<version>-<os>-<arch>…`
            to: download
                .file_name()
                .and_then(|n| {
                    let name = n.to_str()?.strip_prefix("ytdlpd-")?;
                    name.split_once(&format!("-{}-", std::env::consts::OS))
                })
                .map_or_else(String::new, |(version, _)| version.into()),
            sha256: sha256.into(),
            relaunch,
        }
    }

    /// The app to open: the old one where it was left, when a failed update could not move it back.
    #[cfg(any(unix, test))]
    fn runnable(&self) -> PathBuf {
        let old = aside(&self.target);
        match !self.target.exists() && old.exists() {
            true => old,
            false => self.target.clone(),
        }
    }

    /// The plan on this process's command line, when it was started as the update card. Only the
    /// first argument counts: a `ytdlpd://` link comes later and must not name a file to run.
    pub fn from_args(args: impl Iterator<Item = String>) -> Option<Self> {
        let mut args = args.skip(1);
        args.next().filter(|a| a == FLAG)?;
        serde_json::from_str(&args.next()?).ok()
    }

    /// Setup's log of the last try.
    pub fn log(&self) -> PathBuf {
        self.folder().join("setup.log")
    }

    fn folder(&self) -> &Path {
        self.installer.parent().unwrap_or(&self.target)
    }

    /// Opens the download for reading (on Windows so that nothing can write to it) and checks it
    /// still has the checksum the app verified. Keep the handle open until it has been used.
    fn locked(&self) -> Result<std::fs::File, Failure> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_SHARE_READ: u32 = 1;
            options.share_mode(FILE_SHARE_READ);
        }
        let mut file = options
            .open(&self.installer)
            .map_err(|_| Failure::Changed)?;
        match super::hex_of(&mut file) {
            Ok(got) if got == self.sha256 => Ok(file),
            _ => Err(Failure::Changed),
        }
    }

    /// Waits for the app and installs, calling `percent` as Windows' setup reports progress.
    /// Blocking.
    pub fn run(&self, percent: impl FnMut(u8)) -> Result<(), Failure> {
        wait_exit(self.pid)?;
        // the download may have been swapped since the app checked it, and Windows runs it elevated
        let _held = self.locked().inspect_err(|_| {
            log::warn!("updates: the download is not the verified file; not installing it");
        })?;
        self.install(percent)
    }
}

#[cfg(windows)]
impl Plan {
    /// Copies the running exe and the DLLs it loads beside the download and starts the card there,
    /// so nothing in the install folder is in use while Setup replaces it.
    pub(super) fn start(&self, exe: &Path) -> Result<()> {
        let run = self.folder().join(RUN_DIR);
        std::fs::create_dir_all(&run).context("cannot make the update folder")?;
        for entry in std::fs::read_dir(&self.target).context("cannot list the install folder")? {
            let path = entry.context("cannot list the install folder")?.path();
            if let (Some(name), Some("dll")) =
                (path.file_name(), path.extension().and_then(OsStr::to_str))
            {
                std::fs::copy(&path, run.join(name)).context("cannot copy a library")?;
            }
        }
        std::fs::copy(exe, run.join(EXE)).context("cannot copy the app")?;
        std::process::Command::new(run.join(EXE))
            .arg(FLAG)
            .arg(serde_json::to_string(self)?)
            .spawn()
            .context("cannot start the update window")?;
        Ok(())
    }

    fn progress(&self) -> PathBuf {
        self.folder().join("setup.progress")
    }

    /// Opens the installed app.
    pub fn open_app(&self) -> Result<()> {
        std::process::Command::new(self.target.join(EXE))
            .spawn()
            .context("cannot open ytdlpd")?;
        Ok(())
    }

    /// A folder this user cannot write (an all-users install in Program Files) needs `/ALLUSERS`
    /// and admin rights; otherwise Setup keeps the mode of the earlier install.
    fn setup_args(&self, writable: bool) -> String {
        format!(
            "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART {}/DIR=\"{}\" /LOG=\"{}\" /PROGRESS=\"{}\"",
            if writable { "" } else { "/ALLUSERS " },
            self.target.display(),
            self.log().display(),
            self.progress().display(),
        )
    }

    fn install(&self, mut percent: impl FnMut(u8)) -> Result<(), Failure> {
        std::fs::remove_file(self.progress()).ok();
        std::fs::remove_file(self.log()).ok();
        let writable = super::install::writable(&self.target);
        let verb = wide(if writable { "open" } else { "runas" });
        let file = wide(&self.installer);
        let args = wide(self.setup_args(writable));
        // SAFETY: the struct is plain data; every pointer outlives the call.
        let process = unsafe {
            let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
            info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
            info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
            info.lpVerb = verb.as_ptr();
            info.lpFile = file.as_ptr();
            info.lpParameters = args.as_ptr();
            info.nShow = SW_SHOWNORMAL;
            if ShellExecuteExW(&mut info) == 0 {
                let error = GetLastError();
                log::warn!("updates: cannot start the installer: error {error}");
                return Err(match error {
                    ERROR_CANCELLED => Failure::Declined,
                    _ => Failure::Start,
                });
            }
            info.hProcess
        };
        if process.is_null() {
            return Err(Failure::Start);
        }
        let mut code = u32::MAX;
        // SAFETY: `process` is the handle ShellExecuteExW gave us, closed once.
        unsafe {
            while WaitForSingleObject(process, TICK.as_millis() as u32) == WAIT_TIMEOUT {
                let text = std::fs::read_to_string(self.progress()).unwrap_or_default();
                if let Some(p) = last_percent(&text) {
                    percent(p);
                }
            }
            GetExitCodeProcess(process, &mut code);
            CloseHandle(process);
        }
        match code {
            0 => Ok(()),
            code => Err(Failure::Exit(code)),
        }
    }
}

#[cfg(unix)]
impl Plan {
    /// Starts the card: this exe on macOS, the AppImage file itself on Linux, whose mount of the
    /// old process goes away when that exits.
    pub(super) fn start(&self, exe: &Path) -> Result<()> {
        fresh(exe)
            .arg(FLAG)
            .arg(serde_json::to_string(self)?)
            .spawn()
            .context("cannot start the update window")?;
        Ok(())
    }

    /// Opens the installed app.
    pub fn open_app(&self) -> Result<()> {
        #[cfg(target_os = "macos")]
        let mut command = {
            // without -n the system only brings the card's own process to the front
            let mut open = fresh(Path::new("/usr/bin/open"));
            open.arg("-n").arg(self.runnable());
            open
        };
        #[cfg(not(target_os = "macos"))]
        let mut command = fresh(&self.runnable());
        command.spawn().context("cannot open ytdlpd")?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    fn install(&self, _: impl FnMut(u8)) -> Result<(), Failure> {
        let fetch = |staged: &Path| unpack_bundle(&self.installer, staged);
        replace(&self.target, ".ytdlpd.app.update", fetch, &on_disk)
    }

    #[cfg(not(target_os = "macos"))]
    fn install(&self, _: impl FnMut(u8)) -> Result<(), Failure> {
        let fetch = |staged: &Path| stage_image(&self.installer, staged);
        replace(&self.target, ".ytdlpd-update.AppImage", fetch, &on_disk)
    }
}

/// A command without what the AppImage runtime told this process about itself.
#[cfg(unix)]
fn fresh(program: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    for name in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        command.env_remove(name);
    }
    command
}

/// Copies `ytdlpd.app` off the dmg into `staged`, then ejects.
#[cfg(target_os = "macos")]
fn unpack_bundle(image: &Path, staged: &Path) -> Result<()> {
    let mount = tempfile::tempdir().context("cannot make a mount point")?;
    command(
        std::process::Command::new("/usr/bin/hdiutil")
            .args([
                "attach",
                "-nobrowse",
                "-readonly",
                "-noautoopen",
                "-mountpoint",
            ])
            .arg(mount.path())
            .arg(image),
    )
    .context("cannot open the disk image")?;
    let copied = command(
        std::process::Command::new("/usr/bin/ditto")
            .arg(mount.path().join("ytdlpd.app"))
            .arg(staged),
    )
    .context("cannot copy the new version off the disk image");
    if let Err(error) = command(
        std::process::Command::new("/usr/bin/hdiutil")
            .args(["detach", "-quiet"])
            .arg(mount.path()),
    ) {
        log::warn!("updates: cannot eject the disk image: {error:#}");
    }
    copied
}

#[cfg(target_os = "macos")]
fn command(command: &mut std::process::Command) -> Result<()> {
    let output = command.output().context("cannot start the command")?;
    anyhow::ensure!(
        output.status.success(),
        "{} exited with {}: {}",
        command.get_program().to_string_lossy(),
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

/// An executable copy beside the old image, so the rename stays on one filesystem.
#[cfg(all(unix, not(target_os = "macos")))]
fn stage_image(download: &Path, staged: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::copy(download, staged).context("cannot copy the new AppImage beside the old")?;
    std::fs::set_permissions(staged, std::fs::Permissions::from_mode(0o755))
        .context("cannot make the new AppImage executable")
}

/// The newest whole line; Setup may be halfway through writing the next.
pub fn last_percent(text: &str) -> Option<u8> {
    let whole = &text[..text.rfind('\n')?];
    let last: u8 = whole.lines().last()?.trim().parse().ok()?;
    Some(last.min(100))
}

#[cfg(windows)]
fn wait_exit(pid: u32) -> Result<(), Failure> {
    // SAFETY: a null handle (already gone) is checked; the handle is closed once.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return Ok(());
        }
        let ended = WaitForSingleObject(process, EXIT_WAIT.as_millis() as u32) == WAIT_OBJECT_0;
        CloseHandle(process);
        ended.then_some(()).ok_or(Failure::StillRunning)
    }
}

#[cfg(unix)]
fn wait_exit(pid: u32) -> Result<(), Failure> {
    let started = std::time::Instant::now();
    // SAFETY: signal 0 sends nothing, it only asks whether the process is there.
    while unsafe { libc::kill(pid as libc::pid_t, 0) } == 0 {
        if started.elapsed() >= EXIT_WAIT {
            return Err(Failure::StillRunning);
        }
        std::thread::sleep(TICK);
    }
    Ok(())
}

#[cfg(windows)]
fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain(Some(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Plan {
        Plan {
            installer: r"C:\c\updates\s.exe".into(),
            target: r"C:\Program Files\ytdlpd".into(),
            pid: 1,
            from: "1.0.5".into(),
            to: "1.0.6".into(),
            sha256: "0".repeat(64),
            relaunch: true,
        }
    }

    #[cfg(windows)]
    #[test]
    fn asks_for_all_users_only_where_it_cannot_write() {
        let rest = r#"/DIR="C:\Program Files\ytdlpd" /LOG="C:\c\updates\setup.log" /PROGRESS="C:\c\updates\setup.progress""#;
        let base = "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART";
        assert_eq!(plan().setup_args(true), format!("{base} {rest}"));
        assert_eq!(plan().setup_args(false), format!("{base} /ALLUSERS {rest}"));
    }

    #[test]
    fn an_installer_other_than_the_verified_one_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let installer = dir.path().join("s.exe");
        std::fs::write(&installer, b"setup").unwrap();
        let mut p = Plan {
            installer: installer.clone(),
            sha256: "0".repeat(64),
            ..plan()
        };
        assert_eq!(p.locked().err(), Some(Failure::Changed));
        p.sha256 = super::super::testkit::sha256_hex(b"setup");
        let held = p.locked().expect("matches");
        // nobody can write to it while the card holds it
        #[cfg(windows)]
        assert!(std::fs::write(&installer, b"swapped").is_err());
        drop(held);
        std::fs::remove_file(&installer).unwrap();
        assert_eq!(p.locked().err(), Some(Failure::Changed));
    }

    #[test]
    fn plan_survives_the_command_line() {
        let json = serde_json::to_string(&plan()).unwrap();
        let args = ["ytdlpd".to_string(), FLAG.to_string(), json];
        assert_eq!(Plan::from_args(args.into_iter()), Some(plan()));
        assert_eq!(Plan::from_args(["ytdlpd".to_string()].into_iter()), None);
    }

    #[test]
    fn a_link_never_starts_the_card() {
        // what a `ytdlpd://` link with a quote in it makes of `"ytdlpd.exe" add "%1"`
        let json = serde_json::to_string(&plan()).unwrap();
        let args = ["ytdlpd", "add", "ytdlpd://add", FLAG, &json].map(String::from);
        assert_eq!(Plan::from_args(args.into_iter()), None);
    }

    fn put(app: &Path, version: &str) {
        std::fs::create_dir_all(app).unwrap();
        std::fs::write(app.join("v"), version).unwrap();
    }

    fn version(app: &Path) -> String {
        std::fs::read_to_string(app.join("v")).unwrap_or_default()
    }

    /// The entries of `dir`, sorted.
    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// Renames, except on the calls (counted from 1) listed in `bad`.
    fn failing(bad: &[u32]) -> impl Fn(&Path, &Path) -> std::io::Result<()> + '_ {
        let calls = std::cell::Cell::new(0);
        move |from, to| {
            calls.set(calls.get() + 1);
            match bad.contains(&calls.get()) {
                true => Err(std::io::Error::other("no")),
                false => std::fs::rename(from, to),
            }
        }
    }

    fn folder_update(app: &Path, bad: &[u32]) -> Result<(), Failure> {
        let fetch = |staged: &Path| {
            put(staged, "new");
            Ok(())
        };
        replace(app, ".staged", fetch, &failing(bad))
    }

    fn file_update(image: &Path, bad: &[u32]) -> Result<(), Failure> {
        let fetch = |staged: &Path| Ok(std::fs::write(staged, "new")?);
        replace(image, ".staged", fetch, &failing(bad))
    }

    #[test]
    fn the_new_copy_takes_the_place_and_nothing_stays_beside() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("y.app");
        put(&app, "old");
        assert_eq!(folder_update(&app, &[]), Ok(()));
        assert_eq!(version(&app), "new");
        assert_eq!(names(dir.path()), ["y.app"]);

        let image = dir.path().join("y.AppImage");
        std::fs::write(&image, "old").unwrap();
        assert_eq!(file_update(&image, &[]), Ok(()));
        assert_eq!(std::fs::read_to_string(&image).unwrap(), "new");
        assert_eq!(names(dir.path()), ["y.AppImage", "y.app"]);
    }

    #[test]
    fn a_failure_at_any_step_keeps_the_old_one() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("y.app");
        put(&app, "old");
        // moving the old one aside, then moving the new one in
        for bad in [1, 2] {
            assert_eq!(folder_update(&app, &[bad]), Err(Failure::Copy), "{bad}");
            assert_eq!(version(&app), "old");
            assert_eq!(names(dir.path()), ["y.app"]);
        }
        // the copy itself breaks off halfway
        let halfway = |staged: &Path| {
            put(staged, "half");
            anyhow::bail!("disk full")
        };
        let cut = replace(&app, ".staged", halfway, &failing(&[]));
        assert_eq!(cut, Err(Failure::Copy));
        assert_eq!(version(&app), "old");
        assert_eq!(names(dir.path()), ["y.app"]);

        let image = dir.path().join("y.AppImage");
        std::fs::write(&image, "old").unwrap();
        assert_eq!(file_update(&image, &[1]), Err(Failure::Copy));
        assert_eq!(std::fs::read_to_string(&image).unwrap(), "old");
        assert_eq!(names(dir.path()), ["y.AppImage", "y.app"]);
    }

    #[test]
    fn a_failed_way_back_says_where_the_old_one_is_and_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("y.app");
        put(&app, "old");
        let old = dir.path().join("y.before-update.app");
        // the new one does not move in, and the old one does not move back
        assert_eq!(
            folder_update(&app, &[2, 3]),
            Err(Failure::Moved(old.clone()))
        );
        assert_eq!(version(&old), "old");
        let p = Plan {
            target: app.clone(),
            ..plan()
        };
        assert_eq!(p.runnable(), old, "the card still opens the old version");
        // trying again must not take the only copy for a leftover
        assert_eq!(folder_update(&app, &[1]), Err(Failure::Moved(old.clone())));
        assert_eq!(version(&old), "old");
        assert_eq!(folder_update(&app, &[]), Ok(()));
        assert_eq!(version(&app), "new");
        assert_eq!(names(dir.path()), ["y.app"]);
        assert_eq!(p.runnable(), app);
    }

    #[test]
    fn leftovers_of_a_cut_off_run_are_cleared_first() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("y.app");
        put(&app, "old");
        put(&dir.path().join("y.before-update.app"), "older");
        put(&dir.path().join(".staged"), "half");
        let fetch = |staged: &Path| {
            anyhow::ensure!(!staged.exists(), "the leftover is still there");
            put(staged, "new");
            Ok(())
        };
        assert_eq!(replace(&app, ".staged", fetch, &failing(&[])), Ok(()));
        assert_eq!(names(dir.path()), ["y.app"]);
    }

    #[test]
    fn the_plan_names_the_version_of_the_download() {
        let os = std::env::consts::OS;
        let download = PathBuf::from(format!("c/ytdlpd-1.3.0-beta.1-{os}-x64.bin"));
        let p = Plan::new(&download, Path::new("t"), true, "ab");
        assert_eq!(p.to, "1.3.0-beta.1");
        assert_eq!(p.pid, std::process::id());
    }

    #[cfg(unix)]
    fn verified(download: PathBuf, target: &Path) -> Plan {
        let sha256 = super::super::testkit::sha256_hex(&std::fs::read(&download).unwrap());
        Plan {
            installer: download,
            target: target.to_path_buf(),
            // no process has it: nothing to wait for
            pid: i32::MAX as u32,
            sha256,
            ..plan()
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_app_off_the_disk_image_replaces_the_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        put(&source.join("ytdlpd.app"), "new");
        let image = dir.path().join("new.dmg");
        let made = std::process::Command::new("/usr/bin/hdiutil")
            .args(["create", "-quiet", "-fs", "HFS+", "-srcfolder"])
            .arg(&source)
            .arg(&image)
            .status()
            .unwrap();
        assert!(made.success());
        let apps = dir.path().join("apps");
        let app = apps.join("ytdlpd.app");
        put(&app, "old");
        assert_eq!(verified(image, &app).run(|_| {}), Ok(()));
        assert_eq!(version(&app), "new");
        assert_eq!(names(&apps), ["ytdlpd.app"]);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_download_replaces_the_app_image_and_may_run() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let download = dir.path().join("new.AppImage");
        std::fs::write(&download, "new").unwrap();
        let apps = dir.path().join("apps");
        std::fs::create_dir(&apps).unwrap();
        let image = apps.join("ytdlpd.AppImage");
        std::fs::write(&image, "old").unwrap();
        assert_eq!(verified(download, &image).run(|_| {}), Ok(()));
        assert_eq!(std::fs::read_to_string(&image).unwrap(), "new");
        let mode = std::fs::metadata(&image).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        assert_eq!(names(&apps), ["ytdlpd.AppImage"]);
    }

    #[test]
    fn progress_reads_whole_lines() {
        assert_eq!(last_percent(""), None);
        assert_eq!(last_percent("1"), None);
        assert_eq!(last_percent("61\n6"), Some(61));
        assert_eq!(last_percent("61\r\n62\r\n"), Some(62));
        assert_eq!(last_percent("x\n"), None);
    }
}
