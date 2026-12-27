//! The apps that open web pages, and which of their windows may be private ones.
//!
//! Neither the window server nor Accessibility says that a window is a private one. Its browser does, in
//! the title and in the user's language. So every window of a browser counts as one until its title shows
//! that it is none.

use std::sync::Arc;

use eileen_contracts::desktop::sanitize;

use crate::ffi::SaidWindow;

/// The bundle identifier of each browser, without what a beta or another edition of it adds. macOS knows
/// which apps the user can choose as their browser. Those that are listed here count without its word,
/// such as one that runs from a folder for temporary files.
const BROWSERS: [&str; 29] = [
    "ai.perplexity.comet",
    "app.zen-browser.zen",
    "com.apple.Safari",
    "com.apple.SafariTechnologyPreview",
    "com.brave.Browser",
    "com.duckduckgo.macos.browser",
    "com.duckduckgo.mobile.ios",
    "com.google.Chrome",
    "com.kagi.kagimacOS",
    "com.microsoft.edgemac",
    "com.naver.Whale",
    "com.openai.atlas",
    "com.operasoftware.Opera",
    "com.operasoftware.OperaAir",
    "com.operasoftware.OperaDeveloper",
    "com.operasoftware.OperaGX",
    "com.operasoftware.OperaNext",
    "com.vivaldi.Vivaldi",
    "company.thebrowser.Browser",
    "company.thebrowser.dia",
    "net.mullvad.mullvadbrowser",
    "net.waterfox.waterfox",
    "one.ablaze.floorp",
    "org.chromium.Chromium",
    "org.chromium.Thorium",
    "org.mozilla.firefox",
    "org.mozilla.firefoxdeveloperedition",
    "org.mozilla.librewolf",
    "org.torproject.torbrowser",
];

/// iTerm2 opens web pages too. It is a terminal, and its windows are named after what runs there.
const TERMINAL: &str = "com.googlecode.iterm2";

/// The browsers that write their own name after the page's title, with the last word of that name.
const NAMED: [(&str, &str); 3] = [
    ("com.brave.Browser", "Brave"),
    ("com.google.Chrome", "Chrome"),
    ("com.microsoft.edgemac", "Edge"),
];

/// Where the words of Safari are. An update of it comes with words of its own, and the older ones stay.
pub(crate) const SAFARI: [&str; 4] = [
    "/System/Volumes/Preboot/Cryptexes/App/System/Library/StagedFrameworks/Safari/Safari.framework",
    "/System/Volumes/Preboot/Cryptexes/App/System/Library/PrivateFrameworks/Safari.framework",
    "/System/Library/StagedFrameworks/Safari/Safari.framework",
    "/System/Library/PrivateFrameworks/Safari.framework",
];

/// What Safari calls the title of a private window among its words, which is that title in English.
pub(crate) const PRIVATE_TITLE: &str = "%@, Private Browsing";

/// How the windows of a browser show that they are not private.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Browser {
    /// Nobody knows how.
    Other,
    /// The browser's own name follows the page's title, and this is the last word of it. In a private
    /// window, or in one of a guest, a word for that comes next, in brackets. In any other one the title
    /// ends there, or a dash or a colon and the name of the user's profile come next.
    Named(&'static str),
    /// The title is the page's own, with one of these around it in a private window.
    Marked(Arc<[Mark]>),
}

impl Browser {
    /// The browser that an app is, or nothing when it is none. `openers` are the apps that open web
    /// pages, as macOS says. `marks` tells how Safari marks a private window.
    pub(crate) fn find(
        bundle_id: &str,
        openers: &[String],
        marks: impl FnOnce() -> Arc<[Mark]>,
    ) -> Option<Self> {
        // A beta has more words in its name, and some languages put them around it or bend it. So nobody
        // knows how its windows show it.
        if is_same(bundle_id, "com.apple.Safari") {
            return Some(Self::Marked(marks()));
        }
        let named = NAMED.iter().find(|(browser, _)| is_same(bundle_id, browser));
        named
            .map(|(_, name)| Self::Named(name))
            .or_else(|| is_one(bundle_id, openers).then_some(Self::Other))
    }

