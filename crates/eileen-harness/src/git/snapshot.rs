//! Recording and restoring the snapshot of a checkout, as the parent module's doc describes.

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use super::quiet::{MAX_SUBMODULES, Quiet};
use super::{
    GIT_DEADLINE, Git, GitError, MAX_LEFT, MAX_NAME_BYTES, MAX_OUTPUT_BYTES, MAX_RESTORES,
    REPLACED_SUFFIX, Restored, Snapshot, TREE_DEADLINE, check_repo, check_top, object_id,
    succeeded, valid_snapshot_name,
};

/// The first line of a snapshot's manifest.
const MANIFEST_MAGIC: &str = "eileen-snapshot 1";

/// The message of a snapshot commit.
const SNAPSHOT_MESSAGE: &str = "Eileen snapshot";

/// The file in a snapshot commit's tree that holds its manifest.
const MANIFEST_FILE: &str = "manifest";

/// The longest branch name a manifest holds.
const MAX_BRANCH_BYTES: usize = 1024;

/// The longest list of untracked files a manifest holds, leaving room for its other lines
/// within [`MAX_OUTPUT_BYTES`] when it is read back.
const MAX_UNTRACKED_BYTES: usize = MAX_OUTPUT_BYTES - 4096;

/// What a restore appends to a snapshot's name: [`REPLACED_SUFFIX`] and up to two digits, as
/// [`MAX_RESTORES`] has.
pub(super) const RESTORE_ROOM: usize = REPLACED_SUFFIX.len() + 2;

/// The files in the git directory whose presence says that an operation is under way, which a
/// reset would cut short.
const UNDER_WAY: [&str; 6] =
    ["MERGE_HEAD", "CHERRY_PICK_HEAD", "REVERT_HEAD", "rebase-merge", "rebase-apply", "sequencer"];

/// What a snapshot's manifest records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Manifest {
    /// The branch checked out, as a full ref; `None` when the checkout was detached.
    pub(super) branch: Option<String>,
    /// The untracked files; `None` when their list was too long to keep.
    pub(super) untracked: Option<BTreeSet<Vec<u8>>>,
}

/// The files the index or a commit holds that another commit lacks, and the other way round.
#[derive(Debug, Default)]
struct Changes {
    added: BTreeSet<Vec<u8>>,
    removed: BTreeSet<Vec<u8>>,
}

/// What sits at a path in the working tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    /// Nothing.
    Free,
    /// A regular file.
    File,
    /// Anything else, or something that could not be looked at.
    Other,
}

impl Git {
    /// Records the snapshot `name` of the checkout at `repo`.
    ///
    /// # Errors
    ///
    /// A [`GitError`] when the name or path is refused, a snapshot of that name exists, the
    /// checkout is one the module doc says is refused (a file staged for deletion still in the
    /// working tree among them), the repository has no commit, or a call fails; the ref is not
    /// written then.
    pub async fn snapshot(&self, repo: &Path, name: &str) -> Result<Snapshot, GitError> {
        check_repo(repo)?;
        if !restorable(name) {
            return Err(GitError::BadSnapshotName);
        }
        let mut git = self.quiet(repo).await?;
        git.check_checkout(repo).await?;
        let head = git.rev(repo, "HEAD^{commit}").await?.ok_or(GitError::NoCommit)?;
        // Applying the stash deletes a file staged for deletion, though the user kept it.
        for file in git.changed(repo, &["--cached", &head]).await?.removed {
            if spot(repo, &file).await != Spot::Free {
                return Err(GitError::PathTaken);
            }
        }
        git.record(repo, name).await
    }

