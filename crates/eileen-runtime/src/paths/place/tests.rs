//! Placing path arguments over an in-memory disk: the spellings, the working folder, shares,
//! the allow-list, links, git directories, hard links, shortcuts and probe failures.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::time::Duration;

use eileen_contracts::core_io::{PathAccess, PathClass};
use eileen_platform::{
    Deadline, FakePathProbe, FileHandler, FinalPath, PathForm, PathProbe, PlatformError, ShareKind,
};
use serde_json::json;

use super::{MAX_DEPTH, MAX_NAMES, Place, Placed, place, tool_facts};
use crate::paths::{PathScope, separator};

mod linux;

const DEADLINE: Deadline = Deadline::after(Duration::from_secs(1));

/// A disk of one form's paths, a drive's by default, spelled exactly as tests write them: the
/// paths that exist, the links and junctions among them, and what the other probe calls answer.
struct Disk {
    form: PathForm,
    exists: BTreeSet<String>,
    links: BTreeMap<String, String>,
    shares: BTreeMap<String, ShareKind>,
    names: BTreeMap<String, Vec<String>>,
    shortcuts: BTreeMap<String, String>,
    calls: Mutex<Vec<(&'static str, String)>>,
}

impl Default for Disk {
    fn default() -> Self {
        Self::new(PathForm::Windows)
    }
}

impl Disk {
    fn new(form: PathForm) -> Self {
        Self {
            form,
            exists: BTreeSet::new(),
            links: BTreeMap::new(),
            shares: BTreeMap::new(),
            names: BTreeMap::new(),
            shortcuts: BTreeMap::new(),
            calls: Mutex::default(),
        }
    }

    /// Makes `path` and every folder above it exist.
    fn add(&mut self, path: &str) -> &mut Self {
        let mut at = String::new();
        for (n, part) in path.split(separator(self.form)).enumerate() {
            if n > 0 {
                at.push(separator(self.form));
            }
            at.push_str(part);
            if n > 0 {
                self.exists.insert(at.clone());
            }
        }
        self
    }

    fn link(&mut self, path: &str, target: &str) -> &mut Self {
        self.add(path);
        self.links.insert(path.to_owned(), target.to_owned());
        self
    }

    /// Makes `folder` a git directory.
    fn git_dir(&mut self, folder: &str) -> &mut Self {
        for entry in ["HEAD", "objects", "refs"] {
            self.add(&format!("{folder}{}{entry}", separator(self.form)));
        }
        self
    }

    fn opened(&self) -> Vec<String> {
        let calls = self.calls.lock().unwrap();
        calls
            .iter()
            .filter(|(call, _)| {
                matches!(*call, "final_path" | "link_names" | "short_path" | "shortcut_target")
            })
            .map(|(_, path)| path.clone())
            .collect()
    }

    fn record(&self, call: &'static str, path: &str) {
        self.calls.lock().unwrap().push((call, path.to_owned()));
    }
}

impl PathProbe for Disk {
    fn full_path(&self, path: &str) -> Result<String, PlatformError> {
        self.record("full_path", path);
        self.form.fully_qualified(path)?;
        Ok(match self.form {
            PathForm::Windows => path.replace('/', "\\"),
            // As Linux's probe answers: `..` is kept for the walk.
            PathForm::Linux => {
                let names = path.split('/').filter(|name| !name.is_empty() && *name != ".");
                format!("/{}", names.collect::<Vec<_>>().join("/"))
            }
        })
    }

