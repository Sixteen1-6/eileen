mod quiet;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use eileen_contracts::harness::WorktreeSpec;
use eileen_contracts::ids::Personal;
use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt;

use super::snapshot::{Manifest, RESTORE_ROOM, manifest, read_manifest, restorable};
use super::{
    Git, GitError, Kept, MAX_NAME_BYTES, REPLACED_SUFFIX, Snapshot, object_id, read_entries,
    read_kept, valid_base, valid_ref_path, valid_snapshot_name,
};
use crate::locate::tests::Scratch;

const NAME: &str = "refs/eileen/job_1";
const OTHER: &str = "refs/eileen/job_2";

/// The `git` on `PATH`, which every test here runs.
fn git_exe() -> PathBuf {
    let path = std::env::var_os("PATH").expect("a PATH");
    std::env::split_paths(&path)
        .map(|dir| dir.join(if cfg!(windows) { "git.exe" } else { "git" }))
        .find(|exe| exe.is_file())
        .expect("git on PATH")
}

/// The environment Eileen's calls get here: the search path, Windows' own folder, which git
/// for Windows needs, and a home of the test's own so no user or system setting reaches them.
fn env(home: &Path) -> Vec<(String, String)> {
    let path = std::env::var("PATH").expect("a PATH");
    let home = home.to_str().expect("a UTF-8 path").to_owned();
    let mut env = vec![
        ("PATH".to_owned(), path),
        ("HOME".to_owned(), home.clone()),
        ("XDG_CONFIG_HOME".to_owned(), home),
        ("GIT_CONFIG_NOSYSTEM".to_owned(), "1".to_owned()),
    ];
    if let Ok(root) = std::env::var("SystemRoot") {
        env.push(("SystemRoot".to_owned(), root));
    }
    env
}

/// Marks `path` executable. Windows has no such bit: git runs a hook there through its shell.
fn executable(path: &Path) {
    #[cfg(unix)]
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    #[cfg(not(unix))]
    assert!(path.is_file(), "{}", path.display());
}

/// A repository with one commit on `main`, made as a user would make it, with Eileen's runner
/// for it.
struct Repo {
    scratch: Scratch,
    git: Git,
}

impl Repo {
    async fn new() -> Self {
        let scratch = Scratch::new();
        fs::create_dir_all(scratch.path().join("home")).unwrap();
        fs::create_dir_all(scratch.path().join("repo")).unwrap();
        let git =
            Git::new(git_exe(), env(&scratch.path().join("home")), &scratch.path().join("data"))
                .unwrap();
        let repo = Self { scratch, git };
        repo.user(&["init", "--quiet", "--initial-branch=main"]).await;
        repo.write("tracked.txt", "one\n");
        repo.write("staged.txt", "one\n");
        repo.user(&["add", "tracked.txt", "staged.txt"]).await;
        repo.user(&["commit", "--quiet", "-m", "first"]).await;
        repo
    }

    fn path(&self) -> PathBuf {
        self.scratch.path().join("repo")
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.path().join(file)).ok()
    }

    /// The snapshots, one name a line.
    async fn snapshots(&self) -> String {
        self.user(&["for-each-ref", "--format=%(refname)", "refs/eileen/"]).await
    }

    /// Runs git in the repository as its user, with hooks on and the user's own name, and
    /// gives its trimmed output.
    async fn user(&self, args: &[&str]) -> String {
        let home = self.scratch.path().join("home");
        let mut command: Vec<OsString> = vec!["-C".into(), self.path().into()];
        command.extend(args.iter().map(OsString::from));
        let spec = ChildSpec {
            env_clear: true,
            raw_stderr: true,
            ..ChildSpec::new("git", git_exe())
                .args(command)
                .envs(env(&home))
                .envs([
                    ("GIT_AUTHOR_NAME", "Some User"),
                    ("GIT_AUTHOR_EMAIL", "user@example.invalid"),
                    ("GIT_COMMITTER_NAME", "Some User"),
                    ("GIT_COMMITTER_EMAIL", "user@example.invalid"),
                    // Where `git diff` puts what a driver reads. Windows has no `/tmp`.
                    ("TMPDIR", home.to_str().unwrap()),
                ])
                .class(ChildClass::Tool)
        };
        let mut child = spawn(&spec).unwrap();
        drop(child.take_stdin());
        let mut stdout = String::new();
        let mut stderr = String::new();
        let mut out = child.take_stdout().unwrap();
        let mut err = child.take_stderr().unwrap();
        let (read_out, read_err) =
            tokio::join!(out.read_to_string(&mut stdout), err.read_to_string(&mut stderr));
        read_out.unwrap();
        read_err.unwrap();
        let status = child.wait().await.unwrap();
        assert!(status.success(), "git {args:?} failed: {stderr}");
        stdout.trim_end().to_owned()
    }
}

