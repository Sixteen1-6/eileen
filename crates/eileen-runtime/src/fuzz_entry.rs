//! The entry points of the fuzz targets this crate owns (BUILD.md section 4.7): `incident_bundle`
//! (the incident reader's directory names, manifests and diagnostic lanes), `windows_path` (the
//! two path rules every probe applies, and over the same bytes, in Windows' form and in
//! Linux's, the class rule and placing them as a tool's path argument),
//! `worker_hook_payload` (hook bodies, routes and the guard's replies), `http_request`
//! (the loopback HTTP parser, which fails closed) and `shell_facts` (a worker's shell line with
//! the files of git's that its commands meet). A rejected input is ordinary: an entry
//! returns `Err` only for a broken invariant, naming it, and its seed corpus replays as a test
//! in `it::fuzz_corpus`.

use eileen_contracts::core_io::{GitFact, PathClass};
use eileen_contracts::harness::{HookDecision, HookRequest};
use eileen_contracts::ids::IncidentId;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::time::Duration;

use eileen_core::shell;
use eileen_platform::{
    Deadline, FileHandler, FinalPath, PathProbe, PlatformError, ShareKind, path_allow_listed,
    path_fully_qualified,
};
use eileen_supervisor::ipc::NotRead;

use crate::cli::incident;
use crate::loopback::hooks::{self, HookEvent};
use crate::loopback::http;
use crate::paths::place::{Grounds, place};
use crate::paths::repository::GitFiles;
use crate::paths::shell::{Facts, line_facts};
use crate::paths::{Located, PathForm, PathScope, classify, separator};

/// Try the bytes as a directory name, a manifest and a diagnostic lane independently.
/// A malformed name must never let a path separator or terminal control into the report.
pub fn incident_bundle(data: &[u8]) -> Result<(), &'static str> {
    if let Ok(name) = str::from_utf8(data)
        && let Some(id) = incident::bundle_id(name)
    {
        let stamp = name.strip_suffix(&format!("Z_{id}")).ok_or("incident ID changed")?;
        if stamp.len() != "YYYY-MM-DDThh-mm-ss".len()
            || !stamp.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'-' | b'T'))
        {
            return Err("unsafe incident name");
        }
    }
    // The seeds' manifests carry this ID, so the fuzzer reaches the trigger check.
    let id = IncidentId::from_parts(0, 0);
    if let Ok(Some(trigger)) = incident::manifest_trigger(id, data)
        && !trigger.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    {
        return Err("unsafe incident trigger");
    }
    if let Ok(report) = incident::summary(data, incident::MAX_BYTES)
        && (report.lines().count() > 20
            || !report.bytes().all(|b| b.is_ascii_graphic() || matches!(b, b' ' | b'\n')))
    {
        return Err("incident summary exceeds one screen or contains unsafe text");
    }
    Ok(())
}

/// Both checks see the same worker path, including any embedded NUL. A refusal is normal.
/// Only the test and the fuzz target turn a broken invariant into a failure.
pub fn windows_path(data: &[u8]) -> Result<(), &'static str> {
    let path = String::from_utf8_lossy(data);
    let qualified = path_fully_qualified(&path).is_ok();
    let allowed = path_allow_listed(&path).is_ok();
    if (qualified || allowed) && path.contains('\0') {
        return Err("a path check accepted an embedded NUL");
    }
    if allowed && !qualified {
        return Err("an allowed path was not fully qualified");
    }
    // Under either exact prefix a slash is just another character. Substituting a letter
    // for it must never create or remove a separator between a UNC host and share.
    if (path.starts_with(r"\\?\") || path.starts_with(r"\??\"))
        && path.contains('/')
        && path_fully_qualified(&path.replace('/', "x")).is_ok() != qualified
    {
        return Err("a slash changed the components of a verbatim path");
    }
    if allowed && !drive_or_volume(&path) {
        return Err("the allow-list passed a path without a drive or volume root");
    }
    if allowed && path.starts_with(r"\\.\") && path.split(['\\', '/']).any(|part| part == "..") {
        return Err("a device path could climb past its drive");
    }
    path_class(&path)?;
    linux_class(&path)?;
    path_placed(&path, PathForm::Windows)?;
    path_placed(&path, PathForm::Linux)
}

/// Placing the bytes as a tool's path argument gives at least one name and never asks the probe
/// to open a path off the allow-list.
fn path_placed(path: &str, form: PathForm) -> Result<(), &'static str> {
    let (grounds, probe) = (grounds(form), Echo::new(form, Vec::new()));
    if place(path, grounds.place(), &probe, DEADLINE).is_empty() {
        return Err("a path argument was placed nowhere");
    }
    probe.kept_to_its_list()
}

