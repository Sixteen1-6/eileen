//! Placing a path argument (BUILD.md section 2.12, worker built-in tools): the steps from the
//! text a tool call carries to the strings [`super::classify`] reads, every OS read made
//! through `eileen_platform::PathProbe`, and the `PathFact`s of a built-in tool's call. The
//! session's [`PathForm`] says how its paths and its environment's names are read; the steps
//! below are Windows' form's, and Linux's differences follow them.
//!
//! One argument can give more than one fact, and the core passes a call only when every fact
//! does, so each name a path could reach is classified on its own:
//!
//! - **Spellings.** The text as written and, when it holds `%VAR%`, `$env:VAR`, `$VAR`,
//!   `${VAR}` or a leading `~`, the text with them expanded against the worker's environment.
//!   A variable the environment does not hold makes that spelling `Unknown`.
//! - **Fully qualified.** A relative path is joined to the session's tracked working folder; a
//!   rooted path with no drive (`\x`, `/x`) takes that folder's drive; a drive-relative path
//!   (`C:x`) is `Unknown`. The probe's `full_path` then applies `..`, `.` and trailing dots and
//!   spaces, except to a `\\?\` or `\??\` path, which Windows takes as written.
//! - **Shares first.** A UNC path in any spelling goes to `share`, which never contacts the
//!   host. One of another machine is classed by its name alone, `Elsewhere` but for a folder of
//!   tier 3 there, and another share of this machine is `Unknown`, both unopened; an
//!   administrative drive share (`C$`) is placed as the local path it names.
//! - **Allow-list.** Anything but a drive or volume path is `Unknown` and never opened (a pipe,
//!   `GLOBALROOT`, a device).
//! - **One reading.** A spelling that `full_path` and the tool opening it could read as two
//!   files is `Unknown`: a component ending in a dot or a space, and under `\\?\` or `\??\` a
//!   slash, an empty component, `.` or `..`.
//! - **Final path.** The probe's `final_path` (links and junctions checked, short names
//!   followed), then the git-directory test: the final path's existing part or a folder above it
//!   that holds `HEAD`, `objects` and `refs` counts as a `.git` component. More than
//!   [`MAX_DEPTH`] components is `Unknown`.
//! - **Other names.** An existing file's other hard-link names, and a `.lnk` file's stored
//!   target (its variables expanded, a relative target taken from the shortcut's folder), are
//!   placed too, one level deep; a file with more than [`MAX_NAMES`] names is `Unknown`.
//!
//! Every probe error, a passed deadline included, makes that name `Unknown`, which the core
//! never passes, and so does every call past [`MAX_CALLS`] for one argument.
//!
//! A relative or driveless path is placed against the tracked working folder, as section 2.12
//! says; a tool that resolved it against another folder would open another file, so the
//! tracked folder must be the one the session's tools use. Grep over a folder is placed at the
//! folder only: links and hard links inside it are read unplaced. The paths of a shell line come
//! through `paths::shell`, which settles what the shell makes of each word and then takes the steps
//! from "Shares first" on. Not here yet: `runs_code` and `opens_web`, which only `apps_open_path`
//! reads.
//!
//! In Linux's form:
//!
//! - **Spellings.** The environment's names are looked up in their own case, since `$job` and
//!   `$JOB` are two variables there, and `~` is `HOME` alone. `%VAR%` and `$env:VAR`, which no
//!   Linux tool expands, stay extra spellings: one more name can only make a call stricter.
//! - **Fully qualified.** An absolute path, from `/`, as it is; anything else, `C:\x`, `\x` and
//!   `\\host\share` among it, is a relative name joined to the working folder with `/`, and
//!   `Unknown` when that folder is not absolute itself. `full_path` keeps `..`, which the
//!   probe's `final_path` applies on its walk.
//! - **No shares.** `//host/share/x` is `/host/share/x`. The allow-list is
//!   [`PathForm::allow_listed`]'s: nothing in `/dev`, `/sys` or `/proc` but a process's folder.
//! - **One reading.** Linux reads every name one way, one that ends in a dot too. But an argument
//!   that starts or ends with a blank is `Unknown`, whole and unopened: the claude CLI trims
//!   a path before it expands `~` or tests for `/`, and can post the hook the text untrimmed, so
//!   a tab before `/etc` is a name in the working folder here and `/etc` to the tool.
//! - **Git directories.** A `HEAD` that is a link to a ref git has packed or not made yet counts
//!   as there, since git takes it (`validate_headref` in its `path.c`).
//! - **Other names.** The shortcut is a desktop entry (`.desktop`): the program or the link it
//!   names is placed too, a bare program name or a URL as a name in the entry's folder.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use eileen_contracts::core_io::{PathAccess, PathClass, PathFact};
use eileen_contracts::ids::Personal;
use eileen_platform::{Deadline, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind};
use serde_json::Value;

