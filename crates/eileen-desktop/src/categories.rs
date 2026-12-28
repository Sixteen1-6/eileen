//! App and site categories (BUILD.md section 2.6): which windows are mail, chat or social apps,
//! terminals, system tools, recorders or browsers, from `app-categories.toml`, the data file
//! compiled into this crate.
//!
//! A window matches an `[[app]]` entry when its process name, its window class or the name that its
//! system knows the app by is listed. That name is a package family on Windows (an AUMID's part
//! before `!`). On macOS it is a bundle identifier, and one that is listed covers those that go on
//! from it after a dot too: a beta of the app, or a web page that a browser installed as an app of
//! its own, which is that browser's page. All are compared without regard to ASCII case and process
//! names with or without `.exe`; an entry with `titles` also needs the window's whole title to be
//! one of them. The first matching entry gives the category.
//!
//! A browser window's category is its page's: the site whose hosts, or their subdomains, hold
//! the host from the address bar; when the host is unknown or on no listed site, the site the
//! page names in its title. A title is split into segments at the
//! separators sites and browsers use (` - `, ` | `, ` / `, ` · `, ` • ` and the dashes), an
//! unread count such as `(3) ` or `• `, and Edge's ` and 3 more pages` for a window of several
//! tabs, are dropped from each, and the rightmost segment that names a site
//! wins, so the browser's own name at the end never matches and an e-mail subject earlier in a
//! Gmail title does not either. A page of no listed site is [`Category::Browser`]. A title can
//! name a site the page is not on, which only makes the page's input stricter, never looser. It
//! counts beside a known host because an edit the user leaves in the address bar reads as a host
//! too: Chromium and Firefox keep it after the bar loses focus, and the page is still the site.
//!
//! The Settings app's window is always titled "Settings", so its security pages are found by the
//! headings of the page's breadcrumb, which the caller reads over UI Automation: a page below a
//! security page, such as Privacy & security's Camera page, counts too
//! ([`AppCategories::is_security_settings_page`]). The Settings window is found by process or by
//! package, since its top-level window belongs to `ApplicationFrameHost.exe`
//! ([`AppCategories::is_settings`]).

use eileen_contracts::desktop::{WindowInfo, sanitize};
use serde::Deserialize;

use crate::selection::is_visible;

/// The data file, as compiled in.
const BUILTIN: &str = include_str!("../app-categories.toml");

/// The separators a title is split at: space, hyphen, space; the vertical bar; the slash; the
/// middle dot; the bullet; and the en and em dashes, written as escapes (house style keeps the
/// dashes themselves out of source files).
const SEPARATORS: [&str; 7] =
    [" - ", " | ", " / ", " \u{b7} ", " \u{2022} ", " \u{2013} ", " \u{2014} "];

/// What kind of app a window belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    /// A mail app or web mail.
    Mail,
    /// A chat app or web chat.
    Chat,
    /// A social network.
    Social,
    /// A terminal or console.
    Terminal,
    /// The Run dialog, the registry editor, Task Manager or Windows Security. On macOS and Linux, a
    /// tool that can change the system, run a script or show the user's passwords, or the system's
    /// question whether an app may do something.
    System,
    /// A screen recorder.
    Recorder,
    /// A browser page of no listed site.
    Browser,
}

impl Category {
    /// Whether Enter, Ctrl+Enter or a send-like click here can send a message to other people:
    /// mail, chat and social.
    #[must_use]
    pub const fn sends_messages(self) -> bool {
        matches!(self, Self::Mail | Self::Chat | Self::Social)
    }
}

/// Why the categories file is not usable.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CategoriesError {
    /// It is not TOML of the expected shape.
    #[error("app-categories.toml does not parse: {0}")]
    Parse(String),
    /// An entry breaks a rule of the format.
    #[error("app-categories.toml entry {entry:?}: {reason}")]
    Invalid {
        /// The entry's name.
        entry: String,
        /// The rule it breaks.
        reason: &'static str,
    },
}

/// The facts about a window that decide its category, borrowed from the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WindowFacts<'a> {
    /// The process name, such as `OUTLOOK.EXE`.
    pub process: &'a str,
    /// What its system knows the app by, when it does: the AUMID of a packaged app on Windows, a
    /// bundle identifier on macOS.
    pub app_id: Option<&'a str>,
    /// The window class.
    pub class: &'a str,
    /// The window title.
    pub title: &'a str,
    /// A browser window's page host from its address bar, when it could be read.
    pub url_host: Option<&'a str>,
}

impl<'a> WindowFacts<'a> {
    /// The facts of a window from `DesktopState`, with what its system knows the app by.
    #[must_use]
    pub fn of(window: &'a WindowInfo, app_id: Option<&'a str>) -> Self {
        Self {
            process: &window.process,
            app_id,
            class: &window.class,
            title: window.title.get(),
            url_host: window.url_host.as_ref().map(|host| host.get().as_str()),
        }
    }
}

