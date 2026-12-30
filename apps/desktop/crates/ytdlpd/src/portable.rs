//! The portable copy: `portable.txt` beside the exe keeps everything in `data` next to it.
use std::path::PathBuf;

/// The data folder of a portable copy, ready to use; `None` for every other copy. An error when
/// it cannot be written: the user has been told and the app must not start. Call before any
/// thread starts.
pub fn enter() -> Result<Option<PathBuf>, ()> {
    let Ok(exe) = std::env::current_exe() else {
        return Ok(None);
    };
    let Some((folder, data)) = exe
        .parent()
        .and_then(|folder| Some((folder, storage::portable_data(folder)?)))
    else {
        return Ok(None);
    };
    let paths = storage::Paths::resolve(Some(&data));
    if let Err(error) = paths.probe() {
        // no path in the log: it holds the user's account name, and logs get shared
        log::error!("ytdlpd: the portable data folder cannot be written: {error}");
        i18n::set(i18n::resolve(i18n::AUTO));
        say(&i18n::t!(
            "err-portable-folder",
            folder = folder.display().to_string()
        ));
        return Err(());
    }
    // deno caches in the user profile unless told otherwise; its runs inherit this
    // SAFETY: no other thread runs yet
    unsafe { std::env::set_var("DENO_DIR", paths.cache.join("deno")) };
    Ok(Some(data))
}

/// There is no window yet, so a system message box says it.
#[cfg(windows)]
fn say(text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide("ytdlpd"));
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

#[cfg(not(windows))]
fn say(text: &str) {
    eprintln!("{text}");
}