    fn final_path(&self, path: &str, _deadline: Deadline) -> Result<FinalPath, PlatformError> {
        self.record("final_path", path);
        self.form.allow_listed(path)?;
        let separator = separator(self.form);
        let join = |parts: &[String]| parts.join(separator.to_string().as_str());
        // Under these prefixes Windows applies nothing: a slash is part of a name.
        let path = [r"\\?\", r"\??\"]
            .into_iter()
            .find_map(|prefix| path.strip_prefix(prefix))
            .unwrap_or(path);
        let mut parts: Vec<String> = path.split(separator).map(str::to_owned).collect();
        let mut at = 1;
        while at < parts.len() {
            if parts[at] == ".." {
                // The folder reached, which the root is for itself.
                let folder = at.max(2) - 1;
                parts.drain(folder..=at);
                at = folder;
                continue;
            }
            let here = join(&parts[..=at]);
            if let Some(target) = self.links.get(&here) {
                self.form.allow_listed(target)?;
                let mut resolved: Vec<String> =
                    target.split(separator).map(str::to_owned).collect();
                let depth = resolved.len();
                resolved.extend(parts.drain(at + 1..));
                parts = resolved;
                // A drive's targets all exist here; Linux's are walked, as its probe does.
                at = if self.form == PathForm::Linux { 1 } else { depth };
                continue;
            }
            if !self.exists.contains(&here) {
                break;
            }
            at += 1;
        }
        let existing = join(&parts[..at]);
        let existing = if at == 1 { format!("{existing}{separator}") } else { existing };
        Ok(FinalPath { existing, missing: parts.iter().skip(at).cloned().collect() })
    }

    fn link_names(&self, path: &str, _deadline: Deadline) -> Result<Vec<String>, PlatformError> {
        self.record("link_names", path);
        self.form.allow_listed(path)?;
        Ok(self.names.get(path).cloned().unwrap_or_else(|| vec![path.to_owned()]))
    }

    fn short_path(&self, path: &str, _deadline: Deadline) -> Result<Option<String>, PlatformError> {
        self.record("short_path", path);
        Ok(None)
    }

    fn share(
        &self,
        host: &str,
        share: &str,
        _deadline: Deadline,
    ) -> Result<ShareKind, PlatformError> {
        let key = format!(r"\\{host}\{share}").to_ascii_lowercase();
        self.record("share", &key);
        Ok(self.shares.get(&key).copied().unwrap_or(ShareKind::NotThisMachine))
    }

    fn shortcut_target(
        &self,
        path: &str,
        _deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        self.record("shortcut_target", path);
        self.form.allow_listed(path)?;
        Ok(self.shortcuts.get(path).cloned())
    }

    fn handler(
        &self,
        _extension: &str,
        _deadline: Deadline,
    ) -> Result<Option<FileHandler>, PlatformError> {
        Ok(None)
    }
}

fn scope() -> PathScope {
    PathScope {
        job_folders: vec![r"C:\job".to_owned()],
        job_temp: vec![r"C:\tmp\job".to_owned()],
        git_dirs: vec![r"C:\job\.git".to_owned()],
        snapshot: None,
        data_dirs: vec![r"C:\Users\u\AppData\Local\eileen".to_owned()],
        toolchains: Vec::new(),
        credentials: vec![r"C:\Users\u\.ssh".to_owned()],
        browser_profiles: Vec::new(),
    }
}

fn env() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("USERPROFILE".to_owned(), r"C:\Users\u".to_owned()),
        ("TEMP".to_owned(), r"C:\tmp\job".to_owned()),
    ])
}

fn disk() -> Disk {
    let mut disk = Disk::default();
    disk.add(r"C:\job\src\main.rs").git_dir(r"C:\job\.git").add(r"C:\Users\u\.ssh\id");
    disk
}

/// Each name `text` reaches, as (class, `git_component`, canonical).
fn placed(disk: &dyn PathProbe, text: &str) -> Vec<(PathClass, bool, String)> {
    let (scope, env) = (scope(), env());
    let at = Place { form: PathForm::Windows, cwd: r"C:\job", env: &env, scope: &scope };
    let all = place(text, at, disk, DEADLINE);
    all.into_iter()
        .map(|Placed { class, git_component, canonical }| (class, git_component, canonical))
        .collect()
}

fn one(class: PathClass, canonical: &str) -> Vec<(PathClass, bool, String)> {
    vec![(class, false, canonical.to_owned())]
}

#[test]
fn a_relative_or_rooted_path_is_placed_from_the_working_folder() {
    let disk = disk();
    assert_eq!(placed(&disk, r"src\main.rs"), one(PathClass::JobFolder, r"C:\job\src\main.rs"));
    assert_eq!(placed(&disk, "src/new.rs"), one(PathClass::JobFolder, r"C:\job\src\new.rs"));
    assert_eq!(placed(&disk, r"\Windows\x"), one(PathClass::Elsewhere, r"C:\Windows\x"));
    assert_eq!(
        placed(&disk, r"C:\job\src\main.rs"),
        one(PathClass::JobFolder, r"C:\job\src\main.rs")
    );
}