#[tokio::test]
async fn a_clean_checkout_is_one_ref_to_its_head_with_eileens_name_on_it() {
    let repo = Repo::new().await;
    let head = repo.user(&["rev-parse", "HEAD"]).await;
    let snapshot = repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    let expected = Snapshot {
        head: head.clone(),
        stash: None,
        branch: Some("refs/heads/main".to_owned()),
        untracked: Some(0),
    };
    assert_eq!(snapshot, expected);
    assert_eq!(repo.snapshots().await, NAME, "one ref and nothing beside it");
    assert_eq!(repo.user(&["rev-parse", &format!("{NAME}^1")]).await, head);
    assert_eq!(
        repo.user(&["log", "-1", "--format=%an <%ae>", NAME]).await,
        "Eileen <eileen@localhost.invalid>"
    );
    assert_eq!(repo.user(&["status", "--porcelain"]).await, "", "the checkout is untouched");
    assert_eq!(repo.git.snapshot(&repo.path(), NAME).await, Err(GitError::SnapshotExists));
}

/// A setting can have git take blanks out of what a restore writes, or refuse it for them.
#[tokio::test]
async fn a_restore_puts_back_every_blank() {
    let blanks = "two  \n \tthree\n\n\n";
    for (key, value) in [
        ("apply.whitespace", "fix"),
        ("apply.whitespace", "error"),
        ("apply.ignoreWhitespace", "change"),
    ] {
        let repo = Repo::new().await;
        repo.user(&["config", key, value]).await;
        repo.write("tracked.txt", blanks);
        repo.user(&["add", "-A"]).await;
        let staged = repo.user(&["rev-parse", ":tracked.txt"]).await;
        repo.git.snapshot(&repo.path(), NAME).await.unwrap();
        repo.write("tracked.txt", "the job's edit\n");
        repo.git.restore(&repo.path(), NAME).await.unwrap();
        assert_eq!(repo.read("tracked.txt").as_deref(), Some(blanks), "{key} {value}");
        assert_eq!(repo.user(&["rev-parse", ":tracked.txt"]).await, staged, "{key} {value}");
    }
}

