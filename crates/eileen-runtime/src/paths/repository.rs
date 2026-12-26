//! Which repository a git command uses, and what git may start by itself in it (BUILD.md section
//! 2.12, "Git runs code too"): the `GitFact`s of a shell line. It is found the way git finds it,
//! never by running git, which would read the very settings that this is about. What git starts is
//! in [`starts`].
//!
//! **The walk.** From the folder that the command works in, as the OS knows it with every link
//! followed, up to the first `.git` that leads to a git directory. A file of that name has to say
//! `gitdir: ` and lead to one, where git stops with an error if it does not; at a folder that is
//! none git goes on. A git directory has a `HEAD` that names a branch or a commit and, in the
//! folder that its `commondir` names or in itself, an `objects` and a `refs`.
//!
//! **Whose it is.** The job's own, when the final paths of its git directory and of the common one
//! are those that the job started with (`PathScope::git_dirs`) or lie below one of them. Below, in
//! `modules`, git keeps the repositories of the submodules. A worker changes no setting and no hook
//! there without a yes by hand, so what they start is as much the user's as what the job's
//! repository starts. What git itself writes there for a worker, a branch `x/HEAD` say, holds
//! nothing but hashes.
//!
//! **No guess.** The user is asked about a git command that has no fact, so whatever could make git
//! use another repository than the one found here gives none: a file that cannot be read, is too
//! long or holds anything else; a link to nothing; a `HEAD` that is a link or that git may not
//! take; an `objects` or a `refs` that nobody can look into, for which git goes on upward; a
//! repository in the job's folders, or below its own, that has its files, its objects, its refs or
//! its common directory somewhere else; and a worker's environment that names a repository
//! ([`NAMES_ONE`]). So does a file in conflict in a folder that a link leads to, since `git diff`
//! opens it all the same (`conflicts`). How the repository is kept that the job started
//! with is the user's choice, and nobody asks.
//!
//! **None to git.** Some repositories git finds and does not use, and then `git diff a keys`
//! compares two files as `diff` does: it reads `a` in the folder that a link `keys` leads to. Such
//! a one has no fact either. Git does not use what belongs to another user (`safe.directory`), be
//! it the root of the working tree, its `.git` or the git directory. Nor a git directory that no
//! `.git` leads to, since every worker's environment says `safe.bareRepository=explicit`: a bare
//! repository, and before version 2.44 the `.git` that a command works inside. And it goes up
//! neither to another disk nor to a folder of `GIT_CEILING_DIRECTORIES`. Nor is there a fact where
//! the line itself may make a git directory of a folder on the way, by `mkdir objects refs` and a
//! `> HEAD`.
//!
//! **Limits.** A link below `objects` or `refs` is not seen; whoever makes one writes in a git
//! directory, which takes a yes by hand. A git that does not know what the repository's settings
//! ask for (`core.repositoryFormatVersion`, `extensions`) does not use it either; what `git diff`
//! then compares the core has looked up, word by word. And a git before version 2.38, which does
//! not know `safe.bareRepository`, uses a bare repository that a `git switch` in the same line has
//! brought. Nor does the look see what another call does before git's own: of two calls judged side
//! by side, a `git merge` and a `git diff`, the second can print a file that the first leaves in
//! conflict behind a link.
//!
//! **What it reads.** Where paths lead comes from the `PathProbe` (decision D86), which opens no
//! share and no device. What stands in a file or a folder that the probe has settled comes from
//! [`GitFiles`], never more than a bound. Such a read has no deadline of its own, unlike the
//! probe's calls: on a disk of another computer that stops answering it waits as long as the system
//! does, and holds its place among the lines that are looked up meanwhile. The line itself is
//! answered in time all the same, without facts, so the user is asked.
//!
//! Prior art: git itself (git/git at dec13ab65fd1, `setup.c`: `repo_discovery_find_dir`,
//! `read_gitfile_gently`, `is_git_directory`, `get_common_dir_noenv`, `ensure_valid_ownership`; and
//! Git for Windows' `compat/mingw.c`, whose `mingw_getcwd` starts from the final path too) says
//! what has to be found. gitoxide (GitoxideLabs/gitoxide at 4ef6b6f18fa2, `gix-discover`) goes on
//! upward from a broken `.git`, where git stops; here such a line has no fact. Codex (openai/codex
//! at f8cc658d4616, `codex-rs/git-utils/src/worktree.rs`) refuses a `.git` that is a link and takes
//! a broken pointer for a boundary, which is where that idea is from; it asks whether to trust a
//! folder, and nothing about hooks. Gemini CLI (google-gemini/gemini-cli at 65067659da4d,
//! `packages/core/src/sandbox/utils/commandSafety.ts`) follows `git -C` and asks only whether it
//! leaves the workspace.

use std::fs;
use std::path::Path;

