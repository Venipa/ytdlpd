//! Copied links on Windows: told of each clipboard change by `AddClipboardFormatListener`, and only
//! while the setting is on. The formats are looked at before anything is read; the text is not
//! read for private content or for what this app copied itself, and nothing of it is logged.
use std::cell::RefCell;

use futures::channel::mpsc::{UnboundedSender, unbounded};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, GetClipboardData, GetClipboardOwner,
    IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW,
    RemoveClipboardFormatListener,
};
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetForegroundWindow, GetWindowThreadProcessId,
    HWND_MESSAGE, RegisterClassW, WM_CLIPBOARDUPDATE, WNDCLASSW,
};

use futures::StreamExt as _;
use gpui::{App, Task};
use state::shelf::Clip;

const CF_UNICODETEXT: u32 = 13;
/// A longer text is not somebody copying links.
const LONGEST: usize = 64 * 1024;
/// The longest link, as the browser extension's bridge takes it.
const LINK: usize = 2048;

/// The clipboard, open.
trait Board {
    fn has(&self, format: u32) -> bool;
    fn dword(&self, format: u32) -> Option<u32>;
    fn text(&self) -> Option<String>;
}

/// The formats a password manager marks its copies with.
#[derive(Clone, Copy)]
struct Marks {
    excluded: u32,
    history: u32,
}

/// Looks at the marks, then, unless one says no, at the links in the text.
fn read(board: &impl Board, marks: Marks) -> Clip {
    // a history mark that cannot be read counts as a no
    let private = board.has(marks.excluded)
        || (board.has(marks.history) && board.dword(marks.history).is_none_or(|v| v == 0));
    let links = match private {
        true => Vec::new(),
        false => board.text().map_or_else(Vec::new, |text| links(&text)),
    };
    Clip {
        links,
        private,
        ..Default::default()
    }
}

fn links(text: &str) -> Vec<String> {
    let mut links = cli::clipboard::candidates(text);
    links.retain(|l| l.len() <= LINK);
    links
}

struct Open;

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: only made after OpenClipboard succeeded.
        unsafe { CloseClipboard() };
    }
}

impl Open {
    /// The bytes of a format, copied out while locked, `most` at the most.
    fn bytes(&self, format: u32, most: usize) -> Option<Vec<u8>> {
        // SAFETY: the clipboard is open; the handle stays the clipboard's and is only locked while
        // its own size is read from it.
        unsafe {
            let handle = GetClipboardData(format);
            if handle.is_null() {
                return None;
            }
            let size = GlobalSize(handle);
            let data = GlobalLock(handle);
            if data.is_null() {
                return None;
            }
            let bytes = (size <= most)
                .then(|| std::slice::from_raw_parts(data.cast::<u8>(), size).to_vec());
            GlobalUnlock(handle);
            bytes
        }
    }
}

impl Board for Open {
    fn has(&self, format: u32) -> bool {
        // SAFETY: no pointers.
        format != 0 && unsafe { IsClipboardFormatAvailable(format) } != 0
    }

    fn dword(&self, format: u32) -> Option<u32> {
        let bytes = self.bytes(format, 64)?;
        Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?))
    }

    fn text(&self) -> Option<String> {
        let bytes = self.bytes(CF_UNICODETEXT, LONGEST * 2)?;
        let wide: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| u16::from_le_bytes(b))
            .take_while(|&c| c != 0)
            .collect();
        Some(String::from_utf16_lossy(&wide))
    }
}

/// Whether `window` belongs to this process.
fn ours(window: HWND) -> bool {
    let mut process = 0;
    // SAFETY: `process` is written by the call; a null or stale window leaves it 0.
    unsafe {
        GetWindowThreadProcessId(window, &mut process);
        !window.is_null() && process == GetCurrentProcessId()
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

thread_local! {
    static HEARD: RefCell<Option<UnboundedSender<()>>> = const { RefCell::new(None) };
}

unsafe extern "system" fn heard(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_CLIPBOARDUPDATE {
        HEARD.with_borrow(|tx| tx.as_ref().map(|tx| tx.unbounded_send(())));
        return 0;
    }
    // SAFETY: the arguments as they came.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// A window nobody sees that Windows tells of clipboard changes.
fn window() -> Option<HWND> {
    let class = wide("ytdlpd-clipboard");
    // SAFETY: the class and its strings are only needed for these calls; a second registration
    // of the class fails and is harmless.
    unsafe {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(heard),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        });
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        );
        if window.is_null() || AddClipboardFormatListener(window) == 0 {
            log::warn!("shelf: cannot listen for copied links");
            return None;
        }
        Some(window)
    }
}