    /// Restores the checkout at `repo` to the snapshot `name`, after recording what it replaces
    /// as `<name>-replaced-<n>`.
    ///
    /// # Errors
    ///
    /// A [`GitError`] when the name or path is refused, the checkout is one the module doc says
    /// is refused, the snapshot is missing, another branch is checked out or a file whose
    /// content no commit holds is in the way (nothing is changed then), or a call fails. A
    /// failure after `<name>-replaced-<n>` is written leaves it holding what was there, so a
    /// restore of it puts that back.
    pub async fn restore(&self, repo: &Path, name: &str) -> Result<Restored, GitError> {
        check_repo(repo)?;
        if !restorable(name) {
            return Err(GitError::BadSnapshotName);
        }
        let mut git = self.quiet(repo).await?;
        git.check_checkout(repo).await?;
        if git.rev(repo, &format!("{name}^{{commit}}")).await?.is_none() {
            return Err(GitError::NoSnapshot);
        }
        let not_one = GitError::Unexpected { step: "rev-parse" };
        let head = git.rev(repo, &format!("{name}^1")).await?.ok_or(not_one)?;
        let stash = git.rev(repo, &format!("{name}^2")).await?;
        let recorded = git.manifest_of(repo, name).await?;
        if git.branch(repo).await? != recorded.branch {
            return Err(GitError::BranchMoved);
        }
        let index = git.changed(repo, &["--cached", &head]).await?;
        let mut created = BTreeSet::new();
        if let Some(stash) = &stash {
            created.extend(git.changed(repo, &[&head, stash]).await?.added);
            let staged = format!("{stash}^2");
            created.extend(git.changed(repo, &[&head, &staged]).await?.added);
        }
        git.check_room(repo, &head, &index, &created).await?;
        let replaced_name = git.next_replaced(repo, name).await?;
        let replaced = git.record(repo, &replaced_name).await?;
        // Tracked only since the snapshot: the reset would delete it and nothing put it back.
        let only_since: BTreeSet<Vec<u8>> = index.added.difference(&created).cloned().collect();
        git.untrack(repo, &only_since).await?;
        let reset = ["reset", "--hard", "--quiet", head.as_str()];
        let answer = git.run(repo, "reset", &reset, None, TREE_DEADLINE).await?;
        succeeded("reset", &answer)?;
        if let Some(stash) = &stash {
            let apply = ["stash", "apply", "--index", "--quiet", stash.as_str()];
            let answer = git.run(repo, "stash apply", &apply, None, TREE_DEADLINE).await?;
            succeeded("stash apply", &answer)?;
        }
        let (left, left_count) = match (recorded.untracked, git.untracked(repo).await?) {
            (Some(before), Some(now)) => {
                let new: Vec<String> = now
                    .difference(&before)
                    .map(|file| String::from_utf8_lossy(file).into_owned())
                    .collect();
                let count = new.len();
                (Some(new.into_iter().take(MAX_LEFT).collect()), count)
            }
            _ => (None, 0),
        };
        Ok(Restored { replaced_name, replaced, left, left_count })
    }
}

