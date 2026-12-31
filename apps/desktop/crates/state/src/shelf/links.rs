//! The web links in what was handed to the app: a link, marked text with its HTML, or files.
use std::collections::HashSet;
use std::io::Read as _;
use std::path::PathBuf;

use domain::split_urls;
use gpui::ExternalLinks;

/// The most links one offer keeps.
const MAX_LINKS: usize = 500;
/// The longest link, as the bridge allows.
const MAX_URL: usize = 2048;

/// Every web link of `from`: the single link of a dragged link, else those of the text and the
/// HTML's `href`s, without repeats.
pub fn links(from: &ExternalLinks) -> Vec<String> {
    if let Some(url) = &from.url {
        return web(url).into_iter().collect();
    }
    let words = from
        .text
        .split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
        .filter_map(in_word);
    let hrefs = from.html.as_deref().map(hrefs).unwrap_or_default();
    let mut seen = HashSet::new();
    words
        .chain(hrefs.iter().map(String::as_str))
        .filter_map(web)
        .filter(|link| seen.insert(link.clone()))
        .take(MAX_LINKS)
        .collect()
}

/// The links in `.txt`, `.url`, `.list`, `.csv` and `.md` files; other files are skipped.
pub fn file_links(paths: &[PathBuf]) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    for path in paths {
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !["txt", "url", "list", "csv", "md"].contains(&ext.as_str()) {
            continue;
        }
        let mut text = String::new();
        // shortcut: the first MiB of a file is read, links further down are ignored
        let read =
            std::fs::File::open(path).and_then(|file| file.take(1 << 20).read_to_string(&mut text));
        if let Err(error) = read {
            log::warn!(
                "downloads: cannot read dropped file {}: {error}",
                path.display()
            );
            continue;
        }
        for link in split_urls(&text.replace("URL=", " ")).urls {
            if !urls.contains(&link) {
                urls.push(link);
            }
        }
    }
    urls
}

/// `link` as the bridge takes it: http or https, with a host, not too long.
fn web(link: &str) -> Option<String> {
    bridge::clean_url(link)
}

/// The link in a word of prose, without the punctuation around it.
fn in_word(word: &str) -> Option<&str> {
    let lower = word.to_ascii_lowercase();
    let start = [lower.find("http://"), lower.find("https://")]
        .into_iter()
        .flatten()
        .min()?;
    let mut link = &word[start..];
    loop {
        let unpaired = |open, close| link.matches(close).count() > link.matches(open).count();
        let cut = match link.chars().last()? {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' => true,
            ')' => unpaired('(', ')'),
            ']' => unpaired('[', ']'),
            '}' => unpaired('{', '}'),
            _ => false,
        };
        // a long tail of brackets would be quadratic, and no such link passes the length limit
        if !cut || link.len() > MAX_URL {
            return Some(link);
        }
        link = &link[..link.len() - 1];
    }
}

/// The `href` of every `<a>` and `<area>`, in one pass over markup nobody checked.
fn hrefs(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            rest = comment.find("-->").map_or("", |end| &comment[end + 3..]);
            continue;
        }
        let name_end = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        let name = &rest[..name_end];
        let linked = name.eq_ignore_ascii_case("a") || name.eq_ignore_ascii_case("area");
        rest = &rest[name_end..];
        // attributes up to the closing bracket, which a quoted value may hold
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
            if rest.is_empty() || rest.starts_with('>') || rest.starts_with('<') {
                break;
            }
            let key_end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '=' | '>' | '<' | '/'))
                .unwrap_or(rest.len());
            // a stray "=" still moves on
            let (key, after) = rest.split_at(key_end.max(1));
            rest = after.trim_start();
            let Some(value) = rest.strip_prefix('=') else {
                continue;
            };
            let value = value.trim_start();
            let value = match value.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    let inner = &value[1..];
                    // never closed: the rest of the input is not a link
                    let Some(end) = inner.find(quote) else {
                        rest = "";
                        break;
                    };
                    rest = &inner[end + 1..];
                    &inner[..end]
                }
                _ => {
                    let end = value
                        .find(|c: char| c.is_whitespace() || c == '>')
                        .unwrap_or(value.len());
                    rest = &value[end..];
                    &value[..end]
                }
            };
            if linked && key.eq_ignore_ascii_case("href") && value.len() <= 4 * MAX_URL {
                out.push(unescape(value));
            }
        }
    }
    out
}

