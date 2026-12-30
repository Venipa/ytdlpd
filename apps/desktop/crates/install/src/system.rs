//! What Windows knows of an installed ytdlpd, and where: the entry in the list of programs, the
//! shortcuts and the link scheme.
use std::io;
use std::os::windows::ffi::OsStringExt as _;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_ProgramFiles,
    FOLDERID_Programs, FOLDERID_PublicDesktop, FOLDERID_System, SHGetKnownFolderPath,
};

pub use crate::reg::Root;
use crate::{APP, Names, guard, packed::plain_name, same, shortcut, step};

/// The program in the install folder.
pub const EXE: &str = "ytdlpd.exe";
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
/// Our own value of the entry: the top-level names the setup put into the folder, for removal.
const FILES: &str = "YtdlpdFiles";

/// The places of Windows a setup writes to, handed in so that a test has places of its own. The
/// pairs are [this user, everyone].
#[derive(Debug, Clone)]
pub struct Pc {
    pub names: Names,
    pub user: Root,
    pub machine: Root,
    /// Start menu program folders.
    pub menu: [PathBuf; 2],
    pub desktop: [PathBuf; 2],
    /// Where a first install goes by default.
    pub programs: [PathBuf; 2],
}

/// The entry of an install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub dir: PathBuf,
    /// Installed for everyone.
    pub all: bool,
    pub version: String,
    /// The top-level names the setup put there; empty for an Inno copy.
    pub files: Vec<String>,
}

impl Pc {
    /// This PC, under the names of this build.
    pub fn real() -> Pc {
        Pc {
            names: APP,
            user: Root::user(),
            machine: Root::machine(),
            menu: [known(&FOLDERID_Programs), known(&FOLDERID_CommonPrograms)],
            desktop: [known(&FOLDERID_Desktop), known(&FOLDERID_PublicDesktop)],
            programs: [
                known(&FOLDERID_LocalAppData).join("Programs"),
                known(&FOLDERID_ProgramFiles),
            ],
        }
    }

    fn root(&self, all: bool) -> &Root {
        match all {
            true => &self.machine,
            false => &self.user,
        }
    }

    fn entry(&self) -> String {
        format!(r"{UNINSTALL}\{}", self.names.key)
    }

    fn scheme(&self) -> String {
        format!(r"Software\Classes\{}", self.names.scheme)
    }

    /// The entry of this user or of everyone.
    pub fn entry_of(&self, all: bool) -> Option<Installed> {
        let (root, entry) = (self.root(all), self.entry());
        let dir = PathBuf::from(root.text(&entry, "InstallLocation")?);
        // Inno writes a backslash at the end
        let dir: PathBuf = dir.components().collect();
        let files = root.text(&entry, FILES).unwrap_or_default();
        Some(Installed {
            dir,
            all,
            version: root.text(&entry, "DisplayVersion").unwrap_or_default(),
            files: files
                .split('|')
                .filter(|n| plain_name(n))
                .map(str::to_owned)
                .collect(),
        })
    }

    /// The install there is, this user's first.
    pub fn existing(&self) -> Option<Installed> {
        self.entry_of(false).or_else(|| self.entry_of(true))
    }

    /// The entry whose install folder is `dir`.
    pub fn at(&self, dir: &Path) -> Option<Installed> {
        // everyone's first: only an administrator writes it
        [true, false]
            .into_iter()
            .filter_map(|all| self.entry_of(all))
            .find(|found| same(&found.dir, dir))
    }

    /// Where a first install goes.
    pub fn default_dir(&self, all: bool) -> PathBuf {
        self.programs[usize::from(all)].join(self.names.name)
    }

    /// Whether this process may write what Windows keeps for this kind of install.
    pub(crate) fn may_register(&self, all: bool) -> bool {
        !all || self.machine.may_write(UNINSTALL)
    }

