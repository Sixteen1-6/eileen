//! The folders every session's [`PathScope`] shares (BUILD.md section 2.12's `Toolchain`,
//! `Credential` and `BrowserProfile` classes), read once when `eileen run` starts: the
//! harness's `SessionGrounds` holds only what one session's job has, and `eileen-cli` adds
//! these when it registers the session.
//!
//! - **Where they come from.** [`RunWide::read`] takes the process's environment as a function,
//!   so the lists are pure and tested on every OS: the user's profile (`USERPROFILE`), roaming
//!   and local application data (`APPDATA`, `LOCALAPPDATA`), and the variables a tool reads to
//!   move its own folder (`CARGO_HOME`, `GH_CONFIG_DIR` and the others below). That is Windows'
//!   layout; Linux's, from `HOME` and the XDG folders, is `linux`'s, and the [`PathForm`] a run
//!   reads its paths in picks one.
//! - **Errs toward more.** A credential or browser folder a variable moves is listed both where
//!   the variable points and where the tool keeps it by default, since a file can be left in
//!   either, and a profile `HOME` names apart from `USERPROFILE` gets the profile's list too. A
//!   toolchain folder, whose class is the one that lowers a tier, is listed only where the tool
//!   keeps it now, and never when it is a drive's or share's root or holds a profile folder or
//!   a tier 3 entry: such a variable is a mistake that would lower every file under it.
//! - **What is left out.** A base variable that is unset, or any variable that is not a full
//!   drive or share path, gives no entry and is named in [`RunWide::unread`] for the caller to
//!   log, since one entry that is not a full path would make every path `Unknown` or tier 3
//!   (see the classifier's module doc); a toolchain variable that is set but unusable lists
//!   nothing rather than the default. A credential the list does not name reads as `Elsewhere`.
//! - **Final paths.** The classifier compares final paths, so [`RunWide::finals`] adds each
//!   folder's final path through the platform's `PathProbe`: beside the written one for the
//!   tier 3 lists, in its place for the toolchains. A folder the probe cannot read keeps its
//!   written form and is counted in [`RunWide::unresolved`], since a junction it hides would
//!   read as `Elsewhere`. In Linux's form a session's own job folders are read the same way
//!   when it registers ([`RunWide::place_job`]).
//!
//! Prior art read: nono's built-in policy (`crates/nono-cli/data/policy.json` at commit
//! 2568fb93bb, groups `deny_credentials`, `deny_browser_data_linux` and `_macos`,
//! `rust_runtime`, `node_runtime`), which lists the same kinds of folders for macOS and Linux
//! but none for Windows, and gives every folder one spelling under the home folder. Eileen
//! takes its credential list and adds Windows's own stores (DPAPI keys, the Credential Manager
//! folders, `_netrc`, Terraform's roaming folder), the vendor CLIs' credential files, the
//! folders each variable moves a tool to as well as its default, every channel of the Chromium
//! browsers it lists and the Store's Firefox, and matches each by its final path as well as its
//! spelling. Where tools read `XDG_CONFIG_HOME` and `HOME` on Windows (git's credential store,
//! GitHub CLI's go-gh), those count too.

use std::ffi::OsString;

use eileen_platform::{Deadline, PathProbe};

use super::{Match, Parsed, PathForm, PathScope, separator};

mod linux;

/// The run-wide lists of one run, with what could not be used.
#[derive(Clone, PartialEq, Eq)]
pub struct RunWide {
    /// The form of the run's paths, and of its variables' names.
    pub form: PathForm,
    /// Toolchain folders: the cargo registry and git checkouts, rustup's toolchains, npm's
    /// global modules, uv's cache.
    pub toolchains: Vec<String>,
    /// Credential stores, folders and files.
    pub credentials: Vec<String>,
    /// Browser profile folders.
    pub browser_profiles: Vec<String>,
    /// The variables that were unset where a list needed them, not a full path, or a toolchain
    /// folder that would hold a profile folder or a tier 3 entry.
    pub unread: Vec<&'static str>,
    /// The folders [`RunWide::finals`] could not read, or whose final path a list could not
    /// take.
    pub unresolved: usize,
    /// The profile folders no toolchain may hold, nor a session's own folder lead to. In Linux's
    /// form [`RunWide::finals`] adds their final paths.
    bases: Vec<String>,
}