impl Quiet<'_> {
    /// Records the snapshot `name`, which must not exist yet.
    async fn record(&self, repo: &Path, name: &str) -> Result<Snapshot, GitError> {
        let head = self.rev(repo, "HEAD^{commit}").await?.ok_or(GitError::NoCommit)?;
        if self.rev(repo, name).await?.is_some() {
            return Err(GitError::SnapshotExists);
        }
        let branch = self.branch(repo).await?;
        let stash = self.stash_create(repo).await?;
        let untracked = self.untracked(repo).await?;
        let manifest = manifest(branch.as_deref(), untracked.as_ref());
        let blob =
            self.write_object(repo, "hash-object", &["hash-object", "-w", "--stdin"], &manifest);
        let blob = blob.await?;
        let entry = format!("100644 blob {blob}\t{MANIFEST_FILE}\n");
        let tree = self.write_object(repo, "mktree", &["mktree"], entry.as_bytes()).await?;
        let mut args = vec!["commit-tree", tree.as_str(), "-p", head.as_str()];
        if let Some(stash) = &stash {
            args.extend(["-p", stash.as_str()]);
        }
        args.extend(["-m", SNAPSHOT_MESSAGE]);
        let commit = self.write_object(repo, "commit-tree", &args, &[]).await?;
        // The empty old value writes the ref only if none of that name appeared meanwhile.
        let update = ["update-ref", name, commit.as_str(), ""];
        let answer = self.run(repo, "update-ref", &update, None, GIT_DEADLINE).await?;
        succeeded("update-ref", &answer)?;
        Ok(Snapshot { head, stash, branch, untracked: untracked.map(|files| files.len()) })
    }

    /// Refuses a checkout the module doc says cannot be recorded or put back whole.
    async fn check_checkout(&mut self, repo: &Path) -> Result<(), GitError> {
        let step = "rev-parse";
        let mut args = vec!["rev-parse", "--show-toplevel"];
        for file in UNDER_WAY {
            args.extend(["--git-path", file]);
        }
        let answer = self.run(repo, step, &args, None, GIT_DEADLINE).await?;
        succeeded(step, &answer)?;
        let unread = GitError::Unexpected { step };
        let text = std::str::from_utf8(&answer.stdout.bytes).map_err(|_| unread)?;
        let mut lines = text.lines();
        let top = lines.next().ok_or(unread)?;
        let found: Vec<&str> = lines.collect();
        if found.len() != UNDER_WAY.len() {
            return Err(unread);
        }
        check_top(top, repo).await?;
        for path in found {
            // Relative to `repo`, or absolute in a linked worktree.
            if tokio::fs::try_exists(repo.join(path)).await.unwrap_or(true) {
                return Err(GitError::InProgress);
            }
        }
        let submodules = self.check_marks(repo, &[]).await?;
        if self.filtered(repo).await? {
            return Err(GitError::Filtered);
        }
        self.enter_submodules(repo, &submodules, MAX_SUBMODULES).await?;
        // A tracked file the working tree lacks: `git stash create` records a folder or an
        // untracked file in its place as no change, and the reset would delete it.
        for file in self.changed(repo, &[]).await?.removed {
            if spot(repo, &file).await != Spot::Free {
                return Err(GitError::PathTaken);
            }
        }
        Ok(())
    }

    /// Refuses a working tree with a tracked file whose edits git does not look at, and gives the
    /// paths of its submodules; asked with `first` before git's command.
    pub(super) async fn check_marks(
        &self,
        repo: &Path,
        first: &[&str],
    ) -> Result<Vec<Vec<u8>>, GitError> {
        let step = "ls-files";
        let args = [first, &["ls-files", "-v", "-s", "-z"]].concat();
        let answer = self.entries(repo, step, &args, TREE_DEADLINE).await?;
        succeeded(step, &answer)?;
        if answer.stdout.marked {
            return Err(GitError::AssumeUnchanged);
        }
        // A sparse checkout's skipped files are absent; one that is present holds edits.
        if answer.stdout.cut {
            return Err(GitError::SkipWorktree);
        }
        for file in &answer.stdout.skipped {
            if spot(repo, file).await != Spot::Free {
                return Err(GitError::SkipWorktree);
            }
        }
        Ok(answer.stdout.links)
    }

    /// Refuses a restore that would write over a file whose content no commit holds: one where
    /// the stash creates a file the index lacks, or one where `head` holds a file the index
    /// lacks and the working tree holds other content.
    async fn check_room(
        &self,
        repo: &Path,
        head: &str,
        index: &Changes,
        created: &BTreeSet<Vec<u8>>,
    ) -> Result<(), GitError> {
        for file in created.difference(&index.added) {
            if spot(repo, file).await != Spot::Free {
                return Err(GitError::RestoreBlocked);
            }
        }
        let mut files = Vec::new();
        for file in &index.removed {
            match spot(repo, file).await {
                Spot::Free => {}
                Spot::File => files.push(file.as_slice()),
                Spot::Other => return Err(GitError::RestoreBlocked),
            }
        }
        if files.is_empty() || self.holds(repo, head, &files).await? {
            Ok(())
        } else {
            Err(GitError::RestoreBlocked)
        }
    }

    /// Whether each of `files`, regular files in the working tree, holds what `head` holds at
    /// its path, as git would record it.
    async fn holds(&self, repo: &Path, head: &str, files: &[&[u8]]) -> Result<bool, GitError> {
        // Both calls read one name a line, and `hash-object` unquotes a line that starts with a
        // double quote.
        let unsafe_name =
            |file: &&[u8]| file.first() == Some(&b'"') || file.iter().any(u8::is_ascii_control);
        if files.iter().any(unsafe_name) {
            return Ok(false);
        }
        let mut paths = Vec::new();
        let mut names = Vec::new();
        for file in files {
            paths.extend_from_slice(file);
            paths.push(b'\n');
            names.extend_from_slice(head.as_bytes());
            names.push(b':');
            names.extend_from_slice(file);
            names.push(b'\n');
        }
        let hash = ["hash-object", "--stdin-paths"];
        let disk = self.run(repo, "hash-object", &hash, Some(&paths), TREE_DEADLINE).await?;
        succeeded("hash-object", &disk)?;
        let check = ["cat-file", "--batch-check=%(objectname)"];
        let kept = self.run(repo, "cat-file", &check, Some(&names), TREE_DEADLINE).await?;
        succeeded("cat-file", &kept)?;
        let (disk, kept) = (disk.stdout, kept.stdout);
        Ok(!disk.cut && !kept.cut && disk.bytes == kept.bytes)
    }

    /// The name of the snapshot that keeps what the next restore of `name` replaces.
    async fn next_replaced(&self, repo: &Path, name: &str) -> Result<String, GitError> {
        let step = "for-each-ref";
        let base = format!("{name}{REPLACED_SUFFIX}");
        let pattern = format!("{base}*");
        let args = ["for-each-ref", "--format=%(refname)", pattern.as_str()];
        let answer = self.run(repo, step, &args, None, GIT_DEADLINE).await?;
        succeeded(step, &answer)?;
        let text = std::str::from_utf8(&answer.stdout.bytes)
            .ok()
            .filter(|_| !answer.stdout.cut)
            .ok_or(GitError::Unexpected { step })?;
        let last = text
            .lines()
            .filter_map(|line| line.strip_prefix(base.as_str()))
            .filter(|number| !number.starts_with('0'))
            .filter_map(|number| number.parse::<u32>().ok())
            .max()
            .unwrap_or(0);
        if last >= MAX_RESTORES {
            return Err(GitError::TooManyRestores);
        }
        Ok(format!("{base}{}", last.saturating_add(1)))
    }

    /// The manifest of the snapshot `name`.
    async fn manifest_of(&self, repo: &Path, name: &str) -> Result<Manifest, GitError> {
        let step = "cat-file";
        let blob = format!("{name}:{MANIFEST_FILE}");
        let cat = ["cat-file", "blob", blob.as_str()];
        let answer = self.run(repo, step, &cat, None, GIT_DEADLINE).await?;
        succeeded(step, &answer)?;
        let manifest = if answer.stdout.cut { None } else { read_manifest(&answer.stdout.bytes) };
        manifest.ok_or(GitError::Unexpected { step })
    }

    /// The branch checked out, as a full ref, or `None` when the checkout is detached.
    async fn branch(&self, repo: &Path) -> Result<Option<String>, GitError> {
        let step = "symbolic-ref";
        let args = ["symbolic-ref", "--quiet", "HEAD"];
        let answer = self.run(repo, step, &args, None, GIT_DEADLINE).await?;
        match answer.code {
            Some(0) => {
                let name = std::str::from_utf8(&answer.stdout.bytes)
                    .ok()
                    .and_then(|name| name.strip_suffix('\n'))
                    .filter(|name| valid_branch(name))
                    .ok_or(GitError::Unexpected { step })?;
                Ok(Some(name.to_owned()))
            }
            Some(1) => Ok(None),
            code => Err(GitError::Failed { step, code }),
        }
    }

    /// The commit `git stash create` made of the uncommitted changes, or `None` when there were
    /// none.
    async fn stash_create(&self, repo: &Path) -> Result<Option<String>, GitError> {
        let step = "stash create";
        let answer = self.run(repo, step, &["stash", "create"], None, TREE_DEADLINE).await?;
        succeeded(step, &answer)?;
        if answer.stdout.bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(None);
        }
        object_id(&answer.stdout.bytes).map(Some).ok_or(GitError::Unexpected { step })
    }

    /// The untracked files that are not ignored, or `None` when their list is too long to keep.
    async fn untracked(&self, repo: &Path) -> Result<Option<BTreeSet<Vec<u8>>>, GitError> {
        let step = "ls-files";
        let args = ["ls-files", "--others", "--exclude-standard", "-z"];
        let answer = self.run(repo, step, &args, None, TREE_DEADLINE).await?;
        succeeded(step, &answer)?;
        if answer.stdout.cut || answer.stdout.bytes.len() > MAX_UNTRACKED_BYTES {
            return Ok(None);
        }
        Ok(Some(nul_list(&answer.stdout.bytes)))
    }

    /// Takes `files` out of the index, leaving them in the working tree, so a reset to a
    /// commit without them keeps them.
    async fn untrack(&self, repo: &Path, files: &BTreeSet<Vec<u8>>) -> Result<(), GitError> {
        if files.is_empty() {
            return Ok(());
        }
        let mut list = Vec::new();
        for file in files {
            list.extend_from_slice(file);
            list.push(0);
        }
        let step = "rm";
        let args = [
            "--literal-pathspecs",
            "rm",
            "--cached",
            "--force",
            "--quiet",
            "--ignore-unmatch",
            "--pathspec-from-file=-",
            "--pathspec-file-nul",
        ];
        let answer = self.run(repo, step, &args, Some(&list), TREE_DEADLINE).await?;
        succeeded(step, &answer)
    }

    /// The files added and removed going from one side to the other `git diff` compares with
    /// `sides` as its arguments: two commits, `--cached` and a commit for the index against
    /// it, or nothing for the working tree against the index.
    async fn changed(&self, repo: &Path, sides: &[&str]) -> Result<Changes, GitError> {
        let step = "diff";
        let mut args =
            vec!["diff", "--name-status", "-z", "--no-renames", "--no-color", "--diff-filter=AD"];
        args.extend(sides);
        args.push("--");
        let answer = self.run(repo, step, &args, None, TREE_DEADLINE).await?;
        succeeded(step, &answer)?;
        let unread = GitError::Unexpected { step };
        let mut changes = Changes::default();
        let stdout = &answer.stdout;
        if stdout.cut {
            return Err(unread);
        }
        if stdout.bytes.is_empty() {
            return Ok(changes);
        }
        let body = stdout.bytes.strip_suffix(b"\0").ok_or(unread)?;
        let fields: Vec<&[u8]> = body.split(|byte| *byte == 0).collect();
        for pair in fields.chunks(2) {
            match pair {
                [b"A", file] if !file.is_empty() => changes.added.insert(file.to_vec()),
                [b"D", file] if !file.is_empty() => changes.removed.insert(file.to_vec()),
                _ => return Err(unread),
            };
        }
        Ok(changes)
    }
}

