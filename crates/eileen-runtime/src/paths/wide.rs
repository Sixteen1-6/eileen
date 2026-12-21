//! The folders every session's [`PathScope`] shares (BUILD.md section 2.12's `Toolchain`,
//! `Credential` and `BrowserProfile` classes), read once when `eileen run` starts: the
//! harness's `SessionGrounds` holds only what one session's job has, and `eileen-cli` adds
//! these when it registers the session.
//!
//! - **Where they come from.** [`RunWide::read`] takes the process's environment as a function,
//!   so the lists are pure and tested on every OS: the user's profile (`USERPROFILE`), roaming
//!   and local application data (`APPDATA`, `LOCALAPPDATA`), and the variables a tool reads to
//!   move its own folder (`CARGO_HOME`, `GH_CONFIG_DIR` and the others below). The layout is
//!   Windows's; Linux's names wait for WP10.
//! - **Errs toward more.** A credential or browser folder a variable moves is listed both where
//!   the variable points and where the tool keeps it by default, since a file can be left in
//!   either. A toolchain folder, whose class is the one that lowers a tier, is listed only where
//!   the tool keeps it now.
//! - **What is left out.** A base variable that is unset, or not a full drive or share path,
//!   gives no entry and is named in [`RunWide::unread`] for the caller to log, since one entry
//!   that is not a full path would make every path `Unknown` or tier 3 (see the classifier's
//!   module doc). A credential the list does not name reads as `Elsewhere`.
//! - **Final paths.** The classifier compares final paths, so [`RunWide::finals`] adds each
//!   folder's final path through the platform's `PathProbe`: beside the written one for the
//!   tier 3 lists, in its place for the toolchains. A folder the probe cannot read keeps its
//!   written form.
//!
//! Prior art read: nono's built-in policy (`crates/nono-cli/data/policy.json` at commit
//! 2568fb93bb, groups `deny_credentials`, `deny_browser_data_linux` and `_macos`,
//! `rust_runtime`, `node_runtime`), which lists the same kinds of folders for macOS and Linux
//! but none for Windows, and gives every folder one spelling under the home folder. Eileen
//! takes its credential list and adds Windows's own stores (DPAPI keys, the Credential Manager
//! folders, `_netrc`), the vendor CLIs' credential files, the folders each variable moves a
//! tool to as well as its default, and every channel of each Chromium browser, and matches
//! each by its final path as well as its spelling.

use std::ffi::OsString;

use eileen_platform::{Deadline, PathProbe};

use super::{Parsed, PathScope};

/// The run-wide lists of one run, with the variables that could not be used.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RunWide {
    /// Toolchain folders: the cargo registry and git checkouts, rustup's toolchains, npm's
    /// global modules, uv's cache.
    pub toolchains: Vec<String>,
    /// Credential stores, folders and files.
    pub credentials: Vec<String>,
    /// Browser profile folders.
    pub browser_profiles: Vec<String>,
    /// The variables that were unset or not a full path where a list needed one.
    pub unread: Vec<&'static str>,
}

/// Shows how much it holds and which variables it could not use, and no path.
impl std::fmt::Debug for RunWide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunWide")
            .field("toolchains", &self.toolchains.len())
            .field("credentials", &self.credentials.len())
            .field("browser_profiles", &self.browser_profiles.len())
            .field("unread", &self.unread)
            .finish()
    }
}

/// Credential folders and files under the user's profile.
const PROFILE_CREDENTIALS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".git-credentials",
    ".netrc",
    "_netrc",
    ".npmrc",
    ".pypirc",
    ".vault-token",
    ".terraform.d",
    ".config\\gh",
    ".config\\gcloud",
    ".config\\op",
    ".cargo\\credentials",
    ".cargo\\credentials.toml",
    ".claude\\.credentials.json",
    ".codex\\auth.json",
];

/// Credential folders under roaming application data.
const ROAMING_CREDENTIALS: &[&str] = &[
    "GitHub CLI",
    "gcloud",
    "gnupg",
    "Microsoft\\Credentials",
    "Microsoft\\Crypto",
    "Microsoft\\Protect",
    "Microsoft\\SystemCertificates",
    "Microsoft\\Vault",
];

/// Credential folders under local application data.
const LOCAL_CREDENTIALS: &[&str] = &["Microsoft\\Credentials", "Microsoft\\Vault"];

/// Variables that move a credential folder or file, each listed beside its default.
const MOVED_CREDENTIALS: &[(&str, Option<&str>)] = &[
    ("GH_CONFIG_DIR", None),
    ("GNUPGHOME", None),
    ("AWS_SHARED_CREDENTIALS_FILE", None),
    ("AWS_CONFIG_FILE", None),
    ("AZURE_CONFIG_DIR", None),
    ("DOCKER_CONFIG", None),
    ("CLOUDSDK_CONFIG", None),
    ("CARGO_HOME", Some("credentials.toml")),
    ("CLAUDE_CONFIG_DIR", Some(".credentials.json")),
    ("CODEX_HOME", Some("auth.json")),
];

