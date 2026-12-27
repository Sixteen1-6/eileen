//! Linux's layout of the run-wide lists (docs/LINUX.md section 5): the home folder and the XDG
//! base folders in place of Windows' profile and application data, with the entries the two
//! share read by [`super::RunWide::read`].
//!
//! - **Bases.** `HOME`, and `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME`, each
//!   `.config`, `.local/share` and `.cache` under the home while its variable is unset. The XDG
//!   specification has a relative one ignored, so the default is read then too, and the
//!   variable is named in [`super::RunWide::unread`]. `USERPROFILE`, `APPDATA` and
//!   `LOCALAPPDATA` are not read.
//! - **Both places.** A credential or a browser folder under a base a variable moves is listed
//!   there and at the default. A cache base counts for browsers, whose caches Linux keeps apart
//!   from their profiles.
//! - **Whole folders, but few.** `.config`, `.cache` and `.var/app` are no entries: each holds
//!   far more than keys and browsers, and what no list names is `Elsewhere`, asked about.
//! - **Toolchains.** npm's global modules only where `NPM_CONFIG_PREFIX` puts them, in `lib`,
//!   since a distribution's own prefix is `/usr` or `/usr/local`; the cache base's `uv`.
//! - **WSL.** The Windows user's own folders (`/mnt/c/Users/<name>`) are not listed: nothing in
//!   Linux's environment names that user, so a key there is `Elsewhere`.
//!
//! The entries Windows' lists lack are those of nono's Linux groups (`deny_credentials`,
//! `deny_keychains_linux` and `deny_browser_data_linux` in the file [`super`] names), with
//! Chrome's and Edge's beta and development channels, KDE's wallets, GNOME Web, and the snaps
//! and Flatpaks of the browsers listed ([`HOME_BROWSERS`]). A browser no list names is
//! `Elsewhere`.

use std::ffi::OsString;

use super::{Env, Layout, PROFILE_CREDENTIALS, PathForm, Tool, Var, join, same, under};

/// Credential folders and files under the home, beside those a Windows profile has too.
const HOME_CREDENTIALS: &[&str] = &[
    ".password-store",
    ".1password",
    ".op",
    ".pki",
    ".gcloud",
    ".credentials",
    ".secrets",
    ".keys",
    ".bunfig.toml",
];

/// Credential folders and files under the config base; the shared lists have the others.
const CONFIG_CREDENTIALS: &[&str] = &["op", "bun/bunfig.toml"];

/// The desktops' keyrings, under the data base.
const DATA_CREDENTIALS: &[&str] = &["keyrings", "kwalletd"];

/// Browser folders under the config base and the cache base.
const BROWSERS: &[&str] = &[
    "google-chrome",
    "google-chrome-beta",
    "google-chrome-unstable",
    "chromium",
    "microsoft-edge",
    "microsoft-edge-beta",
    "microsoft-edge-dev",
    "BraveSoftware",
    "vivaldi",
    "opera",
    "mozilla",
    "epiphany",
];

/// Browser folders under the data base.
const DATA_BROWSERS: &[&str] = &["epiphany"];

/// Browser folders under the home: Firefox's own, and what snap and Flatpak keep for a browser.
const HOME_BROWSERS: &[&str] = &[
    ".mozilla",
    "snap/firefox",
    "snap/chromium",
    "snap/brave",
    "snap/opera",
    "snap/vivaldi",
    ".var/app/org.mozilla.firefox",
    ".var/app/com.google.Chrome",
    ".var/app/com.google.ChromeDev",
    ".var/app/org.chromium.Chromium",
    ".var/app/com.brave.Browser",
    ".var/app/com.microsoft.Edge",
    ".var/app/com.microsoft.EdgeDev",
    ".var/app/com.opera.Opera",
    ".var/app/com.vivaldi.Vivaldi",
    ".var/app/org.gnome.Epiphany",
];

/// An XDG base folder.
struct Base {
    default: Option<String>,
    /// Where its variable puts it, when that is another folder.
    moved: Option<String>,
}

impl Base {
    fn read<F: Fn(&str) -> Option<OsString>>(
        env: &mut Env<F>,
        var: &'static str,
        home: Option<&str>,
        name: &str,
    ) -> Self {
        let default = home.map(|home| join(home, name, PathForm::Linux));
        let moved = match env.read(var) {
            Var::Path(path) => Some(path),
            Var::Unset | Var::Unusable => None,
        };
        Self { default, moved }
    }

    /// Where programs keep the folder now.
    fn now(&self) -> Option<&str> {
        self.moved.as_deref().or(self.default.as_deref())
    }

    /// Each place the folder has, once.
    fn places(&self) -> impl Iterator<Item = &str> {
        let default = self.default.as_deref();
        let moved = self.moved.as_deref();
        let other = move |moved: &&str| default.is_none_or(|d| !same(moved, d, PathForm::Linux));
        default.into_iter().chain(moved.filter(other))
    }

    /// `names` in each place the folder has.
    fn under(&self, names: &[&str]) -> Vec<String> {
        self.places().flat_map(|place| under(Some(place), names, PathForm::Linux)).collect()
    }
}

/// Linux's folders: the home's and the XDG base folders'.
pub(super) fn layout<F: Fn(&str) -> Option<OsString>>(env: &mut Env<F>) -> Layout {
    let home = env.path("HOME");
    if home.is_none() {
        env.unread("HOME");
    }
    let home = home.as_deref();
    let config = Base::read(env, "XDG_CONFIG_HOME", home, ".config");
    let data = Base::read(env, "XDG_DATA_HOME", home, ".local/share");
    let cache = Base::read(env, "XDG_CACHE_HOME", home, ".cache");
    let mut credentials = under(home, PROFILE_CREDENTIALS, PathForm::Linux);
    credentials.extend(under(home, HOME_CREDENTIALS, PathForm::Linux));
    credentials.extend(config.under(CONFIG_CREDENTIALS));
    credentials.extend(data.under(DATA_CREDENTIALS));
    credentials.extend(env.path("PASSWORD_STORE_DIR"));
    let mut browser_profiles = under(home, HOME_BROWSERS, PathForm::Linux);
    browser_profiles.extend(config.under(BROWSERS));
    browser_profiles.extend(cache.under(BROWSERS));
    browser_profiles.extend(data.under(DATA_BROWSERS));
    let default = |base: Option<&str>, name| base.map(|base| join(base, name, PathForm::Linux));
    let tools = [
        Tool { var: "CARGO_HOME", default: default(home, ".cargo"), parts: &["registry", "git"] },
        Tool { var: "RUSTUP_HOME", default: default(home, ".rustup"), parts: &["toolchains"] },
        Tool { var: "NPM_CONFIG_PREFIX", default: None, parts: &["lib/node_modules"] },
        Tool { var: "UV_CACHE_DIR", default: default(cache.now(), "uv"), parts: &[] },
    ];
    let bases = home.into_iter().chain([&config, &data, &cache].into_iter().flat_map(Base::places));
    Layout { credentials, browser_profiles, bases: bases.map(str::to_owned).collect(), tools }
}