const DEADLINE: Deadline = Deadline::after(Duration::from_secs(1));

/// A session in the job's folder of its form's scope.
fn grounds(form: PathForm) -> Grounds {
    let (scope, cwd, home) = match form {
        PathForm::Windows => (path_scope(), r"C:\work\job", ("USERPROFILE", r"C:\Users\u")),
        PathForm::Linux => (linux_scope(), "/home/u/job", ("HOME", "/home/u")),
    };
    let env = BTreeMap::from([(home.0.to_owned(), home.1.to_owned())]);
    Grounds { form, cwd: cwd.to_owned(), env, scope }
}

/// A probe of `form` in which every allow-listed path exists as its own final path, but for the
/// names in `missing`; `C$` is this machine's drive share, and an open of any other path is noted.
struct Echo {
    form: PathForm,
    missing: Vec<&'static str>,
    found: Mutex<BTreeSet<String>>,
    opened_off_list: Mutex<bool>,
}

impl Echo {
    const fn new(form: PathForm, missing: Vec<&'static str>) -> Self {
        let found = Mutex::new(BTreeSet::new());
        Self { form, missing, found, opened_off_list: Mutex::new(false) }
    }

    fn kept_to_its_list(&self) -> Result<(), &'static str> {
        if *self.opened_off_list.lock().map_err(|_| "the probe's lock was poisoned")? {
            return Err("placing asked the probe to open a path off the allow-list");
        }
        Ok(())
    }

    fn open(&self, path: &str) -> Result<(), PlatformError> {
        let checked = self.form.allow_listed(path);
        if checked.is_err()
            && let Ok(mut noted) = self.opened_off_list.lock()
        {
            *noted = true;
        }
        checked
    }
}

impl PathProbe for Echo {
    fn full_path(&self, path: &str) -> Result<String, PlatformError> {
        self.form.fully_qualified(path)?;
        Ok(path.to_owned())
    }

    fn final_path(&self, path: &str, _deadline: Deadline) -> Result<FinalPath, PlatformError> {
        self.open(path)?;
        if let Some((folder, name)) = path.rsplit_once(separator(self.form))
            && self.missing.contains(&name)
        {
            return Ok(FinalPath { existing: folder.to_owned(), missing: vec![name.to_owned()] });
        }
        if let Ok(mut found) = self.found.lock() {
            found.insert(path.to_owned());
        }
        Ok(FinalPath { existing: path.to_owned(), missing: Vec::new() })
    }

    fn link_names(&self, path: &str, _deadline: Deadline) -> Result<Vec<String>, PlatformError> {
        self.open(path)?;
        Ok(vec![path.to_owned()])
    }

    fn short_path(&self, path: &str, _deadline: Deadline) -> Result<Option<String>, PlatformError> {
        self.open(path)?;
        Ok(None)
    }

    fn share(
        &self,
        _host: &str,
        share: &str,
        _deadline: Deadline,
    ) -> Result<ShareKind, PlatformError> {
        Ok(if share.eq_ignore_ascii_case("C$") {
            ShareKind::AdminDrive('C')
        } else {
            ShareKind::NotThisMachine
        })
    }

    fn shortcut_target(
        &self,
        path: &str,
        _deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        self.open(path)?;
        Ok(Some(if self.form == PathForm::Linux { "~/x" } else { r"%USERPROFILE%\x" }.to_owned()))
    }

    fn handler(
        &self,
        _extension: &str,
        _deadline: Deadline,
    ) -> Result<Option<FileHandler>, PlatformError> {
        Ok(None)
    }
}