/// Browser profile folders under local application data.
const LOCAL_BROWSERS: &[&str] = &[
    "Google\\Chrome\\User Data",
    "Google\\Chrome Beta\\User Data",
    "Google\\Chrome Dev\\User Data",
    "Google\\Chrome SxS\\User Data",
    "Chromium\\User Data",
    "Microsoft\\Edge\\User Data",
    "Microsoft\\Edge Beta\\User Data",
    "Microsoft\\Edge Dev\\User Data",
    "Microsoft\\Edge SxS\\User Data",
    "BraveSoftware\\Brave-Browser\\User Data",
    "Vivaldi\\User Data",
    "Mozilla\\Firefox",
];

/// Browser profile folders under roaming application data.
const ROAMING_BROWSERS: &[&str] = &["Mozilla\\Firefox", "Opera Software"];

impl RunWide {
    /// The lists for the environment `var` reads, as Windows lays the folders out.
    #[must_use]
    pub fn read(var: impl Fn(&str) -> Option<OsString>) -> Self {
        let mut unread = Vec::new();
        let mut path = |name: &'static str, base: bool| {
            let Some(value) = var(name) else {
                // A tool's own variable that is unset leaves its folder where it was.
                if base && !unread.contains(&name) {
                    unread.push(name);
                }
                return None;
            };
            let value = value.into_string().ok().filter(|value| full(value));
            if value.is_none() && !unread.contains(&name) {
                unread.push(name);
            }
            value
        };
        let profile = path("USERPROFILE", true);
        let roaming = path("APPDATA", true);
        let local = path("LOCALAPPDATA", true);
        let mut credentials = under(profile.as_deref(), PROFILE_CREDENTIALS);
        credentials.extend(under(roaming.as_deref(), ROAMING_CREDENTIALS));
        credentials.extend(under(local.as_deref(), LOCAL_CREDENTIALS));
        for &(name, file) in MOVED_CREDENTIALS {
            if let Some(folder) = path(name, false) {
                credentials.push(file.map_or_else(|| folder.clone(), |file| join(&folder, file)));
            }
        }
        let mut browser_profiles = under(local.as_deref(), LOCAL_BROWSERS);
        browser_profiles.extend(under(roaming.as_deref(), ROAMING_BROWSERS));
        let moved_or = |moved: Option<String>, base: Option<&str>, default: &str| {
            moved.or_else(|| base.map(|base| join(base, default)))
        };
        let cargo = moved_or(path("CARGO_HOME", false), profile.as_deref(), ".cargo");
        let rustup = moved_or(path("RUSTUP_HOME", false), profile.as_deref(), ".rustup");
        let npm = moved_or(path("NPM_CONFIG_PREFIX", false), roaming.as_deref(), "npm");
        let uv = moved_or(path("UV_CACHE_DIR", false), local.as_deref(), "uv\\cache");
        let mut toolchains = under(cargo.as_deref(), &["registry", "git"]);
        toolchains.extend(under(rustup.as_deref(), &["toolchains"]));
        toolchains.extend(under(npm.as_deref(), &["node_modules"]));
        toolchains.extend(uv);
        Self { toolchains, credentials, browser_profiles, unread }
    }

    /// The lists with each folder's final path through `probe`: added beside the written path
    /// for credentials and browser profiles, in its place for toolchains. A folder the probe
    /// cannot read keeps its written path.
    #[must_use]
    pub fn finals(self, probe: &dyn PathProbe, deadline: Deadline) -> Self {
        let final_of = |path: &str| {
            let at = probe.final_path(path, deadline).ok()?;
            let joined = at.missing.iter().fold(at.existing, |path, part| join(&path, part));
            full(&joined).then_some(joined)
        };
        let beside = |paths: Vec<String>| {
            let mut out = Vec::with_capacity(paths.len() * 2);
            for path in paths {
                let found = final_of(&path).filter(|found| *found != path);
                out.push(path);
                out.extend(found);
            }
            out
        };
        let toolchains =
            self.toolchains.into_iter().map(|path| final_of(&path).unwrap_or(path)).collect();
        Self {
            toolchains,
            credentials: beside(self.credentials),
            browser_profiles: beside(self.browser_profiles),
            unread: self.unread,
        }
    }

    /// `scope` with these lists in it.
    #[must_use]
    pub fn into_scope(self, scope: PathScope) -> PathScope {
        PathScope {
            toolchains: self.toolchains,
            credentials: self.credentials,
            browser_profiles: self.browser_profiles,
            ..scope
        }
    }
}

/// A full drive or share path with no `.` or `..` component.
fn full(path: &str) -> bool {
    !Parsed::new(path).malformed()
}

/// Each of `names` under `base`, or none when there is no base.
fn under(base: Option<&str>, names: &[&str]) -> Vec<String> {
    base.map(|base| names.iter().map(|name| join(base, name)).collect()).unwrap_or_default()
}

/// `name` under `base`, with one separator between.
fn join(base: &str, name: &str) -> String {
    format!("{}\\{name}", base.trim_end_matches(['\\', '/']))
}

#[cfg(test)]
mod tests;
