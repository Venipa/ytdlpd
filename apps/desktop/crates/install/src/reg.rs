//! The little of the registry that setup and removal need. The names are those of the 64-bit view,
//! which a 64-bit program has by itself.
use std::io;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_CREATE_SUB_KEY, KEY_READ, REG_DWORD, REG_SZ,
    RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyValueW, RegDeleteTreeW, RegEnumValueW, RegGetValueW,
    RegOpenKeyExW, RegSetKeyValueW,
};

use crate::{step, wide};

/// A place in the registry: a hive, and in tests a scratch key below it.
#[derive(Clone, Debug)]
pub struct Root {
    hive: isize,
    base: String,
}

impl Root {
    pub(crate) fn user() -> Root {
        Root {
            hive: HKEY_CURRENT_USER as isize,
            base: String::new(),
        }
    }

    pub(crate) fn machine() -> Root {
        Root {
            hive: HKEY_LOCAL_MACHINE as isize,
            base: String::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn scratch(base: String) -> Root {
        Root {
            hive: HKEY_CURRENT_USER as isize,
            base,
        }
    }

    fn hive(&self) -> HKEY {
        self.hive as HKEY
    }

    fn path(&self, sub: &str) -> String {
        match (self.base.as_str(), sub) {
            ("", sub) => sub.to_owned(),
            (base, "") => base.to_owned(),
            (base, sub) => format!(r"{base}\{sub}"),
        }
    }

    /// The path to change. In the test build nothing but a scratch key is changed.
    fn change(&self, sub: &str) -> io::Result<Vec<u16>> {
        let path = self.path(sub);
        #[cfg(test)]
        assert!(
            path.starts_with(r"Software\ytdlpd-test-"),
            "a test may not change {path}"
        );
        if path.is_empty() {
            return Err(io::Error::other("no key named"));
        }
        step()?;
        Ok(wide(path))
    }

    pub(crate) fn text(&self, sub: &str, name: &str) -> Option<String> {
        let (sub, name) = (wide(self.path(sub)), wide(name));
        let mut data = vec![0u16; 4096];
        let mut bytes = (data.len() * 2) as u32;
        // SAFETY: the names end with NUL, and `bytes` says how much room `data` has.
        let done = unsafe {
            RegGetValueW(
                self.hive(),
                sub.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                data.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        (done == ERROR_SUCCESS).then(|| {
            let text = String::from_utf16_lossy(&data[..bytes as usize / 2]);
            text.trim_end_matches('\0').to_owned()
        })
    }

    pub(crate) fn set(&self, sub: &str, name: &str, value: &str) -> io::Result<()> {
        let value = wide(value);
        self.write(sub, name, REG_SZ, value.as_ptr().cast(), value.len() * 2)
    }

    pub(crate) fn set_number(&self, sub: &str, name: &str, value: u32) -> io::Result<()> {
        self.write(sub, name, REG_DWORD, (&raw const value).cast(), 4)
    }

    fn write(
        &self,
        sub: &str,
        name: &str,
        kind: u32,
        data: *const std::ffi::c_void,
        bytes: usize,
    ) -> io::Result<()> {
        let (sub, name) = (self.change(sub)?, wide(name));
        // SAFETY: the names end with NUL; both callers give as many bytes as `data` has.
        ok(unsafe {
            RegSetKeyValueW(
                self.hive(),
                sub.as_ptr(),
                name.as_ptr(),
                kind,
                data,
                bytes as u32,
            )
        })
    }

    fn open(&self, sub: &str, access: u32) -> Option<Key> {
        let sub = wide(self.path(sub));
        let mut key = null_mut();
        // SAFETY: the name ends with NUL; `Key` closes what was opened.
        let done = unsafe { RegOpenKeyExW(self.hive(), sub.as_ptr(), 0, access, &mut key) };
        (done == ERROR_SUCCESS).then_some(Key(key))
    }

    #[cfg(test)]
    pub(crate) fn has(&self, sub: &str) -> bool {
        self.open(sub, KEY_READ).is_some()
    }

    /// Whether this process may make keys below `sub`.
    pub(crate) fn may_write(&self, sub: &str) -> bool {
        // a scratch key is not there yet and is always ours
        !self.base.is_empty() || self.open(sub, KEY_CREATE_SUB_KEY).is_some()
    }

    /// The names of the values of a key.
    pub(crate) fn values(&self, sub: &str) -> Vec<String> {
        let Some(key) = self.open(sub, KEY_READ) else {
            return vec![];
        };
        let mut all = vec![];
        for n in 0.. {
            let mut name = [0u16; 512];
            let mut length = name.len() as u32;
            // SAFETY: `length` says how much room `name` has, and nothing else is asked for.
            let done = unsafe {
                RegEnumValueW(
                    key.0,
                    n,
                    name.as_mut_ptr(),
                    &mut length,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if done != ERROR_SUCCESS {
                break;
            }
            all.push(String::from_utf16_lossy(&name[..length as usize]));
        }
        all
    }

    /// A key and all below it. Fine if it is not there.
    pub(crate) fn delete(&self, sub: &str) -> io::Result<()> {
        let sub = self.change(sub)?;
        // SAFETY: the name ends with NUL and is not empty.
        gone(unsafe { RegDeleteTreeW(self.hive(), sub.as_ptr()) })
    }

    /// Fine if it is not there.
    pub(crate) fn delete_value(&self, sub: &str, name: &str) -> io::Result<()> {
        let (sub, name) = (self.change(sub)?, wide(name));
        // SAFETY: the names end with NUL.
        gone(unsafe { RegDeleteKeyValueW(self.hive(), sub.as_ptr(), name.as_ptr()) })
    }
}

/// An open key, closed once.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened by `Root::open`.
        unsafe { RegCloseKey(self.0) };
    }
}

fn ok(done: u32) -> io::Result<()> {
    match done {
        ERROR_SUCCESS => Ok(()),
        e => Err(io::Error::from_raw_os_error(e as i32)),
    }
}

fn gone(done: u32) -> io::Result<()> {
    match done {
        ERROR_FILE_NOT_FOUND => Ok(()),
        done => ok(done),
    }
}