/// The character references an address can hold.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let read = rest
            .bytes()
            .take(12)
            .position(|b| b == b';')
            .and_then(|end| {
                let name = &rest[1..end];
                let c = match name {
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => {
                        let number = name.strip_prefix('#')?;
                        let code = match number.strip_prefix(['x', 'X']) {
                            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                            None => number.parse().ok()?,
                        };
                        char::from_u32(code)?
                    }
                };
                Some((c, end + 1))
            });
        let (c, used) = read.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[used..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dragged(text: &str, html: Option<&str>, url: Option<&str>) -> Vec<String> {
        links(&ExternalLinks {
            text: text.into(),
            html: html.map(Into::into),
            url: url.map(Into::into),
        })
    }

    #[test]
    fn a_link_is_exactly_that_one() {
        let html = r#"<a href="https://a.com/v"><img src="https://i.com/t.jpg"></a><a href="https://b.com/">x</a>"#;
        assert_eq!(
            dragged("see https://c.com/", Some(html), Some("https://a.com/v")),
            ["https://a.com/v"]
        );
        assert_eq!(dragged("x", None, Some("javascript:alert(1)")), [""; 0]);
    }

    #[test]
    fn marked_text_gives_every_link_of_the_text_and_the_html_once() {
        let html = r#"<p><a href='https://only.html/x?a=1&amp;b=2'>A title</a> <A  class="q>" HREF = https://a.com/one >again</A></p>"#;
        assert_eq!(
            dragged(
                "A title (https://a.com/one), https://en.wikipedia.org/wiki/X_(y). <https://c.com/z>",
                Some(html),
                None,
            ),
            [
                "https://a.com/one",
                "https://en.wikipedia.org/wiki/X_(y)",
                "https://c.com/z",
                "https://only.html/x?a=1&b=2",
            ]
        );
        assert_eq!(dragged("no link here, ftp://x.com/", None, None), [""; 0]);
    }

    #[test]
    fn html_with_other_schemes_and_relative_links_adds_none_of_them() {
        let html = r#"<a href="javascript:alert(1)">a</a><a href="data:text/html,x">b</a>
            <a href="/relative">c</a><a href="../up">d</a><a href="file:///c:/x">e</a>
            <a href="&#106;avascript:alert(2)">f</a><!-- <a href="https://comment.com/"> -->
            <a data-href="https://data.com/">g</a><abbr href="https://abbr.com/">h</abbr>
            <a href="https://ok.com/">i</a><a href="https://unclosed.com/"#;
        assert_eq!(dragged("", Some(html), None), ["https://ok.com/"]);
    }

    #[test]
    fn huge_input_is_bounded_and_long_links_are_dropped() {
        let many: String = (0..20_000)
            .map(|i| format!("<a href=\"https://a.com/{i}\">é</a>"))
            .collect();
        assert_eq!(dragged("", Some(&many), None).len(), MAX_LINKS);
        let long = format!("https://a.com/{}", "x".repeat(MAX_URL));
        assert_eq!(dragged(&long, None, None), [""; 0]);
        assert_eq!(
            dragged(&"<".repeat(1 << 20), Some(&"<a ".repeat(300_000)), None),
            [""; 0]
        );
    }

    /// What X11 and Wayland hand over: a url list, text, and HTML that Firefox writes in UTF-16.
    #[test]
    fn the_unix_forms_give_the_same_links() {
        let link = ExternalLinks::from_unix(
            Some(b"# comment\r\nhttps://a.com/v\r\n"),
            Some(b"A title"),
            None,
        )
        .unwrap();
        assert_eq!(links(&link), ["https://a.com/v"]);
        let wide: Vec<u8> = [0xfeff]
            .into_iter()
            .chain("<a href=\"https://w.com/\">t</a>\0".encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        let marked = ExternalLinks::from_unix(None, Some(b"t"), Some(&wide)).unwrap();
        assert_eq!(
            (marked.url.as_deref(), links(&marked)),
            (None, vec!["https://w.com/".into()])
        );
        assert_eq!(
            ExternalLinks::from_unix(Some(b"file:///tmp/a\r\n"), None, None),
            None
        );
        assert_eq!(
            ExternalLinks::from_unix(None, Some(b"  "), Some(&[0xff, 0xfe, 1])),
            None
        );
    }

    #[test]
    fn files_are_read_as_the_window_reads_them() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            path
        };
        let paths = [
            file("a.URL", "[InternetShortcut]\r\nURL=https://a.com/v\r\n"),
            file("b.md", "x https://b.com/ https://a.com/v"),
            file("c.exe", "https://no.com/"),
            dir.path().join("gone.txt"),
        ];
        assert_eq!(file_links(&paths), ["https://a.com/v", "https://b.com/"]);
    }
}
