//! `--install <setup file>` and `--uninstall [--quiet]`: the windows of the app's own Windows
//! setup and the work behind them. The setup itself is `crates/install`.
//!
//! `--install` runs from the folder the setup unpacked the program into and starts that setup
//! again, quietly. `--uninstall` starts a copy of the program outside the install folder, which
//! is what removes it (`--dir`).
use std::ffi::OsString;
use std::io::Write as _;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gpui::{Image, ImageFormat, SharedString};
use i18n::t;
use install::system::{EXE, Pc};
use install::{Fault, rights};
use views::setup::{
    INSTALL_SIZE, InstallSpec, InstallWindow, Installer, REMOVE_SIZE, RemoveWindow, Remover,
    Trouble,
};

/// The folders a removal runs from start with this. Only such a folder is ever deleted afterwards.
const COPY: &str = "ytdlpd-remove-";
/// The exit code when the setup window cannot be shown, which the setup says in a message box.
const NO_WINDOW: u8 = 100;

#[derive(Debug, PartialEq, Eq)]
enum Run {
    Install(PathBuf),
    Uninstall {
        quiet: bool,
        /// Set in the copy: the install folder to remove.
        dir: Option<PathBuf>,
        /// Where an elevated removal writes how it ended.
        result: Option<PathBuf>,
    },
}

/// What the command line asks of the setup, and the `--data-dir` before it. Only the first
/// argument counts: a `ytdlpd://` link comes later in the line and must never remove anything.
fn parse(args: impl IntoIterator<Item = OsString>) -> Option<(Option<PathBuf>, Run)> {
    let mut args = args.into_iter().skip(1);
    let mut first = args.next()?;
    let mut data_dir = None;
    if first == "--data-dir" {
        data_dir = args.next().map(PathBuf::from);
        first = args.next()?;
    }
    let run = match first.to_str()? {
        "--install" => Run::Install(args.next()?.into()),
        "--uninstall" => {
            let (mut quiet, mut dir, mut result) = (false, None, None);
            while let Some(arg) = args.next() {
                match arg.to_str() {
                    Some("--quiet") => quiet = true,
                    Some("--dir") => dir = args.next().map(PathBuf::from),
                    Some("--result") => result = args.next().map(PathBuf::from),
                    _ => {}
                }
            }
            Run::Uninstall { quiet, dir, result }
        }
        _ => return None,
    };
    Some((data_dir, run))
}

/// The setup's command line: Inno's, see `install::command`.
fn setup_line(everyone: bool, dir: &Path, desktop: bool, progress: &Path) -> String {
    format!(
        "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /{} /DIR=\"{}\" /PROGRESS=\"{}\"{}",
        if everyone { "ALLUSERS" } else { "CURRENTUSER" },
        dir.display(),
        progress.display(),
        if desktop { " /DESKTOPICON=1" } else { "" },
    )
}

/// The setup's exit code ([`Fault::code`]) as the install window says it.
fn install_trouble(code: i32) -> Result<(), Trouble> {
    Err(Trouble::Failed(match code {
        0 => return Ok(()),
        2 => return Err(Trouble::Open),
        4 => return Err(Trouble::Declined),
        1 => t!("setup-err-write"),
        3 => t!("setup-err-busy"),
        5 => t!("setup-err-damaged"),
        6 => t!("setup-err-room"),
        code => t!("setup-err-code", code = code.to_string()),
    }))
}

/// The same for a removal.
fn remove_trouble(code: i32) -> Result<(), Trouble> {
    match code {
        0 => Ok(()),
        2 => Err(Trouble::Open),
        4 => Err(Trouble::Declined),
        3 => Err(Trouble::Failed(t!("setup-err-busy"))),
        _ => Err(Trouble::Failed(t!("setup-remove-err"))),
    }
}

