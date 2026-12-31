//! ytdlpd: links and text dragged in from another program, out of the OLE data object.

use gpui::{DRAGGED_LIMIT, ExternalLinks};
use windows::{
    Win32::System::{
        Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL},
        DataExchange::RegisterClipboardFormatW,
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        Ole::{CF_UNICODETEXT, ReleaseStgMedium},
    },
    core::{PCWSTR, w},
};

/// The url, `HTML Format` and text of a drag, `None` when it carries none of them.
pub(crate) fn dragged_links(data: &IDataObject) -> Option<ExternalLinks> {
    let registered = |name: PCWSTR| unsafe { RegisterClipboardFormatW(name) } as u16;
    let url = bytes(data, registered(w!("UniformResourceLocatorW"))).map(|b| utf16(&b));
    let html = bytes(data, registered(w!("HTML Format"))).and_then(|b| html_fragment(&b));
    let text = bytes(data, CF_UNICODETEXT.0).map(|b| utf16(&b));
    ExternalLinks::new(text, html, url)
}

/// One `HGLOBAL` format, copied out, at most twice [`DRAGGED_LIMIT`] bytes.
fn bytes(data: &IDataObject, format: u16) -> Option<Vec<u8>> {
    let format = FORMATETC {
        cfFormat: format,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // SAFETY: the medium is released exactly once, and only an HGLOBAL is locked.
    unsafe {
        let mut medium = data.GetData(&format).ok()?;
        let mut copy = None;
        if medium.tymed == TYMED_HGLOBAL.0 as u32 {
            let global = medium.u.hGlobal;
            let size = GlobalSize(global).min(2 * DRAGGED_LIMIT);
            let locked = GlobalLock(global);
            if !locked.is_null() {
                copy = Some(std::slice::from_raw_parts(locked.cast::<u8>(), size).to_vec());
                GlobalUnlock(global).ok();
            }
        }
        ReleaseStgMedium(&mut medium);
        copy
    }
}

fn utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// The marked part of a `HTML Format` block. Its header gives byte offsets into the block, which the
/// source program wrote and nothing checked: anything out of range gives `None`.
fn html_fragment(block: &[u8]) -> Option<String> {
    let header = String::from_utf8_lossy(&block[..block.len().min(1024)]);
    let offset = |key: &str| {
        let line = header.lines().find_map(|line| line.strip_prefix(key))?;
        line.strip_prefix(':')?.trim().parse::<usize>().ok()
    };
    let part = |start: &str, end: &str| block.get(offset(start)?..offset(end)?);
    let part = part("StartFragment", "EndFragment").or_else(|| part("StartHTML", "EndHTML"))?;
    Some(String::from_utf8_lossy(part).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::ManuallyDrop;
    use windows::Win32::{
        System::{
            Com::{STGMEDIUM, STGMEDIUM_0},
            Memory::{GMEM_MOVEABLE, GlobalAlloc},
        },
        UI::Shell::SHCreateDataObject,
    };

    /// The shell's own data object, which keeps any format set on it.
    fn data_object(formats: &[(u16, &[u8])]) -> IDataObject {
        unsafe {
            let data: IDataObject = SHCreateDataObject(None, None, None).unwrap();
            for &(format, content) in formats {
                let global = GlobalAlloc(GMEM_MOVEABLE, content.len()).unwrap();
                let locked = GlobalLock(global).cast::<u8>();
                locked.copy_from_nonoverlapping(content.as_ptr(), content.len());
                GlobalUnlock(global).ok();
                let format = FORMATETC {
                    cfFormat: format,
                    ptd: std::ptr::null_mut(),
                    dwAspect: DVASPECT_CONTENT.0,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL.0 as u32,
                };
                let medium = STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 { hGlobal: global },
                    pUnkForRelease: ManuallyDrop::new(None),
                };
                data.SetData(&format, &medium, true).unwrap();
            }
            data
        }
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn cf_html(fragment: &str) -> Vec<u8> {
        let head = |start: usize, end: usize| {
            format!(
                "Version:0.9\r\nStartFragment:{start:010}\r\nEndFragment:{end:010}\r\n<html><!--StartFragment-->"
            )
        };
        let start = head(0, 0).len();
        let mut block = head(start, start + fragment.len()).into_bytes();
        block.extend_from_slice(fragment.as_bytes());
        block.extend_from_slice(b"<!--EndFragment--></html>\0");
        block
    }

    #[test]
    fn a_dragged_link_gives_url_html_and_text() {
        let url = wide("https://a.example/v?x=1");
        let fragment = "<a href=\"https://a.example/v?x=1\">Caf\u{e9} talk</a>";
        let html = cf_html(fragment);
        let text = wide("Caf\u{e9} talk");
        let format = |name: PCWSTR| unsafe { RegisterClipboardFormatW(name) } as u16;
        let data = data_object(&[
            (format(w!("UniformResourceLocatorW")), &url),
            (format(w!("HTML Format")), &html),
            (CF_UNICODETEXT.0, &text),
        ]);
        let links = dragged_links(&data).unwrap();
        assert_eq!(links.url.as_deref(), Some("https://a.example/v?x=1"));
        assert_eq!(links.html.as_deref(), Some(fragment));
        assert_eq!(links.text, "Caf\u{e9} talk");
    }

    #[test]
    fn a_drag_without_text_or_link_gives_nothing() {
        assert_eq!(dragged_links(&data_object(&[])), None);
    }

    #[test]
    fn html_offsets_outside_the_block_are_refused() {
        let bad = [
            "StartFragment:5\r\nEndFragment:999999\r\n<a>",
            "StartFragment:40\r\nEndFragment:2\r\n<a>",
            "StartFragment:-1\r\nEndFragment:99999999999999999999999\r\n<a>",
            "<a href=x>",
        ];
        for block in bad {
            assert_eq!(html_fragment(block.as_bytes()), None, "{block}");
        }
        // an offset inside a character is replaced, never a panic
        let cut = "StartFragment:42\r\nEndFragment:43\r\n<!-- -->\u{e9}";
        assert_eq!(html_fragment(cut.as_bytes()).as_deref(), Some("\u{fffd}"));
    }
}