/// What sits at the working tree path `file`, whose parts git separates with `/`; a path this
/// module cannot name reads as [`Spot::Other`].
async fn spot(repo: &Path, file: &[u8]) -> Spot {
    let parts: Option<Vec<&OsStr>> = file.split(|byte| *byte == b'/').map(os_part).collect();
    let Some(parts) = parts else {
        return Spot::Other;
    };
    let last = parts.len().saturating_sub(1);
    let mut path = repo.to_path_buf();
    for (at, part) in parts.into_iter().enumerate() {
        path.push(part);
        let found = match tokio::fs::symlink_metadata(&path).await {
            Ok(found) => found,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Spot::Free,
            Err(_) => return Spot::Other,
        };
        if at == last {
            return if found.is_file() { Spot::File } else { Spot::Other };
        }
        if !found.is_dir() {
            return Spot::Other;
        }
    }
    Spot::Free
}

/// The working tree path `file`, whose parts git separates with `/`; `None` when this module cannot
/// name it.
pub(super) fn place(repo: &Path, file: &[u8]) -> Option<PathBuf> {
    let parts: Option<Vec<&OsStr>> = file.split(|byte| *byte == b'/').map(os_part).collect();
    Some(parts?.into_iter().fold(repo.to_path_buf(), |path, part| path.join(part)))
}

