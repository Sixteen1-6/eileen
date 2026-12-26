//! Git for coding jobs (BUILD.md sections 2.5 and 6.5): the worktree a fan-out child works in,
//! and the snapshot a single coding job records of the user's checkout before it edits in
//! place, so that "undo that" can put back what was there.
//!
//! - Every call runs the user's `git` through `eileen_supervisor` with a deadline, from an
//!   environment the caller gives less its `GIT_` variables (those choosing configuration files
//!   aside), in a Job Object killed when the deadline passes. A call
//!   killed that way can leave `index.lock` behind, and git then refuses to write the index
//!   until it is removed. The commits Eileen makes carry Eileen's own name, never the user's.
//! - No call starts a program that a repository's settings name, and none fetches: hooks, clean
//!   and smudge filters (Git LFS's too) and the file system monitor are off, and so is recursion
//!   into submodules. The `quiet` module, the only one that starts git, says how. For that git
//!   has to be 2.31 or newer. A repository that another user of the computer owns is refused, as
//!   git does nothing in it.
//! - A snapshot is one ref under [`SNAPSHOT_PREFIX`] (the core names it `refs/eileen/<job>`),
//!   created once and written last, so it is whole or absent. It points at a commit whose
//!   first parent is the commit checked out, whose second parent, when there were uncommitted
//!   changes to tracked files or the index, is the commit `git stash create` made of them, and
//!   whose tree holds a `manifest`: the branch checked out and the names of the untracked
//!   files. The contents of untracked files are not recorded, as `git stash create` records
//!   none. The parents keep both commits from garbage collection while the ref stays.
//! - [`Git::snapshot`] and [`Git::restore`] refuse a checkout they cannot record or put back
//!   whole: a folder that is not the top of its working tree (so also one whose
//!   `core.worktree` points elsewhere, and one with such a submodule), a merge, rebase,
//!   cherry-pick or revert under way, a file marked assume-unchanged or one marked
//!   skip-worktree that is present, whose edits `git stash create` skips, a folder or
//!   untracked file where the index has a tracked file, which it records as no change, or a
//!   tracked file under a filter that the settings name: with the filter off, a large file
//!   under Git LFS would come back as its pointer. `git stash create` itself refuses an index
//!   with conflicts or intent-to-add entries. A submodule's own checkout is neither recorded
//!   nor touched.
//! - [`Git::snapshot`] also refuses a file staged for deletion that is still in the working
//!   tree, since applying the stash would delete it.
//! - [`Git::restore`] refuses when another branch is checked out than the one the snapshot
//!   recorded, or when a file whose content no commit holds sits where it would write one. It
//!   records what it replaces as the snapshot `<name>-replaced-<n>`, resets the checkout to the
//!   first parent and applies the second with its index. It deletes or overwrites no file
//!   whose content no commit holds: one that only the commits and the index since the snapshot
//!   track is taken out of the index first, so the reset leaves it, and the result names it
//!   among the untracked files that appeared since. The contents of untracked files the job
//!   deleted are gone, as they were never recorded.
//! - A worktree is added on a new branch from its base, first without files: which programs its
//!   settings name and where its files would go is asked in it, and only then are they written. A
//!   file under a filter comes as git stores it. When that fails, the worktree is taken back.
//! - It is removed with `git worktree remove`, which refuses one that holds changes or untracked
//!   files, also those that a setting hides, and deletes its ignored files, such as build output.
//!   One with an assume-unchanged file, a present skip-worktree file or anything in the folder of a
//!   submodule is refused first, since git would delete such work unseen. The branch stays, also
//!   after a failure.
//! - Names that reach a command line are checked first: refs and branches are runs of ASCII
//!   letters, digits, `.`, `_` and `-` between slashes, never starting with `-` or `.`, and
//!   paths are absolute, so none is read as an option. Output is read up to
//!   [`MAX_OUTPUT_BYTES`]; standard error is drained and dropped, since it names the user's
//!   files.

pub(crate) mod fuzz;
mod quiet;
mod snapshot;
#[cfg(test)]
mod tests;

use std::ffi::OsStr;
use std::io;
use std::io::ErrorKind::{NotADirectory, NotFound};
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_contracts::harness::WorktreeSpec;
use eileen_supervisor::Child;
use eileen_supervisor::watch::with_deadline;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};

use quiet::{AS_GIT_REMOVES, Quiet};
use snapshot::place;