    /// Whether a window of it may be a private one, for all that its title says.
    pub(crate) fn may_be_private(&self, window: &SaidWindow) -> bool {
        /// In bytes. A title of this length can have lost its end, which is where a browser writes.
        const CUT: usize = 1 << 16;
        /// How the identifier of a window with pages begins. What Safari shows to a developer, or its
        /// settings, is in windows of other kinds, whose titles have no mark.
        const PAGES: &str = "SafariWindow?";
        /// What stands between a browser's name and the user's profile, in one language or another.
        const APART: [&str; 5] = [": ", " - ", " \u{2013} ", " \u{2014} ", "\u{A0}\u{2014} "];
        /// Brave's word for a guest in Mongolian, the only one that stands before the page's title.
        const GUEST: &str = "(Зочин)";
        /// Edge's name for it, which it has in every language, wherever it puts it.
        const PRIVATE: &str = "InPrivate";
        let title = sanitize(&window.title, usize::MAX);
        let title = title.get().trim();
        let is_ordinary = match self {
            Self::Other => false,
            Self::Named(name) => title.rsplit_once(name).is_some_and(|(page, rest)| {
                // Some languages have quotation marks around the name. A tool for developers shows an
                // address instead, which can end in that name but has no space before it.
                let is_a_word = page.ends_with(|c: char| c.is_whitespace() || is_quote(c));
                let rest = rest.trim_start_matches(is_quote);
                let is_last = rest.is_empty() || APART.iter().any(|apart| rest.starts_with(apart));
                is_a_word && is_last && !page.starts_with(GUEST) && !rest.contains(PRIVATE)
            }),
            Self::Marked(marks) => {
                window.identifier.starts_with(PAGES)
                    && !title.is_empty()
                    && !marks.is_empty()
                    && !marks.iter().any(|mark| mark.is_on(title))
            }
        };
        !is_ordinary || window.title.len() >= CUT
    }
}

const fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\u{201C}'..='\u{201F}' | '\u{AB}' | '\u{BB}')
}

/// Whether an app is a browser. A page that a browser installed as an app of its own is none: it opens
/// in no private window.
fn is_one(bundle_id: &str, openers: &[String]) -> bool {
    let is_opener = openers.iter().any(|opener| is_same(bundle_id, opener));
    is_opener && !is_same(bundle_id, TERMINAL)
        || BROWSERS.iter().any(|browser| is_edition(bundle_id, browser))
}

const fn is_same(bundle_id: &str, other: &str) -> bool {
    bundle_id.eq_ignore_ascii_case(other)
}

/// Whether a bundle identifier is that of a browser, or of an edition of it.
fn is_edition(bundle_id: &str, browser: &str) -> bool {
    let rest = bundle_id
        .get(..browser.len())
        .filter(|start| is_same(start, browser))
        .and_then(|_| bundle_id.get(browser.len()..));
    let is_app = |rest: &str| rest.starts_with(".app.") || rest.starts_with(".WebApp.");
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.') && !is_app(rest))
}

/// The marks of a private window, from what Safari has for [`PRIVATE_TITLE`] in each language. There
/// are none when one of them cannot be read, because that one could be the user's.
pub(crate) fn marks(titles: &[String]) -> Arc<[Mark]> {
    // In a language that has no words of its own for it, Safari shows the key.
    let key = titles.first().map(|_| PRIVATE_TITLE);
    let titles = titles.iter().map(String::as_str).chain(key);
    titles.map(Mark::new).collect::<Option<_>>().unwrap_or_default()
}

/// What a browser writes around a page's title in a private window, in one language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mark {
    before: String,
    after: String,
}

impl Mark {
    /// Reads it from such a title, in which a word like `%@` stands for the page's, or gives nothing when
    /// there is no such word.
    pub(crate) fn new(title: &str) -> Option<Self> {
        let title = sanitize(title, usize::MAX);
        let (before, rest) = title.get().trim().split_once('%')?;
        let (_, after) = rest.split_once('@')?;
        Some(Self { before: before.to_owned(), after: after.to_owned() })
    }

    fn is_on(&self, title: &str) -> bool {
        title.starts_with(&self.before) && title.ends_with(&self.after)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Browser, Mark, marks};
    use crate::ffi::SaidWindow;

    fn window(title: &str) -> SaidWindow {
        let identifier = "SafariWindow?IsSecure=false&UUID=F417B2C4".to_owned();
        SaidWindow { title: title.to_owned(), identifier, ..SaidWindow::default() }
    }

