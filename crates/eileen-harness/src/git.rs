//! Git for coding jobs (BUILD.md sections 2.5 and 6.5): the worktree a fan-out child works in,
//! and the snapshot a single coding job records of the user's checkout before it edits in
//! place, so that "undo that" can put back what was there.
//!
//! - Every call runs the user's `git` through `eileen_supervisor` with a deadline, from an
//!   environment the caller gives less its `GIT_` variables (those choosing configuration files
//!   aside), in a Job Object killed when the deadline passes. A call
//!   killed that way can leave `index.lock` behind, and git then refuses to write the index
//!   until it is removed. Hooks, the file system monitor and recursion into submodules are off
//!   for Eileen's calls (`core.hooksPath` names an empty folder in Eileen's data directory).
//!   The clean and smudge filters the user configured, Git LFS's for one, still run, as they
//!   do for the user's own git. The commits Eileen makes carry Eileen's own name, never the
//!   user's.
//! - A snapshot is one ref under [`SNAPSHOT_PREFIX`] (the core names it `refs/eileen/<job>`),
//!   created once and written last, so it is whole or absent. It points at a commit whose
//!   first parent is the commit checked out, whose second parent, when there were uncommitted
//!   changes to tracked files or the index, is the commit `git stash create` made of them, and
//!   whose tree holds a `manifest`: the branch checked out and the names of the untracked
//!   files. The contents of untracked files are not recorded, as `git stash create` records
//!   none. The parents keep both commits from garbage collection while the ref stays.
//! - [`Git::snapshot`] and [`Git::restore`] refuse a checkout they cannot record or put back
//!   whole: a folder that is not the top of its working tree (so also one whose
//!   `core.worktree` points elsewhere), a merge, rebase, cherry-pick or revert under way, a
//!   file marked assume-unchanged or one marked skip-worktree that is present, whose edits
//!   `git stash create` skips, or a folder or untracked file where the index has a tracked
//!   file, which it records as no change. `git stash create` itself refuses an index with
//!   conflicts or intent-to-add entries. A submodule's own checkout is neither recorded nor
//!   touched.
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
//! - A worktree is added on a new branch from its base and removed with `git worktree remove`,
//!   which refuses one that holds changes or untracked files and deletes its ignored files,
//!   such as build output; its branch stays.
//! - Names that reach a command line are checked first: refs and branches are runs of ASCII
//!   letters, digits, `.`, `_` and `-` between slashes, never starting with `-` or `.`, and
//!   paths are absolute, so none is read as an option. Output is read up to
//!   [`MAX_OUTPUT_BYTES`]; standard error is drained and dropped, since it names the user's
//!   files.

mod snapshot;
#[cfg(test)]
mod tests;

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_contracts::harness::WorktreeSpec;
use eileen_supervisor::watch::with_deadline;
use eileen_supervisor::{Child, ChildClass, ChildSpec, SupervisorError, spawn_in_turn};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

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
    /// The folder is not the top of its working tree.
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
    /// As `ls-files -v -z` entries, keeping only what [`Kept`] says of them.
    Entries,
}