#[test]
fn a_drive_relative_or_empty_path_is_unknown_and_never_probed() {
    let disk = disk();
    assert_eq!(placed(&disk, "D:x"), one(PathClass::Unknown, "D:x"));
    assert_eq!(placed(&disk, ""), one(PathClass::Unknown, ""));
    assert_eq!(*disk.calls.lock().unwrap(), Vec::new());
}

#[test]
fn a_junction_out_of_the_job_folder_is_classified_where_it_leads() {
    let mut disk = disk();
    disk.link(r"C:\job\ext", r"D:\other").add(r"D:\other\.git\config");
    assert_eq!(
        placed(&disk, r"C:\job\ext\.git\config"),
        vec![(PathClass::Elsewhere, true, r"D:\other\.git\config".to_owned())]
    );
    disk.link(r"C:\job\keys", r"C:\Users\u\.ssh");
    assert_eq!(placed(&disk, r"keys\id"), one(PathClass::Credential, r"C:\Users\u\.ssh\id"));
}

#[test]
fn a_folder_holding_head_objects_and_refs_counts_as_a_git_component() {
    let mut disk = disk();
    disk.git_dir(r"C:\job\vendored").add(r"C:\job\vendored\hooks");
    assert_eq!(
        placed(&disk, r"vendored\hooks\pre-commit"),
        vec![(PathClass::GitInternals, true, r"C:\job\vendored\hooks\pre-commit".to_owned())]
    );
    disk.git_dir(r"D:\bare").link(r"C:\job\gd", r"D:\bare");
    assert_eq!(
        placed(&disk, r"gd\config"),
        vec![(PathClass::Elsewhere, true, r"D:\bare\config".to_owned())]
    );
    assert_eq!(placed(&disk, r"src\main.rs"), one(PathClass::JobFolder, r"C:\job\src\main.rs"));
}

#[test]
fn a_share_is_settled_by_name_and_opened_only_as_a_local_drive() {
    let mut disk = disk();
    disk.shares.insert(r"\\localhost\c$".to_owned(), ShareKind::AdminDrive('C'));
    disk.shares.insert(r"\\localhost\docs".to_owned(), ShareKind::OtherShare);
    assert_eq!(
        placed(&disk, r"\\localhost\C$\job\src\main.rs"),
        one(PathClass::JobFolder, r"C:\job\src\main.rs")
    );
    let unopened = [
        (r"\\server\share\x", PathClass::Elsewhere),
        (r"\\?\UNC\server\share\x", PathClass::Elsewhere),
        ("//server/share/x", PathClass::Elsewhere),
        (r"\\localhost\docs\x", PathClass::Unknown),
    ];
    for (path, class) in unopened {
        let disk = Disk { shares: disk.shares.clone(), ..Disk::default() };
        assert_eq!(placed(&disk, path).first().map(|placed| placed.0), Some(class), "{path}");
        assert!(disk.opened().iter().all(|call| call.starts_with(r"\\")), "{path} was opened");
    }
}

#[test]
fn a_pipe_or_a_device_is_unknown_and_never_opened() {
    for path in [r"\\.\pipe\eileen", r"\\?\GLOBALROOT\Device\x", r"\\.\NUL"] {
        let disk = disk();
        assert_eq!(placed(&disk, path).first().map(|placed| placed.0), Some(PathClass::Unknown));
        assert_eq!(disk.opened(), Vec::<String>::new(), "{path} was opened");
    }
}

#[test]
fn every_hard_link_name_and_a_shortcut_s_target_are_placed_too() {
    let mut disk = disk();
    disk.add(r"C:\job\a.txt").names.insert(
        r"C:\job\a.txt".to_owned(),
        vec![r"C:\job\a.txt".to_owned(), r"C:\Users\u\.ssh\id".to_owned()],
    );
    assert_eq!(
        placed(&disk, "a.txt"),
        vec![
            (PathClass::JobFolder, false, r"C:\job\a.txt".to_owned()),
            (PathClass::Credential, false, r"C:\Users\u\.ssh\id".to_owned()),
        ]
    );
    disk.add(r"C:\job\keys.LNK")
        .shortcuts
        .insert(r"C:\job\keys.LNK".to_owned(), r"%USERPROFILE%\.ssh\id".to_owned());
    let names = placed(&disk, "keys.LNK");
    assert!(names.contains(&(PathClass::JobFolder, false, r"C:\job\keys.LNK".to_owned())));
    assert!(names.contains(&(PathClass::Credential, false, r"C:\Users\u\.ssh\id".to_owned())));
}