/// No list, in the form of the OS this build targets.
impl Default for RunWide {
    fn default() -> Self {
        Self {
            form: PathForm::NATIVE,
            toolchains: Vec::new(),
            credentials: Vec::new(),
            browser_profiles: Vec::new(),
            unread: Vec::new(),
            unresolved: 0,
            bases: Vec::new(),
        }
    }
}

/// Shows how much it holds and which variables it could not use, and no path.
impl std::fmt::Debug for RunWide {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunWide")
            .field("toolchains", &self.toolchains.len())
            .field("credentials", &self.credentials.len())
            .field("browser_profiles", &self.browser_profiles.len())
            .field("unread", &self.unread)
            .field("unresolved", &self.unresolved)
            .finish_non_exhaustive()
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
    ".config\\git\\credentials",
    ".netrc",
    "_netrc",
    ".npmrc",
    ".pypirc",
    ".vault-token",
    ".terraform.d",
    ".terraformrc",
    ".config\\gh",
    ".config\\gcloud",
    ".config\\op",
    ".cargo\\credentials",
    ".cargo\\credentials.toml",
    ".claude\\.credentials.json",
    ".codex\\auth.json",
];

/// Credential folders and files under roaming application data.
const ROAMING_CREDENTIALS: &[&str] = &[
    "GitHub CLI",
    "gcloud",
    "gnupg",
    "terraform.d",
    "terraform.rc",
    "Microsoft\\Credentials",
    "Microsoft\\Crypto",
    "Microsoft\\Protect",
    "Microsoft\\SystemCertificates",
    "Microsoft\\Vault",
];

/// Credential folders under local application data.
const LOCAL_CREDENTIALS: &[&str] =
    &["Microsoft\\Credentials", "Microsoft\\Vault", ".IdentityService"];

/// Variables that move credential folders or files, each with what it names under it (nothing:
/// the variable names the folder or file itself). Each is listed beside the defaults.
const MOVED_CREDENTIALS: &[(&str, &[&str])] = &[
    ("GH_CONFIG_DIR", &[]),
    ("GNUPGHOME", &[]),
    ("AWS_SHARED_CREDENTIALS_FILE", &[]),
    ("AWS_CONFIG_FILE", &[]),
    ("AZURE_CONFIG_DIR", &[]),
    ("DOCKER_CONFIG", &[]),
    ("CLOUDSDK_CONFIG", &[]),
    ("GOOGLE_APPLICATION_CREDENTIALS", &[]),
    ("TF_CLI_CONFIG_FILE", &[]),
    ("CARGO_HOME", &["credentials", "credentials.toml"]),
    ("CLAUDE_CONFIG_DIR", &[".credentials.json"]),
    ("CODEX_HOME", &["auth.json"]),
    ("XDG_CONFIG_HOME", &["gh", "git\\credentials", "gcloud"]),
];

/// Variables that hold a list of credential files, split as the form's OS lists paths: at `;`
/// on Windows and at `:` on Linux.
const LISTED_CREDENTIALS: &[&str] = &["KUBECONFIG"];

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
    "BraveSoftware",
    "Vivaldi\\User Data",
    "Mozilla\\Firefox",
    "Packages\\Mozilla.Firefox_n80bbvh6b1yt2\\LocalCache\\Roaming\\Mozilla\\Firefox",
];

/// Browser profile folders under roaming application data.
const ROAMING_BROWSERS: &[&str] = &["Mozilla\\Firefox", "Opera Software"];

/// One variable, as a list can use it.
enum Var {
    /// Not set.
    Unset,
    /// Set, but not a full path, or not Unicode.
    Unusable,
    /// A full path.
    Path(String),
}

/// The environment as the lists read it, with the variables it could not use.
struct Env<F> {
    form: PathForm,
    var: F,
    unread: Vec<&'static str>,
}

/// One form's folders, before what the two share is read.
struct Layout {
    credentials: Vec<String>,
    browser_profiles: Vec<String>,
    /// The folders a toolchain may not hold.
    bases: Vec<String>,
    tools: [Tool; 4],
}