#[tokio::test]
async fn a_restore_puts_back_the_files_the_index_and_the_commit_and_keeps_what_it_replaced() {
    let repo = Repo::new().await;
    let head = repo.user(&["rev-parse", "HEAD"]).await;
    repo.write("tracked.txt", "two, not staged\n");
    repo.write("staged.txt", "two, staged\n");
    repo.user(&["add", "staged.txt"]).await;
    repo.write("notes.txt", "the user's own untracked file\n");
    let snapshot = repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    assert!(snapshot.stash.is_some(), "the uncommitted changes are kept");
    assert_eq!(snapshot.untracked, Some(1));
    assert_eq!(repo.user(&["status", "--porcelain"]).await.lines().count(), 3, "untouched");

    // The job edits, commits everything, the user's untracked file too, and leaves a file.
    repo.write("tracked.txt", "the job's edit\n");
    repo.write("new.rs", "fn main() {}\n");
    repo.user(&["add", "-A"]).await;
    repo.user(&["commit", "--quiet", "-m", "the job's commit"]).await;
    let job_commit = repo.user(&["rev-parse", "HEAD"]).await;
    repo.write("left.log", "build output\n");

    let restored = repo.git.restore(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.user(&["rev-parse", "HEAD"]).await, head, "the commit checked out");
    assert_eq!(repo.read("tracked.txt").as_deref(), Some("two, not staged\n"));
    assert_eq!(repo.read("staged.txt").as_deref(), Some("two, staged\n"));
    assert_eq!(repo.user(&["diff", "--cached", "--name-only"]).await, "staged.txt", "the index");
    assert_eq!(repo.user(&["diff", "--name-only"]).await, "tracked.txt");
    assert_eq!(repo.read("notes.txt").as_deref(), Some("the user's own untracked file\n"));
    assert_eq!(repo.read("new.rs").as_deref(), Some("fn main() {}\n"), "no file is deleted");
    assert_eq!(repo.user(&["ls-files", "notes.txt", "new.rs"]).await, "", "both untracked");
    assert_eq!(repo.read("left.log").as_deref(), Some("build output\n"));
    let left = ["left.log".to_owned(), "new.rs".to_owned()];
    assert_eq!(restored.left.as_deref(), Some(&left[..]), "what appeared since the snapshot");
    assert_eq!(restored.left_count, 2);
    let replaced = format!("{NAME}{REPLACED_SUFFIX}1");
    assert_eq!(restored.replaced_name, replaced);
    assert_eq!(restored.replaced.head, job_commit, "what was replaced is kept");
    assert_eq!(repo.user(&["rev-parse", &format!("{replaced}^1")]).await, job_commit);

    // The untracked copies are what the job's commit holds, so the undo can be undone.
    let again = repo.git.restore(&repo.path(), &replaced).await.unwrap();
    assert_eq!(repo.user(&["rev-parse", "HEAD"]).await, job_commit, "undo of the undo");
    assert_eq!(repo.user(&["status", "--porcelain"]).await, "?? left.log");
    assert_eq!((again.left, again.left_count), (Some(Vec::new()), 0));

    let third = repo.git.restore(&repo.path(), NAME).await.unwrap();
    assert_eq!(third.replaced_name, format!("{NAME}{REPLACED_SUFFIX}2"), "a second restore");
    let snapshots = repo.snapshots().await;
    let expected = [
        NAME.to_owned(),
        format!("{NAME}{REPLACED_SUFFIX}1"),
        format!("{NAME}{REPLACED_SUFFIX}1{REPLACED_SUFFIX}1"),
        format!("{NAME}{REPLACED_SUFFIX}2"),
    ];
    assert_eq!(snapshots.lines().collect::<Vec<_>>(), expected, "every replaced state stays");
}

#[tokio::test]
async fn a_restore_on_another_branch_or_of_no_snapshot_changes_nothing() {
    let repo = Repo::new().await;
    assert_eq!(repo.git.restore(&repo.path(), NAME).await, Err(GitError::NoSnapshot));
    repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    repo.user(&["switch", "--quiet", "-c", "elsewhere"]).await;
    repo.write("tracked.txt", "work on another branch\n");
    assert_eq!(repo.git.restore(&repo.path(), NAME).await, Err(GitError::BranchMoved));
    assert_eq!(repo.read("tracked.txt").as_deref(), Some("work on another branch\n"));
    assert_eq!(repo.snapshots().await, NAME, "no replaced snapshot was recorded");
}

#[tokio::test]
async fn a_detached_checkout_is_restored_only_while_detached() {
    let repo = Repo::new().await;
    let head = repo.user(&["rev-parse", "HEAD"]).await;
    repo.user(&["switch", "--quiet", "--detach"]).await;
    let snapshot = repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    assert_eq!(snapshot.branch, None);
    repo.write("tracked.txt", "the job's edit\n");
    repo.user(&["commit", "--quiet", "-am", "the job's commit"]).await;
    repo.git.restore(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.user(&["rev-parse", "HEAD"]).await, head);
    assert_eq!(repo.user(&["branch", "--show-current"]).await, "", "still detached");
    repo.user(&["switch", "--quiet", "main"]).await;
    assert_eq!(repo.git.restore(&repo.path(), NAME).await, Err(GitError::BranchMoved));
}