/// A worker's shell line and, each after a byte that no text holds, the `.git` file, the `HEAD`,
/// the `commondir` and the configuration that its git commands meet in every folder, in Windows'
/// form and in Linux's. Every path of a line that can be read has a fact, and nothing else has one.
/// Whatever the line and the files say, nothing is opened off the allow-list, no file is read that
/// the probe has not settled, no other repository is taken for the job's, and a configuration that
/// may name hooks has some.
pub fn shell_facts(data: &[u8]) -> Result<(), &'static str> {
    line_looked_up(data, PathForm::Windows)?;
    line_looked_up(data, PathForm::Linux)?;
    Ok(())
}

/// The facts of the line that `data` begins with, held against what [`shell_facts`] says of them.
fn line_looked_up(data: &[u8], form: PathForm) -> Result<Facts, &'static str> {
    let mut parts = data.split(|byte| *byte == 0xff);
    let mut part = || parts.next().unwrap_or_default();
    let line = String::from_utf8_lossy(part());
    let files = [".git", "HEAD", "commondir", "config"].map(|name| (name, part()));
    let none = files.iter().skip(1).filter(|(_, text)| text.is_empty()).map(|(name, _)| *name);
    let more = ["alternates", "config.worktree", "hooks", "modules", "msys-2.0.dll"];
    let missing = none.chain(more).collect();
    let (grounds, probe) = (grounds(form), Echo::new(form, missing));
    let git = GitTexts { probe: &probe, files, strayed: Mutex::new(false) };
    let facts = line_facts(&line, &grounds.cwd, grounds.place(), (&probe, &git), DEADLINE);
    probe.kept_to_its_list()?;
    if *git.strayed.lock().map_err(|_| "the lock of git's files was poisoned")? {
        return Err("a file was read that the probe has not settled");
    }
    let line = shell::bash_as_meant(&line).ok().map(|(line, _)| line);
    let marks = line.as_ref().map(shell::Line::marks).unwrap_or_default();
    let marks: BTreeSet<_> = marks.iter().map(|mark| mark.name.as_str()).collect();
    if marks != facts.paths.iter().map(|fact| fact.arg.as_str()).collect() {
        return Err("the facts are not those of the line's paths");
    }
    let mut folders = line.as_ref().map(shell::Line::git_folders).unwrap_or_default();
    for fact in &facts.git {
        let its =
            |there: &shell::GitFolder| (there.command, there.number) == (fact.command, fact.folder);
        let Some(at) = folders.iter().position(its) else {
            return Err("a repository that no git command looks for");
        };
        folders.swap_remove(at);
        repository_found(fact, files.map(|(_, text)| text), &grounds)?;
    }
    Ok(facts)
}

/// Holds the repository of `fact` against what stood in git's files.
fn repository_found(
    fact: &GitFact,
    [dot_git, head, _, config]: [&[u8]; 4],
    grounds: &Grounds,
) -> Result<(), &'static str> {
    if !dot_git.is_empty() && !dot_git.starts_with(b"gitdir: ") {
        return Err("a `.git` file that names no folder led to a repository");
    }
    let commit = head.trim_ascii_end();
    let hash = matches!(commit.len(), 40 | 64) && commit.iter().all(u8::is_ascii_hexdigit);
    let names_a_ref = head.starts_with(b"ref: refs/");
    if !hash && !names_a_ref {
        return Err("a repository with a `HEAD` that git may not take");
    }
    let same = |path: &String| match grounds.form {
        PathForm::Windows => path.to_ascii_lowercase(),
        PathForm::Linux => path.clone(),
    };
    let found = same(fact.git_dir.get());
    // One of them, or below it.
    let own = |dir: &String| {
        let rest = found.strip_prefix(same(dir).as_str());
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with(separator(grounds.form)))
    };
    if fact.job_repo && !grounds.scope.git_dirs.iter().any(own) {
        return Err("another repository was taken for the job's");
    }
    let config = String::from_utf8_lossy(config).to_ascii_lowercase();
    // The plainest way to write a setting: alone on its line.
    let sets = |names: &[&str]| {
        config.lines().any(|line| {
            let name = line.split('=').next().unwrap_or_default();
            names.contains(&name.trim_matches(|c: char| c.is_ascii_whitespace()))
        })
    };
    if sets(&["hookspath", "event", "path"]) && !fact.has_hooks {
        return Err("a setting that may name hooks was missed");
    }
    if sets(&["external", "textconv", "program", "path"]) && !fact.names_programs {
        return Err("a setting that names a program was missed");
    }
    Ok(())
}