use eileen_contracts::core_io::GitFact;
use eileen_contracts::ids::Personal;
use eileen_supervisor::ipc::{NotRead, belongs_to_the_user, read_at_most};

use super::place::{Ask, MAX_DEPTH, Unclear, joined};
use super::trail::{Trail, above, drive};
use super::{Match, Parsed, PathForm, broad_key, separator};
use settings::{Settings, holds_only, is_as_written};

mod conflicts;
mod settings;
mod starts;

/// The longest `.git` file, `commondir` or `HEAD` read, in bytes. No OS has a longer path.
const MAX_POINTER: usize = 64 * 1024;

/// The variables with which git uses another repository, or another's objects or branches, than it
/// finds, or none.
const NAMES_ONE: [&str; 9] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    // From git 2.54 on, and what later versions call it.
    "GIT_REFERENCE_BACKEND",
    "GIT_REF_STORAGE_FORMAT",
    "GIT_OBJECT_STORAGE_FORMAT",
    // Then all that it finds belongs to somebody else.
    "GIT_TEST_ASSUME_DIFFERENT_OWNER",
];

/// The settings that say how a repository keeps its branches and its objects: `files`, or since git
/// 2.54 `files://<folder>` for those of another one.
const STORAGE: [&str; 2] = ["refStorage", "objectStorage"];

/// What stands in git's own files and folders, for paths that a `PathProbe` has settled.
pub(crate) trait GitFiles: Send + Sync {
    /// The whole of the file at `path`, when it has at most `longest` bytes; [`NotRead::NotAFile`]
    /// for a folder.
    fn read(&self, path: &str, longest: usize) -> Result<Vec<u8>, NotRead>;

    /// The names in the folder at `path`, at most `most` of them.
    fn names(&self, path: &str, most: usize) -> Result<Vec<String>, NotRead>;

    /// Whether what is at `path` belongs to the user that this process and every worker runs as. Of
    /// a link it is the link's own owner that counts.
    fn is_ours(&self, path: &str) -> Result<bool, NotRead>;

    /// The number of the disk that the folder at `path` is on, as git tells one from another.
    fn disk(&self, path: &str) -> Result<u64, NotRead>;
}

/// The computer's own.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OsFiles;

impl GitFiles for OsFiles {
    fn read(&self, path: &str, longest: usize) -> Result<Vec<u8>, NotRead> {
        read_at_most(Path::new(path), longest)
    }

    fn names(&self, path: &str, most: usize) -> Result<Vec<String>, NotRead> {
        let mut names = Vec::new();
        for entry in fs::read_dir(path)?.take(most) {
            names.push(entry?.file_name().to_string_lossy().into_owned());
        }
        Ok(names)
    }

    fn is_ours(&self, path: &str) -> Result<bool, NotRead> {
        Ok(belongs_to_the_user(Path::new(path))?)
    }

    #[cfg(unix)]
    fn disk(&self, path: &str) -> Result<u64, NotRead> {
        Ok(std::os::unix::fs::MetadataExt::dev(&fs::metadata(path)?))
    }

    /// On Windows git gives every file the same number.
    #[cfg(not(unix))]
    fn disk(&self, _path: &str) -> Result<u64, NotRead> {
        Ok(0)
    }
}

/// What a repository is looked for with.
#[derive(Clone, Copy)]
pub(super) struct Look<'a> {
    pub(super) ask: Ask<'a>,
    pub(super) files: &'a dyn GitFiles,
    /// The final paths of what the line itself writes.
    pub(super) written: &'a [String],
}

/// A repository, by the final paths of its folders.
struct Repository {
    /// What belongs to one working tree: its `HEAD` and its index.
    git_dir: String,
    /// What all its working trees share. The same folder, but for a worktree that was added.
    common_dir: String,
    /// The root of the working tree, which holds the `.git` that led here.
    work_tree: String,
    /// Its `objects` or its `refs` is a link.
    linked: bool,
}

/// Where the name of something in a folder leads.
struct There {
    path: String,
    /// It is a link.
    linked: bool,
}