#[tokio::test]
async fn a_subfolder_an_assume_unchanged_file_or_a_merge_under_way_is_refused() {
    let repo = Repo::new().await;
    repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    repo.write("sub/file.txt", "in a subfolder\n");
    let sub = repo.git.snapshot(&repo.path().join("sub"), OTHER).await;
    assert_eq!(sub, Err(GitError::NotTopLevel), "it would list only that folder's files");

    repo.user(&["update-index", "--assume-unchanged", "tracked.txt"]).await;
    repo.write("tracked.txt", "an edit git does not look at\n");
    assert_eq!(repo.git.snapshot(&repo.path(), OTHER).await, Err(GitError::AssumeUnchanged));
    assert_eq!(repo.git.restore(&repo.path(), NAME).await, Err(GitError::AssumeUnchanged));
    assert_eq!(repo.read("tracked.txt").as_deref(), Some("an edit git does not look at\n"));
    repo.user(&["update-index", "--no-assume-unchanged", "tracked.txt"]).await;
    repo.user(&["checkout", "--quiet", "--", "tracked.txt"]).await;

    repo.user(&["switch", "--quiet", "-c", "other"]).await;
    repo.write("other.txt", "from another branch\n");
    repo.user(&["add", "other.txt"]).await;
    repo.user(&["commit", "--quiet", "-m", "other"]).await;
    repo.user(&["switch", "--quiet", "main"]).await;
    repo.user(&["merge", "--quiet", "--no-ff", "--no-commit", "other"]).await;
    assert_eq!(repo.git.snapshot(&repo.path(), OTHER).await, Err(GitError::InProgress));
    assert_eq!(repo.git.restore(&repo.path(), NAME).await, Err(GitError::InProgress));
    assert_eq!(repo.read("other.txt").as_deref(), Some("from another branch\n"), "untouched");
    assert_eq!(repo.snapshots().await, NAME, "nothing was written");
}

#[tokio::test]
async fn an_ignored_file_the_job_committed_stays_after_the_restore() {
    let repo = Repo::new().await;
    repo.write(".gitignore", "*.log\n");
    repo.user(&["add", ".gitignore"]).await;
    repo.user(&["commit", "--quiet", "-m", "ignore logs"]).await;
    repo.write("secret.log", "ignored, and the only copy\n");
    repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    repo.user(&["add", "--force", "secret.log"]).await;
    repo.user(&["commit", "--quiet", "-m", "the job's commit"]).await;
    let restored = repo.git.restore(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.read("secret.log").as_deref(), Some("ignored, and the only copy\n"));
    assert_eq!(repo.user(&["ls-files", "secret.log"]).await, "", "untracked again");
    assert_eq!((restored.left, restored.left_count), (Some(Vec::new()), 0), "and ignored");
}

#[tokio::test]
async fn a_staged_new_file_comes_back_unless_the_job_left_it_untracked() {
    let repo = Repo::new().await;
    let head = repo.user(&["rev-parse", "HEAD"]).await;
    repo.write("added.txt", "the user's new file\n");
    repo.user(&["add", "added.txt"]).await;
    repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    repo.write("added.txt", "the job's version\n");
    repo.user(&["commit", "--quiet", "-am", "the job's commit"]).await;
    repo.git.restore(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.user(&["rev-parse", "HEAD"]).await, head);
    assert_eq!(repo.read("added.txt").as_deref(), Some("the user's new file\n"));
    assert_eq!(repo.user(&["diff", "--cached", "--name-only"]).await, "added.txt", "staged");

    // Untracked by the job, the file would stop the stash from applying halfway through.
    repo.git.snapshot(&repo.path(), OTHER).await.unwrap();
    repo.user(&["rm", "--cached", "--quiet", "added.txt"]).await;
    repo.write("added.txt", "the job's untracked version\n");
    assert_eq!(repo.git.restore(&repo.path(), OTHER).await, Err(GitError::RestoreBlocked));
    assert_eq!(repo.read("added.txt").as_deref(), Some("the job's untracked version\n"));
    assert!(!repo.snapshots().await.contains(&format!("{OTHER}{REPLACED_SUFFIX}")));
}

#[tokio::test]
async fn a_deleted_file_comes_back_unless_an_untracked_change_sits_in_its_place() {
    let repo = Repo::new().await;
    repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    repo.user(&["rm", "--quiet", "tracked.txt"]).await;
    repo.user(&["commit", "--quiet", "-m", "the job's commit"]).await;
    repo.git.restore(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.read("tracked.txt").as_deref(), Some("one\n"));

    // Untracked by the job and unchanged: the reset writes what is there already.
    repo.git.snapshot(&repo.path(), OTHER).await.unwrap();
    repo.user(&["rm", "--cached", "--quiet", "tracked.txt"]).await;
    repo.user(&["commit", "--quiet", "-m", "the job's commit"]).await;
    repo.git.restore(&repo.path(), OTHER).await.unwrap();
    assert_eq!(repo.user(&["ls-files", "tracked.txt"]).await, "tracked.txt", "tracked again");

    let third = "refs/eileen/job_3";
    repo.git.snapshot(&repo.path(), third).await.unwrap();
    repo.user(&["rm", "--cached", "--quiet", "tracked.txt"]).await;
    repo.write("tracked.txt", "a change no commit holds\n");
    assert_eq!(repo.git.restore(&repo.path(), third).await, Err(GitError::RestoreBlocked));
    assert_eq!(repo.read("tracked.txt").as_deref(), Some("a change no commit holds\n"));
}