/// The file's shape.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    app: Vec<AppEntry>,
    #[serde(default)]
    site: Vec<SiteEntry>,
    settings: SettingsEntry,
}

/// One `[[app]]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct AppEntry {
    name: String,
    category: Category,
    #[serde(default)]
    processes: Vec<String>,
    #[serde(default)]
    packages: Vec<String>,
    #[serde(default)]
    classes: Vec<String>,
    #[serde(default)]
    titles: Vec<String>,
}

/// One `[[site]]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct SiteEntry {
    name: String,
    category: Category,
    #[serde(default)]
    hosts: Vec<String>,
    #[serde(default)]
    titles: Vec<String>,
}

/// `[settings]`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsEntry {
    processes: Vec<String>,
    #[serde(default)]
    packages: Vec<String>,
    security_pages: Vec<String>,
}

/// The categories, read and checked, with every name folded for matching.
#[derive(Debug, Clone)]
pub struct AppCategories {
    apps: Vec<AppEntry>,
    sites: Vec<SiteEntry>,
    settings: SettingsEntry,
}

impl AppCategories {
    /// The categories compiled into this crate.
    pub fn builtin() -> Result<Self, CategoriesError> {
        Self::from_toml(BUILTIN)
    }

    /// Categories from the text of a categories file.
    pub fn from_toml(text: &str) -> Result<Self, CategoriesError> {
        let file: File =
            toml::from_str(text).map_err(|error| CategoriesError::Parse(error.to_string()))?;
        let mut apps = file.app;
        for app in &mut apps {
            let invalid = |reason| CategoriesError::Invalid { entry: app.name.clone(), reason };
            if app.processes.is_empty() && app.packages.is_empty() && app.classes.is_empty() {
                return Err(invalid("names no process, package or class"));
            }
            for process in &mut app.processes {
                *process = check_name(process)
                    .ok_or_else(|| invalid("a process name is a path or empty"))?;
            }
            for name in app.packages.iter_mut().chain(&mut app.classes).chain(&mut app.titles) {
                if name.trim().is_empty() {
                    return Err(invalid("a package, class or title is empty"));
                }
            }
            fold_all(&mut app.packages);
            fold_all(&mut app.classes);
        }
        let mut sites = file.site;
        for site in &mut sites {
            let invalid = |reason| CategoriesError::Invalid { entry: site.name.clone(), reason };
            if !site.category.sends_messages() {
                return Err(invalid("a site is mail, chat or social"));
            }
            if site.hosts.is_empty() {
                return Err(invalid("a site names no host"));
            }
            for host in &mut site.hosts {
                *host =
                    check_host(host).ok_or_else(|| invalid("a host is not a bare host name"))?;
            }
            if site.titles.iter().any(|title| title.trim().is_empty()) {
                return Err(invalid("a title is empty"));
            }
            for title in &mut site.titles {
                *title = title.trim().to_lowercase();
            }
        }
        let mut settings = file.settings;
        for process in &mut settings.processes {
            *process = check_name(process).ok_or_else(|| CategoriesError::Invalid {
                entry: "settings".to_owned(),
                reason: "a process name is a path or empty",
            })?;
        }
        fold_all(&mut settings.packages);
        for page in &mut settings.security_pages {
            *page = page.trim().to_lowercase();
        }
        Ok(Self { apps, sites, settings })
    }

    /// The category of a window, or `None` for an app the file does not list.
    #[must_use]
    pub fn classify(&self, window: &WindowFacts<'_>) -> Option<Category> {
        let app = self.app(window)?;
        if app.category != Category::Browser {
            return Some(app.category);
        }
        Some(self.site_category(window).unwrap_or(Category::Browser))
    }

    /// Whether the window is a browser's, whatever page it shows.
    #[must_use]
    pub fn is_browser(&self, window: &WindowFacts<'_>) -> bool {
        self.app(window).is_some_and(|app| app.category == Category::Browser)
    }

    fn app(&self, window: &WindowFacts<'_>) -> Option<&AppEntry> {
        let process = process_key(window.process);
        let package = package_key(window.app_id);
        let class = window.class.to_ascii_lowercase();
        self.apps.iter().find(|app| {
            let named = app.processes.contains(&process)
                || package.as_ref().is_some_and(|package| names(&app.packages, package))
                || app.classes.contains(&class);
            named && (app.titles.is_empty() || app.titles.iter().any(|t| t == window.title))
        })
    }

    /// Whether a process of the recorder category runs under this name.
    #[must_use]
    pub fn is_recorder(&self, process: &str) -> bool {
        let process = process_key(process);
        self.apps
            .iter()
            .any(|app| app.category == Category::Recorder && app.processes.contains(&process))
    }

    /// Whether the window is the Settings app's, by its process or its package.
    #[must_use]
    pub fn is_settings(&self, window: &WindowFacts<'_>) -> bool {
        self.settings.processes.contains(&process_key(window.process))
            || package_key(window.app_id)
                .is_some_and(|package| names(&self.settings.packages, &package))
    }