    /// Safari, with its words in some of the languages that it has.
    fn safari() -> Browser {
        let titles = [
            "%@, \u{201E}Privates Surfen\u{201C}",
            "\u{200F}%@\u{60C} \u{627}\u{644}\u{62A}\u{635}\u{641}\u{62D} \u{627}\u{644}\u{62E}\u{627}\u{635}",
            "%@ con navegación privada",
            "%@、プライベートブラウズ",
            "ท่องเว็บแบบส่วนตัวเรื่อง%[tt]@",
        ];
        Browser::Marked(marks(&titles.map(str::to_owned)))
    }

    fn no_marks() -> Arc<[Mark]> {
        Arc::default()
    }

    #[test]
    fn editions_of_a_browser_count_and_the_apps_it_made_do_not() {
        let safari = Browser::Marked(Arc::default());
        for (id, browser) in [
            ("com.google.Chrome", Some(Browser::Named("Chrome"))),
            ("com.google.chrome", Some(Browser::Named("Chrome"))),
            ("com.google.Chrome.canary", Some(Browser::Other)),
            ("com.google.chrome.for.testing", Some(Browser::Other)),
            ("com.google.Chrome.app.fmgjjmmmlfnkbppncabfkddbjimcfncm", None),
            ("com.google.ChromeRemoteDesktop", None),
            ("com.microsoft.edgemac", Some(Browser::Named("Edge"))),
            ("com.brave.Browser", Some(Browser::Named("Brave"))),
            ("com.brave.Browser.nightly", Some(Browser::Other)),
            ("com.apple.Safari", Some(safari)),
            ("com.apple.Safari.WebApp.5E8B1A6D-2F0C-4C55-9B57-6C1D1A7A5A10", None),
            ("com.apple.SafariTechnologyPreview", Some(Browser::Other)),
            ("org.mozilla.firefox", Some(Browser::Other)),
            ("com.apple.TextEdit", None),
            ("", None),
        ] {
            assert_eq!(Browser::find(id, &[], no_marks), browser, "{id}");
        }
    }

    /// These are what macOS 15 says of Helium, a browser that few people have, and of iTerm2.
    #[test]
    fn an_app_that_opens_web_pages_counts_unless_it_is_a_terminal() {
        let openers = ["com.google.Chrome", "net.imput.helium", "com.googlecode.iterm2"];
        let openers = openers.map(str::to_owned);
        for (id, browser) in [
            ("net.imput.helium", Some(Browser::Other)),
            ("net.imput.Helium", Some(Browser::Other)),
            ("net.imput", None),
            ("com.googlecode.iterm2", None),
            ("com.google.Chrome", Some(Browser::Named("Chrome"))),
            ("org.mozilla.firefox", Some(Browser::Other)),
            ("com.apple.TextEdit", None),
        ] {
            assert_eq!(Browser::find(id, &openers, no_marks), browser, "{id}");
        }
    }