use super::{
    Classified, Located, PathForm, PathScope, classify, classify_new, is_short_name, separator,
};

/// The most components of a final path the git-directory test walks.
pub const MAX_DEPTH: usize = 64;

/// The most probe calls placing one path argument makes; every call past it fails, which
/// gives `Unknown`. With each call's own deadline this bounds the whole placement.
pub const MAX_CALLS: usize = 512;

/// The most hard-link names of one file placed; a file with more is `Unknown`.
pub const MAX_NAMES: usize = 8;

/// What the runtime knows of one session for placing its paths.
#[derive(Debug, Clone, Copy)]
pub struct Place<'a> {
    /// The form the session's paths are written in, and its environment's names are read in.
    pub form: PathForm,
    /// The session's tracked working folder, a full path: on Windows from a drive.
    pub cwd: &'a str,
    /// The worker's environment, each name in ASCII upper case in Windows' form and as it is in
    /// Linux's.
    pub env: &'a BTreeMap<String, String>,
    /// The folders of the session's job.
    pub scope: &'a PathScope,
}

/// What one session's paths are placed against, kept beside its tokens: their form, its tracked
/// working folder, its environment and its job's folders. Its `Debug` shows only the working
/// folder, since the environment can hold personal data.
#[derive(Clone, PartialEq, Eq)]
pub struct Grounds {
    /// The form the session's paths are written in, and its environment's names are read in.
    pub form: PathForm,
    /// The session's working folder, a full path: on Windows from a drive.
    pub cwd: String,
    /// The worker's environment, each name in ASCII upper case in Windows' form and as it is in
    /// Linux's.
    pub env: BTreeMap<String, String>,
    /// The folders of the session's job.
    pub scope: PathScope,
}

/// No folder and no variable, in the form of the OS this build targets, so every path is
/// `Unknown` or tier 3.
impl Default for Grounds {
    fn default() -> Self {
        Self {
            form: PathForm::NATIVE,
            cwd: String::new(),
            env: BTreeMap::new(),
            scope: PathScope::default(),
        }
    }
}

impl Grounds {
    /// The view [`place`] and [`tool_facts`] read.
    #[must_use]
    pub fn place(&self) -> Place<'_> {
        Place { form: self.form, cwd: &self.cwd, env: &self.env, scope: &self.scope }
    }
}

impl std::fmt::Debug for Grounds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Grounds").field("cwd", &self.cwd).finish_non_exhaustive()
    }
}

/// One name a path argument reaches, classified.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Placed {
    /// Its class.
    pub class: PathClass,
    /// A component of it is a git directory or pointer file.
    pub git_component: bool,
    /// A name in it stands for settings from which a program may start by itself.
    pub program_settings: bool,
    /// The name: its final path, or the furthest form reached before it became `Unknown` or
    /// `Elsewhere`.
    pub canonical: String,
}

impl Placed {
    /// The name `canonical`, of the class `found`.
    const fn new(found: Classified, canonical: String) -> Self {
        let Classified { class, git_component, program_settings } = found;
        Self { class, git_component, program_settings, canonical }
    }

