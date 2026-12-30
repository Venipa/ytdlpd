//! Taken from maple (same owner, GPL-3.0). Shortcuts, through the two interfaces of Windows that write and read them. `windows-sys` has no interfaces, so the few
//! methods that are needed are called by their place in the table, as shobjidl_core.h and objidl.h give it.

use crate::{guard, step, wide};
use std::{
    ffi::c_void,
    fs, io,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::{
    Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        },
        UI::Shell::ShellLink,
    },
    core::{GUID, HRESULT},
};

const SHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

/// The place of each method in its table.
mod method {
    pub const QUERY_INTERFACE: usize = 0;
    pub const RELEASE: usize = 2;
    // IShellLinkW
    pub const GET_PATH: usize = 3;
    pub const SET_WORKING_DIRECTORY: usize = 9;
    pub const SET_PATH: usize = 20;
    // IPersistFile
    pub const LOAD: usize = 5;
    pub const SAVE: usize = 6;
}

/// An interface of a COM object, released once.
struct Object(*mut c_void);

impl Drop for Object {
    fn drop(&mut self) {
        type Release = unsafe extern "system" fn(*mut c_void) -> u32;
        // SAFETY: a live interface, and every one has this method.
        unsafe { self.method::<Release>(method::RELEASE)(self.0) };
    }
}

impl Object {
    /// # Safety
    /// `F` is the type of the method at `place` in the table of this interface.
    unsafe fn method<F: Copy>(&self, place: usize) -> F {
        // SAFETY: an interface points to its table of methods, and the caller vouches for the place and the type.
        unsafe { std::mem::transmute_copy(&*(*self.0.cast::<*const *const c_void>()).add(place)) }
    }

    /// An empty shortcut.
    fn link() -> io::Result<Object> {
        let mut link = null_mut();
        // SAFETY: the class and the interface of a shortcut, in this process. COM stays open: the process ends soon, and
        // another kind of apartment does as well.
        let made = unsafe {
            CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
            CoCreateInstance(
                &ShellLink,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &SHELL_LINK,
                &mut link,
            )
        };
        ok(made).map(|()| Object(link))
    }

    /// The side of a shortcut that reads and writes files.
    fn file(&self) -> io::Result<Object> {
        type Query =
            unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
        let mut file = null_mut();
        // SAFETY: every interface has this method; what it gives is ours to release.
        ok(unsafe {
            self.method::<Query>(method::QUERY_INTERFACE)(self.0, &PERSIST_FILE, &mut file)
        })
        .map(|()| Object(file))
    }

    /// Hands a text to a method that takes nothing else.
    ///
    /// # Safety
    /// `place` is such a method.
    unsafe fn text(&self, place: usize, text: &Path) -> io::Result<()> {
        type Text = unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT;
        let text = wide(text);
        // SAFETY: the text ends with NUL and outlives the call, and the caller vouches for the place.
        ok(unsafe { self.method::<Text>(place)(self.0, text.as_ptr()) })
    }
}

fn ok(done: HRESULT) -> io::Result<()> {
    match done < 0 {
        true => Err(io::Error::from_raw_os_error(done)),
        false => Ok(()),
    }
}

/// Writes the shortcut `at` for `program`, over one that is there.
pub(crate) fn make(at: &Path, program: &Path) -> io::Result<()> {
    type Save = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT;
    guard(at);
    step()?;
    if let Some(up) = at.parent() {
        fs::create_dir_all(up)?;
    }
    let link = Object::link()?;
    // SAFETY: two methods of IShellLinkW that take a text.
    unsafe {
        link.text(method::SET_PATH, program)?;
        link.text(
            method::SET_WORKING_DIRECTORY,
            program.parent().unwrap_or_else(|| Path::new("")),
        )?;
    }
    let (file, at) = (link.file()?, wide(at));
    // SAFETY: the name ends with NUL and outlives the call.
    ok(unsafe { file.method::<Save>(method::SAVE)(file.0, at.as_ptr(), 1) })
}

/// The program a shortcut starts.
pub(crate) fn target(at: &Path) -> Option<PathBuf> {
    type Load = unsafe extern "system" fn(*mut c_void, *const u16, u32) -> HRESULT;
    type GetPath =
        unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> HRESULT;
    let link = Object::link().ok()?;
    let (file, at) = (link.file().ok()?, wide(at));
    let mut path = [0u16; 1024];
    // SAFETY: the name ends with NUL; Windows writes at most as much as `path` holds.
    unsafe {
        ok(file.method::<Load>(method::LOAD)(file.0, at.as_ptr(), 0)).ok()?;
        ok(link.method::<GetPath>(method::GET_PATH)(
            link.0,
            path.as_mut_ptr(),
            path.len() as i32,
            null_mut(),
            0,
        ))
        .ok()?;
    }
    let end = path.iter().position(|&c| c == 0)?;
    (end > 0).then(|| std::ffi::OsString::from_wide(&path[..end]).into())
}
