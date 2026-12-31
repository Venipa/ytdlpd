mod link;
mod navigation;

pub use link::Link;
pub use navigation::{Navigation, NavigationEvent};

use gpui::{App, AppContext as _, Entity, Global};

/// One page of settings, in the order the settings side nav lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPage {
    General,
    Downloads,
    Formats,
    Network,
    Browser,
    /// Listed on Windows only: the shelf comes out nowhere else yet.
    Shelf,
    Cookies,
    Rules,
    Tools,
    Appearance,
    Updates,
    About,
}

impl SettingsPage {
    /// Every page of this system, top to bottom.
    pub const ALL: &'static [Self] = Self::listed(cfg!(windows));

    /// The pages of a system; `windows` has the drop shelf.
    const fn listed(windows: bool) -> &'static [Self] {
        const ALL: [SettingsPage; 11] = [
            SettingsPage::General,
            SettingsPage::Downloads,
            SettingsPage::Formats,
            SettingsPage::Network,
            SettingsPage::Browser,
            SettingsPage::Cookies,
            SettingsPage::Rules,
            SettingsPage::Tools,
            SettingsPage::Appearance,
            SettingsPage::Updates,
            SettingsPage::About,
        ];
        const WITH: [SettingsPage; 12] = [
            SettingsPage::General,
            SettingsPage::Downloads,
            SettingsPage::Formats,
            SettingsPage::Network,
            SettingsPage::Browser,
            SettingsPage::Shelf,
            SettingsPage::Cookies,
            SettingsPage::Rules,
            SettingsPage::Tools,
            SettingsPage::Appearance,
            SettingsPage::Updates,
            SettingsPage::About,
        ];
        if windows { &WITH } else { &ALL }
    }

    /// The id the page is announced and stored by.
    pub fn id(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Downloads => "downloads",
            Self::Formats => "formats",
            Self::Network => "network",
            Self::Browser => "browser",
            Self::Shelf => "shelf",
            Self::Cookies => "cookies",
            Self::Rules => "rules",
            Self::Tools => "tools",
            Self::Appearance => "appearance",
            Self::Updates => "updates",
            Self::About => "about",
        }
    }

    /// The Fluent key of the page's name.
    pub fn key(self) -> &'static str {
        match self {
            Self::General => "set-page-general",
            Self::Downloads => "set-page-downloads",
            Self::Formats => "set-page-formats",
            Self::Network => "set-page-network",
            Self::Browser => "set-page-browser",
            Self::Shelf => "set-page-shelf",
            Self::Cookies => "set-page-cookies",
            Self::Rules => "set-page-rules",
            Self::Tools => "set-page-tools",
            Self::Appearance => "set-page-appearance",
            Self::Updates => "set-page-updates",
            Self::About => "set-page-about",
        }
    }

    /// The page an id names.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|page| page.id() == id)
    }
}

/// A page of the app. Frozen at the end of Phase 0a: adding a variant is a contract change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    /// The Getting ready screen shown while the tools are fetched.
    Welcome,
    Downloads,
    Logs,
    Settings(SettingsPage),
}

impl Destination {
    /// Whether the title-bar entry leading to `self` is lit while `other` is open. Every
    /// settings page lights the one Settings entry.
    pub fn same_section(&self, other: &Destination) -> bool {
        (self.in_settings() && other.in_settings()) || self == other
    }

    /// Whether this destination is a settings page.
    pub fn in_settings(&self) -> bool {
        matches!(self, Destination::Settings(_))
    }
}

#[derive(Clone)]
struct Router(Entity<Navigation>);

impl Global for Router {}

/// Starts navigation on `start`.
pub fn init(start: Destination, cx: &mut App) {
    let navigation = cx.new(|_| Navigation::new(start));
    cx.set_global(Router(navigation));
}

/// The navigation entity.
pub fn trail(cx: &App) -> Entity<Navigation> {
    cx.global::<Router>().0.clone()
}

/// Opens `destination`.
pub fn navigate(destination: Destination, cx: &mut App) {
    trail(cx).update(cx, |navigation, cx| navigation.go(destination, cx));
}

/// Replaces the current destination so Back and Forward do not revisit a page that disappeared.
pub fn replace(destination: Destination, cx: &mut App) {
    trail(cx).update(cx, |navigation, cx| navigation.replace(destination, cx));
}

/// Goes back one page.
pub fn back(cx: &mut App) {
    trail(cx).update(cx, |navigation, cx| navigation.back(cx));
}

/// Goes forward one page.
pub fn forward(cx: &mut App) {
    trail(cx).update(cx, |navigation, cx| navigation.forward(cx));
}

/// Opens settings on the page they last showed, or on General the first time.
pub fn open_settings(cx: &mut App) {
    trail(cx).update(cx, |navigation, cx| navigation.open_settings(cx));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_pages_round_trip_and_light_one_entry() {
        for &page in SettingsPage::ALL {
            assert_eq!(SettingsPage::from_id(page.id()), Some(page));
        }
        let a = Destination::Settings(SettingsPage::General);
        let b = Destination::Settings(SettingsPage::About);
        assert!(a.same_section(&b));
        assert!(!a.same_section(&Destination::Logs));
    }

    /// Off Windows the page is nowhere: not in the side bar, not by its id.
    #[test]
    fn the_drop_shelf_page_is_listed_on_windows_only() {
        let with = SettingsPage::listed(true);
        let without = SettingsPage::listed(false);
        let at = with.iter().position(|p| *p == SettingsPage::Shelf);
        assert_eq!(at, Some(5), "next to Browser");
        assert_eq!(with[4], SettingsPage::Browser);
        assert!(!without.contains(&SettingsPage::Shelf));
        assert_eq!(with.len(), without.len() + 1);
        let here = SettingsPage::from_id("shelf");
        assert_eq!(here.is_some(), cfg!(windows));
    }
}
