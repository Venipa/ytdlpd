//! The setup: the payload is a resource of this exe. No window of its own, no console.
//!
//! With `/VERYSILENT` (Inno's command line, which every 1.1.x update card sends) it sets ytdlpd up
//! and exits with 0 only when everything is in place. Started by hand it unpacks the program into a
//! folder of its own and lets it show the setup window (`--install <this file>`).
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
    };
    // SAFETY: nothing to it. A DLL planted beside a download is never loaded.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    std::process::exit(windows::run());
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod windows {
    use std::fs;
    use std::io::Write as _;
    use std::path::Path;

    use install::command::{Command, parse};
    use install::packed::Packed;
    use install::setup::{Request, target};
    use install::system::Pc;
    use install::{Fault, rights};
    use windows_sys::Win32::System::Environment::GetCommandLineW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

    fn line() -> Vec<u16> {
        // SAFETY: the command line of this process, NUL terminated and never freed.
        unsafe {
            let text = GetCommandLineW();
            let length = (0..).take_while(|&n| *text.add(n) != 0).count();
            std::slice::from_raw_parts(text, length).to_vec()
        }
    }

    pub fn run() -> i32 {
        let line = line();
        let command = parse(&line);
        let done = match command.quiet {
            true => quiet(&command, &line),
            // nobody reads an exit code here, and the window may never have shown
            false => by_hand().inspect_err(say),
        };
        done.unwrap_or_else(|fault| {
            note(command.log.as_deref(), &format!("failed: {fault}"));
            fault.code()
        })
    }

    /// The one thing this exe shows itself: why the setup window did not come.
    fn say(fault: &Fault) {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let text = wide(&format!("ytdlpd could not be installed: {fault}."));
        let title = wide("ytdlpd Setup");
        // SAFETY: both strings are NUL terminated and outlive the call
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            )
        };
    }

    /// The setup window ends with 0 or 1, the setup it runs with a [`Fault::code`]. Anything else
    /// is a program that did not start or died.
    fn window_end(code: Option<i32>) -> Result<i32, Fault> {
        match code {
            Some(code @ 0..=6) => Ok(code),
            _ => Err(Fault::Folder("ytdlpd.exe did not start")),
        }
    }

    /// One line at the end of the file, if one was named.
    fn note(file: Option<&Path>, text: &str) {
        let Some(file) = file else { return };
        let file = fs::OpenOptions::new().append(true).create(true).open(file);
        if let Ok(mut file) = file {
            let _ = file.write_all(format!("{text}\n").as_bytes());
        }
    }

    fn quiet(command: &Command, line: &[u16]) -> Result<i32, Fault> {
        let pc = Pc::real();
        let packed = Packed::mine()?;
        if let Some(folder) = &command.extract {
            packed.unpack(folder, &|_| true, &mut |_, _| {})?;
            return Ok(0);
        }
        let request = Request {
            all: command.all,
            dir: command.dir.clone(),
            desktop: command.desktop,
        };
        let (all, _) = target(&pc, &request);
        let log = command.log.as_deref();
        // the folder can hold the user's account name, and logs get shared: it stays out
        note(
            log,
            &format!("setting up {} {}", pc.names.name, packed.version()),
        );
        if all && !rights::elevated() {
            // as Inno did: the whole run again as administrator, which Windows asks for
            let line = String::from_utf16_lossy(line);
            return rights::run_as_administrator(&own()?, after_name(&line));
        }
        let progress = command.progress.as_deref();
        install::setup::install(&pc, &packed, &request, &mut |percent| {
            note(progress, &percent.to_string())
        })?;
        note(log, "done");
        Ok(0)
    }

    fn own() -> Result<std::path::PathBuf, Fault> {
        Ok(std::env::current_exe()?)
    }

    /// The command line without the program's name.
    fn after_name(line: &str) -> &str {
        match line.strip_prefix('"') {
            Some(rest) => rest.split_once('"').map_or("", |(_, rest)| rest),
            None => line.split_once(' ').map_or("", |(_, rest)| rest),
        }
    }

    fn by_hand() -> Result<i32, Fault> {
        let me = own()?;
        let packed = Packed::mine()?;
        // a process with more rights never starts anything from a folder the user can write
        let base = match rights::elevated() {
            true => Pc::real().programs[1].clone(),
            false => std::env::temp_dir(),
        };
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let folder = base.join(format!("ytdlpd-setup-{}-{nonce:08x}", std::process::id()));
        let at_root = |path: &str| {
            let path = path.to_ascii_lowercase();
            !path.contains('/') && (path.ends_with(".exe") || path.ends_with(".dll"))
        };
        packed.unpack(&folder, &at_root, &mut |_, _| {})?;
        let status = std::process::Command::new(folder.join(install::system::EXE))
            .arg("--install")
            .arg(&me)
            .status();
        let _ = fs::remove_dir_all(&folder);
        window_end(status?.code())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_window_that_never_came_is_said() {
            assert!(matches!(window_end(Some(0)), Ok(0)));
            assert!(matches!(window_end(Some(1)), Ok(1)));
            // no window, a panic, a missing library, killed
            for code in [Some(100), Some(101), Some(-1073741515), None] {
                assert!(window_end(code).is_err(), "{code:?}");
            }
        }
    }
}