#[tokio::test]
async fn work_inside_a_submodule_is_left_alone_even_when_the_user_recurses_into_them() {
    let repo = Repo::new().await;
    let library = repo.scratch.path().join("library");
    fs::create_dir_all(&library).unwrap();
    let at = library.to_str().unwrap();
    repo.user(&["-C", at, "init", "--quiet", "--initial-branch=main"]).await;
    fs::write(library.join("lib.txt"), "library\n").unwrap();
    repo.user(&["-C", at, "add", "lib.txt"]).await;
    repo.user(&["-C", at, "commit", "--quiet", "-m", "library"]).await;
    let add = ["-c", "protocol.file.allow=always", "submodule", "add", "--quiet", at, "lib"];
    repo.user(&add).await;
    repo.user(&["commit", "--quiet", "-m", "add the library"]).await;
    repo.user(&["config", "submodule.recurse", "true"]).await;
    repo.write("lib/lib.txt", "the user's work inside the submodule\n");

    repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    repo.write("tracked.txt", "the job's edit\n");
    repo.user(&["commit", "--quiet", "-am", "the job's commit"]).await;
    repo.git.restore(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.read("tracked.txt").as_deref(), Some("one\n"));
    let work = repo.read("lib/lib.txt");
    assert_eq!(work.as_deref(), Some("the user's work inside the submodule\n"));
}

#[tokio::test]
async fn a_folder_or_file_where_a_tracked_file_was_is_refused_before_and_after_the_job() {
    let repo = Repo::new().await;
    fs::remove_file(repo.path().join("tracked.txt")).unwrap();
    repo.write("tracked.txt/notes.txt", "the user's notes\n");
    assert_eq!(repo.git.snapshot(&repo.path(), NAME).await, Err(GitError::PathTaken));
    fs::remove_dir_all(repo.path().join("tracked.txt")).unwrap();
    repo.user(&["checkout", "--quiet", "--", "tracked.txt"]).await;

    repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    fs::remove_file(repo.path().join("staged.txt")).unwrap();
    repo.write("staged.txt/output.log", "the job's untracked output\n");
    assert_eq!(repo.git.restore(&repo.path(), NAME).await, Err(GitError::PathTaken));
    repo.user(&["rm", "--cached", "--quiet", "staged.txt"]).await;
    let untracked = repo.git.restore(&repo.path(), NAME).await;
    assert_eq!(untracked, Err(GitError::RestoreBlocked), "the reset would write a file there");
    assert_eq!(repo.read("staged.txt/output.log").as_deref(), Some("the job's untracked output\n"));
}

#[tokio::test]
async fn a_present_skip_worktree_file_or_a_kept_staged_deletion_is_refused() {
    let repo = Repo::new().await;
    repo.user(&["update-index", "--skip-worktree", "tracked.txt"]).await;
    repo.write("tracked.txt", "an edit git does not look at\n");
    assert_eq!(repo.git.snapshot(&repo.path(), NAME).await, Err(GitError::SkipWorktree));
    fs::remove_file(repo.path().join("tracked.txt")).unwrap();
    repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    repo.user(&["update-index", "--no-skip-worktree", "tracked.txt"]).await;
    repo.user(&["checkout", "--quiet", "--", "tracked.txt"]).await;

    // Untracked by the user and kept: applying the stash would delete it.
    repo.user(&["rm", "--cached", "--quiet", "staged.txt"]).await;
    assert_eq!(repo.git.snapshot(&repo.path(), OTHER).await, Err(GitError::PathTaken));
    assert_eq!(repo.snapshots().await, NAME);
}

