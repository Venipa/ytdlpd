//! URL candidates from clipboard text. Read only: this module has no way to write the clipboard.
use crate::deeplink::http_url;

/// At most this many candidates per read.
const LIMIT: usize = 20;

/// Whatever supplies clipboard text. Read only by design.
pub trait ClipboardRead {
    /// Current clipboard text, if any.
    fn text(&self) -> Option<String>;
}

/// What starts with http(s) in the words of `text`, without the punctuation and brackets around it.
/// Not checked yet: see [`http_url`].
pub fn links(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
        .filter_map(|word| {
            let lower = word.to_ascii_lowercase();
            let start = [lower.find("http://"), lower.find("https://")];
            let (before, link) = word.split_at(start.into_iter().flatten().min()?);
            // a closing bracket belongs to it when it closes one inside it (`Rust_(language)`), or
            // when the link goes on after it and does not stand in brackets itself
            let inside = before.ends_with(['(', '[', '{']);
            let last = link.rfind(char::is_alphanumeric)?;
            let mut open = [0; 3];
            let end = link.char_indices().find(|&(at, c)| {
                let Some(kind) = "()[]{}".find(c) else {
                    return false;
                };
                open[kind / 2] += if kind % 2 == 0 { 1 } else { -1 };
                open[kind / 2] < 0 && (inside || at > last)
            });
            let link = &link[..end.map_or(link.len(), |(at, _)| at)];
            Some(link.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'']))
        })
}

/// The http(s) links in `text`, deduplicated.
pub fn candidates(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for link in links(text).filter_map(http_url) {
        if !out.contains(&link) {
            out.push(link);
        }
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

/// Remembers the last clipboard text so reactivating the window offers a link once.
#[derive(Default)]
pub struct Watcher {
    last: Option<String>,
}

impl Watcher {
    /// Called when the window is activated: candidates when the clipboard changed since last time.
    pub fn check(&mut self, clipboard: &dyn ClipboardRead) -> Vec<String> {
        let text = clipboard.text();
        if text == self.last {
            return vec![];
        }
        let found = text.as_deref().map(candidates).unwrap_or_default();
        self.last = text;
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Fake(RefCell<Option<String>>);
    impl ClipboardRead for Fake {
        fn text(&self) -> Option<String> {
            self.0.borrow().clone()
        }
    }

    #[test]
    fn clipboard_candidates() {
        let t = "see (https://a.b/x), and https://a.b/x again\nhttp://c.d/y?z=1 ftp://no javascript:x file:///x plain words";
        assert_eq!(candidates(t), ["https://a.b/x", "http://c.d/y?z=1"]);
        assert_eq!(
            candidates(
                "(https://en.wikipedia.org/wiki/Rust_(language)) https://en.wikipedia.org/wiki/Rust_(language)"
            ),
            ["https://en.wikipedia.org/wiki/Rust_(language)"]
        );
        for wrapped in [
            "(<https://x.y/a>)",
            "(\"https://x.y/a\")",
            "(see https://x.y/a).",
            "https://x.y/a!",
        ] {
            assert_eq!(candidates(wrapped), ["https://x.y/a"], "{wrapped}");
        }
        assert_eq!(candidates("(https://x.y/a_(b))"), ["https://x.y/a_(b)"]);
        // Markdown, and a link that stands against a word
        assert_eq!(
            candidates("**[Video](https://x.y/a)**, Link:https://x.y/b"),
            ["https://x.y/a", "https://x.y/b"]
        );
        assert_eq!(
            candidates("[https://x.y/a](https://x.y/a) (see https://x.y/b)."),
            ["https://x.y/a", "https://x.y/b"]
        );
        // a bracket in the middle of a link that stands alone
        assert_eq!(
            candidates("https://x.y/?q=:)&p=1"),
            ["https://x.y/?q=:)&p=1"]
        );
        assert!(candidates("").is_empty() && candidates("hello world").is_empty());
        let many: String = (0..50).map(|i| format!("https://a.b/{i} ")).collect();
        assert_eq!(candidates(&many).len(), LIMIT);
        // the watcher offers a change once
        let fake = Fake(RefCell::new(Some("https://a.b/1".into())));
        let mut w = Watcher::default();
        assert_eq!(w.check(&fake), ["https://a.b/1"]);
        assert!(w.check(&fake).is_empty());
        *fake.0.borrow_mut() = Some("https://a.b/2".into());
        assert_eq!(w.check(&fake), ["https://a.b/2"]);
    }

    #[test]
    fn clipboard_never_writes() {
        // `ClipboardRead` has no write method; the gpui adapter must not call the write API either.
        // The needle is assembled so this file does not match itself.
        let needle = ["write_to", "_clipboard"].concat();
        for src in [
            include_str!("clipboard.rs"),
            include_str!("../../ytdlpd/src/platform/clipboard.rs"),
        ] {
            assert!(!src.contains(&needle), "clipboard code must not write");
        }
    }
}