/// Where every snapshot's ref lives.
pub const SNAPSHOT_PREFIX: &str = "refs/eileen/";

/// What a restore appends to the snapshot's name, before a number, to keep what it replaced.
pub const REPLACED_SUFFIX: &str = "-replaced-";

/// The most restores of one snapshot, each keeping what it replaced under its own number.
pub const MAX_RESTORES: u32 = 99;

/// How long one quick call may take: reading or writing a ref or one object.
pub const GIT_DEADLINE: Duration = Duration::from_secs(30);

/// How long a call that reads or writes the whole index or working tree may take: listing
/// files, `git stash create`, `diff`, `reset --hard`, applying a stash, adding a worktree.
pub const TREE_DEADLINE: Duration = Duration::from_secs(300);

/// The most standard output kept from one call. A longer list of untracked files is not kept.
pub const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

/// The most new untracked files a restore names.
pub const MAX_LEFT: usize = 100;

/// The longest ref or branch name accepted.
const MAX_NAME_BYTES: usize = 200;

/// The name and address on the snapshot commits.
const SNAPSHOT_AUTHOR: (&str, &str) = ("Eileen", "eileen@localhost.invalid");

/// The folder under Eileen's data directory that `core.hooksPath` names: empty, so no hook runs.
const HOOKS_OFF: &str = "git-hooks-off";

/// The `GIT_` variables of the caller's environment that are kept: they choose configuration
/// files. Every other one could point git at another repository, index or setting.
const GIT_VARIABLES_KEPT: [&str; 3] =
    ["GIT_CONFIG_NOSYSTEM", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM"];

/// Runs the user's `git` for Eileen.
#[derive(Debug, Clone)]
pub struct Git {
    exe: PathBuf,
    env: Vec<(String, String)>,
    hooks_off: PathBuf,
}

/// What a snapshot holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The commit checked out.
    pub head: String,
    /// The commit of the uncommitted changes, when there were any.
    pub stash: Option<String>,
    /// The branch checked out, as a full ref; `None` when the checkout was detached.
    pub branch: Option<String>,
    /// How many untracked files there were; `None` when their list was too long to keep.
    pub untracked: Option<usize>,
}

/// What a restore did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    /// The snapshot that keeps what the restore replaced: `<name>-replaced-<n>`.
    pub replaced_name: String,
    /// What it replaced.
    pub replaced: Snapshot,
    /// Untracked files that appeared after the snapshot and were left in place, at most
    /// [`MAX_LEFT`] of them in order; `None` when either list was too long to keep.
    pub left: Option<Vec<String>>,
    /// How many such files there were in all; 0 when `left` is `None`.
    pub left_count: usize,
}

