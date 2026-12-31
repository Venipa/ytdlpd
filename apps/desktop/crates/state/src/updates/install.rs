//! Putting a verified update in place (ported from maple `updates/install.rs`): which copy may
//! replace itself, and starting the update card (`apply.rs`) that does it once this process exits.
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[cfg(windows)]
use anyhow::Context as _;
use anyhow::Result;

/// How this copy was installed, which decides whether it may replace itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Install {
    /// Installed by our setup, or by Inno up to 1.1.x.
    #[cfg(windows)]
    Setup(PathBuf),
    /// An app bundle in a folder this user can write.
    #[cfg(target_os = "macos")]
    Bundle(PathBuf),
    /// An AppImage in a folder this user can write.
    #[cfg(all(unix, not(target_os = "macos")))]
    AppImage(PathBuf),
    /// A dev build, a portable copy or a package manager's: it only links to the release.
    Managed,
}

impl Install {
    /// Works out how this copy was installed, once per run.
    pub(super) fn current() -> &'static Self {
        static CURRENT: OnceLock<Install> = OnceLock::new();
        CURRENT.get_or_init(|| {
            let install = detect();
            log::info!(
                "updates: this copy {}",
                if install.updates_itself() {
                    "updates itself"
                } else {
                    "only links to releases"
                }
            );
            install
        })
    }

    pub(super) fn updates_itself(&self) -> bool {
        *self != Self::Managed
    }

    /// Starts the update card, which waits for this process to exit, puts the download in place
    /// and opens ytdlpd again when `relaunch`. The caller quits right after.
    pub(super) fn launch(&self, download: &Path, relaunch: bool, sha256: &str) -> Result<()> {
        let plan = |target: &Path| super::apply::Plan::new(download, target, relaunch, sha256);
        match self {
            #[cfg(windows)]
            Self::Setup(exe) => plan(exe.parent().context("the exe has no folder")?).start(exe),
            #[cfg(target_os = "macos")]
            Self::Bundle(bundle) => plan(bundle).start(&std::env::current_exe()?),
            #[cfg(all(unix, not(target_os = "macos")))]
            Self::AppImage(image) => plan(image).start(image),
            Self::Managed => {
                let _ = (plan, relaunch, sha256);
                anyhow::bail!("this copy of ytdlpd does not update itself")
            }
        }
    }
}

#[cfg(windows)]
fn detect() -> Install {
    match std::env::current_exe() {
        // the fixture server (YTDLPD_UPDATES_API) lets a dev build walk the real install path
        Ok(exe) => windows_install(exe, std::env::var_os(super::API_ENV).is_some(), installed),
        Err(_) => Install::Managed,
    }
}

/// Whether Windows lists an install in this folder: true for our setup's and for Inno's copies.
#[cfg(windows)]
fn installed(dir: &Path) -> bool {
    install::system::Pc::real().at(dir).is_some()
}

#[cfg(windows)]
fn windows_install(exe: PathBuf, fixtures: bool, registered: impl Fn(&Path) -> bool) -> Install {
    let installed = exe.parent().is_some_and(registered);
    match installed || fixtures {
        true => Install::Setup(exe),
        false => Install::Managed,
    }
}

/// A bundle counts when it is not on a disk image, translocated, in the Nix store or unwritable.
#[cfg(target_os = "macos")]
fn detect() -> Install {
    let bundle = std::env::current_exe()
        .and_then(|exe| exe.canonicalize())
        .ok()
        .and_then(|exe| Some(exe.parent()?.parent()?.parent()?.to_path_buf()))
        .filter(|b| b.extension().is_some_and(|e| e == "app"));
    let Some(bundle) = bundle else {
        return Install::Managed;
    };
    let foreign = bundle.starts_with("/Volumes")
        || bundle.starts_with("/nix/store")
        || bundle.to_string_lossy().contains("/AppTranslocation/");
    match !foreign && bundle.parent().is_some_and(writable) {
        true => Install::Bundle(bundle),
        false => Install::Managed,
    }
}

/// The AppImage runtime names the image it started from in `APPIMAGE`.
#[cfg(all(unix, not(target_os = "macos")))]
fn detect() -> Install {
    match std::env::var_os("APPIMAGE").map(PathBuf::from) {
        Some(image) if image.is_file() && image.parent().is_some_and(writable) => {
            Install::AppImage(image)
        }
        _ => Install::Managed,
    }
}

#[cfg(not(any(windows, unix)))]
fn detect() -> Install {
    Install::Managed
}

#[cfg(any(windows, unix))]
pub(super) fn writable(folder: &Path) -> bool {
    let probe = folder.join(format!(".ytdlpd-write-{}", std::process::id()));
    let ok = std::fs::File::create(&probe).is_ok();
    std::fs::remove_file(&probe).ok();
    ok
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn writable_tells_folders_apart() {
        let dir = tempfile::tempdir().unwrap();
        assert!(writable(dir.path()));
        assert!(!writable(&dir.path().join("missing")));
    }

    #[test]
    fn only_the_registered_folder_updates_itself() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("ytdlpd.exe");
        // neither a portable copy nor Inno's uninstaller says anything, the entry does
        std::fs::write(dir.path().join("portable.txt"), "").unwrap();
        std::fs::write(dir.path().join("unins000.exe"), "").unwrap();
        let managed = windows_install(exe.clone(), false, |_| false);
        assert_eq!(managed, Install::Managed);
        std::fs::remove_file(dir.path().join("unins000.exe")).unwrap();
        let listed = windows_install(exe.clone(), false, |folder| folder == dir.path());
        assert_eq!(listed, Install::Setup(exe));
    }
}