    /// The titles are those of Chrome, Edge and Brave 159 on macOS 15, seen there or made of the words
    /// that they have for it, in as many languages as they differ in.
    #[test]
    fn what_follows_the_browser_s_name_tells_a_private_window() {
        let (chrome, edge) = (Browser::Named("Chrome"), Browser::Named("Edge"));
        let brave = Browser::Named("Brave");
        for (browser, title) in [
            (&chrome, "Example Domain - Google Chrome"),
            (&chrome, "Example Domain - Google Chrome - Person 1"),
            (&chrome, "Example Domain - Google Chrome \u{2013} Robin (Work)"),
            (&chrome, "Example Domain - Google Chrome \u{2014} Robin"),
            (&chrome, "Example Domain - Google Chrome\u{A0}\u{2014} Robin"),
            (&chrome, "Example Domain - Chrome"),
            (&chrome, "Example Domain\u{2013} \u{201E}Google Chrome\u{201C}"),
            (&chrome, "\u{200E}Example Domain - Google Chrome - Robin\u{200E}"),
            (&chrome, "How to browse in private (Incognito) - Google Chrome"),
            (&edge, "Example Domain - Microsoft Edge"),
            (&edge, "Example Domain: Microsoft Edge"),
            (&edge, "Example Domain \u{200F}- Microsoft Edge"),
            (&edge, "Example Domain - Microsoft Edge - Profile 2"),
            (&edge, "Example Domain \u{200F}- Microsoft Edge\u{200F} - Profile 2"),
            (&brave, "Example Domain -- Brave"),
            (
                &brave,
                "\u{201E}Example Domain\u{201C} \u{2013} \u{201E}Brave\u{201C} \u{2013} Robin",
            ),
            (&brave, "Example Domain: Brave: Robin"),
        ] {
            assert!(!browser.may_be_private(&window(title)), "{title}");
        }
        for (browser, title) in [
            (&chrome, "Untitled - Google Chrome (Incognito)"),
            (&chrome, "Example Domain - Google Chrome (Guest)"),
            (&chrome, "Example Domain - Google Chrome（シークレット モード）"),
            (&chrome, "Example Domain - Google Chrome(ছদ্মবেশী)"),
            (
                &chrome,
                "\u{201E}Example Domain\u{2013} \u{201E}Google Chrome\u{201C}\u{201C} (Inkognito)",
            ),
            (&chrome, "Google Chrome - News - Google Chrome (Incognito)"),
            (&edge, "Example Domain \u{200F}- Microsoft Edge\u{200F} (InPrivate)"),
            (&edge, "Example Domain - Microsoft Edge - InPrivate"),
            (&brave, "Example Domain - Brave (Private)"),
            (&brave, "(Зочин) Example Domain - Brave"),
            // A page in a window without the browser's name, a tool for developers, and no title yet.
            (&chrome, "Example Domain (Guest)"),
            (&chrome, "DevTools - example.com/"),
            (&chrome, "DevTools - example.com/Google_Chrome"),
            (&chrome, ""),
        ] {
            assert!(browser.may_be_private(&window(title)), "{title}");
        }
    }

    /// The titles are those of Safari on macOS 15 and 26, and of its words in a language that has them
    /// before the page's title.
    #[test]
    fn a_mark_around_the_page_s_title_tells_a_private_window_of_safari() {
        let safari = safari();
        for title in ["Start Page", "Startseite", "Private Browsing, explained", "100 % @ home"] {
            assert!(!safari.may_be_private(&window(title)), "{title}");
        }
        for title in [
            "Example Domain, Private Browsing",
            "Startseite, \u{201E}Privates Surfen\u{201C}",
            "\u{200F}Example\u{60C} \u{627}\u{644}\u{62A}\u{635}\u{641}\u{62D} \u{627}\u{644}\u{62E}\u{627}\u{635}",
            "スタートページ、プライベートブラウズ",
            "ท่องเว็บแบบส่วนตัวเรื่องExample Domain",
            "",
        ] {
            assert!(safari.may_be_private(&window(title)), "{title}");
        }
        // A window of another kind has no mark, and one of which nobody knows the marks tells nothing.
        let settings = SaidWindow { identifier: String::new(), ..window("General") };
        assert!(safari.may_be_private(&settings));
        assert!(Browser::Marked(Arc::default()).may_be_private(&window("Start Page")));
    }

    #[test]
    fn a_window_that_tells_nothing_may_be_a_private_one() {
        let chrome = Browser::Named("Chrome");
        assert!(Browser::Other.may_be_private(&window("Example Domain - Browser")));
        // The page can write what it likes, up to where the title is cut.
        let long = format!("{}Google Chrome", "x".repeat(65_523));
        assert!(!chrome.may_be_private(&window(long.get(1..).unwrap())));
        assert!(chrome.may_be_private(&window(&long)));
    }

    #[test]
    fn a_language_whose_mark_cannot_be_read_leaves_none_for_the_others() {
        let german = "%@, \u{201E}Privates Surfen\u{201C}";
        assert_eq!(marks(&[]).len(), 0, "no words of Safari at all");
        assert_eq!(marks(&[german.to_owned()]).len(), 2, "German, and what the others show");
        for title in ["Private Browsing", "100 %", "", "me@example.com"] {
            assert_eq!(marks(&[german, title].map(str::to_owned)).len(), 0, "{title}");
        }
        let everything = Mark::new("%@").unwrap();
        assert!(everything.is_on("Start Page"), "a language without a mark tells nothing");
    }
}
