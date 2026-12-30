//! Files holding secrets (cookies, pairing keys): readable by the owner only.
use std::io::Write as _;
use std::path::Path;

/// Writes `text` readable by the owner only: mode 0600 on unix, an owner-only ACL on Windows. The
/// file is restricted before the text goes in; when that fails nothing is left behind.
pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut file = o.open(path)?;
    #[cfg(windows)]
    let restricted = restrict_acl(path);
    #[cfg(not(windows))]
    let restricted: std::io::Result<()> = Ok(());
    let done = restricted.and_then(|()| file.write_all(text.as_bytes()));
    if done.is_err() {
        drop(file);
        std::fs::remove_file(path).ok();
    }
    done
}

#[cfg(windows)]
fn restrict_acl(path: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let user = std::env::var("USERNAME").map_err(std::io::Error::other)?;
    let st = std::process::Command::new("icacls")
        .arg(path)
        .args(["/inheritance:r", "/grant:r"])
        .arg(format!("{user}:(R,W,D)"))
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()?;
    if !st.status.success() {
        return Err(std::io::Error::other(
            "cannot restrict the file permissions",
        ));
    }
    Ok(())
}