/// One part of a path git printed; `None` when it is empty, `.` or `..`.
#[cfg(unix)]
fn os_part(part: &[u8]) -> Option<&OsStr> {
    use std::os::unix::ffi::OsStrExt as _;
    (!matches!(part, b"" | b"." | b"..")).then_some(OsStr::from_bytes(part))
}

/// One part of a path git printed; `None` when it is empty, `.` or `..`, not UTF-8, or holds a
/// character Windows reads as a separator or a drive.
#[cfg(not(unix))]
fn os_part(part: &[u8]) -> Option<&OsStr> {
    let part = std::str::from_utf8(part).ok()?;
    (!matches!(part, "" | "." | "..") && !part.contains(['\\', ':'])).then_some(OsStr::new(part))
}

/// A snapshot name that leaves room for the names of what its restores replace.
pub(super) fn restorable(name: &str) -> bool {
    valid_snapshot_name(name) && name.len() <= MAX_NAME_BYTES - RESTORE_ROOM
}

/// A branch as `symbolic-ref` names it: a full ref without spaces or control characters,
/// which a manifest keeps on one line.
fn valid_branch(name: &str) -> bool {
    name.starts_with("refs/")
        && name.len() <= MAX_BRANCH_BYTES
        && !name.bytes().any(|byte| byte == b' ' || byte.is_ascii_control())
}