/// The fact about the repository that git uses in `folder`, the final path of a folder that exists.
/// Its `command` and its `folder` are 0, for the caller to fill in. None when there is no
/// repository, or when nobody can say which it is.
pub(super) fn used_in(folder: &str, look: Look<'_>) -> Option<GitFact> {
    let (scope, form) = (look.ask.at.scope, look.ask.at.form);
    if NAMES_ONE.iter().any(|name| look.ask.at.env.contains_key(*name)) {
        return None;
    }
    let found = look.find(folder).ok()??;
    let dirs = [&found.git_dir, &found.common_dir].map(|dir| Parsed::new(dir, form));
    let own: Vec<_> = scope.git_dirs.iter().map(|own| Parsed::new(own, form)).collect();
    let is_known = scope.problem(form).is_none();
    // Whether the job started with both of its folders or, `below`, with one that holds them.
    let is_own = |below: bool| {
        let is_it = |dir: &Parsed, own: &Parsed| {
            dir.within(own, Match::Strict) && (below || own.within(dir, Match::Strict))
        };
        is_known && dirs.iter().all(|dir| own.iter().any(|own| is_it(dir, own)))
    };
    if !is_own(false) && !look.keeps_to_itself(&found).ok()? {
        return None;
    }
    if !look.conflicts_lie_there(&found).ok()? {
        return None;
    }
    let starts = look.starts(&found);
    Some(GitFact {
        command: 0,
        folder: 0,
        job_repo: is_own(true),
        git_dir: Personal::new(found.git_dir),
        has_hooks: starts.hooks,
        names_programs: starts.programs,
    })
}