/// Where a tool keeps its packages.
struct Tool {
    /// The variable that moves its folder.
    var: &'static str,
    /// Its folder when that variable is unset.
    default: Option<String>,
    /// What holds packages under its folder; nothing when the whole folder does.
    parts: &'static [&'static str],
}

impl<F: Fn(&str) -> Option<OsString>> Env<F> {
    fn unread(&mut self, name: &'static str) {
        if !self.unread.contains(&name) {
            self.unread.push(name);
        }
    }

    fn read(&mut self, name: &'static str) -> Var {
        match (self.var)(name).map(OsString::into_string) {
            None => Var::Unset,
            // An empty variable is an unset one to the XDG folders and to these tools.
            Some(Ok(value)) if value.is_empty() && self.form == PathForm::Linux => Var::Unset,
            Some(Ok(value)) if full(&value, self.form) => Var::Path(value),
            Some(Ok(_) | Err(_)) => {
                self.unread(name);
                Var::Unusable
            }
        }
    }

    fn path(&mut self, name: &'static str) -> Option<String> {
        match self.read(name) {
            Var::Path(path) => Some(path),
            Var::Unset | Var::Unusable => None,
        }
    }

    /// The full paths of the list `name` holds.
    fn list(&mut self, name: &'static str) -> Vec<String> {
        let Some(value) = (self.var)(name) else { return Vec::new() };
        let Ok(value) = value.into_string() else {
            self.unread(name);
            return Vec::new();
        };
        let between = match self.form {
            PathForm::Windows => ';',
            PathForm::Linux => ':',
        };
        let (paths, rest): (Vec<&str>, Vec<&str>) = value
            .split(between)
            .filter(|path| !path.is_empty())
            .partition(|path| full(path, self.form));
        if !rest.is_empty() {
            self.unread(name);
        }
        paths.into_iter().map(str::to_owned).collect()
    }
}

/// Windows' folders: the profile's, and roaming and local application data.
fn windows<F: Fn(&str) -> Option<OsString>>(env: &mut Env<F>) -> Layout {
    let form = PathForm::Windows;
    let under = |base: &Option<String>, names: &[&str]| under(base.as_deref(), names, form);
    let profile = env.path("USERPROFILE");
    let roaming = env.path("APPDATA");
    let local = env.path("LOCALAPPDATA");
    for (name, value) in
        [("USERPROFILE", &profile), ("APPDATA", &roaming), ("LOCALAPPDATA", &local)]
    {
        if value.is_none() {
            env.unread(name);
        }
    }
    let home =
        env.path("HOME").filter(|home| profile.as_deref().is_none_or(|p| !same(home, p, form)));
    let mut credentials = under(&profile, PROFILE_CREDENTIALS);
    credentials.extend(under(&home, PROFILE_CREDENTIALS));
    credentials.extend(under(&roaming, ROAMING_CREDENTIALS));
    credentials.extend(under(&local, LOCAL_CREDENTIALS));
    let mut browser_profiles = under(&local, LOCAL_BROWSERS);
    browser_profiles.extend(under(&roaming, ROAMING_BROWSERS));
    let default = |base: &Option<String>, name| base.as_deref().map(|base| join(base, name, form));
    let tools = [
        Tool {
            var: "CARGO_HOME",
            default: default(&profile, ".cargo"),
            parts: &["registry", "git"],
        },
        Tool { var: "RUSTUP_HOME", default: default(&profile, ".rustup"), parts: &["toolchains"] },
        Tool {
            var: "NPM_CONFIG_PREFIX",
            default: default(&roaming, "npm"),
            parts: &["node_modules"],
        },
        Tool { var: "UV_CACHE_DIR", default: default(&local, "uv\\cache"), parts: &[] },
    ];
    let bases = [profile, home, roaming, local].into_iter().flatten().collect();
    Layout { credentials, browser_profiles, bases, tools }
}