#[tokio::test]
async fn a_checkout_in_a_linked_worktree_is_recorded_and_restored_there() {
    let repo = Repo::new().await;
    let path = repo.scratch.path().join("worktrees").join("linked");
    let spec = WorktreeSpec {
        repo: Personal::new(repo.path().to_str().unwrap().to_owned()),
        path: Personal::new(path.to_str().unwrap().to_owned()),
        branch: "linked".to_owned(),
        base: "main".to_owned(),
    };
    repo.git.add_worktree(&spec).await.unwrap();
    fs::write(path.join("tracked.txt"), "work in the linked worktree\n").unwrap();
    repo.git.snapshot(&path, NAME).await.unwrap();
    fs::write(path.join("tracked.txt"), "the job's edit\n").unwrap();
    let at = path.to_str().unwrap();
    repo.user(&["-C", at, "commit", "--quiet", "-am", "the job's commit"]).await;
    repo.write("other.txt", "a commit on main\n");
    repo.user(&["add", "other.txt"]).await;
    repo.user(&["commit", "--quiet", "-m", "main moves on"]).await;
    repo.user(&["-C", at, "merge", "--quiet", "--no-ff", "--no-commit", "main"]).await;
    assert_eq!(repo.git.restore(&path, NAME).await, Err(GitError::InProgress));
    repo.user(&["-C", at, "merge", "--abort"]).await;
    repo.git.restore(&path, NAME).await.unwrap();
    let work = fs::read_to_string(path.join("tracked.txt")).unwrap();
    assert_eq!(work, "work in the linked worktree\n");
    assert_eq!(repo.read("tracked.txt").as_deref(), Some("one\n"), "the main checkout untouched");
}

#[tokio::test]
async fn git_variables_in_the_callers_environment_do_not_reach_git() {
    let repo = Repo::new().await;
    let mut env = env(&repo.scratch.path().join("home"));
    let elsewhere = repo.scratch.path().join("elsewhere").to_str().unwrap().to_owned();
    env.extend([
        ("GIT_DIR".to_owned(), elsewhere.clone()),
        ("GIT_INDEX_FILE".to_owned(), elsewhere),
    ]);
    let git = Git::new(git_exe(), env, &repo.scratch.path().join("data")).unwrap();
    let head = repo.user(&["rev-parse", "HEAD"]).await;
    assert_eq!(git.snapshot(&repo.path(), NAME).await.unwrap().head, head);
}

#[tokio::test]
async fn a_repository_without_a_commit_or_a_bad_name_or_path_writes_nothing() {
    let repo = Repo::new().await;
    let empty = repo.scratch.path().join("empty");
    fs::create_dir_all(&empty).unwrap();
    let init = ["-C", empty.to_str().unwrap(), "init", "--quiet"];
    repo.user(&init).await;
    assert_eq!(repo.git.snapshot(&empty, NAME).await, Err(GitError::NoCommit));
    for name in ["refs/heads/main", "refs/eileen/", "refs/eileen/-x", "refs/eileen/a..b"] {
        let refused = repo.git.snapshot(&repo.path(), name).await;
        assert_eq!(refused, Err(GitError::BadSnapshotName), "{name}");
    }
    // One byte too long to leave room for the names of what its restores replace.
    let long = format!("refs/eileen/{}", "x".repeat(MAX_NAME_BYTES - RESTORE_ROOM - 11));
    assert!(valid_snapshot_name(&long) && !restorable(&long));
    assert_eq!(repo.git.snapshot(&repo.path(), &long).await, Err(GitError::BadSnapshotName));
    assert_eq!(repo.git.restore(&repo.path(), &long).await, Err(GitError::BadSnapshotName));
    let relative = repo.git.snapshot(Path::new("repo"), NAME).await;
    assert_eq!(relative, Err(GitError::NotAbsolute));
    assert_eq!(repo.snapshots().await, "", "nothing was written");
}