    /// The fact of the argument `arg` that this name gives, used as `access` says.
    pub(super) fn fact(self, arg: &str, access: PathAccess) -> PathFact {
        PathFact {
            arg: arg.to_owned(),
            class: self.class,
            access,
            canonical: Personal::new(self.canonical),
            runs_code: false,
            opens_web: false,
            git_component: self.git_component,
            program_settings: self.program_settings,
        }
    }
}

/// The path arguments of a built-in tool: the argument's name, how the call uses it, and
/// whether a call without it uses the working folder.
fn tool_args(tool: &str) -> &'static [(&'static str, PathAccess, bool)] {
    match tool {
        "Read" => &[("file_path", PathAccess::Read, false)],
        "Write" | "Edit" | "MultiEdit" => &[("file_path", PathAccess::Write, false)],
        "NotebookEdit" => &[("notebook_path", PathAccess::Write, false)],
        "Grep" | "Glob" => &[("path", PathAccess::Read, true)],
        _ => &[],
    }
}

/// Whether `tool` has a path argument [`tool_facts`] places, so a call to any other needs no
/// probe.
#[must_use]
pub fn takes_paths(tool: &str) -> bool {
    !tool_args(tool).is_empty()
}

/// The `PathFact`s of a built-in tool's call: one per name each path argument reaches. A tool
/// with no path argument, or a call missing one it needs, gives none, which the core refuses
/// for every tool it would otherwise pass.
#[must_use]
pub fn tool_facts(
    tool: &str,
    input: &Value,
    at: Place<'_>,
    probe: &dyn PathProbe,
    deadline: Deadline,
) -> Vec<PathFact> {
    let mut facts = Vec::new();
    for &(arg, access, defaults_to_cwd) in tool_args(tool) {
        let placed = match input.get(arg) {
            Some(Value::String(text)) => place(text, at, probe, deadline),
            None | Some(Value::Null) if defaults_to_cwd => place(at.cwd, at, probe, deadline),
            None => continue,
            Some(other) => vec![unknown(&other.to_string())],
        };
        facts.extend(placed.into_iter().map(|placed| placed.fact(arg, access)));
    }
    facts
}

/// Every name `text`, a path argument as written, reaches, classified; never empty.
#[must_use]
pub fn place(text: &str, at: Place<'_>, probe: &dyn PathProbe, deadline: Deadline) -> Vec<Placed> {
    if at.form == PathForm::Linux && (text.starts_with(trimmed) || text.ends_with(trimmed)) {
        return vec![unknown(text)];
    }
    let counted = Counted::new(probe, MAX_CALLS);
    let ask = Ask { at, probe: &counted, deadline };
    let mut all = Vec::new();
    for spelling in spellings(text, at) {
        match spelling {
            Some(spelling) => place_one(&spelling, at.cwd, ask, true, &mut all),
            None => all.push(unknown(text)),
        }
    }
    all.sort();
    all.dedup();
    all
}

/// Whether JavaScript's `trim`, which the claude CLI gives a path, removes `c`: Unicode's white
/// space and the byte order mark.
const fn trimmed(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// What placing a path reads from: the session and the probe, with each call's deadline.
#[derive(Clone, Copy)]
pub(super) struct Ask<'a> {
    pub(super) at: Place<'a>,
    pub(super) probe: &'a dyn PathProbe,
    pub(super) deadline: Deadline,
}

/// Places one spelling, relative to `base`, into `all`; `follow` places its other names too.
pub(super) fn place_one(
    spelling: &str,
    base: &str,
    ask: Ask<'_>,
    follow: bool,
    all: &mut Vec<Placed>,
) {
    let at = ask.at;
    let qualified = qualify(spelling, base, at.form);
    let Some(qualified) = qualified.filter(|path| !read_two_ways(path, at.form)) else {
        all.push(unknown(spelling));
        return;
    };
    let (written, found) = match settle(qualified, ask) {
        Ok(settled) => settled,
        Err(unopened) => return all.push(unopened),
    };
    let final_path = joined(&found, at.form);
    let Ok(under_git_dir) = git_dir_above(&found, ask) else {
        return all.push(unknown(&final_path));
    };
    let located = Located { written: &written, final_path: &final_path, under_git_dir };
    let classified = classify_new(located, found.missing.len(), at.scope, at.form);
    all.push(Placed::new(classified, final_path.clone()));
    if follow && found.missing.is_empty() {
        other_names(&final_path, ask, all);
    }
}