/// The data folders and the folders of the user's downloads, which stay whole. Settings that
/// cannot be read do not say where the downloads are, so then every data folder stays.
fn folders(paths: &storage::Paths) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let data = vec![
        paths.config.clone(),
        paths.data.clone(),
        paths.cache.clone(),
    ];
    let loaded = domain::Settings::load(&paths.settings_file(), &Default::default());
    if loaded.error.is_some() {
        return (data.clone(), data);
    }
    let settings = loaded.settings;
    let rules = settings
        .site_rules
        .iter()
        .filter_map(|r| r.output_dir.as_ref());
    let keep = std::iter::once(&settings.output_dir)
        .chain(rules)
        .filter(|dir| !dir.is_empty())
        // the app's working folder is <data>/tmp, so that is where a relative one leads
        .map(|dir| paths.data.join("tmp").join(dir))
        .collect();
    (data, keep)
}

/// Whether `exe` is a copy this module made, whose folder may be deleted.
fn is_copy(exe: &Path) -> bool {
    exe.parent()
        .and_then(|folder| folder.file_name()?.to_str())
        .is_some_and(|name| name.starts_with(COPY))
}

/// Runs the setup's part when the command line asks for it. `None` means start the app normally.
pub fn dispatch() -> Option<ExitCode> {
    let (data_dir, run) = parse(std::env::args_os())?;
    Some(ExitCode::from(match run {
        Run::Install(setup) => install_window(setup, data_dir),
        Run::Uninstall { quiet, dir, result } => uninstall(data_dir, quiet, dir, result),
    }))
}

fn icon() -> Arc<Image> {
    Arc::new(Image::from_bytes(
        ImageFormat::Png,
        crate::apply::ICON.to_vec(),
    ))
}

struct Setup {
    file: PathBuf,
    progress: PathBuf,
    done: Arc<AtomicBool>,
}