#[test]
fn a_variable_is_placed_both_as_written_and_expanded() {
    let disk = disk();
    for path in [
        r"%userprofile%\.ssh\id",
        r"$env:USERPROFILE\.ssh\id",
        r"${USERPROFILE}\.ssh\id",
        r"~\.ssh\id",
    ] {
        let names = placed(&disk, path);
        assert!(
            names.contains(&(PathClass::Credential, false, r"C:\Users\u\.ssh\id".to_owned())),
            "{path}"
        );
        assert!(names.iter().any(|name| name.0 == PathClass::JobFolder), "{path} as written");
    }
    assert!(placed(&disk, r"%NOPE%\x").iter().any(|name| name.0 == PathClass::Unknown));
    assert_eq!(placed(&disk, r"$TEMP\x"), {
        let mut both = one(PathClass::JobFolder, r"C:\job\$TEMP\x");
        both.extend(one(PathClass::JobTemp, r"C:\tmp\job\x"));
        both
    });
}

#[test]
fn a_probe_that_fails_or_runs_past_its_deadline_gives_unknown() {
    let slow = FakePathProbe::default();
    slow.set_file_time(Duration::from_secs(2));
    assert_eq!(placed(&slow, r"C:\job\x"), one(PathClass::Unknown, r"C:\job\x"));
    let failing = FakePathProbe::default();
    failing
        .set_full_path(r"C:\job\x", Err(PlatformError::Refused { what: "path", reason: "test" }));
    assert_eq!(placed(&failing, "x"), one(PathClass::Unknown, r"C:\job\x"));
}

#[test]
fn a_path_deeper_than_the_walk_is_unknown() {
    let deep = |n| format!(r"C:\job\{}", vec!["d"; n].join("\\"));
    let class = |path: &str| placed(&disk(), path).first().map(|placed| placed.0);
    assert_eq!(class(&deep(MAX_DEPTH - 1)), Some(PathClass::JobFolder), "at the limit");
    assert_eq!(class(&deep(MAX_DEPTH)), Some(PathClass::Unknown), "past it");
}

#[test]
fn a_verbatim_path_is_taken_as_written_unless_it_reads_two_ways() {
    let mut disk = disk();
    disk.link(r"C:\job\keys", r"C:\Users\u\.ssh");
    assert_eq!(
        placed(&disk, r"\\?\C:\job\src\main.rs"),
        one(PathClass::JobFolder, r"C:\job\src\main.rs")
    );
    let two_ways = [
        r"\\?\C:\job\keys/id",
        r"\\?\C:\job\\keys\id",
        r"\??\C:\job\.\keys\id",
        r"\\?\C:\job\x\..\keys\id",
        r"C:\job\keys.\id",
        r"C:\job\keys \id",
        r"C:\job\notes.",
    ];
    for path in two_ways {
        let disk = Disk { links: disk.links.clone(), ..Disk::default() };
        assert_eq!(placed(&disk, path), one(PathClass::Unknown, path), "{path}");
        assert_eq!(disk.opened(), Vec::<String>::new(), "{path} was opened");
    }
}

#[test]
fn a_git_directory_named_as_the_path_itself_is_a_git_component() {
    let mut disk = disk();
    disk.git_dir(r"C:\job\vendored");
    assert_eq!(
        placed(&disk, r"C:\job\vendored"),
        vec![(PathClass::GitInternals, true, r"C:\job\vendored".to_owned())]
    );
}

#[test]
fn every_share_spelling_is_settled_by_name() {
    let mut shares = BTreeMap::new();
    shares.insert(r"\\localhost\c$".to_owned(), ShareKind::AdminDrive('C'));
    for path in [r"\\.\UNC\server\share\x", r"\??\UNC\server\share\x"] {
        let disk = Disk { shares: shares.clone(), ..Disk::default() };
        assert_eq!(placed(&disk, path).first().map(|placed| placed.0), Some(PathClass::Elsewhere));
        assert_eq!(disk.opened(), Vec::<String>::new(), "{path} was opened");
    }
    let disk = Disk { shares, ..disk() };
    assert_eq!(
        placed(&disk, r"\\?\UNC\localhost\C$\job\src\main.rs"),
        one(PathClass::JobFolder, r"C:\job\src\main.rs")
    );
}

