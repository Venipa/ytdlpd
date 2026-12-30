//! `extension.json`: paired devices (token hash + pinned Origin), one file per data dir.
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// Renames an unreadable file to `extension.json.bad` so a later save cannot wipe the pairings in it.
fn set_aside(path: &Path, why: &str) {
    let bad = path.with_extension("json.bad");
    match std::fs::rename(path, &bad) {
        Ok(()) => log::warn!(
            "bridge: unreadable extension.json ({why}), kept as {}",
            bad.display()
        ),
        Err(e) => {
            log::error!("bridge: unreadable extension.json ({why}) and cannot move it aside: {e}")
        }
    }
}

/// A paired browser.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    /// Lowercase hex SHA-256 of the token.
    pub hash: String,
    /// Device name given at pairing.
    pub name: String,
    /// Origin seen at pairing; `auth` must come from the same one.
    pub origin: String,
    /// Unix seconds.
    pub created: i64,
    /// Unix seconds.
    pub last_seen: i64,
    /// Base64 key the browser seals its cookies with. Absent for older pairings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

impl std::fmt::Debug for Stored {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // the key stays out on purpose
        f.debug_struct("Stored")
            .field("name", &self.name)
            .field("origin", &self.origin)
            .field("key", &self.key.as_ref().map(|_| "[hidden]"))
            .finish_non_exhaustive()
    }
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    devices: Vec<Stored>,
}

/// The device list and its file.
pub(crate) struct Store {
    path: PathBuf,
    pub(crate) devices: Vec<Stored>,
    /// Unix seconds of the last write.
    pub(crate) saved: i64,
    /// `write_private`, replaced by the test of its failure.
    pub(crate) write: fn(&Path, &str) -> std::io::Result<()>,
    warned: bool,
}

/// Hex SHA-256 of a token.
pub(crate) fn hash_token(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Unix seconds now.
pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl Store {
    /// Reads `<dir>/extension.json`; a missing or unreadable file means no devices.
    pub(crate) fn load(dir: &Path) -> Self {
        let path = dir.join("extension.json");
        let devices = match std::fs::read(&path) {
            Ok(b) => match serde_json::from_slice::<File>(&b) {
                Ok(f) => f.devices,
                Err(e) => {
                    set_aside(&path, &e.to_string());
                    vec![]
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => {
                set_aside(&path, &e.to_string());
                vec![]
            }
        };
        Self {
            path,
            devices,
            saved: 0,
            write: crate::write_private,
            warned: false,
        }
    }

    /// Writes the file (temp + rename), readable by the owner only: it holds the pairing keys.
    /// Where it cannot be made private, it is written without them.
    pub(crate) fn save(&mut self) -> Result<()> {
        let mut file = File {
            devices: self.devices.clone(),
        };
        let tmp = self.path.with_extension("json.tmp");
        if let Err(error) = (self.write)(&tmp, &serde_json::to_string_pretty(&file)?) {
            if !std::mem::replace(&mut self.warned, true) {
                log::warn!(
                    "bridge: cannot make extension.json private, pairing keys are not saved: {error}"
                );
            }
            file.devices.iter_mut().for_each(|d| d.key = None);
            std::fs::write(&tmp, serde_json::to_string_pretty(&file)?)
                .context("cannot write extension.json")?;
        }
        std::fs::rename(&tmp, &self.path).context("cannot replace extension.json")?;
        self.saved = now();
        Ok(())
    }
}