impl Installer for Setup {
    fn install(
        &self,
        everyone: bool,
        dir: &Path,
        desktop: bool,
        progress: &mut dyn FnMut(u8),
    ) -> Result<(), Trouble> {
        let line = setup_line(everyone, dir, desktop, &self.progress);
        let _ = std::fs::remove_file(&self.progress);
        let code = std::thread::scope(|scope| {
            let run = scope.spawn(|| -> Result<i32, Fault> {
                match everyone && !rights::elevated() {
                    // Windows asks the user; the window itself stays unelevated
                    true => rights::run_as_administrator(&self.file, &line),
                    false => {
                        let status = Command::new(&self.file).raw_arg(&line).status()?;
                        Ok(status.code().unwrap_or(-1))
                    }
                }
            });
            while !run.is_finished() {
                std::thread::sleep(Duration::from_millis(50));
                let text = std::fs::read_to_string(&self.progress).unwrap_or_default();
                if let Some(percent) = state::updates::apply::last_percent(&text) {
                    progress(percent);
                }
            }
            match run.join() {
                Ok(Ok(code)) => code,
                Ok(Err(fault)) => {
                    log::warn!("setup: cannot run the setup: {fault}");
                    fault.code()
                }
                Err(_) => -1,
            }
        });
        install_trouble(code)?;
        self.done.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn open(&self, dir: &Path) -> Result<bool, SharedString> {
        // an elevated process never starts the app: it would run with its rights
        if rights::elevated() {
            return Ok(false);
        }
        match Command::new(dir.join(EXE)).current_dir(dir).spawn() {
            Ok(_) => Ok(true),
            Err(error) => {
                log::warn!("setup: cannot open the installed app: {error}");
                Err(t!("setup-err-open-app"))
            }
        }
    }
}

/// Window 1A. 0 once ytdlpd is installed, else 1.
fn install_window(setup: PathBuf, data_dir: Option<PathBuf>) -> u8 {
    let pc = Pc::real();
    let done = Arc::new(AtomicBool::new(false));
    let progress = match std::env::current_exe() {
        Ok(exe) => exe.with_file_name("setup.progress"),
        Err(_) => return NO_WINDOW,
    };
    let spec = InstallSpec {
        version: env!("CARGO_PKG_VERSION").into(),
        there: pc.existing().map(|found| (found.all, found.dir)),
        folders: [pc.default_dir(false), pc.default_dir(true)],
        icon: icon(),
        hooks: Arc::new(Setup {
            file: setup,
            progress,
            done: done.clone(),
        }),
    };
    let shown = Arc::new(AtomicBool::new(false));
    let opened = shown.clone();
    gpui_platform::application()
        .with_assets(crate::assets::Assets)
        .run(move |cx| {
            let ok = crate::apply::show(INSTALL_SIZE, data_dir.as_deref(), cx, |window, cx| {
                InstallWindow::new(spec, window, cx)
            });
            opened.store(ok, Ordering::SeqCst);
        });
    match (shown.load(Ordering::SeqCst), done.load(Ordering::SeqCst)) {
        (false, _) => NO_WINDOW,
        (true, true) => 0,
        (true, false) => 1,
    }
}

struct Removal {
    /// The install folder.
    dir: PathBuf,
    everyone: bool,
    /// The copy that runs this.
    copy: PathBuf,
    done: Arc<AtomicBool>,
}

/// Takes the install in `dir` off in this process; `delete`: with the user's data.
fn remove(dir: &Path, delete: bool) -> Result<Vec<PathBuf>, Fault> {
    let (data, keep) = match delete {
        true => folders(&storage::Paths::resolve(None)),
        false => Default::default(),
    };
    install::remove::remove(&Pc::real(), dir, &data, &keep)
}

/// The arguments of the elevated, quiet removal.
fn quiet_line(result: Option<&Path>) -> String {
    match result {
        Some(file) => format!("--uninstall --quiet --result \"{}\"", file.display()),
        None => "--uninstall --quiet".into(),
    }
}

/// Waits for the elevated removal to say how it ended: the program in the install folder only
/// starts the copy that does the work.
fn answer(file: &Path, patience: Duration) -> i32 {
    let end = Instant::now() + patience;
    loop {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        if let Some(code) = text.strip_suffix('\n') {
            return code.parse().unwrap_or(1);
        }
        if Instant::now() >= end {
            return 1;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl Remover for Removal {
    fn remove(&self, delete: bool) -> Result<Vec<PathBuf>, Trouble> {
        let left = if self.everyone && !rights::elevated() {
            let result = self.copy.with_file_name("result");
            let _ = std::fs::remove_file(&result);
            // the program in the install folder, which only an administrator can write
            let code =
                rights::run_as_administrator(&self.dir.join(EXE), &quiet_line(Some(&result)))
                    .unwrap_or_else(|fault| fault.code());
            remove_trouble(code)?;
            remove_trouble(answer(&result, Duration::from_secs(120)))?;
            vec![]
        } else {
            match remove(&self.dir, delete) {
                Ok(left) => left,
                Err(fault) => {
                    log::warn!("setup: cannot remove: {fault}");
                    remove_trouble(fault.code())?;
                    vec![]
                }
            }
        };
        self.done.store(true, Ordering::SeqCst);
        Ok(left)
    }
}

/// Copies the program and its libraries out of `dir` into a new folder and starts the removal
/// there. An elevated process copies to a folder only administrators can write.
fn start_copy(
    exe: &Path,
    dir: &Path,
    data_dir: Option<&Path>,
    quiet: bool,
    result: Option<&Path>,
) -> std::io::Result<()> {
    let base = match rights::elevated() {
        true => Pc::real().programs[1].clone(),
        false => std::env::temp_dir(),
    };
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let folder = base.join(format!("{COPY}{}-{nonce:08x}", std::process::id()));
    // fails on a folder that is there, which could hold anything
    std::fs::create_dir(&folder)?;
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
            && let Some(name) = path.file_name()
        {
            std::fs::copy(&path, folder.join(name))?;
        }
    }
    std::fs::copy(exe, folder.join(EXE))?;
    let mut copy = Command::new(folder.join(EXE));
    if let Some(data_dir) = data_dir {
        copy.arg("--data-dir").arg(data_dir);
    }
    copy.arg("--uninstall").arg("--dir").arg(dir);
    if quiet {
        copy.arg("--quiet");
    }
    if let Some(result) = result {
        copy.arg("--result").arg(result);
    }
    // not in the install folder, which has to go
    copy.current_dir(&folder).spawn()?;
    Ok(())
}

/// The copy's own folder goes a moment after it has ended.
fn leave() {
    if let Ok(exe) = std::env::current_exe()
        && is_copy(&exe)
        && let Some(folder) = exe.parent()
        && let Err(error) = install::system::delete_later(folder)
    {
        log::warn!("setup: cannot delete the copy: {error}");
    }
}

fn uninstall(
    data_dir: Option<PathBuf>,
    quiet: bool,
    dir: Option<PathBuf>,
    result: Option<PathBuf>,
) -> u8 {
    let Ok(exe) = std::env::current_exe() else {
        return 1;
    };
    let pc = Pc::real();
    let byte = |code: i32| u8::try_from(code).unwrap_or(1);
    let Some(dir) = dir else {
        let Some(folder) = exe.parent() else { return 1 };
        let everyone = pc.at(folder).is_some_and(|found| found.all);
        if quiet && everyone && !rights::elevated() {
            let line = quiet_line(result.as_deref());
            let code = rights::run_as_administrator(&exe, &line);
            return byte(code.unwrap_or_else(|fault| fault.code()));
        }
        let data_dir = data_dir.as_deref();
        return match start_copy(&exe, folder, data_dir, quiet, result.as_deref()) {
            Ok(()) => 0,
            Err(error) => {
                log::error!("setup: cannot start the removal: {error}");
                1
            }
        };
    };
    if quiet {
        let code = match remove(&dir, false) {
            Ok(_) => 0,
            Err(fault) => {
                log::error!("setup: cannot remove: {fault}");
                fault.code()
            }
        };
        // a new file only: this may run elevated and the path comes from outside
        if let Some(file) = result {
            let _ = std::fs::File::create_new(file).and_then(|mut f| writeln!(f, "{code}"));
        }
        leave();
        return byte(code);
    }
    let everyone = pc.at(&dir).is_some_and(|found| found.all);
    let done = Arc::new(AtomicBool::new(false));
    let hooks = Arc::new(Removal {
        dir,
        everyone,
        copy: exe,
        done: done.clone(),
    });
    gpui_platform::application()
        .with_assets(crate::assets::Assets)
        .run(move |cx| {
            crate::apply::show(REMOVE_SIZE, data_dir.as_deref(), cx, move |window, cx| {
                RemoveWindow::new(!everyone, icon(), hooks, window, cx)
            });
        });
    leave();
    u8::from(!done.load(Ordering::SeqCst))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(args: &[&str]) -> Option<(Option<PathBuf>, Run)> {
        parse(["ytdlpd.exe"].iter().chain(args).map(OsString::from))
    }

    #[test]
    fn the_setup_flags_are_read() {
        let install = Run::Install(r"C:\d\setup.exe".into());
        assert_eq!(
            line(&["--install", r"C:\d\setup.exe"]),
            Some((None, install))
        );
        let quiet = Run::Uninstall {
            quiet: true,
            dir: Some("d".into()),
            result: Some("r".into()),
        };
        let args = [
            "--data-dir",
            "x",
            "--uninstall",
            "--quiet",
            "--dir",
            "d",
            "--result",
            "r",
        ];
        assert_eq!(line(&args), Some((Some("x".into()), quiet)));
        let plain = Run::Uninstall {
            quiet: false,
            dir: None,
            result: None,
        };
        assert_eq!(line(&["--uninstall"]), Some((None, plain)));
    }

    #[test]
    fn a_link_never_reaches_the_setup() {
        assert_eq!(line(&[]), None);
        assert_eq!(line(&["add", "--uninstall", "--quiet"]), None);
        assert_eq!(line(&["https://a.test", "--install", "x"]), None);
        assert_eq!(line(&["--install"]), None);
    }

    #[test]
    fn the_setup_gets_inno_s_command_line() {
        let line = setup_line(
            true,
            Path::new(r"C:\P F\ytdlpd"),
            true,
            Path::new(r"C:\t\p"),
        );
        let words: Vec<u16> = format!("\"s.exe\" {line}").encode_utf16().collect();
        let command = install::command::parse(&words);
        assert!(command.quiet && command.desktop);
        assert_eq!(command.all, Some(true));
        assert_eq!(command.dir, Some(r"C:\P F\ytdlpd".into()));
        assert_eq!(command.progress, Some(r"C:\t\p".into()));
        let line = setup_line(false, Path::new("d"), false, Path::new("p"));
        assert!(line.contains(" /CURRENTUSER ") && !line.contains("DESKTOPICON"));
    }

    #[test]
    fn exit_codes_are_what_the_windows_say() {
        assert_eq!(install_trouble(0), Ok(()));
        assert_eq!(install_trouble(Fault::Open.code()), Err(Trouble::Open));
        assert_eq!(
            install_trouble(Fault::NotAllowed.code()),
            Err(Trouble::Declined)
        );
        for fault in [Fault::Damaged, Fault::Room, Fault::Busy, Fault::Folder("x")] {
            assert!(matches!(
                install_trouble(fault.code()),
                Err(Trouble::Failed(_))
            ));
        }
        assert_eq!(remove_trouble(0), Ok(()));
        assert_eq!(remove_trouble(2), Err(Trouble::Open));
        assert_eq!(remove_trouble(4), Err(Trouble::Declined));
        assert!(matches!(remove_trouble(1), Err(Trouble::Failed(_))));
    }

    #[test]
    fn the_downloads_stay_wherever_the_settings_put_them() {
        let dir = tempfile::tempdir().unwrap();
        let paths = storage::Paths::resolve(Some(dir.path()));
        paths.ensure().unwrap();
        let mut settings = domain::Settings {
            output_dir: "videos".into(),
            ..Default::default()
        };
        settings.site_rules = vec![domain::SiteRule {
            output_dir: Some(dir.path().join("clips").display().to_string()),
            ..serde_json::from_str(
                r#"{"id":"1","on":true,"kind":"domain","pattern":"a","clipboard":null,"preset":null,"fix":[]}"#,
            )
            .unwrap()
        }];
        let text = serde_json::to_string(&settings).unwrap();
        std::fs::write(paths.settings_file(), text).unwrap();
        let (data, keep) = folders(&paths);
        assert_eq!(data.len(), 3);
        assert_eq!(
            keep,
            [
                paths.data.join("tmp").join("videos"),
                dir.path().join("clips")
            ]
        );
        std::fs::write(paths.settings_file(), "{").unwrap();
        let (data, keep) = folders(&paths);
        assert_eq!(data, keep, "unreadable settings: all data stays");
    }

    #[test]
    fn only_a_copy_s_folder_is_deleted() {
        assert!(is_copy(Path::new(r"C:\t\ytdlpd-remove-1-0\ytdlpd.exe")));
        assert!(!is_copy(Path::new(r"C:\Program Files\ytdlpd\ytdlpd.exe")));
        assert!(!is_copy(Path::new("ytdlpd.exe")));
    }

    #[test]
    fn the_elevated_removal_is_waited_for() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("result");
        assert_eq!(answer(&file, Duration::ZERO), 1);
        std::fs::write(&file, "2\n").unwrap();
        assert_eq!(answer(&file, Duration::ZERO), 2);
        assert_eq!(quiet_line(None), "--uninstall --quiet");
    }
}