impl RunWide {
    /// The lists for the environment `var` reads, as `form`'s OS lays the folders out.
    #[must_use]
    pub fn read(form: PathForm, var: impl Fn(&str) -> Option<OsString>) -> Self {
        let mut env = Env { form, var, unread: Vec::new() };
        let Layout { mut credentials, browser_profiles, bases, tools } = match form {
            PathForm::Windows => windows(&mut env),
            PathForm::Linux => linux::layout(&mut env),
        };
        for &(name, files) in MOVED_CREDENTIALS {
            if let Some(folder) = env.path(name) {
                if files.is_empty() {
                    credentials.push(folder);
                } else {
                    credentials.extend(under(Some(&folder), files, form));
                }
            }
        }
        for &name in LISTED_CREDENTIALS {
            credentials.extend(env.list(name));
        }
        let mut toolchains = Vec::new();
        for Tool { var, default, parts } in tools {
            let folder = match env.read(var) {
                Var::Unset => default,
                Var::Unusable => None,
                Var::Path(path) => Some(path),
            };
            let Some(folder) = folder else { continue };
            let folders =
                if parts.is_empty() { vec![folder] } else { under(Some(&folder), parts, form) };
            let guarded = [&bases, &credentials, &browser_profiles];
            if folders.iter().any(|folder| too_wide(folder, guarded, form)) {
                env.unread(var);
            } else {
                toolchains.extend(folders);
            }
        }
        let unread = env.unread;
        Self { form, toolchains, credentials, browser_profiles, unread, unresolved: 0, bases }
    }

    /// The lists with each folder's final path through `probe`: added beside the written path
    /// for credentials and browser profiles, in its place for toolchains. A folder the probe
    /// cannot read keeps its written path and is counted in [`RunWide::unresolved`]; so is a
    /// toolchain whose final path is too wide to lower, which is dropped. In Linux's form the
    /// home and the XDG folders are read too, so a folder that leads to the home by its final
    /// path is known for one.
    #[must_use]
    pub fn finals(self, probe: &dyn PathProbe, deadline: Deadline) -> Self {
        let (form, mut unresolved) = (self.form, self.unresolved);
        let ask = Ask { form, probe, deadline };
        let credentials = beside(self.credentials, ask, &mut unresolved);
        let browser_profiles = beside(self.browser_profiles, ask, &mut unresolved);
        let bases = match form {
            PathForm::Windows => self.bases,
            PathForm::Linux => beside(self.bases, ask, &mut unresolved),
        };
        let guarded = [&bases, &credentials, &browser_profiles];
        let mut toolchains = Vec::with_capacity(self.toolchains.len());
        for path in self.toolchains {
            match ask.final_of(&path) {
                Some(found) if too_wide(&found, guarded, form) => unresolved += 1,
                Some(found) => toolchains.push(found),
                None => {
                    unresolved += 1;
                    toolchains.push(path);
                }
            }
        }
        Self { toolchains, credentials, browser_profiles, unresolved, bases, ..self }
    }

    /// A folder of the run's own, `path`, a full path, as a scope holds it (Eileen's data folder,
    /// or the user's jobs folder): its final path through `probe`, the parts that are not there yet
    /// included, or as written when the probe cannot read one, which counts in
    /// [`RunWide::unresolved`].
    #[must_use]
    pub fn final_folder(
        &mut self,
        path: String,
        probe: &dyn PathProbe,
        deadline: Deadline,
    ) -> String {
        Ask { form: self.form, probe, deadline }.final_of(&path).unwrap_or_else(|| {
            self.unresolved += 1;
            path
        })
    }