/// The full path of `path`, a fully qualified one that is read one way, and where that leads. What
/// may not be opened or cannot be settled is the error, by its name: a path on another machine's
/// share has the class of that name, and everything else is `Unknown`.
pub(super) fn settle(path: String, ask: Ask<'_>) -> Result<(String, FinalPath), Placed> {
    let Ask { at, probe, deadline } = ask;
    let written = if is_verbatim(&path) {
        path
    } else {
        probe.full_path(&path).map_err(|_| unknown(&path))?
    };
    let written = match share_of(&written, at.form) {
        None => written,
        Some((host, share, rest)) => match probe.share(host, share, deadline) {
            Ok(ShareKind::AdminDrive(drive)) => format!(r"{drive}:\{}", rest.replace('/', "\\")),
            Ok(ShareKind::NotThisMachine) => {
                let named =
                    Located { written: &written, final_path: &written, under_git_dir: false };
                let found = classify(named, at.scope, at.form);
                let is_refused = matches!(
                    found.class,
                    PathClass::Credential | PathClass::BrowserProfile | PathClass::EileenData
                );
                // Nobody asks the other machine which name a short one stands for.
                let may_be_another = written.split(['\\', '/']).any(is_short_name);
                return Err(if may_be_another && !is_refused {
                    unknown(&written)
                } else {
                    Placed::new(found, written)
                });
            }
            Ok(ShareKind::OtherShare) | Err(_) => return Err(unknown(&written)),
        },
    };
    if at.form.allow_listed(&written).is_err() {
        return Err(unknown(&written));
    }
    match probe.final_path(&written, deadline) {
        Ok(found) => Ok((written, found)),
        Err(_) => Err(unknown(&written)),
    }
}

/// Places an existing file's other hard-link names and, for a shortcut, its target.
fn other_names(final_path: &str, ask: Ask<'_>, all: &mut Vec<Placed>) {
    let Ask { at, probe, deadline } = ask;
    match probe.link_names(final_path, deadline) {
        Ok(names) if names.len() > MAX_NAMES => all.push(unknown(final_path)),
        Ok(names) => {
            for name in names.iter().filter(|name| name.as_str() != final_path) {
                place_one(name, at.cwd, ask, false, all);
            }
        }
        Err(_) => all.push(unknown(final_path)),
    }
    let shortcut = match at.form {
        PathForm::Windows => ".lnk",
        PathForm::Linux => ".desktop",
    };
    if !ends_with_ignore_ascii_case(final_path, shortcut) {
        return;
    }
    let folder =
        final_path.rsplit_once(separator(at.form)).map_or(final_path, |(folder, _)| folder);
    match probe.shortcut_target(final_path, deadline) {
        Ok(None) => {}
        Ok(Some(target)) => {
            for spelling in spellings(&target, at) {
                match spelling {
                    Some(spelling) => place_one(&spelling, folder, ask, false, all),
                    None => all.push(unknown(&target)),
                }
            }
        }
        Err(_) => all.push(unknown(final_path)),
    }
}

/// An `Unknown` name.
pub(super) fn unknown(canonical: &str) -> Placed {
    let class = PathClass::Unknown;
    let found = Classified { class, git_component: false, program_settings: false };
    Placed::new(found, canonical.to_owned())
}