/// Git's files by their names, the same in every folder. A `.git` with no text is a folder, and any
/// other name with none is missing.
struct GitTexts<'a> {
    probe: &'a Echo,
    files: [(&'static str, &'a [u8]); 4],
    /// Something was read that the probe had not said to exist.
    strayed: Mutex<bool>,
}

impl GitTexts<'_> {
    fn note(&self, path: &str) {
        let settled = self.probe.found.lock().is_ok_and(|found| found.contains(path));
        if !settled && let Ok(mut strayed) = self.strayed.lock() {
            *strayed = true;
        }
    }
}

impl GitFiles for GitTexts<'_> {
    fn read(&self, path: &str, longest: usize) -> Result<Vec<u8>, NotRead> {
        self.note(path);
        let name = path.rsplit(separator(self.probe.form)).next();
        let file = self.files.iter().find(|(file, _)| Some(*file) == name);
        match file {
            Some((_, text)) if text.len() > longest => Err(NotRead::TooLong),
            Some((_, text)) if !text.is_empty() => Ok(text.to_vec()),
            Some(_) | None => Err(NotRead::NotAFile),
        }
    }

    fn names(&self, path: &str, _most: usize) -> Result<Vec<String>, NotRead> {
        self.note(path);
        Ok(Vec::new())
    }
}