impl Look<'_> {
    /// The repository that git finds from `folder`, a final path.
    fn find(self, folder: &str) -> Result<Option<Repository>, Unclear> {
        let disk = |folder: &str| self.files.disk(folder).map_err(|_| Unclear);
        let mut here = folder.to_owned();
        for _ in 0..MAX_DEPTH {
            if let Some(found) = self.of_the_tree(&here)? {
                return Ok(Some(found));
            }
            let Some(next) = above(&here, self.ask.at.form) else { return Ok(None) };
            // Git goes up to no other disk, and to none of the folders that this one names.
            let ceilings = self.ask.at.env.contains_key("GIT_CEILING_DIRECTORIES");
            if ceilings || self.may_become_one(&here)? || disk(&next)? != disk(&here)? {
                return Err(Unclear);
            }
            here = next;
        }
        Err(Unclear)
    }

    /// Whether the line itself may make a git directory of `folder`, which is none yet, before git
    /// comes there: it writes one of the names that are missing for it.
    fn may_become_one(self, folder: &str) -> Result<bool, Unclear> {
        let there = Parsed::new(folder, self.ask.at.form);
        for path in self.written {
            let path = Parsed::new(path, self.ask.at.form);
            let below = path.parts.get(there.parts.len());
            let Some(name) = below.filter(|_| path.within(&there, Match::Broad)) else { continue };
            let is_part = match broad_key(name).as_str() {
                // These two are files.
                "COMMONDIR" | "HEAD" => path.parts.len() == there.parts.len() + 1,
                "OBJECTS" | "REFS" => true,
                _ => false,
            };
            if is_part && self.entry(folder, name)?.is_none() {
                return Ok(true);
            }
        }
        // With this file what is missing is missing somewhere else, or the file is written again.
        Ok(!self.written.is_empty() && self.entry(folder, "commondir")?.is_some())
    }

    /// The repository of the working tree whose root is the folder `root`, a final path, when it is
    /// the root of one.
    fn of_the_tree(self, root: &str) -> Result<Option<Repository>, Unclear> {
        if let Some(dot_git) = self.entry(root, ".git")? {
            let found = match self.files.read(&dot_git.path, MAX_POINTER) {
                Ok(text) => Some(self.pointed_at(&text, root)?),
                // It is a folder.
                Err(NotRead::NotAFile) => self.repository(&dot_git.path, root)?,
                Err(NotRead::Missing | NotRead::TooLong | NotRead::Os(_)) => return Err(Unclear),
            };
            if let Some(found) = found {
                // Of a `.git` that is a link one system's git asks about the link, another's about
                // what it leads to.
                let by_name = self.child(root, ".git");
                let all = [root, &by_name, &dot_git.path, &found.git_dir];
                let is_ours = all.iter().all(|path| self.files.is_ours(path) == Ok(true));
                return if is_ours { Ok(Some(found)) } else { Err(Unclear) };
            }
        }
        // It may be a git directory itself, which git does not use wherever it merely finds one.
        if self.repository(root, root)?.is_some() { Err(Unclear) } else { Ok(None) }
    }

    /// The repository of the working tree `root` that the `.git` file there, which holds `text`,
    /// leads to.
    fn pointed_at(self, text: &[u8], root: &str) -> Result<Repository, Unclear> {
        let path = line(text)?.strip_prefix("gitdir: ").ok_or(Unclear)?;
        self.repository(&self.named(path, root)?, root)?.ok_or(Unclear)
    }

    /// The repository whose git directory is `dir`, a final path, when it is one, with the working
    /// tree `root`.
    fn repository(self, dir: &str, root: &str) -> Result<Option<Repository>, Unclear> {
        let Some(head) = self.entry(dir, "HEAD")? else { return Ok(None) };
        let common_dir = match self.entry(dir, "commondir")? {
            None => dir.to_owned(),
            Some(file) => self.named(line(&self.read(&file.path)?)?, dir)?,
        };
        let objects = self.entry(&common_dir, "objects")?;
        let (Some(objects), Some(refs)) = (objects, self.entry(&common_dir, "refs")?) else {
            return Ok(None);
        };
        if head.linked || !is_head(line(&self.read(&head.path)?)?) {
            return Err(Unclear);
        }
        for folder in [&objects.path, &refs.path] {
            // A file is no folder to the first of the two, and only the second has to go into one.
            self.files.names(folder, 0).map_err(|_| Unclear)?;
            self.entry(folder, "info")?;
        }
        let linked = objects.linked || refs.linked;
        let (git_dir, work_tree) = (dir.to_owned(), root.to_owned());
        Ok(Some(Repository { git_dir, common_dir, work_tree, linked }))
    }

    /// Whether a repository in the job's folders, or below its own, has all that git reads there
    /// too. One that has it elsewhere would show files that are not the job's under a name that is.
    fn keeps_to_itself(self, found: &Repository) -> Result<bool, Unclear> {
        let (scope, form) = (self.ask.at.scope, self.ask.at.form);
        let is_the_jobs = |dir: &str| {
            let dir = Parsed::new(dir, form);
            let folders = scope.job_folders.iter().chain(&scope.job_temp);
            let mut folders = folders.chain(&scope.git_dirs);
            folders.any(|folder| dir.within(&Parsed::new(folder, form), Match::Strict))
        };
        if !is_the_jobs(&found.git_dir) {
            return Ok(true);
        }
        let info = self.child(&self.child(&found.common_dir, "objects"), "info");
        let shared = self.settings(&found.common_dir, "config")?;
        let own = self.settings(&found.git_dir, "config.worktree")?;
        Ok(!found.linked
            && is_the_jobs(&found.common_dir)
            && self.entry(&info, "alternates")?.is_none()
            && shared.named(&STORAGE).all(|(_, value)| holds_only(value, b""))
            && self.works_in(found, &shared)
            && self.works_in(found, &own))
    }

    /// Whether `settings` name no other working tree than the one of `found`. Those of a submodule
    /// name the folder that its `.git` file is in.
    fn works_in(self, found: &Repository, settings: &Settings) -> bool {
        settings.named(&["worktree"]).all(|(_, path)| {
            let path = str::from_utf8(path).ok().filter(|path| is_as_written(path));
            let root = path.and_then(|path| self.named(path, &found.git_dir).ok());
            root.as_ref() == Some(&found.work_tree)
        })
    }

    /// Where the name `name` in `folder`, a final path, leads; none when nothing has it. A link to
    /// nothing is unclear: git takes some for missing and stops at others.
    fn entry(self, folder: &str, name: &str) -> Result<Option<There>, Unclear> {
        let asked = self.child(folder, name);
        let found = self.ask.probe.final_path(&asked, self.ask.deadline).map_err(|_| Unclear)?;
        let path = joined(&found, self.ask.at.form);
        let linked = path != asked;
        match (found.missing.is_empty(), linked) {
            (true, _) => Ok(Some(There { path, linked })),
            (false, false) => Ok(None),
            (false, true) => Err(Unclear),
        }
    }

    /// The path of the name `name` in `folder`.
    fn child(self, folder: &str, name: &str) -> String {
        let separator = separator(self.ask.at.form);
        format!("{}{separator}{name}", folder.trim_end_matches(separator))
    }

    /// The final path of the folder that a file of git's names as `path`, from the folder `base`.
    fn named(self, path: &str, base: &str) -> Result<String, Unclear> {
        let full = match self.ask.at.form {
            PathForm::Windows => path.starts_with(['/', '\\']) || drive(path).is_some(),
            PathForm::Linux => path.starts_with('/'),
        };
        let mut trail = Trail::of(if full { path } else { base }, self.ask)?;
        if !full {
            trail.follow(path, self.ask)?;
        }
        let found = trail.found(self.ask)?;
        if path.is_empty() || !found.missing.is_empty() {
            return Err(Unclear);
        }
        Ok(joined(&found, self.ask.at.form))
    }

    /// What stands in one of git's files of one line.
    fn read(self, path: &str) -> Result<Vec<u8>, Unclear> {
        self.files.read(path, MAX_POINTER).map_err(|_| Unclear)
    }
}

/// The text of one of git's files of one line, without the line's end.
fn line(text: &[u8]) -> Result<&str, Unclear> {
    let text = str::from_utf8(text).map_err(|_| Unclear)?;
    // Git stops at the first NUL.
    if text.contains('\0') { Err(Unclear) } else { Ok(text.trim_end_matches(['\r', '\n'])) }
}

/// Whether `text` is a `HEAD` as git writes it: the name of a ref, or the hash of a commit.
fn is_head(text: &str) -> bool {
    let hash = matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit());
    hash || text.starts_with("ref: refs/")
}

#[cfg(test)]
mod tests;