/// The text as written and, when it names a variable or starts with `~`, the text expanded;
/// `None` for an expansion that names a variable the environment does not hold.
fn spellings(text: &str, at: Place<'_>) -> Vec<Option<String>> {
    let expanded = expand(text, at);
    match &expanded {
        Some(expanded) if expanded == text => vec![Some(text.to_owned())],
        _ => vec![Some(text.to_owned()), expanded],
    }
}

/// `text` with `%VAR%`, `$env:VAR`, `${VAR}`, `$VAR` and a leading `~` expanded, each name read
/// as the form's environment spells it.
fn expand(text: &str, at: Place<'_>) -> Option<String> {
    let lookup = |name: &str| match at.form {
        PathForm::Windows => at.env.get(&name.to_ascii_uppercase()).cloned(),
        PathForm::Linux => at.env.get(name).cloned(),
    };
    let home = || match at.form {
        PathForm::Windows => lookup("USERPROFILE").or_else(|| lookup("HOME")),
        PathForm::Linux => lookup("HOME"),
    };
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    if let Some(after) = rest.strip_prefix('~')
        && (after.is_empty() || after.starts_with(['\\', '/']))
    {
        out.push_str(&home()?);
        rest = after;
    }
    while let Some(at) = rest.find(['%', '$']) {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let (value, after) = match variable(from) {
            Some((name, after)) => (lookup(name)?, after),
            None => {
                (from.get(..1).unwrap_or_default().to_owned(), from.get(1..).unwrap_or_default())
            }
        };
        out.push_str(&value);
        rest = after;
    }
    out.push_str(rest);
    Some(out)
}

/// The variable `from` starts with, and the text after it.
fn variable(from: &str) -> Option<(&str, &str)> {
    let word = |text: &str| text.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'));
    if let Some(body) = from.strip_prefix('%') {
        let end = body.find('%')?;
        let name = body.get(..end)?;
        return (!name.is_empty()).then(|| (name, body.get(end + 1..).unwrap_or_default()));
    }
    let body = from.strip_prefix('$')?;
    if let Some(braced) = body.strip_prefix('{') {
        let end = braced.find('}')?;
        let name = braced.get(..end)?;
        return (!name.is_empty()).then(|| (name, braced.get(end + 1..).unwrap_or_default()));
    }
    let body = match body.get(..4) {
        Some(prefix) if prefix.eq_ignore_ascii_case("env:") => body.get(4..).unwrap_or_default(),
        _ => body,
    };
    if !body.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        return None;
    }
    let end = word(body).unwrap_or(body.len());
    Some((body.get(..end)?, body.get(end..).unwrap_or_default()))
}

/// `path` made fully qualified against `base`, a full path; `None` for an empty path, in
/// Windows' form for a drive-relative one, and in Linux's for one that holds a NUL or whose
/// `base` is not absolute.
fn qualify(path: &str, base: &str, form: PathForm) -> Option<String> {
    if form.fully_qualified(path).is_ok() {
        return Some(path.to_owned());
    }
    if form == PathForm::Linux {
        // A path from `/` that is not fully qualified holds a NUL.
        let relative = !path.is_empty() && !path.starts_with('/');
        return (relative && form.fully_qualified(base).is_ok())
            .then(|| format!("{}/{path}", base.trim_end_matches('/')));
    }
    let bytes = path.as_bytes();
    if path.is_empty() || matches!(bytes, [letter, b':', ..] if letter.is_ascii_alphabetic()) {
        return None;
    }
    if path.starts_with(['\\', '/']) {
        let drive = base.get(..2).filter(|drive| drive.ends_with(':'))?;
        return Some(format!("{drive}{path}"));
    }
    Some(format!(r"{}\{path}", base.trim_end_matches(['\\', '/'])))
}