#[tokio::test]
async fn a_worktree_is_added_on_its_own_branch_without_running_the_repositorys_hooks() {
    let repo = Repo::new().await;
    let marker = repo.scratch.path().join("hook-ran");
    let hook = repo.path().join(".git").join("hooks").join("post-checkout");
    fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    executable(&hook);
    let path = repo.scratch.path().join("worktrees").join("agent-two");
    let spec = WorktreeSpec {
        repo: Personal::new(repo.path().to_str().unwrap().to_owned()),
        path: Personal::new(path.to_str().unwrap().to_owned()),
        branch: "eileen/agent-two".to_owned(),
        base: "main".to_owned(),
    };
    repo.git.add_worktree(&spec).await.unwrap();
    assert_eq!(fs::read_to_string(path.join("tracked.txt")).unwrap(), "one\n");
    assert!(!marker.exists(), "the post-checkout hook did not run");
    let branch = repo.user(&["-C", path.to_str().unwrap(), "branch", "--show-current"]).await;
    assert_eq!(branch, "eileen/agent-two");
    assert!(repo.git.add_worktree(&spec).await.is_err(), "the branch exists already");

    fs::write(path.join("work.txt"), "unsaved work\n").unwrap();
    let refused = repo.git.remove_worktree(&spec).await;
    assert!(matches!(refused, Err(GitError::Failed { .. })), "{refused:?}");
    assert!(path.join("work.txt").exists(), "a worktree with work in it stays");
    fs::remove_file(path.join("work.txt")).unwrap();
    repo.git.remove_worktree(&spec).await.unwrap();
    assert!(!path.exists());
    let branches = repo.user(&["branch", "--list", "eileen/*", "--format=%(refname:short)"]).await;
    assert_eq!(branches, "eileen/agent-two", "its branch stays");

    // The control: the same hook runs when the user's own git adds a worktree.
    #[cfg(unix)]
    {
        let own = repo.scratch.path().join("worktrees").join("own");
        repo.user(&["worktree", "add", "--quiet", "-b", "own", own.to_str().unwrap()]).await;
        assert!(marker.exists(), "the hook runs for the user's own git");
    }
}

