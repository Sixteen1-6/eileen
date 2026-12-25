//! Which repository a git command uses, and whether git runs hooks in it (BUILD.md section 2.12,
//! "Git runs code too"): the `GitFact`s of a shell line. It is found the way git finds it, never by
//! running git, which would read the very configuration that this is about.
//!
//! **The walk.** From the folder that the command works in, as the OS knows it with every link
//! followed, up to the root. In each folder first its `.git`: a file has to say `gitdir: ` and lead
//! to a git directory, where git stops with an error if it does not; a folder counts if it is a git
//! directory, and git goes on if it is none. Then the folder itself, which is a git directory when
//! it is a bare repository, or when the command works inside a `.git`. A git directory has a `HEAD`
//! that names a branch or a commit and, in the folder that its `commondir` names or in itself, an
//! `objects` and a `refs`.
//!
//! **No guess.** The user is asked about a git command that has no fact, so whatever could make git
//! use another repository than the one found here gives none: a file that cannot be read, is too
//! long or holds anything else; a link to nothing; a `HEAD` that is a link or that git may not take;
//! an `objects` or a `refs` that nobody can look into, for which git goes on upward; a repository in
//! the job's folders that keeps its objects, its refs or its common directory somewhere else; and a
//! worker's environment that names a repository ([`NAMES_ONE`]).
//!
//! **Hooks.** A repository has them when its `hooks` folder holds anything but a `*.sample`, or when
//! its configuration may name some: `core.hooksPath`, a hook of its own (`[hook "x"]`, which git 2.54
//! runs), or another file that it includes. The text is searched for the words and nothing in it is
//! worked out. What cannot be read counts as having hooks, and so does a hooks folder or a
//! configuration that is a link, since whoever may write where it leads could add one. Hooks that
//! the user's own configuration names for every repository are the user's, and are not looked for.
//! Neither is `core.worktree`, with which a repository of the user's has its files elsewhere.
//!
//! **What it reads.** Where paths lead comes from the `PathProbe` (decision D86), which opens no
//! share and no device. What stands in a file or a folder that the probe has settled comes from
//! [`GitFiles`], never more than a bound.
//!
//! Prior art: git itself (git/git at dec13ab65fd1, `setup.c`: `setup_git_directory_gently_1`,
//! `read_gitfile_gently`, `is_git_directory`, `get_common_dir_noenv`; `hook.c`; and Git for Windows'
//! `compat/mingw.c`, whose `mingw_getcwd` starts from the final path too) says what has to be found.
//! gitoxide (GitoxideLabs/gitoxide at 4ef6b6f18fa2, `gix-discover`) goes on upward from a broken
//! `.git`, where git stops; here such a line has no fact. Codex (openai/codex at f8cc658d4616,
//! `codex-rs/git-utils/src/worktree.rs`) refuses a `.git` that is a link and takes a broken pointer
//! for a boundary, which is where that idea is from; it asks whether to trust a folder, and nothing
//! about hooks. Gemini CLI (google-gemini/gemini-cli at 65067659da4d,
//! `packages/core/src/sandbox/utils/commandSafety.ts`) follows `git -C` and asks only whether it
//! leaves the workspace.

use std::fs;
use std::path::Path;

use eileen_contracts::core_io::GitFact;
use eileen_contracts::ids::Personal;
use eileen_supervisor::ipc::{NotRead, read_at_most};

use super::place::{Ask, MAX_DEPTH, Unclear, joined};
use super::trail::{Trail, above, drive};
use super::{Match, Parsed, PathForm, separator};

/// The longest `.git` file, `commondir` or `HEAD` read, in bytes. No OS has a longer path.
const MAX_POINTER: usize = 64 * 1024;

/// The longest configuration read, in bytes. A longer one counts as naming hooks.
const MAX_CONFIG: usize = 256 * 1024;

/// The most names of a hooks folder read. Git's own samples are fourteen; a folder with this many
/// names counts as holding hooks.
const MAX_HOOKS: usize = 64;

/// The variables with which git uses another repository, or another's objects, than it finds.
const NAMES_ONE: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
];

/// What stands in git's own files and folders, for paths that a `PathProbe` has settled.
pub(crate) trait GitFiles: Send + Sync {
    /// The whole of the file at `path`, when it has at most `longest` bytes; [`NotRead::NotAFile`]
    /// for a folder.
    fn read(&self, path: &str, longest: usize) -> Result<Vec<u8>, NotRead>;

    /// The names in the folder at `path`, at most `most` of them.
    fn names(&self, path: &str, most: usize) -> Result<Vec<String>, NotRead>;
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
}

/// What a repository is looked for with.
#[derive(Clone, Copy)]
pub(super) struct Look<'a> {
    pub(super) ask: Ask<'a>,
    pub(super) files: &'a dyn GitFiles,
}