/// Why a git call for a job failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GitError {
    /// The executable, the data directory, a repository or a worktree path is not absolute.
    #[error("a path given for git is not absolute")]
    NotAbsolute,
    /// A snapshot name is not a ref under `refs/eileen/` this module accepts, or leaves no
    /// room for the names of what its restores replace.
    #[error("the snapshot name is not a ref under refs/eileen/")]
    BadSnapshotName,
    /// A branch or base is not a name this module accepts.
    #[error("the branch or base is not a name git can take safely")]
    BadName,
    /// The folder that turns hooks off could not be made, or holds files.
    #[error("the folder that turns git hooks off is not an empty folder")]
    HooksFolder,
    /// A folder the call needs could not be made.
    #[error("a folder for the worktree could not be made: {kind}")]
    Folder {
        /// The OS's error.
        kind: io::ErrorKind,
    },
    /// Git could not be started.
    #[error("git could not start: {kind}")]
    Spawn {
        /// The OS's error.
        kind: io::ErrorKind,
    },
    /// A call passed its deadline and was killed.
    #[error("git {step} gave no answer within {secs} s")]
    Deadline {
        /// The step.
        step: &'static str,
        /// The deadline, in seconds.
        secs: u64,
    },
    /// Reading a call's output or waiting for it failed.
    #[error("waiting for git {step} failed: {kind}")]
    Wait {
        /// The step.
        step: &'static str,
        /// The OS's error.
        kind: io::ErrorKind,
    },
    /// A call exited with an error.
    #[error("git {step} failed with exit code {code:?}")]
    Failed {
        /// The step.
        step: &'static str,
        /// Its exit code, `None` when a signal ended it.
        code: Option<i32>,
    },
    /// A call's answer was not of the form expected.
    #[error("git {step} gave an answer this module cannot read")]
    Unexpected {
        /// The step.
        step: &'static str,
    },
    /// Git does nothing in the repository, since another user of the computer owns it. The user can
    /// allow that with git's own setting `safe.directory`.
    #[error("another user of this computer owns the repository")]
    ForeignOwner,
    /// Git is older than 2.31 and takes no settings from its environment, so what the
    /// repository's settings start could not be turned off.
    #[error("git is older than 2.31")]
    TooOld,
    /// The folder is not the top of its working tree, or the files of a new worktree or of a
    /// submodule belong elsewhere by its settings.
    #[error("the folder is not the top of a git working tree")]
    NotTopLevel,
    /// A merge, rebase, cherry-pick or revert is under way.
    #[error("a merge, rebase, cherry-pick or revert is under way")]
    InProgress,
    /// A tracked file is marked assume-unchanged, so its edits would not be recorded.
    #[error("a tracked file is marked assume-unchanged")]
    AssumeUnchanged,
    /// A file marked skip-worktree is in the working tree, so its edits would not be recorded.
    #[error("a file marked skip-worktree is in the working tree")]
    SkipWorktree,
    /// A folder or an untracked file sits where the index has a tracked file, or a file staged
    /// for deletion is still in the working tree.
    #[error("an untracked file or folder sits where a tracked file is or was")]
    PathTaken,
    /// There is something in the folder of a submodule. Git removes no worktree in which one is
    /// checked out, and says nothing of files where none is.
    #[error("the folder of a submodule is not empty")]
    InSubmodule,
    /// A filter that the settings name changes a tracked file when git reads or writes it. With
    /// the filter off, putting the checkout back would write the file as git stores it.
    #[error("a filter of the settings changes a tracked file")]
    Filtered,
    /// More than 256 submodules are checked out, so not each could be asked what its settings
    /// name.
    #[error("the repository has too many submodules")]
    TooManySubmodules,
    /// The repository has no commit checked out yet.
    #[error("the repository has no commit to snapshot")]
    NoCommit,
    /// A snapshot by that name exists already.
    #[error("a snapshot by that name exists already")]
    SnapshotExists,
    /// No snapshot by that name exists.
    #[error("no snapshot by that name exists")]
    NoSnapshot,
    /// Another branch is checked out than the one the snapshot recorded.
    #[error("another branch is checked out than the one the snapshot recorded")]
    BranchMoved,
    /// A file no commit holds sits where the restore would write one.
    #[error("a file no commit holds sits where the restore would write one")]
    RestoreBlocked,
    /// The snapshot was restored [`MAX_RESTORES`] times already.
    #[error("the snapshot was restored too often to keep what another restore replaces")]
    TooManyRestores,
}

/// One call's answer.
struct Answer {
    code: Option<i32>,
    /// Standard output, as [`Read`] said to keep it.
    stdout: Kept,
}

/// How a call's standard output is read.
#[derive(Debug, Clone, Copy)]
enum Read {
    /// Its first bytes, up to the count given.
    Keep(usize),
    /// As `ls-files -v -s -z` entries, keeping only what [`Kept`] says of them.
    Entries,
}

/// What was read of a call's standard output.
#[derive(Debug, Default, PartialEq, Eq)]
struct Kept {
    /// The bytes kept, for [`Read::Keep`].
    bytes: Vec<u8>,
    /// Whether more came than was kept: past the count, or past [`MAX_OUTPUT_BYTES`] of the
    /// entries' paths.
    cut: bool,
    /// For [`Read::Entries`], whether an entry's tag is a lowercase letter: assume-unchanged.
    marked: bool,
    /// For [`Read::Entries`], the paths of the entries tagged `S`: skip-worktree.
    skipped: Vec<Vec<u8>>,
    /// For [`Read::Entries`], the paths of the other entries that are submodules.
    links: Vec<Vec<u8>>,
}