/// What was read of a call's standard output.
#[derive(Debug, Default, PartialEq, Eq)]
struct Kept {
    /// The bytes kept, for [`Read::Keep`].
    bytes: Vec<u8>,
    /// Whether more came than was kept: past the count, or past [`MAX_OUTPUT_BYTES`] of the
    /// skip-worktree paths, which are then dropped.
    cut: bool,
    /// For [`Read::Entries`], whether an entry's tag is a lowercase letter: assume-unchanged.
    marked: bool,
    /// For [`Read::Entries`], the paths of the entries tagged `S`: skip-worktree.
    skipped: Vec<Vec<u8>>,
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
    /// which it does when the branch already exists or the folder is not empty.
    pub async fn add_worktree(&self, spec: &WorktreeSpec) -> Result<(), GitError> {
        let (repo, path) = worktree_paths(spec)?;
        if !valid_ref_path(&spec.branch) || !valid_base(&spec.base) {
            return Err(GitError::BadName);
        }
        self.hooks_ready().await?;
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|error| GitError::Folder { kind: error.kind() })?;
        }
        let args: [&OsStr; 6] = [
            "worktree".as_ref(),
            "add".as_ref(),
            "-b".as_ref(),
            spec.branch.as_ref(),
            path.as_os_str(),
            spec.base.as_ref(),
        ];
        let answer = self.run(repo, "worktree add", &args, None, TREE_DEADLINE).await?;
        succeeded("worktree add", &answer)
    }

    /// Removes the worktree `spec` names, keeping its branch.
    ///
    /// # Errors
    ///
    /// A [`GitError`] when a path is refused or git fails, which it does when the worktree
    /// holds changes or untracked files.
    pub async fn remove_worktree(&self, spec: &WorktreeSpec) -> Result<(), GitError> {
        let (repo, path) = worktree_paths(spec)?;
        self.hooks_ready().await?;
        let args: [&OsStr; 3] = ["worktree".as_ref(), "remove".as_ref(), path.as_os_str()];
        let answer = self.run(repo, "worktree remove", &args, None, TREE_DEADLINE).await?;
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

    /// Runs one git call in `repo` to its exit or its deadline, keeping up to
    /// [`MAX_OUTPUT_BYTES`] of its output.
    async fn run<S: AsRef<OsStr>>(
        &self,
        repo: &Path,
        step: &'static str,
        args: &[S],
        input: Option<&[u8]>,
        deadline: Duration,
    ) -> Result<Answer, GitError> {
        let child = self.start(repo, args).await?;
        finish(child, step, input, deadline, Read::Keep(MAX_OUTPUT_BYTES)).await
    }

    /// Runs one git call in `repo` that reads nothing and prints `ls-files -v -z` entries, to
    /// its exit or its deadline.
    async fn entries<S: AsRef<OsStr>>(
        &self,
        repo: &Path,
        step: &'static str,
        args: &[S],
        deadline: Duration,
    ) -> Result<Answer, GitError> {
        let child = self.start(repo, args).await?;
        finish(child, step, None, deadline, Read::Entries).await
    }

    /// Starts one git call in `repo`, with hooks, the file system monitor and submodule
    /// recursion off and Eileen's name on any commit.
    async fn start<S: AsRef<OsStr>>(&self, repo: &Path, args: &[S]) -> Result<Child, GitError> {
        let mut hooks = OsString::from("core.hooksPath=");
        hooks.push(&self.hooks_off);
        let mut command: Vec<OsString> = vec!["-C".into(), repo.into(), "-c".into(), hooks];
        for setting in ["core.fsmonitor=false", "submodule.recurse=false"] {
            command.extend(["-c".into(), setting.into()]);
        }
        command.extend(args.iter().map(|arg| arg.as_ref().to_owned()));
        let (name, email) = SNAPSHOT_AUTHOR;
        let spec = ChildSpec {
            env_clear: true,
            raw_stderr: true,
            ..ChildSpec::new("git", &self.exe)
                .args(command)
                .envs(self.env.iter().cloned())
                .envs([
                    ("GIT_TERMINAL_PROMPT", "0"),
                    ("GIT_AUTHOR_NAME", name),
                    ("GIT_AUTHOR_EMAIL", email),
                    ("GIT_COMMITTER_NAME", name),
                    ("GIT_COMMITTER_EMAIL", email),
                ])
                .class(ChildClass::Tool)
        };
        let started = spawn_in_turn(&spec).await;
        started.map_err(|SupervisorError::Spawn { source, .. }| GitError::Spawn {
            kind: source.kind(),
        })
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

/// Reads `ls-files -v -z` entries (a tag, a space, a path, a NUL) from `pipe` to its end,
/// keeping whether a tag was a lowercase letter and the paths tagged `S`.
async fn read_entries(pipe: Option<impl AsyncRead + Unpin>) -> io::Result<Kept> {
    let mut kept = Kept::default();
    let Some(mut pipe) = pipe else {
        return Ok(kept);
    };
    let mut chunk = vec![0_u8; 8192];
    // Where the next byte falls in its entry, whether that entry is tagged `S`, its path so
    // far and the bytes of skip-worktree paths held in all.
    let (mut at, mut skipped, mut path, mut held) = (0_usize, false, Vec::new(), 0_usize);
    loop {
        let read = pipe.read(&mut chunk).await?;
        let Some(bytes) = chunk.get(..read).filter(|bytes| !bytes.is_empty()) else {
            return Ok(kept);
        };
        for &byte in bytes {
            if byte == 0 {
                if skipped && !kept.cut {
                    kept.skipped.push(std::mem::take(&mut path));
                }
                (at, skipped) = (0, false);
                continue;
            }
            if at == 0 {
                kept.marked |= byte.is_ascii_lowercase();
                skipped = byte == b'S';
            } else if at > 1 && skipped && !kept.cut {
                held = held.saturating_add(1);
                if held > MAX_OUTPUT_BYTES {
                    kept.cut = true;
                    kept.skipped = Vec::new();
                    path = Vec::new();
                } else {
                    path.push(byte);
                }
            }
            at = at.saturating_add(1);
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