#[test]
fn a_failed_share_link_or_shortcut_read_gives_unknown() {
    const REFUSED: PlatformError = PlatformError::Refused { what: "path", reason: "test" };
    let share = FakePathProbe::default();
    share.set_share("localhost", "C$", Err(REFUSED));
    assert_eq!(
        placed(&share, r"\\localhost\C$\job\x").first().map(|placed| placed.0),
        Some(PathClass::Unknown)
    );
    let names = FakePathProbe::default();
    names.set_link_names(r"C:\job\x", Err(REFUSED));
    assert!(placed(&names, r"C:\job\x").iter().any(|placed| placed.0 == PathClass::Unknown));
    let shortcut = FakePathProbe::default();
    shortcut.set_shortcut_target(r"C:\job\x.lnk", Err(REFUSED));
    assert!(placed(&shortcut, r"C:\job\x.lnk").iter().any(|placed| placed.0 == PathClass::Unknown));
}

#[test]
fn a_file_with_too_many_names_or_too_many_probe_calls_is_unknown() {
    let mut disk = disk();
    let many: Vec<String> = (0..=MAX_NAMES).map(|n| format!(r"C:\job\n{n}")).collect();
    for name in &many {
        disk.add(name);
    }
    disk.names.insert(many[0].clone(), many.clone());
    assert_eq!(
        placed(&disk, &many[0]).iter().filter(|placed| placed.0 == PathClass::Unknown).count(),
        1
    );

    // Each name of a file 63 components deep costs about 66 calls (its full and final paths
    // and a git test on every folder above it), so eight names need more than MAX_CALLS.
    let deep = |n: usize| format!(r"C:\job\n{n}\{}\f", vec!["d"; MAX_DEPTH - 4].join("\\"));
    let mut disk = Disk::default();
    let names: Vec<String> = (0..MAX_NAMES).map(deep).collect();
    for name in &names {
        disk.add(name);
    }
    disk.names.insert(names[0].clone(), names.clone());
    let all = placed(&disk, &names[0]);
    assert!(all.iter().any(|placed| placed.0 == PathClass::Unknown), "{all:?}");
}

#[test]
fn each_file_tool_s_path_argument_becomes_its_facts() {
    let (disk, scope, env) = (disk(), scope(), env());
    let at = Place { form: PathForm::Windows, cwd: r"C:\job", env: &env, scope: &scope };
    let facts = |tool: &str, input: serde_json::Value| {
        tool_facts(tool, &input, at, &disk, DEADLINE)
            .into_iter()
            .map(|fact| (fact.arg, fact.class, fact.access, fact.canonical.into_inner()))
            .collect::<Vec<_>>()
    };
    let job = |arg: &str, access, path: &str| {
        vec![(arg.to_owned(), PathClass::JobFolder, access, path.to_owned())]
    };
    assert_eq!(
        facts("Read", json!({"file_path": r"src\main.rs"})),
        job("file_path", PathAccess::Read, r"C:\job\src\main.rs")
    );
    assert_eq!(
        facts("Edit", json!({"file_path": r"C:\job\a"})),
        job("file_path", PathAccess::Write, r"C:\job\a")
    );
    assert_eq!(facts("Grep", json!({"pattern": "x"})), job("path", PathAccess::Read, r"C:\job"));
    assert_eq!(
        facts("Grep", json!({"pattern": "x", "path": "src"})),
        job("path", PathAccess::Read, r"C:\job\src")
    );
    assert_eq!(
        facts("Write", json!({"file_path": 7})),
        vec![("file_path".to_owned(), PathClass::Unknown, PathAccess::Write, "7".to_owned())]
    );
    assert_eq!(
        facts("MultiEdit", json!({"file_path": "a"})),
        job("file_path", PathAccess::Write, r"C:\job\a")
    );
    assert_eq!(
        facts("NotebookEdit", json!({"notebook_path": "n.ipynb"})),
        job("notebook_path", PathAccess::Write, r"C:\job\n.ipynb")
    );
    assert_eq!(facts("Glob", json!({"pattern": "*.rs"})), job("path", PathAccess::Read, r"C:\job"));
    assert_eq!(
        facts("Read", json!({"file_path": null})),
        vec![("file_path".to_owned(), PathClass::Unknown, PathAccess::Read, "null".to_owned())]
    );
    assert_eq!(facts("Read", json!({})), Vec::new(), "no path, so the core refuses");
    assert_eq!(facts("WebFetch", json!({"url": "https://example.com"})), Vec::new());
}