    /// Writes the entry, the shortcuts and the link scheme for the program in `dir`, and takes
    /// away what an Inno install left.
    pub(crate) fn register(
        &self,
        all: bool,
        dir: &Path,
        version: &str,
        size: u64,
        files: &[String],
        desktop: bool,
    ) -> io::Result<()> {
        let (root, entry) = (self.root(all), self.entry());
        let exe = dir.join(EXE);
        // read before our values take its place
        let inno = root
            .text(&entry, "Inno Setup: App Path")
            .filter(|path| same(Path::new(path), dir))
            .and_then(|_| root.text(&entry, "UninstallString"))
            .and_then(|command| uninstaller(dir, &command));
        let shown = exe.display().to_string();
        for (name, value) in [
            ("DisplayName", self.names.name),
            ("DisplayVersion", version),
            ("Publisher", "ytdlpd"),
            ("DisplayIcon", &shown),
            ("InstallLocation", &dir.display().to_string()),
            ("UninstallString", &format!("\"{shown}\" --uninstall")),
            (
                "QuietUninstallString",
                &format!("\"{shown}\" --uninstall --quiet"),
            ),
            (FILES, &files.join("|")),
        ] {
            root.set(&entry, name, value)?;
        }
        let size = u32::try_from(size / 1024).unwrap_or(u32::MAX);
        for (name, value) in [("EstimatedSize", size), ("NoModify", 1), ("NoRepair", 1)] {
            root.set_number(&entry, name, value)?;
        }

        let place = usize::from(all);
        let link = format!("{}.lnk", self.names.name);
        shortcut::make(&self.menu[place].join(self.names.name).join(&link), &exe)?;
        if desktop {
            shortcut::make(&self.desktop[place].join(&link), &exe)?;
        }

        // per user, also for everyone: the app writes the same values again when it starts
        let scheme = self.scheme();
        let protocol = format!("URL:{}", self.names.scheme);
        self.user.set(&scheme, "", &protocol)?;
        self.user.set(&scheme, "URL Protocol", "")?;
        self.user.set(
            &format!(r"{scheme}\DefaultIcon"),
            "",
            &format!("\"{shown}\",0"),
        )?;
        let command = format!("\"{shown}\" add \"%1\"");
        self.user
            .set(&format!(r"{scheme}\shell\open\command"), "", &command)?;

        if let Some(inno) = inno {
            for extension in ["exe", "dat", "msg"] {
                let file = inno.with_extension(extension);
                guard(&file);
                step()?;
                match std::fs::remove_file(&file) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
            }
        }
        for name in root.values(&entry) {
            if name.starts_with("Inno Setup")
                || [
                    "MajorVersion",
                    "MinorVersion",
                    "VersionMajor",
                    "VersionMinor",
                ]
                .contains(&name.as_str())
            {
                root.delete_value(&entry, &name)?;
            }
        }
        Ok(())
    }

    /// Takes away the shortcuts and the link scheme that start the program in `dir`.
    pub(crate) fn unregister(&self, all: bool, dir: &Path) -> io::Result<()> {
        let exe = dir.join(EXE);
        let place = usize::from(all);
        let link = format!("{}.lnk", self.names.name);
        let group = self.menu[place].join(self.names.name);
        for at in [group.join(&link), self.desktop[place].join(&link)] {
            if shortcut::target(&at).is_some_and(|to| same(&to, &exe)) {
                guard(&at);
                step()?;
                std::fs::remove_file(at)?;
            }
        }
        // only when empty
        let _ = std::fs::remove_dir(group);
        let scheme = self.scheme();
        let ours = format!("\"{}\"", exe.display()).to_lowercase();
        let command = self.user.text(&format!(r"{scheme}\shell\open\command"), "");
        if command.is_some_and(|c| c.to_lowercase().starts_with(&ours)) {
            self.user.delete(&scheme)?;
        }
        Ok(())
    }

    /// Takes the entry out of the list of programs.
    pub(crate) fn unlist(&self, all: bool) -> io::Result<()> {
        self.root(all).delete(&self.entry())
    }
}

/// Deletes `folder` a few seconds from now, when this process has ended: a running program cannot
/// delete itself. Nothing shows.
pub fn delete_later(folder: &Path) -> io::Result<()> {
    crate::guard(folder);
    let system = known(&FOLDERID_System);
    let ping = system.join("PING.EXE");
    // the path goes in through a variable read late, so no sign in it means anything to cmd
    Command::new(system.join("cmd.exe"))
        .raw_arg(format!(
            "/d /v:on /c \"\"{}\" -n 4 127.0.0.1 >nul & rmdir /s /q \"!YTDLPD_GONE!\"\"",
            ping.display()
        ))
        .env("YTDLPD_GONE", folder)
        .current_dir(&system)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    Ok(())
}

/// The `uninsNNN.exe` in `dir` that an Inno entry's command names.
fn uninstaller(dir: &Path, command: &str) -> Option<PathBuf> {
    let path = PathBuf::from(command.trim().trim_matches('"'));
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let number = name.strip_prefix("unins")?.strip_suffix(".exe")?;
    let ours = number.len() == 3 && number.bytes().all(|b| b.is_ascii_digit());
    (ours && same(path.parent()?, dir)).then_some(path)
}

/// A folder of Windows. Empty when it does not say, which no path below it survives the checks of.
pub(crate) fn known(id: &windows_sys::core::GUID) -> PathBuf {
    let mut text = std::ptr::null_mut();
    // SAFETY: Windows gives a NUL-terminated string that is freed once, whatever it returned.
    unsafe {
        let done = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut text);
        let mut path = PathBuf::new();
        if done >= 0 {
            let length = (0..).take_while(|&n| *text.add(n) != 0).count();
            path = std::ffi::OsString::from_wide(std::slice::from_raw_parts(text, length)).into();
        }
        CoTaskMemFree(text.cast());
        path
    }
}
