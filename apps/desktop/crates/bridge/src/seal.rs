//! One-time cookies: the extension seals them with the pairing key (AES-256-GCM).
use std::fmt;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};

/// A value that must never reach a log: its `Debug` prints a placeholder.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub Arc<str>);

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[hidden]")
    }
}

/// Opens `sealed` (base64 of nonce, ciphertext and tag) with the base64 `key`; `url` is the
/// associated data. `None` when anything about it is wrong.
pub(crate) fn open(key: &str, sealed: &str, url: &str) -> Option<Secret> {
    let key = STANDARD.decode(key).ok()?;
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key).ok()?);
    let mut data = STANDARD.decode(sealed).ok()?;
    let (nonce, rest) = data.split_at_mut_checked(NONCE_LEN)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let text = key
        .open_in_place(nonce, Aad::from(url.as_bytes()), rest)
        .ok()?;
    std::str::from_utf8(text).ok().map(|t| Secret(t.into()))
}

#[cfg(test)]
pub(crate) mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};

    use super::open;

    // made with WebCrypto, the same vector the extension's test uses
    const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
    const URL: &str = "https://www.youtube.com/watch?v=a1b2c3&t=1";
    const TEXT: &str = ".youtube.com\tTRUE\t/\tTRUE\t1900000000\tSID\tsécret-1\nwww.youtube.com\tFALSE\t/\tTRUE\t0\tsess\tx=y\n";
    const SEALED: &str = "oKGio6SlpqeoqaqryGETWDG+YNpMBui+Di6SizWldhnG5RcplT8ftk+bRTHiRnf2/GsXNCxfrat7H/fUdhExPxX+YxE0Kn48wV7m39m1wy589qHp2+urStqLxYrEeM7XtsjhR5d/ylXkdWIQ5znNlo6sALf85g==";

    /// What the extension does, for the tests that need their own text or link.
    pub(crate) fn seal(key: &str, text: &[u8], url: &str) -> String {
        let key = STANDARD.decode(key).unwrap();
        let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key).unwrap());
        let iv = [7u8; 12];
        let mut data = text.to_vec();
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(iv),
            Aad::from(url.as_bytes()),
            &mut data,
        )
        .unwrap();
        STANDARD.encode([&iv[..], &data].concat())
    }

    #[test]
    fn the_webcrypto_vector_opens() {
        let got = open(KEY, SEALED, URL).expect("opens");
        assert_eq!(&*got.0, TEXT);
        assert_eq!(format!("{got:?}"), "[hidden]");
    }

    #[test]
    fn wrong_key_url_or_bytes_are_refused() {
        let other = STANDARD.encode([9u8; 32]);
        assert!(open(&other, SEALED, URL).is_none(), "key");
        assert!(
            open(KEY, SEALED, "https://www.youtube.com/watch?v=a1b2c3").is_none(),
            "url"
        );
        assert!(open(KEY, "not base64!", URL).is_none());
        assert!(open(KEY, "AAAA", URL).is_none(), "shorter than a nonce");
        assert!(open("c2hvcnQ=", SEALED, URL).is_none(), "short key");
        assert!(
            open(KEY, &seal(KEY, &[0xff, 0xfe], URL), URL).is_none(),
            "not text"
        );
    }
}