impl Git {
    /// Git at `exe`, run with exactly `env`, keeping its hooks-off folder under `data_dir`.
    ///
    /// # Errors
    ///
    /// [`GitError::NotAbsolute`] when `exe` or `data_dir` is not absolute.
    pub fn new(
        exe: PathBuf,
        env: Vec<(String, String)>,
        data_dir: &Path,
    ) -> Result<Self, GitError> {
        if !exe.is_absolute() || !data_dir.is_absolute() {
            return Err(GitError::NotAbsolute);
        }
        let env = env
            .into_iter()
            .filter(|(name, _)| {
                let name = name.to_ascii_uppercase();
                !name.starts_with("GIT_") || GIT_VARIABLES_KEPT.contains(&name.as_str())
            })
            .collect();
        Ok(Self { exe, env, hooks_off: data_dir.join("run").join(HOOKS_OFF) })
    }

    /// Adds the worktree `spec` names, on its new branch from its base.
    ///
    /// # Errors
    ///
    /// A [`GitError`] when a path or name is refused, its folder cannot be made, or git fails,
    /// which it does when the branch already exists or the folder is not empty. A worktree whose
    /// files could not be written is taken back; its branch stays.
    pub async fn add_worktree(&self, spec: &WorktreeSpec) -> Result<(), GitError> {
        let (repo, path) = worktree_paths(spec)?;
        if !valid_ref_path(&spec.branch) || !valid_base(&spec.base) {
            return Err(GitError::BadName);
        }
        let git = self.quiet(repo).await?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|error| GitError::Folder { kind: error.kind() })?;
        }
        let args: [&OsStr; 7] = [
            "worktree".as_ref(),
            "add".as_ref(),
            "--no-checkout".as_ref(),
            "-b".as_ref(),
            spec.branch.as_ref(),
            path.as_os_str(),
            spec.base.as_ref(),
        ];
        let answer = git.run(repo, "worktree add", &args, None, TREE_DEADLINE).await?;
        succeeded("worktree add", &answer)?;
        let filled = self.fill_worktree(path).await;
        if filled.is_err() {
            // Forced, since the missing files count as changes. Nobody else wrote here yet.
            let args: [&OsStr; 4] =
                ["worktree".as_ref(), "remove".as_ref(), "--force".as_ref(), path.as_os_str()];
            let _taken_back = git.run(repo, "worktree remove", &args, None, TREE_DEADLINE).await;
        }
        filled
    }

    /// Writes the files of the new worktree at `path`, with off what the settings name there.
    async fn fill_worktree(&self, path: &Path) -> Result<(), GitError> {
        let git = self.quiet(path).await?;
        // A `core.worktree` that the repository's settings name can count here too
        // (`extensions.worktreeConfig`), and the files would be written over those of the user.
        git.check_place(path, &[]).await?;
        let args = ["reset", "--hard", "--quiet"];
        let answer = git.run(path, "reset", &args, None, TREE_DEADLINE).await?;
        succeeded("reset", &answer)
    }

    /// Removes the worktree `spec` names, keeping its branch.
    ///
    /// # Errors
    ///
    /// A [`GitError`] when a path is refused, a file there is marked assume-unchanged or is
    /// present and marked skip-worktree, a submodule's folder holds anything, or git fails, which
    /// it does when the worktree holds changes or untracked files.
    pub async fn remove_worktree(&self, spec: &WorktreeSpec) -> Result<(), GitError> {
        let (repo, path) = worktree_paths(spec)?;
        let mut git = self.quiet(repo).await?;
        // Git forgets one whose folder is gone.
        if tokio::fs::try_exists(path).await.unwrap_or(true) {
            git.enter_worktree(path).await?;
            let submodules = git.check_marks(path, AS_GIT_REMOVES).await?;
            nothing_in(path, &submodules).await?;
        } else {
            git.takes_names_as_they_are();
        }
        let args: [&OsStr; 3] = ["worktree".as_ref(), "remove".as_ref(), path.as_os_str()];
        let answer = git.run(repo, "worktree remove", &args, None, TREE_DEADLINE).await?;
        succeeded("worktree remove", &answer)
    }

    /// Makes the hooks-off folder, and refuses one that holds anything.
    async fn hooks_ready(&self) -> Result<(), GitError> {
        tokio::fs::create_dir_all(&self.hooks_off).await.map_err(|_| GitError::HooksFolder)?;
        let mut entries =
            tokio::fs::read_dir(&self.hooks_off).await.map_err(|_| GitError::HooksFolder)?;
        match entries.next_entry().await {
            Ok(None) => Ok(()),
            Ok(Some(_)) | Err(_) => Err(GitError::HooksFolder),
        }
    }
}

