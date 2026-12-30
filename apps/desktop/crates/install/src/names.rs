//! Every name by which Windows knows ytdlpd. A build for trials and every debug build has names of
//! its own, so neither ever meets the ytdlpd the owner of this PC uses.

/// The names of one kind of ytdlpd.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Names {
    /// The program folder, the start menu group, the shortcuts and the name in the list of programs.
    pub name: &'static str,
    /// The key of its entry in the list of programs: Inno's, which a 1.1.x install already has.
    pub key: &'static str,
    /// The link scheme Windows hands to it.
    pub scheme: &'static str,
}

/// What an update must never change: an installed ytdlpd would lose its place.
pub const RELEASE: Names = Names {
    name: "ytdlpd",
    key: "{6B1C0E52-3D54-4E0B-9F7A-5A7C3C0F9E21}_is1",
    scheme: "ytdlpd",
};

/// Builds made with `YTDLPD_SETUP_KIND=test`, and debug builds.
pub const TEST: Names = Names {
    name: "ytdlpd Test",
    key: "{7E570000-3D54-4E0B-9F7A-5A7C3C0F9E21}_is1",
    scheme: "ytdlpd-test",
};

const TEST_BUILD: bool =
    matches!(option_env!("YTDLPD_SETUP_KIND"), Some(kind) if matches!(kind.as_bytes(), b"test"));

/// The names of this build.
pub const APP: Names = if TEST_BUILD || cfg!(debug_assertions) {
    TEST
} else {
    RELEASE
};

/// The link scheme the app registers at launch; only a test build has another.
pub const SCHEME: &str = if TEST_BUILD {
    TEST.scheme
} else {
    RELEASE.scheme
};
