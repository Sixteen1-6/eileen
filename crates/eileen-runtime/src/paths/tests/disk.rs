//! An in-memory disk for the tests of `paths`: the paths that exist, the links and junctions among
//! them, whose they are, what stands in the files, and what the other probe calls answer. It is a
//! `PathProbe` and a reader of git's files, and it notes every call.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Mutex;

use eileen_platform::{
    Deadline, FileHandler, FinalPath, PathForm, PathProbe, PlatformError, ShareKind,
};
use eileen_supervisor::ipc::NotRead;

use crate::paths::repository::GitFiles;
use crate::paths::separator;

/// `path`, written from the home and with slashes (`~/job/a`), as `form` spells it, so that a test
/// can say the same of both forms.
pub(in crate::paths) fn spelled(form: PathForm, path: &str) -> String {
    match form {
        PathForm::Windows => path.replacen('~', r"C:\Users\u", 1).replace('/', r"\"),
        PathForm::Linux => path.replacen('~', "/home/u", 1),
    }
}

/// A path of `form` as [`spelled`] takes it.
pub(in crate::paths) fn shown(form: PathForm, path: &str) -> String {
    let (path, home) = match form {
        PathForm::Windows => (bare(path).replace('\\', "/"), "C:/Users/u"),
        PathForm::Linux => (path.to_owned(), "/home/u"),
    };
    let below = path.strip_prefix(home).filter(|rest| rest.is_empty() || rest.starts_with('/'));
    below.map_or_else(|| path.clone(), |rest| format!("~{rest}"))
}

/// A disk of one form's paths, a drive's by default, spelled exactly as tests write them.
pub(in crate::paths) struct Disk {
    pub(in crate::paths) form: PathForm,
    /// Whether a final path begins with `\\?\`, as Windows' own does.
    pub(in crate::paths) verbatim: bool,
    pub(in crate::paths) exists: BTreeSet<String>,
    pub(in crate::paths) links: BTreeMap<String, String>,
    pub(in crate::paths) shares: BTreeMap<String, ShareKind>,
    pub(in crate::paths) names: BTreeMap<String, Vec<String>>,
    pub(in crate::paths) shortcuts: BTreeMap<String, String>,
    /// What stands in the files that are ever read. Anything else that exists reads as a folder.
    pub(in crate::paths) texts: BTreeMap<String, Vec<u8>>,
    /// The files and folders that nobody may read.
    pub(in crate::paths) locked: BTreeSet<String>,
    /// The folders that may be read, but not gone into.
    pub(in crate::paths) shut: BTreeSet<String>,
    /// Whether what is at a path is the user's, where the answer is anything but a yes.
    pub(in crate::paths) owners: BTreeMap<String, Result<bool, NotRead>>,
    /// The folders at which another disk begins than the one with the number 0, with what is said
    /// of its number.
    pub(in crate::paths) mounts: BTreeMap<String, Result<u64, NotRead>>,
    pub(in crate::paths) calls: Mutex<Vec<(&'static str, String)>>,
}

impl Default for Disk {
    fn default() -> Self {
        Self::new(PathForm::Windows)
    }
}

impl Disk {
    pub(in crate::paths) fn new(form: PathForm) -> Self {
        Self {
            form,
            verbatim: false,
            exists: BTreeSet::new(),
            links: BTreeMap::new(),
            shares: BTreeMap::new(),
            names: BTreeMap::new(),
            shortcuts: BTreeMap::new(),
            texts: BTreeMap::new(),
            locked: BTreeSet::new(),
            shut: BTreeSet::new(),
            owners: BTreeMap::new(),
            mounts: BTreeMap::new(),
            calls: Mutex::default(),
        }
    }

    /// Makes `path` and every folder above it exist.
    pub(in crate::paths) fn add(&mut self, path: &str) -> &mut Self {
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

    pub(in crate::paths) fn link(&mut self, path: &str, target: &str) -> &mut Self {
        self.add(path);
        self.links.insert(path.to_owned(), target.to_owned());
        self
    }

    /// Makes `path` a file that holds `text`.
    pub(in crate::paths) fn write(&mut self, path: &str, text: impl AsRef<[u8]>) -> &mut Self {
        self.add(path);
        self.texts.insert(path.to_owned(), text.as_ref().to_owned());
        self
    }

    /// Makes `folder` a git directory.
    pub(in crate::paths) fn git_dir(&mut self, folder: &str) -> &mut Self {
        let entry = |name: &str| format!("{folder}{}{name}", separator(self.form));
        let (head, objects, refs) = (entry("HEAD"), entry("objects"), entry("refs"));
        self.write(&head, "ref: refs/heads/main\n").add(&objects).add(&refs)
    }

    /// Every path that was looked at on the disk: opened, or asked where it leads.
    pub(in crate::paths) fn opened(&self) -> Vec<String> {
        let calls = self.calls.lock().unwrap();
        let opens = |call| !matches!(call, "full_path" | "share");
        calls.iter().filter(|(call, _)| opens(*call)).map(|(_, path)| path.clone()).collect()
    }

    fn record(&self, call: &'static str, path: &str) {
        self.calls.lock().unwrap().push((call, path.to_owned()));
    }
}

/// `path` without the prefix under which Windows applies nothing: a slash is part of a name there.
fn bare(path: &str) -> &str {
    [r"\\?\", r"\??\"].into_iter().find_map(|prefix| path.strip_prefix(prefix)).unwrap_or(path)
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
        let mut parts: Vec<String> = bare(path).split(separator).map(str::to_owned).collect();
        // A root ends with its separator, and nothing has a name after it.
        if matches!(parts.as_slice(), [_, last] if last.is_empty()) {
            parts.truncate(1);
        }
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
                    bare(target).split(separator).map(str::to_owned).collect();
                resolved.extend(parts.drain(at + 1..));
                parts = resolved;
                // Walked from its start, as every probe does: there may be links in it, or nothing.
                at = 1;
                continue;
            }
            if !self.exists.contains(&here) {
                break;
            }
            at += 1;
            if at < parts.len() && self.shut.contains(&here) {
                return Err(PlatformError::Refused { what: "path", reason: "no permission" });
            }
        }
        let existing = join(&parts[..at]);
        let existing = if at == 1 { format!("{existing}{separator}") } else { existing };
        let prefix = if self.verbatim { r"\\?\" } else { "" };
        Ok(FinalPath {
            existing: format!("{prefix}{existing}"),
            missing: parts.iter().skip(at).cloned().collect(),
        })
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

impl GitFiles for Disk {
    fn read(&self, path: &str, longest: usize) -> Result<Vec<u8>, NotRead> {
        self.record("read", path);
        let path = bare(path);
        if self.locked.contains(path) {
            return Err(NotRead::Os(io::ErrorKind::PermissionDenied));
        }
        match self.texts.get(path) {
            Some(text) if text.len() > longest => Err(NotRead::TooLong),
            Some(text) => Ok(text.clone()),
            None if self.exists.contains(path) => Err(NotRead::NotAFile),
            None => Err(NotRead::Missing),
        }
    }

    fn names(&self, path: &str, most: usize) -> Result<Vec<String>, NotRead> {
        self.record("names", path);
        let path = bare(path);
        if self.locked.contains(path) || self.texts.contains_key(path) {
            return Err(NotRead::Os(io::ErrorKind::PermissionDenied));
        }
        let separator = separator(self.form);
        let folder = format!("{path}{separator}");
        let below = self.exists.iter().filter_map(|path| path.strip_prefix(&folder));
        let names = below.filter(|name| !name.contains(separator));
        Ok(names.take(most).map(str::to_owned).collect())
    }

    fn is_ours(&self, path: &str) -> Result<bool, NotRead> {
        self.record("is_ours", path);
        self.owners.get(bare(path)).copied().unwrap_or(Ok(true))
    }

    fn disk(&self, path: &str) -> Result<u64, NotRead> {
        self.record("disk", path);
        let path = format!("{}{}", bare(path), separator(self.form));
        let on = |mount: &str| path.starts_with(&format!("{mount}{}", separator(self.form)));
        // Of two, the one further down.
        let mounts = self.mounts.iter().filter(|(mount, _)| on(mount));
        mounts.max_by_key(|(mount, _)| mount.len()).map_or(Ok(0), |(_, number)| *number)
    }
}