#[tokio::test]
async fn a_hooks_folder_with_anything_in_it_is_refused() {
    let repo = Repo::new().await;
    let hooks = repo.scratch.path().join("data").join("run").join("git-hooks-off");
    fs::create_dir_all(&hooks).unwrap();
    fs::write(hooks.join("post-checkout"), "#!/bin/sh\n").unwrap();
    assert_eq!(repo.git.snapshot(&repo.path(), NAME).await, Err(GitError::HooksFolder));
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn a_git_that_never_answers_is_killed_at_its_deadline() {
    let scratch = Scratch::new();
    let exe = scratch.file("bin/git", "#!/bin/sh\nexec sleep 600\n");
    executable(&exe);
    let git = Git::new(exe, env(scratch.path()), &scratch.path().join("data")).unwrap();
    let repo = scratch.path().join("repo");
    let secs = super::GIT_DEADLINE.as_secs();
    let answer = git.snapshot(&repo, NAME).await;
    assert_eq!(answer, Err(GitError::Deadline { step: "rev-parse", secs }));
}

#[tokio::test]
async fn output_past_its_cap_is_cut_and_said_to_be() {
    let kept = |bytes: &[u8], cut| Kept { bytes: bytes.to_vec(), cut, ..Kept::default() };
    assert_eq!(read_kept(Some(&b"abcdef"[..]), 4).await.unwrap(), kept(b"abcd", true));
    assert_eq!(read_kept(Some(&b"abcd"[..]), 4).await.unwrap(), kept(b"abcd", false));
    let drained = read_kept(Some(&b"error text"[..]), 0).await.unwrap();
    assert_eq!(drained, kept(b"", true), "drained and dropped");
    assert_eq!(read_kept(None::<&[u8]>, 4).await.unwrap(), Kept::default());
}

#[tokio::test]
async fn ls_files_entries_say_which_files_are_assume_unchanged_or_skipped() {
    let entries = |of: &[(&str, &str, &str)]| -> Vec<u8> {
        let oid = "5626abf0f72e58d7a153368ba57db4c673c0e171";
        let line =
            |(tag, mode, path): &(&str, &str, &str)| format!("{tag} {mode} {oid} 0\t{path}\0");
        of.iter().map(line).collect::<String>().into_bytes()
    };
    let printed = entries(&[
        ("H", "100644", "a.txt"),
        ("S", "100644", "dir/b c.txt"),
        ("H", "100755", "S 160000\tx.txt"),
        ("H", "160000", "lib/one"),
        ("S", "160000", "lib/two"),
    ]);
    let plain = read_entries(Some(&printed[..])).await.unwrap();
    assert!(!plain.marked, "letters inside a path do not count");
    assert_eq!(plain.skipped, [b"dir/b c.txt".to_vec(), b"lib/two".to_vec()]);
    assert_eq!(plain.links, [b"lib/one".to_vec()]);
    assert!(plain.bytes.is_empty() && !plain.cut);
    let printed = entries(&[("H", "100644", "a.txt"), ("h", "160000", "lib")]);
    let marked = read_entries(Some(&printed[..])).await.unwrap();
    assert!(marked.marked && marked.skipped.is_empty());
    assert_eq!(marked.links, [b"lib".to_vec()]);
    for broken in [&b"H a.txt\0"[..], b"H 100644 5626abf 0\ta.txt"] {
        let refused = read_entries(Some(broken)).await.unwrap_err();
        assert_eq!(refused.kind(), std::io::ErrorKind::InvalidData, "{broken:?}");
    }
}

#[test]
fn a_runner_needs_absolute_paths() {
    let relative = Git::new(PathBuf::from("git"), Vec::new(), Path::new("/data"));
    assert_eq!(relative.err(), Some(GitError::NotAbsolute));
    let data = Git::new(git_exe(), Vec::new(), Path::new("data"));
    assert_eq!(data.err(), Some(GitError::NotAbsolute));
}

#[test]
fn names_that_could_be_options_or_leave_the_prefix_are_refused() {
    assert!(valid_snapshot_name(NAME));
    assert!(valid_snapshot_name("refs/eileen/job_01JX/agent.two-1"));
    for name in [
        "refs/eileen/",
        "refs/heads/main",
        "refs/eileen/-n",
        "refs/eileen/.hidden",
        "refs/eileen/a..b",
        "refs/eileen/x.lock",
        "refs/eileen/x.LOCK",
        "refs/eileen//x",
        "refs/eileen/a b",
        "refs/eileen/a:b",
        "refs/eileen/a^1",
        "refs/eileen/a*",
    ] {
        assert!(!valid_snapshot_name(name), "{name}");
    }
    assert!(!valid_snapshot_name(&format!("refs/eileen/{}", "x".repeat(MAX_NAME_BYTES))));
    assert!(restorable(&format!("refs/eileen/{}", "x".repeat(MAX_NAME_BYTES - RESTORE_ROOM - 12))));
    assert!(valid_ref_path("eileen/agent-two"));
    assert!(!valid_ref_path("-b"));
    assert!(valid_base("main"));
    assert!(valid_base(&"a".repeat(40)));
    assert!(!valid_base("--orphan"));
    assert!(!valid_base("HEAD~1"));
}

#[test]
fn object_ids_are_lowercase_hex_of_either_hash_length() {
    let sha1 = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(object_id(format!("{sha1}\n").as_bytes()).as_deref(), Some(sha1));
    assert!(object_id(&[b'a'; 64]).is_some());
    assert!(object_id(sha1.to_uppercase().as_bytes()).is_none());
    assert!(object_id(b"0123").is_none());
    assert!(object_id(format!("{sha1} extra").as_bytes()).is_none());
}

#[test]
fn a_manifest_reads_back_and_anything_else_is_refused() {
    let files: std::collections::BTreeSet<Vec<u8>> =
        [b"a.txt".to_vec(), b"dir/b c.txt".to_vec(), "\u{e9}.md".as_bytes().to_vec()].into();
    let branch = "refs/heads/feature/\u{fc}ber";
    let bytes = manifest(Some(branch), Some(&files));
    let expected = Manifest { branch: Some(branch.to_owned()), untracked: Some(files) };
    assert_eq!(read_manifest(&bytes), Some(expected));
    let detached = manifest(None, None);
    assert_eq!(read_manifest(&detached), Some(Manifest { branch: None, untracked: None }));
    assert_eq!(read_manifest(b"eileen-snapshot 2\nbranch -\nuntracked -\n"), None);
    assert_eq!(read_manifest(b"eileen-snapshot 1\nbranch -x\nuntracked -\n"), None);
    assert_eq!(read_manifest(b"eileen-snapshot 1\nbranch refs/a b\nuntracked -\n"), None);
    assert_eq!(read_manifest(b"eileen-snapshot 1\nbranch -\nuntracked 2\na\0"), None);
    assert_eq!(read_manifest(b"eileen-snapshot 1\nbranch -\nuntracked 1\na"), None);
}