    /// Whether a Settings page is a security page or below one: any heading of its breadcrumb,
    /// from the top, names a security page.
    #[must_use]
    pub fn is_security_settings_page<'h>(
        &self,
        breadcrumb: impl IntoIterator<Item = &'h str>,
    ) -> bool {
        breadcrumb
            .into_iter()
            .any(|heading| self.settings.security_pages.contains(&heading.trim().to_lowercase()))
    }

    /// A browser page's site category: by host when the host is on a listed site, else by
    /// title.
    fn site_category(&self, window: &WindowFacts<'_>) -> Option<Category> {
        let host =
            window.url_host.map(|host| host.trim().trim_end_matches('.').to_ascii_lowercase());
        let by_host = host.filter(|host| !host.is_empty()).and_then(|host| {
            self.sites
                .iter()
                .find(|site| site.hosts.iter().any(|listed| covers(listed, &host)))
                .map(|site| site.category)
        });
        by_host.or_else(|| {
            segments(window.title).into_iter().rev().find_map(|segment| {
                let segment = drop_decorations(segment).to_lowercase();
                self.sites
                    .iter()
                    .find(|site| site.titles.contains(&segment))
                    .map(|site| site.category)
            })
        })
    }
}

/// A process name as the file and the matcher compare it: lower case, without `.exe`, and without
/// what nobody sees, so that two names that read the same are the same.
pub(crate) fn process_key(process: &str) -> String {
    let shown = |c: char| if c.is_whitespace() { Some(' ') } else { is_visible(c).then_some(c) };
    let name = sanitize(process, usize::MAX).get().chars().filter_map(shown).collect::<String>();
    let lower = name.trim().to_lowercase();
    if let Some(stem) = lower.strip_suffix(".exe") {
        return stem.to_owned();
    }
    lower
}

/// What a list of `packages` has of an app, folded: the package family of an AUMID (its part before
/// `!`), or a whole bundle identifier.
pub(crate) fn package_key(app_id: Option<&str>) -> Option<String> {
    app_id.and_then(|id| id.split('!').next()).map(|name| name.trim().to_ascii_lowercase())
}

/// Whether one of the listed packages is this one, or a bundle identifier that this one goes on from
/// after a dot. No package family has a dot after the publisher's part at its end.
fn names(packages: &[String], package: &str) -> bool {
    packages.iter().any(|listed| {
        package.strip_prefix(listed).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    })
}

/// A listed process name, folded, or `None` when it is empty or a path.
fn check_name(name: &str) -> Option<String> {
    let key = process_key(name);
    (!key.is_empty() && !key.contains(['/', '\\'])).then_some(key)
}

/// A listed host, folded, or `None` when it is not a bare host name.
fn check_host(host: &str) -> Option<String> {
    let host = host.trim().to_ascii_lowercase();
    let bare = !host.is_empty()
        && host.split('.').all(|label| !label.is_empty())
        && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    bare.then_some(host)
}

/// Folds every name to ASCII lower case.
fn fold_all(names: &mut [String]) {
    for name in names {
        *name = name.trim().to_ascii_lowercase();
    }
}

/// Whether the listed host covers `host`: the same host, or a subdomain of it.
fn covers(listed: &str, host: &str) -> bool {
    host.strip_suffix(listed).is_some_and(|front| front.is_empty() || front.ends_with('.'))
}

/// A title's segments, left to right, split at every separator in one pass.
pub(crate) fn segments(title: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut start, mut index) = (0, 0);
    while let Some(tail) = title.get(index..).filter(|tail| !tail.is_empty()) {
        if let Some(separator) = SEPARATORS.iter().find(|separator| tail.starts_with(**separator)) {
            parts.push(title.get(start..index).unwrap_or_default().trim());
            index += separator.len();
            start = index;
        } else {
            index += tail.chars().next().map_or(1, char::len_utf8);
        }
    }
    parts.push(title.get(start..).unwrap_or_default().trim());
    parts
}

/// A segment without its decorations: a leading unread count such as `(3) ` or a bullet, and
/// the ` and 3 more pages` Edge appends for a window of several tabs.
pub(crate) fn drop_decorations(segment: &str) -> &str {
    let mut segment = segment.trim_start_matches(['\u{2022}', '\u{25cf}', '*', ' ']);
    if let Some(inner) = segment.strip_prefix('(')
        && let Some((count, rest)) = inner.split_once(')')
        && !count.is_empty()
        && count.chars().all(|c| c.is_ascii_digit() || c == '+')
    {
        segment = rest.trim_start();
    }
    if let Some((page, more)) = segment.rsplit_once(" and ")
        && let Some(count) =
            more.strip_suffix(" more pages").or_else(|| more.strip_suffix(" more page"))
        && !count.is_empty()
        && count.chars().all(|c| c.is_ascii_digit())
    {
        segment = page;
    }
    segment.trim()
}

#[cfg(test)]
mod tests;