/// Whether `path` could name one file to `full_path` and another to the tool that opens it, so
/// placing it could miss a link. In Windows' form that is a component ending in a dot or a space,
/// which `full_path` drops and a tool opening the exact name keeps, or under `\\?\` or `\??\`,
/// where Windows applies nothing, a slash, an empty component or a `.` or `..` component, which a
/// tool normalises before it adds the prefix itself. In Linux's it is nothing.
pub(super) fn read_two_ways(path: &str, form: PathForm) -> bool {
    if form == PathForm::Linux {
        return false;
    }
    let trailing = |part: &str| part != "." && part != ".." && part.ends_with(['.', ' ']);
    if path.split(['\\', '/']).any(trailing) {
        return true;
    }
    let Some(rest) = [r"\\?\", r"\??\"].into_iter().find_map(|prefix| path.strip_prefix(prefix))
    else {
        return false;
    };
    rest.contains('/')
        || rest.split('\\').any(|part| part.is_empty() || part == "." || part == "..")
}

/// Whether Windows takes `path` as written.
fn is_verbatim(path: &str) -> bool {
    path.starts_with(r"\\?\") || path.starts_with(r"\??\")
}

/// The host, share and the rest of a UNC path in any of its spellings; no Linux path has them.
pub(super) fn share_of(path: &str, form: PathForm) -> Option<(&str, &str, &str)> {
    if form == PathForm::Linux {
        return None;
    }
    let prefixed = [r"\\?\", r"\??\", r"\\.\"].into_iter().find_map(|prefix| {
        let bare = path.strip_prefix(prefix)?;
        let unc = bare.get(..4).filter(|unc| unc.eq_ignore_ascii_case(r"UNC\"))?;
        bare.get(unc.len()..)
    });
    let (body, separators): (&str, &[char]) = if let Some(body) = prefixed {
        (body, &['\\'])
    } else {
        let body = path.strip_prefix(r"\\").or_else(|| path.strip_prefix("//"))?;
        if body.starts_with(['?', '.']) && body.get(1..2).is_some_and(|c| c == "\\" || c == "/") {
            return None;
        }
        (body, &['\\', '/'])
    };
    let mut parts = body.splitn(3, separators);
    let host = parts.next().filter(|host| !host.is_empty())?;
    let share = parts.next().filter(|share| !share.is_empty())?;
    Some((host, share, parts.next().unwrap_or_default()))
}

/// The final path: the existing part's, then the parts that do not exist.
pub(super) fn joined(found: &FinalPath, form: PathForm) -> String {
    let separator = separator(form);
    let mut path = found.existing.trim_end_matches(separator).to_owned();
    for part in &found.missing {
        path.push(separator);
        path.push_str(part);
    }
    if found.missing.is_empty() && found.existing.ends_with(separator) {
        path.push(separator);
    }
    path
}

/// Whether the final path's existing part, or a folder above it, is a git directory: one that
/// holds `HEAD`, `objects` and `refs`.
fn git_dir_above(found: &FinalPath, ask: Ask<'_>) -> Result<bool, Unclear> {
    let separator = separator(ask.at.form);
    let root = root_len(&found.existing, ask.at.form).ok_or(Unclear)?;
    let (root, rest) = found.existing.split_at(root);
    let parts: Vec<&str> = rest.split(separator).filter(|part| !part.is_empty()).collect();
    if parts.len().saturating_add(found.missing.len()) > MAX_DEPTH {
        return Err(Unclear);
    }
    for depth in (0..=parts.len()).rev() {
        let mut folder = root.trim_end_matches(separator).to_owned();
        for part in parts.iter().take(depth) {
            folder.push(separator);
            folder.push_str(part);
        }
        if is_git_dir(&folder, ask)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What a probe said of each path asked for its final path.
type Finals = BTreeMap<String, Result<FinalPath, PlatformError>>;

/// A probe that fails every call once it has made as many as it was given. A final path it was
/// asked for before is answered as before and costs none, so a folder that many paths of one call
/// share is looked at once, and leads to one place for all of them.
pub(super) struct Counted<'a> {
    probe: &'a dyn PathProbe,
    left: AtomicUsize,
    finals: Mutex<Finals>,
}

impl<'a> Counted<'a> {
    pub(super) fn new(probe: &'a dyn PathProbe, most: usize) -> Self {
        Self { probe, left: AtomicUsize::new(most), finals: Mutex::default() }
    }

    fn spend(&self, call: &'static str) -> Result<(), PlatformError> {
        self.left
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |left| left.checked_sub(1))
            .map(drop)
            .map_err(|_| PlatformError::DeadlineExceeded { call })
    }
}

impl PathProbe for Counted<'_> {
    fn full_path(&self, path: &str) -> Result<String, PlatformError> {
        self.spend("full_path")?;
        self.probe.full_path(path)
    }

    fn final_path(&self, path: &str, deadline: Deadline) -> Result<FinalPath, PlatformError> {
        let finals = || self.finals.lock().unwrap_or_else(PoisonError::into_inner);
        let before = finals().get(path).cloned();
        if let Some(answer) = before {
            return answer;
        }
        self.spend("final_path")?;
        let answer = self.probe.final_path(path, deadline);
        finals().insert(path.to_owned(), answer.clone());
        answer
    }

    fn link_names(&self, path: &str, deadline: Deadline) -> Result<Vec<String>, PlatformError> {
        self.spend("link_names")?;
        self.probe.link_names(path, deadline)
    }

    fn short_path(&self, path: &str, deadline: Deadline) -> Result<Option<String>, PlatformError> {
        self.spend("short_path")?;
        self.probe.short_path(path, deadline)
    }

    fn share(
        &self,
        host: &str,
        share: &str,
        deadline: Deadline,
    ) -> Result<ShareKind, PlatformError> {
        self.spend("share")?;
        self.probe.share(host, share, deadline)
    }

    fn shortcut_target(
        &self,
        path: &str,
        deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        self.spend("shortcut_target")?;
        self.probe.shortcut_target(path, deadline)
    }

    fn handler(
        &self,
        extension: &str,
        deadline: Deadline,
    ) -> Result<Option<FileHandler>, PlatformError> {
        self.spend("handler")?;
        self.probe.handler(extension, deadline)
    }
}

/// A name the probe could not settle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unclear;

/// Whether `folder`, a final path, holds `HEAD`, `objects` and `refs`, git's own test for a git
/// directory.
fn is_git_dir(folder: &str, ask: Ask<'_>) -> Result<bool, Unclear> {
    let form = ask.at.form;
    for entry in ["HEAD", "objects", "refs"] {
        let asked = format!("{folder}{}{entry}", separator(form));
        let found = ask.probe.final_path(&asked, ask.deadline).map_err(|_| Unclear)?;
        // In Linux's form a `HEAD` that leads elsewhere is a link, to a ref that may be packed.
        let link = form == PathForm::Linux && entry == "HEAD" && joined(&found, form) != asked;
        if !found.missing.is_empty() && !link {
            return Ok(false);
        }
    }
    Ok(true)
}

/// The length of a final path's root (`C:\`, `\\?\C:\`, `\\?\Volume{GUID}\`, or Linux's `/`),
/// with its separator.
pub(super) fn root_len(path: &str, form: PathForm) -> Option<usize> {
    if form == PathForm::Linux {
        return path.starts_with('/').then_some(1);
    }
    let prefix = [r"\\?\", r"\??\", r"\\.\"]
        .into_iter()
        .find(|prefix| path.starts_with(prefix))
        .map_or(0, str::len);
    let bare = path.get(prefix..)?;
    let drive = bare.as_bytes();
    if matches!(drive, [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic()) {
        return Some(prefix + 3);
    }
    let volume = bare.get(..7).filter(|volume| volume.eq_ignore_ascii_case("Volume{"))?;
    let end = bare.find('\\')?;
    (prefix > 0 && end > volume.len()).then_some(prefix + end + 1)
}

fn ends_with_ignore_ascii_case(text: &str, suffix: &str) -> bool {
    text.len() >= suffix.len()
        && text.get(text.len() - suffix.len()..).is_some_and(|end| end.eq_ignore_ascii_case(suffix))
}

#[cfg(test)]
mod tests;
