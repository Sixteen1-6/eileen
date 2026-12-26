//! The apps that open web pages, whose windows can be private ones.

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

/// Whether an app is a browser. A page that a browser installed as an app of its own is none: it opens
/// in no private window.
pub(crate) fn is_one(bundle_id: &str) -> bool {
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
            assert_eq!(is_one(id), is, "{id}");
        }
    }
}