    /// `scope` with one session's own folders (its job's, its temporary ones, its git
    /// directories and its snapshot) as their final paths, which is what the classifier compares
    /// with, so a job in a folder reached through a link is still the job's.
    ///
    /// Only in Linux's form: Windows' are taken as written, as they always were, so whoever makes a
    /// job's folder gives its final path ([`RunWide::final_folder`]). A folder stays
    /// as written, which matches no more than itself, when:
    ///
    /// - the probe cannot read it;
    /// - it lies in one of `scope`'s data folders: those are final paths already, and Eileen
    ///   makes the folders in them itself, so a link there was put in the place of one;
    /// - its final path is the root, or holds the user's home or one of its XDG folders, all of
    ///   which would turn into the job's;
    /// - its final path lies in a data folder or holds one, where other sessions' folders are.
    #[must_use]
    pub fn place_job(
        &self,
        scope: PathScope,
        probe: &dyn PathProbe,
        deadline: Deadline,
    ) -> PathScope {
        if self.form == PathForm::Windows {
            return scope;
        }
        let ask = Ask { form: self.form, probe, deadline };
        let data: Vec<Parsed> =
            scope.data_dirs.iter().map(|folder| Parsed::new(folder, self.form)).collect();
        let place = |path: String| {
            let written = Parsed::new(&path, self.form);
            if data.iter().any(|data| written.within(data, Match::Broad)) {
                return path;
            }
            let found = ask.final_of(&path).filter(|found| {
                let at = Parsed::new(found, self.form);
                !too_wide(found, [&self.bases, &scope.data_dirs], self.form)
                    && !data.iter().any(|data| at.within(data, Match::Broad))
            });
            found.unwrap_or(path)
        };
        let all = |paths: Vec<String>| paths.into_iter().map(place).collect();
        PathScope {
            job_folders: all(scope.job_folders),
            job_temp: all(scope.job_temp),
            git_dirs: all(scope.git_dirs),
            snapshot: scope.snapshot.map(place),
            ..scope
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

/// Each of `paths` with its final path beside it where that differs; `unresolved` counts the
/// ones the probe could not read.
fn beside(paths: Vec<String>, ask: Ask<'_>, unresolved: &mut usize) -> Vec<String> {
    let mut out = Vec::with_capacity(paths.len() * 2);
    for path in paths {
        let found = ask.final_of(&path);
        if found.is_none() {
            *unresolved += 1;
        }
        let found = found.filter(|found| !same(found, &path, ask.form));
        out.push(path);
        out.extend(found);
    }
    out
}

/// What reads a folder's final path.
#[derive(Clone, Copy)]
struct Ask<'a> {
    form: PathForm,
    probe: &'a dyn PathProbe,
    deadline: Deadline,
}

impl Ask<'_> {
    /// The final path of `path`, when the probe reads one that is a full path.
    fn final_of(self, path: &str) -> Option<String> {
        let at = self.probe.final_path(path, self.deadline).ok()?;
        let joined = at.missing.iter().fold(at.existing, |path, part| join(&path, part, self.form));
        full(&joined, self.form).then_some(joined)
    }
}

/// How long one folder's final path may take to read, when a run starts and when a session
/// registers.
pub const AT_START: Deadline = Deadline::after(std::time::Duration::from_millis(500));

/// A full path of `form` (on Windows a drive's or a share's) with no `.` or `..` component.
fn full(path: &str, form: PathForm) -> bool {
    !Parsed::new(path, form).malformed()
}

/// `a` and `b` name the same folder, by the broad rule tier 3 matches with.
fn same(a: &str, b: &str, form: PathForm) -> bool {
    let (a, b) = (Parsed::new(a, form), Parsed::new(b, form));
    a.within(&b, Match::Broad) && b.within(&a, Match::Broad)
}

/// A `folder` that is a root, or holds an entry of one of the `guarded` lists.
fn too_wide<const N: usize>(folder: &str, guarded: [&Vec<String>; N], form: PathForm) -> bool {
    let folder = Parsed::new(folder, form);
    folder.parts.is_empty()
        || guarded
            .into_iter()
            .flatten()
            .any(|entry| Parsed::new(entry, form).within(&folder, Match::Broad))
}

/// Each of `names`, a list written with `\` for both forms, under `base`, or none when there is
/// no base.
fn under(base: Option<&str>, names: &[&str], form: PathForm) -> Vec<String> {
    let name = |name: &&str| name.replace('\\', separator(form).to_string().as_str());
    base.map(|base| names.iter().map(|part| join(base, &name(part), form)).collect())
        .unwrap_or_default()
}

/// `name` under `base`, with one separator between.
fn join(base: &str, name: &str, form: PathForm) -> String {
    let base = match form {
        PathForm::Windows => base.trim_end_matches(['\\', '/']),
        PathForm::Linux => base.trim_end_matches('/'),
    };
    format!("{base}{}{name}", separator(form))
}

#[cfg(test)]
mod tests;
