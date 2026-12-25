//! Git itself, for the tests that hold what is found in a repository against what git makes of it.
//! It gets an environment of its own: under a hook of git's, the tests' names another repository.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::time::Duration;

use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

/// Every git that is found by its name.
pub(in crate::paths) fn gits() -> BTreeSet<PathBuf> {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    let found = std::env::split_paths(&folders).filter_map(|at| at.join("git").canonicalize().ok());
    let found: BTreeSet<_> = found.collect();
    assert!(!found.is_empty(), "this test needs git");
    found
}

/// What `git` says to `words` in `folder`, where it knows no settings but the repository's.
pub(in crate::paths) async fn said(git: &Path, words: &str, folder: &Path) -> String {
    let (said, status) = ran(git, words, folder).await;
    assert!(status.success(), "{} {words}: {status}", git.display());
    said
}

/// The same with how `git` ended, for a command that ends with a number for what it found.
pub(in crate::paths) async fn ran(git: &Path, words: &str, folder: &Path) -> (String, ExitStatus) {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut spec = ChildSpec::new("test.git", git)
        .args(words.split(' '))
        .envs([("PATH", path.as_os_str()), ("HOME", folder.as_os_str())])
        .envs([("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "/dev/null")])
        .envs(["AUTHOR", "COMMITTER"].map(|who| (format!("GIT_{who}_NAME"), "a")))
        .envs(["AUTHOR", "COMMITTER"].map(|who| (format!("GIT_{who}_EMAIL"), "a@example.com")))
        .class(ChildClass::Tool);
    spec.env_clear = true;
    spec.cwd = Some(folder.to_owned());
    let mut child = spawn(&spec).unwrap();
    let mut said = String::new();
    let hang = Duration::from_secs(25);
    let mut stdout = child.take_stdout().unwrap();
    timeout(hang, stdout.read_to_string(&mut said)).await.expect("git hung").unwrap();
    let status = timeout(hang, child.wait()).await.expect("git did not exit").unwrap();
    (said, status)
}