impl Quiet<'_> {
    /// The object id `rev` names, or `None` when it names none.
    async fn rev(&self, repo: &Path, rev: &str) -> Result<Option<String>, GitError> {
        let step = "rev-parse";
        let args = ["rev-parse", "--verify", "--quiet", rev];
        let answer = self.run(repo, step, &args, None, GIT_DEADLINE).await?;
        match answer.code {
            Some(0) => {
                object_id(&answer.stdout.bytes).map(Some).ok_or(GitError::Unexpected { step })
            }
            Some(1) => Ok(None),
            code => Err(GitError::Failed { step, code }),
        }
    }

    /// Refuses a `folder` that is not the top of its working tree, asked with `first` before git's
    /// command.
    async fn check_place(&self, folder: &Path, first: &[&str]) -> Result<(), GitError> {
        let step = "rev-parse";
        let args = [first, &["rev-parse", "--show-toplevel"]].concat();
        let answer = self.run(folder, step, &args, None, GIT_DEADLINE).await?;
        succeeded(step, &answer)?;
        let top = std::str::from_utf8(&answer.stdout.bytes).ok().and_then(|top| top.lines().next());
        check_top(top.ok_or(GitError::Unexpected { step })?, folder).await
    }

    /// Runs a call that writes one object, with `input` on its standard input, and gives the
    /// object's id.
    async fn write_object(
        &self,
        repo: &Path,
        step: &'static str,
        args: &[&str],
        input: &[u8],
    ) -> Result<String, GitError> {
        let answer = self.run(repo, step, args, Some(input), GIT_DEADLINE).await?;
        succeeded(step, &answer)?;
        object_id(&answer.stdout.bytes).ok_or(GitError::Unexpected { step })
    }
}

/// Feeds `child` its input and reads it to its exit or `deadline`, reading its standard output
/// as `read` says.
async fn finish(
    mut child: Child,
    step: &'static str,
    input: Option<&[u8]>,
    deadline: Duration,
    read: Read,
) -> Result<Answer, GitError> {
    let stdin = child.take_stdin();
    let stdout = child.take_stdout();
    let stderr = child.take_stderr();
    let call = async {
        let write = async {
            if let Some(mut stdin) = stdin {
                stdin.write_all(input.unwrap_or_default()).await?;
                stdin.shutdown().await?;
            }
            Ok::<_, io::Error>(())
        };
        let out = async {
            match read {
                Read::Keep(keep) => read_kept(stdout, keep).await,
                Read::Entries => read_entries(stdout).await,
            }
        };
        let (written, kept, drained) = tokio::join!(write, out, read_kept(stderr, 0));
        written?;
        drained?;
        let stdout = kept?;
        let status = child.wait().await?;
        Ok::<_, io::Error>(Answer { code: status.code(), stdout })
    };
    match with_deadline("git", deadline, call).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(error)) => Err(GitError::Wait { step, kind: error.kind() }),
        // Dropping the child kills its Job Object, and with it everything git started.
        Err(_) => Err(GitError::Deadline { step, secs: deadline.as_secs() }),
    }
}

/// Ok when the call exited 0.
const fn succeeded(step: &'static str, answer: &Answer) -> Result<(), GitError> {
    match answer.code {
        Some(0) => Ok(()),
        code => Err(GitError::Failed { step, code }),
    }
}

/// Reads `pipe` to its end, keeping its first `keep` bytes and saying whether more came, so a
/// chatty child never blocks on a full pipe. A missing pipe reads as empty.
async fn read_kept(pipe: Option<impl AsyncRead + Unpin>, keep: usize) -> io::Result<Kept> {
    let mut kept = Kept::default();
    let Some(mut pipe) = pipe else {
        return Ok(kept);
    };
    // On the heap: two of these live in each call's future.
    let mut chunk = vec![0_u8; 8192];
    loop {
        let read = pipe.read(&mut chunk).await?;
        let Some(bytes) = chunk.get(..read).filter(|bytes| !bytes.is_empty()) else {
            return Ok(kept);
        };
        let room = keep.saturating_sub(kept.bytes.len());
        kept.cut |= read > room;
        kept.bytes.extend_from_slice(bytes.get(..read.min(room)).unwrap_or_default());
    }
}