fn forget(window: HWND) {
    // SAFETY: our own window, taken down once.
    unsafe {
        RemoveClipboardFormatListener(window);
        DestroyWindow(window);
    }
}

/// The registration; dropped, nothing listens.
pub(super) struct Listener {
    window: isize,
    _pump: Task<()>,
}

impl Listener {
    /// `None` when Windows refuses. `told` runs for every change, on the main thread.
    pub(super) fn new(cx: &mut App, told: impl Fn(Clip, &mut App) + 'static) -> Option<Self> {
        let window = window()?;
        let (tx, mut rx) = unbounded();
        HEARD.set(Some(tx));
        // SAFETY: the names are terminated and live through the calls.
        let marks = unsafe {
            Marks {
                excluded: RegisterClipboardFormatW(
                    wide("ExcludeClipboardContentFromMonitorProcessing").as_ptr(),
                ),
                history: RegisterClipboardFormatW(wide("CanIncludeInClipboardHistory").as_ptr()),
            }
        };
        let handle = window as isize;
        let pump = cx.spawn(async move |cx| {
            while rx.next().await.is_some() {
                // the program that copied may still hold the clipboard
                for _ in 0..5 {
                    if let Some(clip) = look(handle as HWND, marks) {
                        cx.update(|cx| told(clip, cx));
                        break;
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(20))
                        .await;
                }
            }
        });
        Some(Self {
            window: handle,
            _pump: pump,
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        HEARD.set(None);
        forget(self.window as HWND);
    }
}

/// One change of the clipboard, `None` when it cannot be opened just now.
fn look(window: HWND, marks: Marks) -> Option<Clip> {
    // SAFETY: no pointers but our own window.
    let (owner, front) = unsafe { (GetClipboardOwner(), GetForegroundWindow()) };
    let (own, in_front) = (ours(owner), ours(front));
    if own || in_front {
        // not even opened: the shelf keeps out of the app's own copies
        return Some(Clip {
            own,
            in_front,
            ..Default::default()
        });
    }
    // SAFETY: closed again by `Open`.
    if unsafe { OpenClipboard(window) } == 0 {
        return None;
    }
    Some(read(&Open, marks))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use windows_sys::Win32::UI::WindowsAndMessaging::SendMessageW;

    use super::*;

    const MARKS: Marks = Marks {
        excluded: 100,
        history: 101,
    };

    struct Fake {
        formats: Vec<(u32, Option<u32>)>,
        text: &'static str,
        read: Cell<bool>,
    }

    impl Board for Fake {
        fn has(&self, format: u32) -> bool {
            self.formats.iter().any(|f| f.0 == format)
        }
        fn dword(&self, format: u32) -> Option<u32> {
            self.formats.iter().find(|f| f.0 == format)?.1
        }
        fn text(&self) -> Option<String> {
            self.read.set(true);
            Some(self.text.into())
        }
    }

    fn board(formats: Vec<(u32, Option<u32>)>) -> Fake {
        Fake {
            formats,
            text: "see https://a.example/v, not ftp://b.example or javascript:alert(1)",
            read: Cell::new(false),
        }
    }

    #[test]
    fn private_content_is_not_read() {
        for formats in [vec![(100, None)], vec![(101, Some(0))], vec![(101, None)]] {
            let board = board(formats);
            let clip = read(&board, MARKS);
            assert!(clip.private && clip.links.is_empty());
            assert!(!board.read.get(), "the text was read");
        }
        for formats in [vec![], vec![(101, Some(1))]] {
            let clip = read(&board(formats), MARKS);
            assert!(!clip.private);
            assert_eq!(clip.links, ["https://a.example/v"]);
        }
    }

    /// The window registers and passes the notice on. The clipboard itself is not touched.
    #[test]
    fn the_listening_window_passes_the_notice_on() {
        let (tx, mut rx) = unbounded();
        HEARD.set(Some(tx));
        let window = window().expect("a listening window");
        // SAFETY: our own window, on this thread.
        unsafe { SendMessageW(window, WM_CLIPBOARDUPDATE, 0, 0) };
        forget(window);
        HEARD.set(None);
        assert!(rx.try_recv().is_ok());
    }

    #[test]
    fn a_link_longer_than_the_bridge_takes_is_no_link() {
        let long = format!("https://a.example/{}", "x".repeat(LINK));
        assert_eq!(
            links(&format!("{long} https://a.example/v")),
            ["https://a.example/v"]
        );
    }
}
