//! The apps that open web pages, whose windows can be private ones.
//!
//! macOS knows which apps the user can choose as their browser. Those that are listed here count as
//! browsers without its word, such as one that runs from a folder for temporary files.

/// The bundle identifier of each, without what a beta or another edition of it adds.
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

/// Whether an app is a browser. `openers` are the apps that open web pages, as macOS says. A page that
/// a browser installed as an app of its own is none: it opens in no private window.
pub(crate) fn is_one(bundle_id: &str, openers: &[String]) -> bool {
    let is_it = |id: &str| id.eq_ignore_ascii_case(bundle_id);
    openers.iter().any(|opener| is_it(opener)) && !is_it(TERMINAL) || is_known(bundle_id)
}

fn is_known(bundle_id: &str) -> bool {
    BROWSERS.iter().any(|browser| {
        let edition = bundle_id
            .get(..browser.len())
            .filter(|start| start.eq_ignore_ascii_case(browser))
            .and_then(|_| bundle_id.get(browser.len()..));
        edition.is_some_and(|rest| rest.is_empty() || is_edition(rest))
    })
}

/// Whether this at the end of a browser's identifier names an edition of it.
fn is_edition(rest: &str) -> bool {
    rest.starts_with('.') && !rest.starts_with(".app.")
}

#[cfg(test)]
mod tests {
    use super::is_one;

    #[test]
    fn editions_of_a_browser_count_and_the_apps_it_made_do_not() {
        for (id, is) in [
            ("com.google.Chrome", true),
            ("com.google.Chrome.canary", true),
            ("com.google.chrome.for.testing", true),
            ("com.google.Chrome.app.fmgjjmmmlfnkbppncabfkddbjimcfncm", false),
            ("com.google.ChromeRemoteDesktop", false),
            ("com.microsoft.edgemac.Dev", true),
            ("com.apple.Safari", true),
            ("com.apple.SafariTechnologyPreview", true),
            ("com.apple.TextEdit", false),
            ("", false),
        ] {
            assert_eq!(is_one(id, &[]), is, "{id}");
        }
    }

    /// These are what macOS 15 says of Helium, a browser that few people have, and of iTerm2.
    #[test]
    fn an_app_that_opens_web_pages_counts_unless_it_is_a_terminal() {
        let openers = ["com.apple.Safari", "net.imput.helium", "com.googlecode.iterm2"];
        let openers = openers.map(str::to_owned);
        for (id, is) in [
            ("net.imput.helium", true),
            ("net.imput.Helium", true),
            ("net.imput", false),
            ("com.googlecode.iterm2", false),
            ("com.apple.Safari", true),
            ("com.google.Chrome", true),
            ("com.apple.TextEdit", false),
        ] {
            assert_eq!(is_one(id, &openers), is, "{id}");
        }
    }
}