/// Reads `ls-files -v -s -z` entries (a tag, the mode, the object and the stage, each followed by a
/// space but the last by a tab, then a path and a NUL) from `pipe` to its end, keeping whether a
/// tag was a lowercase letter, the paths tagged `S` and those of submodules.
async fn read_entries(pipe: Option<impl AsyncRead + Unpin>) -> io::Result<Kept> {
    let mut kept = Kept::default();
    let Some(pipe) = pipe else {
        return Ok(kept);
    };
    let mut pipe = BufReader::new(pipe);
    // One entry, and the bytes of paths kept in all.
    let (mut entry, mut held) = (Vec::new(), 0_usize);
    loop {
        entry.clear();
        let longest = u64::try_from(MAX_OUTPUT_BYTES).unwrap_or(u64::MAX);
        if (&mut pipe).take(longest).read_until(0, &mut entry).await? == 0 {
            return Ok(kept);
        }
        let mut parts = entry.splitn(2, |byte| *byte == b'\t');
        let (about, path) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        let path = path.strip_suffix(b"\0").ok_or(io::ErrorKind::InvalidData)?;
        kept.marked |= about.first().is_some_and(u8::is_ascii_lowercase);
        let list = match (about.first(), about.get(2..8)) {
            (Some(b'S'), _) => &mut kept.skipped,
            (_, Some(b"160000")) => &mut kept.links,
            _ => continue,
        };
        held = held.saturating_add(path.len());
        kept.cut |= held > MAX_OUTPUT_BYTES;
        if !kept.cut {
            list.push(path.to_vec());
        }
    }
}

/// The repository and the worktree's folder, both absolute.
fn worktree_paths(spec: &WorktreeSpec) -> Result<(&Path, &Path), GitError> {
    let repo = Path::new(spec.repo.get());
    let path = Path::new(spec.path.get());
    check_repo(repo)?;
    check_repo(path)?;
    Ok((repo, path))
}

fn check_repo(path: &Path) -> Result<(), GitError> {
    if path.is_absolute() { Ok(()) } else { Err(GitError::NotAbsolute) }
}

/// Refuses a worktree with anything in the folder of one of its `submodules`.
async fn nothing_in(worktree: &Path, submodules: &[Vec<u8>]) -> Result<(), GitError> {
    for link in submodules {
        let folder = place(worktree, link).ok_or(GitError::Unexpected { step: "ls-files" })?;
        let first = match tokio::fs::read_dir(folder).await {
            Ok(mut names) => names.next_entry().await,
            // Git itself sees what is there in the place of a folder.
            Err(error) if matches!(error.kind(), NotFound | NotADirectory) => Ok(None),
            Err(error) => Err(error),
        };
        if !matches!(first, Ok(None)) {
            return Err(GitError::InSubmodule);
        }
    }
    Ok(())
}

/// Refuses a folder that is not `top`, which git names as the top of its working tree.
async fn check_top(top: &str, folder: &Path) -> Result<(), GitError> {
    let top = tokio::fs::canonicalize(top).await.ok();
    if top.is_none() || top != tokio::fs::canonicalize(folder).await.ok() {
        return Err(GitError::NotTopLevel);
    }
    Ok(())
}

/// A lowercase SHA-1 or SHA-256 object id, alone on its line.
fn object_id(stdout: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(stdout).ok()?.trim_end();
    let hex = text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    (hex && matches!(text.len(), 40 | 64)).then(|| text.to_owned())
}

/// A snapshot's name: a ref path under [`SNAPSHOT_PREFIX`], at most [`MAX_NAME_BYTES`] long.
fn valid_snapshot_name(name: &str) -> bool {
    name.strip_prefix(SNAPSHOT_PREFIX).is_some_and(|rest| !rest.is_empty())
        && name.len() <= MAX_NAME_BYTES
        && valid_ref_path(name)
}

/// Runs of ASCII letters, digits, `.`, `_` and `-` between single slashes, none starting with
/// `.` or `-` or ending in `.lock` in any case, with no `..`: a subset of what
/// `git check-ref-format` takes that no command line reads as an option.
fn valid_ref_path(name: &str) -> bool {
    name.len() <= MAX_NAME_BYTES
        && !name.contains("..")
        && name.split('/').all(|part| {
            !part.is_empty()
                && !part.starts_with(['.', '-'])
                && !Path::new(part).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("lock"))
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        })
}

/// A worktree's base: a branch or tag name, or an object id.
fn valid_base(base: &str) -> bool {
    base.len() <= MAX_NAME_BYTES && (valid_ref_path(base) || object_id(base.as_bytes()).is_some())
}
