//! Which apps are browsers, and which of their windows may be private ones.
//!
//! AT-SPI2 does not say that a window is a private one. Its browser does, in the title and in the
//! user's language. So every window of a browser counts as one until its title shows that it is
//! none, as on macOS (`eileen-desktop-mac`'s `browsers`). A browser that nobody here knows by name
//! is not found; the shared list, in `eileen-desktop`, is not within this crate's reach.

use crate::atspi::NAME_CHARS;

/// The browsers, by the file name of their program, which an edition of one goes on from: `zen-bin`,
/// `brave-browser`. A name that has the word `browser` in it needs no line here.
const BROWSERS: [&str; 38] = [
    "arc",
    "basilisk",
    "brave",
    "chrome",
    "chromium",
    "comet",
    "cromite",
    "dooble",
    "duckduckgo",
    "epiphany",
    "falkon",
    "firefox",
    "floorp",
    "google-chrome",
    "helium",
    "icecat",
    "iridium",
    "konqueror",
    "ladybird",
    "librewolf",
    "luakit",
    "microsoft-edge",
    "midori",
    "msedge",
    "naver-whale",
    "nyxt",
    "opera",
    "orion",
    "palemoon",
    "qutebrowser",
    "seamonkey",
    "surf",
    "thorium",
    "ungoogled-chromium",
    "vivaldi",
    "waterfox",
    "whale",
    "zen",
];

/// How a browser ends the title of a window that is not private.
struct Named {
    /// Its program, as in [`BROWSERS`].
    programs: &'static [&'static str],
    /// Its own name.
    names: &'static [&'static str],
    /// What stands between the page's title and that name.
    apart: &'static [&'static str],
}

/// The browsers whose private titles were read in every language that has one: none ends in what is
/// given here but [`CZECH`]'s. Firefox writes the private title after the same dash, and in
/// some languages it ends in the browser's name with other words before it. Chromium puts a word in
/// brackets last. Edge is not here, since it puts its mark before its name.
const NAMED: [Named; 2] = [
    Named { programs: &["firefox"], names: &["Mozilla Firefox"], apart: &[" \u{2014} "] },
    // Chromium's own program is called `chrome` too.
    Named {
        programs: &["chrome", "chromium", "google-chrome"],
        names: &["Google Chrome", "Chromium"],
        apart: &[" - ", " \u{2013} ", " \u{2014} "],
    },
];

/// What a Czech Firefox writes before the dash and its name in a private window, where its name
/// comes without the cases of the language.
const CZECH: &str = "Anonymní prohlížení";

/// Whether a window of the app whose program is `process` may be a private browser window, for all
/// that its `title` says: `title` is as the client keeps it, at most [`NAME_CHARS`] characters.
pub(crate) fn may_be_private(process: &str, title: &str) -> bool {
    let process = process.to_ascii_lowercase();
    if !process.contains("browser") && !BROWSERS.iter().any(|browser| is_one(&process, browser)) {
        return false;
    }
    // The browser writes at the end of a title, which a longer one has lost.
    let is_whole = title.chars().count() < NAME_CHARS;
    let known = NAMED.iter().find(|named| named.programs.iter().any(|one| is_one(&process, one)));
    let is_ordinary = known.is_some_and(|known| known.names_itself_last(title));
    !(is_whole && is_ordinary)
}

impl Named {
    /// Whether `title` is one of its names alone, or ends in one with the page's title before it.
    fn names_itself_last(&self, title: &str) -> bool {
        self.names.iter().filter_map(|name| title.strip_suffix(name)).any(|page| {
            let page = if page.is_empty() {
                Some(page)
            } else {
                self.apart.iter().find_map(|apart| page.strip_suffix(apart))
            };
            page.is_some_and(|page| !page.ends_with(CZECH))
        })
    }
}

/// Whether `process` is `browser`'s program, or that of an edition of it.
fn is_one(process: &str, browser: &str) -> bool {
    let rest = process.strip_prefix(browser);
    rest.is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::{NAME_CHARS, may_be_private};

    #[test]
    fn a_browser_is_known_by_its_program_and_its_editions() {
        for browser in [
            "firefox-esr",
            "Firefox",
            "zen-bin",
            "brave-browser",
            "yandex_browser",
            "whale",
            "naver-whale-stable",
            "ungoogled-chromium",
        ] {
            assert!(may_be_private(browser, "News"), "{browser}");
        }
        for other in ["nautilus", "chromecast", "archive", "thunderbird", "surface", "whalebird"] {
            assert!(!may_be_private(other, "Private Browsing"), "{other} opens no private window");
        }
    }

    #[test]
    fn a_title_that_may_have_lost_its_end_shows_nothing() {
        // The page writes what looks like the browser's end right where the client cuts.
        let end = " \u{2014} Mozilla Firefox";
        let title = |chars: usize| "x".repeat(chars - end.chars().count()) + end;
        assert!(!may_be_private("firefox", &title(NAME_CHARS - 1)), "whole");
        assert!(may_be_private("firefox", &title(NAME_CHARS)), "perhaps cut");
    }
}
