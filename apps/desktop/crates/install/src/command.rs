//! The setup's command line: Inno's, because every installed 1.1.x sends it for as long as it
//! lives.
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt as _;
use std::path::PathBuf;

/// What the command line asks for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Command {
    /// `/VERYSILENT` or `/SILENT`; without either the setup was started by hand.
    pub quiet: bool,
    /// `/ALLUSERS` or `/CURRENTUSER`; neither keeps the mode of the install that is there.
    pub all: Option<bool>,
    /// `/DIR="..."`
    pub dir: Option<PathBuf>,
    /// `/LOG="..."`
    pub log: Option<PathBuf>,
    /// `/PROGRESS="..."`
    pub progress: Option<PathBuf>,
    /// `/DESKTOPICON=1`
    pub desktop: bool,
    /// `/EXTRACT="..."`: only write the files there, for the packaging's check.
    pub extract: Option<PathBuf>,
}

/// Reads a whole command line, the program's own name included, the way Inno does: a quote only
/// opens or closes, and a backslash is a backslash. Unknown switches are passed over.
pub fn parse(line: &[u16]) -> Command {
    let mut command = Command::default();
    for word in split(line).iter().skip(1) {
        let (name, value) = match word.iter().position(|&c| c == u16::from(b'=')) {
            Some(at) => (&word[..at], &word[at + 1..]),
            None => (&word[..], &word[..0]),
        };
        let path = || (!value.is_empty()).then(|| PathBuf::from(OsString::from_wide(value)));
        match String::from_utf16_lossy(name).to_ascii_uppercase().as_str() {
            "/VERYSILENT" | "/SILENT" => command.quiet = true,
            "/ALLUSERS" => command.all = Some(true),
            "/CURRENTUSER" => command.all = Some(false),
            "/DIR" => command.dir = path(),
            "/LOG" => command.log = path(),
            "/EXTRACT" => command.extract = path(),
            "/PROGRESS" => command.progress = path(),
            "/DESKTOPICON" => command.desktop = value == [u16::from(b'1')],
            _ => {}
        }
    }
    command
}

fn split(line: &[u16]) -> Vec<Vec<u16>> {
    let (mut words, mut word, mut quoted, mut any) = (vec![], vec![], false, false);
    for &c in line.iter().take_while(|&&c| c != 0) {
        if c == u16::from(b'"') {
            quoted = !quoted;
            any = true;
        } else if !quoted && (c == u16::from(b' ') || c == u16::from(b'\t')) {
            if any {
                words.push(std::mem::take(&mut word));
            }
            any = false;
        } else {
            word.push(c);
            any = true;
        }
    }
    if any {
        words.push(word);
    }
    words
}