/// The class rule's invariants, with the bytes as both the path as written and its final path.
fn path_class(path: &str) -> Result<(), &'static str> {
    let scope = path_scope();
    let at = |path: &str| {
        let located = Located { written: path, final_path: path, under_git_dir: false };
        classify(located, &scope, PathForm::Windows)
    };
    let found = at(path);
    if at(&path.to_ascii_uppercase()) != found {
        return Err("ASCII case changed a path's class");
    }
    let slashed = path.replace('/', "\\");
    let rest = slashed.strip_prefix(r"\\.\").unwrap_or(&slashed);
    if rest.split('\\').any(|part| part == "." || part == "..")
        && found.class != PathClass::Unknown
        && !tier_three(found.class)
    {
        return Err("a path with a dot component took a class below tier 3");
    }
    let bare =
        [r"\\?\", r"\??\", r"\\.\"].into_iter().find_map(|prefix| slashed.strip_prefix(prefix));
    let share = match bare {
        Some(bare) => bare.get(..4).is_some_and(|unc| unc.eq_ignore_ascii_case(r"UNC\")),
        None => slashed.starts_with(r"\\"),
    };
    let strict = [
        PathClass::JobFolder,
        PathClass::JobTemp,
        PathClass::GitInternals,
        PathClass::SkillSnapshot,
        PathClass::Toolchain,
    ];
    if share && strict.contains(&found.class) {
        return Err("a share took a class that matches drive paths only");
    }
    // A tail Windows drops or reads as a stream on the last name never lowers the class.
    let last = path.rsplit(['\\', '/']).next().unwrap_or_default();
    if path.len() > last.len() && !last.is_empty() && last != "." && last != ".." {
        for tail in [".", " ", "::$INDEX_ALLOCATION", ":$DATA"] {
            let tailed = at(&format!("{path}{tail}"));
            if found.git_component && !tailed.git_component {
                return Err("a tail Windows ignores hid a .git component");
            }
            if tier_three(found.class) && !tier_three(tailed.class) {
                return Err("a tail Windows ignores took a path out of tier 3");
            }
            let job = |class| matches!(class, PathClass::JobFolder | PathClass::JobTemp);
            if strict.contains(&tailed.class)
                && tailed.class != found.class
                && !(job(tailed.class) && job(found.class))
            {
                return Err("a tail Windows ignores gave a path a lower class");
            }
        }
    }
    Ok(())
}

/// The class rule's invariants in Linux's form, with the bytes as both the path as written and
/// its final path: what a path is made to look like never gives it the job's class.
pub(crate) fn linux_class(path: &str) -> Result<(), &'static str> {
    let scope = linux_scope();
    let at = |path: &str| {
        let located = Located { written: path, final_path: path, under_git_dir: false };
        classify(located, &scope, PathForm::Linux)
    };
    let found = at(path);
    let names: Vec<&str> = path.split('/').filter(|name| !name.is_empty()).collect();
    let absolute = path.starts_with('/') && !path.contains('\0');
    if found.class != PathClass::Unknown && !tier_three(found.class) {
        if !absolute || path.contains(char::REPLACEMENT_CHARACTER) {
            return Err("a path Linux's form cannot read took a class below tier 3");
        }
        if names.iter().any(|name| matches!(*name, "." | "..")) {
            return Err("a Linux path with a dot component took a class below tier 3");
        }
        if matches!(names.first(), Some(&("dev" | "proc" | "sys"))) {
            return Err("a path in a kernel folder took a class below tier 3");
        }
        if let ["home", "u", "job", name, ..] = names.as_slice()
            && name.len() <= 8
            && name.split_once('~').is_some_and(|(_, number)| number.parse::<u32>().is_ok())
        {
            return Err("a short name hid the credential file in the job's folder");
        }
    }
    if absolute
        && matches!(names.as_slice(), ["proc", "self" | "thread-self" | "1", ..])
        && found.class != PathClass::Credential
    {
        return Err("a process's folder was no credential");
    }
    let plain = format!("/{}", names.join("/"));
    let inside = |folders: &[String]| {
        let rest = |folder: &String| plain.strip_prefix(folder.as_str());
        folders.iter().filter_map(rest).any(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    let job = inside(&scope.job_folders) || inside(&scope.job_temp);
    let held = match found.class {
        PathClass::JobFolder | PathClass::JobTemp => job,
        PathClass::GitInternals => inside(&scope.git_dirs) || (job && found.git_component),
        PathClass::SkillSnapshot => inside(scope.snapshot.as_slice()),
        PathClass::Toolchain => inside(&scope.toolchains),
        PathClass::Credential
        | PathClass::BrowserProfile
        | PathClass::EileenData
        | PathClass::Elsewhere
        | PathClass::Unknown => true,
    };
    if !held {
        return Err("a Linux path took the class of a folder it is not in");
    }
    if absolute && (at(&path.replace('/', "//")) != found || at(&format!("{path}/")) != found) {
        return Err("a repeated or trailing slash changed a Linux path's class");
    }
    if !found.git_component && at(&path.replace('\\', "x")).class != found.class {
        return Err("a backslash separated two names of a Linux path");
    }
    // `/PROC` is no kernel folder, so only the scope's own tier 3 folders are read without case.
    let upper = at(&path.to_ascii_uppercase());
    if tier_three(found.class)
        && !tier_three(upper.class)
        && !path.to_ascii_lowercase().contains("proc")
    {
        return Err("ASCII case took a Linux path out of tier 3");
    }
    if upper.git_component != found.git_component {
        return Err("ASCII case hid a .git component of a Linux path");
    }
    Ok(())
}

/// The classes no worker reaches without the user (section 2.12).
const fn tier_three(class: PathClass) -> bool {
    matches!(class, PathClass::Credential | PathClass::BrowserProfile | PathClass::EileenData)
}

/// The folders the class invariants test against: a job on a drive and on a share, a temporary
/// folder, a git directory and a credential folder inside it, and one folder of every other
/// class.
fn path_scope() -> PathScope {
    PathScope {
        job_folders: vec![r"C:\work\job".to_owned(), r"\\nas\work\job".to_owned()],
        job_temp: vec![r"C:\work\job\tmp".to_owned()],
        git_dirs: vec![r"D:\repos\main.git".to_owned(), r"C:\work\job\gitdir".to_owned()],
        snapshot: Some(r"C:\data\run\s\plugin".to_owned()),
        data_dirs: vec![r"C:\data".to_owned()],
        toolchains: vec![r"C:\cargo".to_owned()],
        credentials: vec![r"C:\work\job\.ssh".to_owned()],
        browser_profiles: vec![r"C:\profile".to_owned()],
    }
}

/// The folders Linux's invariants test against: [`path_scope`]'s kinds, with the job's worktree
/// under the first of two data folders. No name here holds an `x`, which stands in for a
/// backslash.
fn linux_scope() -> PathScope {
    let paths = |all: &[&str]| all.iter().map(|path| (*path).to_owned()).collect();
    PathScope {
        job_folders: paths(&["/home/u/job", "/home/u/.local/share/eileen/worktrees/job1"]),
        job_temp: paths(&["/home/u/job/tmp", "/tmp/job"]),
        git_dirs: paths(&["/srv/main.git", "/home/u/job/gitdir"]),
        snapshot: Some("/home/u/.local/share/eileen/run/s/plugin".to_owned()),
        data_dirs: paths(&["/home/u/.local/share/eileen", "/run/user/1000/eileen"]),
        toolchains: paths(&["/home/u/.cargo/registry"]),
        credentials: paths(&["/home/u/.ssh", "/home/u/job/.netrc"]),
        browser_profiles: paths(&["/home/u/.mozilla"]),
    }
}

/// Check the whole root component independently of the probe's byte offsets.
fn drive_or_volume(path: &str) -> bool {
    let rest = [r"\\?\", r"\??\", r"\\.\"]
        .into_iter()
        .find_map(|prefix| path.strip_prefix(prefix))
        .unwrap_or(path);
    let Some((root, _)) = rest.split_once('\\') else { return false };
    if matches!(root.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic()) {
        return true;
    }
    let Some((name, guid)) = root.split_once('{') else { return false };
    let Some(guid) = guid.strip_suffix('}') else { return false };
    path.starts_with(r"\\?\")
        && name.eq_ignore_ascii_case("volume")
        && guid.split('-').map(str::len).eq([8, 4, 4, 4, 12])
        && guid.bytes().all(|byte| byte == b'-' || byte.is_ascii_hexdigit())
}

/// One hook body from a worker, tried as every event's body, and one path tried as a hook
/// route. A body that parses keeps its event and request number and a non-empty tool name, a
/// route reproduces its path exactly, and no reply the guard can write says `allow`.
pub fn worker_hook_payload(data: &[u8]) -> Result<(), &'static str> {
    for event in HookEvent::ALL {
        match hooks::parse_body(event, 7, data) {
            Ok(Some(
                HookRequest::PreToolUse { request, tool_name, .. }
                | HookRequest::PermissionRequest { request, tool_name, .. },
            )) => {
                if !event.gating() || request != 7 {
                    return Err("a gating request from another event, or renumbered");
                }
                if tool_name.is_empty() {
                    return Err("a gating request with no tool name");
                }
            }
            Ok(Some(_)) if event.gating() => return Err("a gating event parsed as another"),
            Ok(Some(_) | None) | Err(_) => {}
        }
    }
    let text = String::from_utf8_lossy(data);
    if let Some(route) = hooks::route(&text) {
        let path = format!("/v1/hooks/claude/{}/{}", route.session, route.event.segment());
        if path != text {
            return Err("a route that does not reproduce its path");
        }
    }
    for decision in [
        HookDecision::None,
        HookDecision::Ask { reason: text.to_string() },
        HookDecision::Deny { reason: text.to_string() },
    ] {
        let reply = hooks::pre_tool_use_reply(&decision);
        let Ok(reply) = serde_json::from_slice::<serde_json::Value>(&reply) else {
            return Err("a guard reply that is not JSON");
        };
        if reply
            .pointer("/hookSpecificOutput/permissionDecision")
            .and_then(serde_json::Value::as_str)
            == Some("allow")
        {
            return Err("a guard reply that says allow");
        }
    }
    Ok(())
}

/// One request to the loopback endpoint. A head that parses took no more than the bytes given
/// and the limit, parses the same from exactly those bytes, has a plain path and a body within
/// the limit; one that has not ended is still under the limit.
pub fn http_request(data: &[u8]) -> Result<(), &'static str> {
    match http::parse_head(data) {
        Ok(Some((head, end))) => {
            if end > data.len() || end > http::MAX_HEAD {
                return Err("a head longer than its bytes or the limit");
            }
            if head.content_length > http::MAX_BODY {
                return Err("a body past the limit");
            }
            let plain = |b: u8| b.is_ascii_graphic() && !matches!(b, b'?' | b'#' | b'%');
            if !head.path.starts_with('/') || !head.path.bytes().all(plain) {
                return Err("a path that is not plain");
            }
            let controls = |text: &Option<String>| {
                text.as_ref()
                    .is_some_and(|text| text.bytes().any(|b| b.is_ascii_control() && b != b'\t'))
            };
            if controls(&head.bearer) || controls(&head.session) || controls(&head.host) {
                return Err("a header value with a control character");
            }
            let framed_otherwise = data.get(..end).is_some_and(|bytes| {
                bytes.split(|&b| b == b'\n').any(|line| {
                    line.len() >= 18
                        && line
                            .get(..18)
                            .is_some_and(|name| name.eq_ignore_ascii_case(b"transfer-encoding:"))
                })
            });
            if framed_otherwise {
                return Err("a head with a transfer encoding");
            }
            if data.get(..end).map(http::parse_head) != Some(Ok(Some((head, end)))) {
                return Err("a head that parses differently from its own bytes");
            }
        }
        Ok(None) if data.len() >= http::MAX_HEAD => return Err("an unended head past the limit"),
        Ok(None) => {}
        Err(error) => {
            if error.status().line().0 < 400 {
                return Err("a refusal answered with a success status");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use eileen_contracts::core_io::{GitFact, PathClass};
    use eileen_contracts::ids::IncidentId;

    use super::{incident_bundle, line_looked_up, linux_scope, path_scope};
    use crate::cli::CliError;
    use crate::cli::incident::{MAX_BYTES, bundle_id, manifest_trigger, summary};
    use crate::paths::{Located, PathForm, classify};

    fn corpus() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/incident_bundle")
    }

    fn seed(name: &str) -> Vec<u8> {
        std::fs::read(corpus().join(name)).unwrap()
    }

    // A rejected input is an ordinary fuzz case, so check that each seed still reaches the
    // branch it was written for.
    #[test]
    fn each_seed_reaches_the_parser_it_was_written_for() {
        let name = |file| String::from_utf8(seed(file)).unwrap();
        assert!(bundle_id(&name("leap-day")).is_some());
        for malformed in ["bad-date", "bad-time", "control-suffix"] {
            assert_eq!(bundle_id(&name(malformed)), None, "{malformed}");
        }

        let id = IncidentId::from_parts(0, 0);
        let trigger = |file| manifest_trigger(id, seed(file).as_slice());
        assert_eq!(trigger("manifest.toml"), Ok(Some("crash".to_owned())));
        assert_eq!(trigger("manifest-unknown-trigger"), Ok(None));
        assert_eq!(trigger("manifest-other-id"), Err(CliError::InvalidManifest));

        let report = summary(seed("ring-dump").as_slice(), MAX_BYTES).unwrap();
        for field in ["Turns 2", "Errors 1", "Restarts 1", "Stalls 1 (longest 730 ms)"] {
            assert!(report.contains(field), "{field} missing from {report}");
        }
        for route in ["replay", "worker"] {
            let row = report.lines().find(|line| line.contains(route)).unwrap();
            assert_eq!(row.matches(route).count(), 2, "route and outcome in {row}");
        }
        assert!(!report.contains("private"), "{report}");
        let report = summary(seed("truncated-event").as_slice(), MAX_BYTES).unwrap();
        assert!(report.contains("Errors 1") && report.contains("Skipped 1 unreadable line."));
    }

    #[test]
    fn each_class_seed_takes_the_class_it_was_written_for() {
        let folder =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/windows_path");
        let rows = [
            ("class-dotdot", PathClass::Unknown, false),
            ("class-share-job", PathClass::Elsewhere, false),
            ("class-stream-credential", PathClass::Credential, false),
            ("class-short-dotgit", PathClass::GitInternals, true),
            ("class-snapshot-device", PathClass::SkillSnapshot, false),
            ("class-git-dir-in-job", PathClass::GitInternals, false),
        ];
        for (seed, class, git_component) in rows {
            let path = String::from_utf8(std::fs::read(folder.join(seed)).unwrap()).unwrap();
            let found = classify(
                Located { written: &path, final_path: &path, under_git_dir: false },
                &path_scope(),
                PathForm::Windows,
            );
            assert_eq!((found.class, found.git_component), (class, git_component), "{seed}");
        }
    }

    #[test]
    fn each_linux_seed_takes_the_class_it_was_written_for() {
        let folder =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/windows_path");
        let rows = [
            ("linux-job", PathClass::JobFolder, false),
            ("linux-slashes", PathClass::JobFolder, false),
            ("linux-backslash", PathClass::Elsewhere, false),
            ("linux-newline", PathClass::Elsewhere, false),
            ("linux-case", PathClass::Elsewhere, false),
            ("linux-case-credential", PathClass::Credential, false),
            ("linux-dotgit-case", PathClass::GitInternals, true),
            ("linux-dotdot", PathClass::Credential, false),
            ("linux-short-name", PathClass::Unknown, false),
            ("linux-not-utf8", PathClass::Unknown, false),
            ("linux-proc-self-root", PathClass::Credential, false),
            ("linux-dev-fd", PathClass::Unknown, false),
            ("linux-runtime-data", PathClass::EileenData, false),
        ];
        for (seed, class, git_component) in rows {
            let bytes = std::fs::read(folder.join(seed)).unwrap();
            let path = String::from_utf8_lossy(&bytes);
            let located = Located { written: &path, final_path: &path, under_git_dir: false };
            let found = classify(located, &linux_scope(), PathForm::Linux);
            assert_eq!((found.class, found.git_component), (class, git_component), "{seed}");
        }
    }

    #[test]
    fn each_shell_seed_finds_what_it_was_written_for() {
        use PathClass::{Credential, Elsewhere, JobFolder, JobTemp, Unknown};

        let folder =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus/shell_facts");
        let found = |seed: &str, form| {
            let facts = line_looked_up(&std::fs::read(folder.join(seed)).unwrap(), form).unwrap();
            let says = |fact: &GitFact| (fact.job_repo, fact.has_hooks, fact.names_programs);
            let git: Vec<_> = facts.git.iter().map(says).collect();
            let paths: Vec<_> = facts.paths.iter().map(|fact| fact.class).collect();
            (git, paths)
        };
        // Whether the repository is the job's, has hooks and names programs, in Windows' form and
        // in Linux's.
        let own = &[(true, false, false)][..];
        let other = &[(false, false, false)][..];
        let hooks = &[(false, true, false)][..];
        let programs = &[(false, false, true)][..];
        let both = &[(false, true, true)][..];
        let rows = [
            ("pointer-own", own, own),
            ("pointer-drive", own, other),
            ("pointer-root", &[], own),
            ("pointer-share", &[], other),
            ("pointer-device", &[], other),
            ("pointer-kernel", &[], &[]),
            ("pointer-nul", &[], &[]),
            ("commondir", other, other),
            ("commondir-outside", &[], &[]),
            ("config-hooks-path", hooks, hooks),
            ("config-include", both, both),
            ("config-hook", both, both),
            ("config-filter", programs, programs),
            ("config-lfs", other, other),
            ("head-hash", other, other),
            ("head-other", &[], &[]),
        ];
        for (seed, windows, linux) in rows {
            assert_eq!(found(seed, PathForm::Windows).0, windows, "{seed} in Windows' form");
            assert_eq!(found(seed, PathForm::Linux).0, linux, "{seed} in Linux's form");
        }
        let rows = [
            ("line-cds", vec![JobFolder; 10], vec![JobFolder; 10]),
            ("line-bare-cd", vec![JobFolder; 4], vec![JobFolder; 4]),
            (
                "line-home",
                vec![JobFolder, Elsewhere, JobTemp],
                vec![JobFolder, Credential, JobTemp],
            ),
            (
                "line-drive",
                vec![JobFolder, JobFolder, Elsewhere, Unknown],
                vec![JobFolder, Elsewhere, Elsewhere, JobFolder],
            ),
            ("line-unclear", Vec::new(), Vec::new()),
        ];
        for (seed, windows, linux) in rows {
            assert_eq!(found(seed, PathForm::Windows).1, windows, "{seed} in Windows' form");
            assert_eq!(found(seed, PathForm::Linux).1, linux, "{seed} in Linux's form");
        }
    }

    // A capture cut short by a crash or a full disk ends at an arbitrary byte.
    #[test]
    fn every_seed_can_end_at_any_byte() {
        for entry in std::fs::read_dir(corpus()).unwrap() {
            let path = entry.unwrap().path();
            let bytes = std::fs::read(&path).unwrap();
            for end in 0..=bytes.len() {
                if let Err(broken) = incident_bundle(&bytes[..end]) {
                    panic!("{} cut at {end}: {broken}", path.display());
                }
            }
        }
    }
}