/// The names in a list each ended by a NUL.
fn nul_list(bytes: &[u8]) -> BTreeSet<Vec<u8>> {
    bytes.split(|byte| *byte == 0).filter(|file| !file.is_empty()).map(<[u8]>::to_vec).collect()
}

/// A snapshot's manifest: its first line, the branch (`-` when detached), the count of
/// untracked files (`-` when their list was not kept), then each file's name ended by a NUL.
pub(super) fn manifest(branch: Option<&str>, untracked: Option<&BTreeSet<Vec<u8>>>) -> Vec<u8> {
    let mut bytes = format!("{MANIFEST_MAGIC}\nbranch {}\n", branch.unwrap_or("-")).into_bytes();
    match untracked {
        Some(files) => {
            bytes.extend_from_slice(format!("untracked {}\n", files.len()).as_bytes());
            for file in files {
                bytes.extend_from_slice(file);
                bytes.push(0);
            }
        }
        None => bytes.extend_from_slice(b"untracked -\n"),
    }
    bytes
}

/// What a manifest records, or `None` when it is not one.
pub(super) fn read_manifest(bytes: &[u8]) -> Option<Manifest> {
    let mut rest = bytes;
    let mut line = || {
        let end = rest.iter().position(|byte| *byte == b'\n')?;
        let (head, tail) = rest.split_at(end);
        rest = tail.get(1..)?;
        std::str::from_utf8(head).ok()
    };
    if line()? != MANIFEST_MAGIC {
        return None;
    }
    let branch = match line()?.strip_prefix("branch ")? {
        "-" => None,
        name if valid_branch(name) => Some(name.to_owned()),
        _ => return None,
    };
    let untracked = match line()?.strip_prefix("untracked ")? {
        "-" => None,
        count => {
            let count: usize = count.parse().ok()?;
            let files = nul_list(rest);
            if files.len() != count || rest.last().is_some_and(|byte| *byte != 0) {
                return None;
            }
            Some(files)
        }
    };
    Some(Manifest { branch, untracked })
}