/// A repository, by the final paths of its folders.
struct Repository {
    /// What belongs to one working tree: its `HEAD` and its index.
    git_dir: String,
    /// What all its working trees share. The same folder, but for a worktree that was added.
    common_dir: String,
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
/// Its `command` is 0, for the caller to fill in. None when there is no repository, or when nobody
/// can say which it is.
pub(super) fn used_in(folder: &str, look: Look<'_>) -> Option<GitFact> {
    let (scope, form) = (look.ask.at.scope, look.ask.at.form);
    if NAMES_ONE.iter().any(|name| look.ask.at.env.contains_key(*name)) {
        return None;
    }
    let found = look.find(folder).ok()??;
    let dirs = [&found.git_dir, &found.common_dir];
    let job_repo = scope.problem(form).is_none()
        && dirs.into_iter().all(|dir| {
            let dir = Parsed::new(dir, form);
            let mut own = scope.git_dirs.iter().map(|own| Parsed::new(own, form));
            own.any(|own| dir.within(&own, Match::Strict) && own.within(&dir, Match::Strict))
        });
    if !job_repo && !look.keeps_to_itself(&found).ok()? {
        return None;
    }
    let has_hooks = look.has_hooks(&found).unwrap_or(true);
    Some(GitFact { command: 0, git_dir: Personal::new(found.git_dir), job_repo, has_hooks })
}

impl Look<'_> {
    /// The repository that git finds from `folder`, a final path.
    fn find(self, folder: &str) -> Result<Option<Repository>, Unclear> {
        let mut here = folder.to_owned();
        for _ in 0..MAX_DEPTH {
            if let Some(dot_git) = self.entry(&here, ".git")? {
                let found = match self.files.read(&dot_git.path, MAX_POINTER) {
                    Ok(text) => Some(self.pointed_at(&text, &here)?),
                    // It is a folder.
                    Err(NotRead::NotAFile) => self.repository(&dot_git.path)?,
                    Err(NotRead::Missing | NotRead::TooLong | NotRead::Os(_)) => {
                        return Err(Unclear);
                    }
                };
                if found.is_some() {
                    return Ok(found);
                }
            }
            if let Some(bare) = self.repository(&here)? {
                return Ok(Some(bare));
            }
            match above(&here, self.ask.at.form) {
                Some(folder) => here = folder,
                None => return Ok(None),
            }
        }
        Err(Unclear)
    }

    /// The repository that the `.git` file in `folder`, which holds `text`, leads to.
    fn pointed_at(self, text: &[u8], folder: &str) -> Result<Repository, Unclear> {
        let path = line(text)?.strip_prefix("gitdir: ").ok_or(Unclear)?;
        self.repository(&self.named(path, folder)?)?.ok_or(Unclear)
    }

    /// The repository whose git directory is `dir`, a final path, when it is one.
    fn repository(self, dir: &str) -> Result<Option<Repository>, Unclear> {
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
        Ok(Some(Repository { git_dir: dir.to_owned(), common_dir, linked }))
    }

    /// Whether a repository in the job's folders has all that git reads there too. One that has it
    /// elsewhere would show files that are not the job's under a name that is.
    fn keeps_to_itself(self, found: &Repository) -> Result<bool, Unclear> {
        let (scope, form) = (self.ask.at.scope, self.ask.at.form);
        let in_the_jobs_folders = |dir: &str| {
            let dir = Parsed::new(dir, form);
            let mut folders = scope.job_folders.iter().chain(&scope.job_temp);
            folders.any(|folder| dir.within(&Parsed::new(folder, form), Match::Strict))
        };
        if !in_the_jobs_folders(&found.git_dir) {
            return Ok(true);
        }
        let info = self.child(&self.child(&found.common_dir, "objects"), "info");
        Ok(!found.linked
            && in_the_jobs_folders(&found.common_dir)
            && self.entry(&info, "alternates")?.is_none())
    }

    /// Whether git may run something that the repository brings along.
    fn has_hooks(self, found: &Repository) -> Result<bool, Unclear> {
        for dir in [&found.common_dir, &found.git_dir] {
            if let Some(hooks) = self.entry(dir, "hooks")? {
                let names = self.files.names(&hooks.path, MAX_HOOKS).map_err(|_| Unclear)?;
                let samples = names.iter().all(|name| name.ends_with(".sample"));
                if hooks.linked || !samples || names.len() >= MAX_HOOKS {
                    return Ok(true);
                }
            }
            for name in ["config", "config.worktree"] {
                let Some(config) = self.entry(dir, name)? else { continue };
                let text = self.files.read(&config.path, MAX_CONFIG).map_err(|_| Unclear)?;
                if config.linked || names_hooks(&text) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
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

/// Whether the configuration `text` may name hooks, itself or in a file that it includes. Git reads
/// the names of sections and of keys in any case, and lets nothing stand inside them.
fn names_hooks(text: &[u8]) -> bool {
    let text = text.to_ascii_lowercase();
    ["hookspath", "[hook", "[include"]
        .iter()
        .any(|name| text.windows(name.len()).any(|part| part == name.as_bytes()))
}

#[cfg(test)]
mod tests;
