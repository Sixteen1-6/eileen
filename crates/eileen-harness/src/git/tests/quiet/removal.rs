//! What settings, marks and submodules hide from git is not deleted with a worktree, against the
//! real git. The user's own git deletes it in each case, which is the control.

use std::fs;
#[cfg(unix)]
use std::time::Duration;

use super::{Repo, slashes, submodules};
use eileen_contracts::ids::Personal;

use crate::git::{Git, GitError};

#[tokio::test]
async fn a_worktree_is_not_removed_while_a_setting_hides_work_in_it() {
    let repo = Repo::new().await;
    let list = repo.scratch.file("ignored.txt", "work.txt\n");
    let hiding = [
        ("status.showUntrackedFiles", "no".to_owned(), "work.txt"),
        ("core.excludesFile", slashes(&list), "work.txt"),
        ("core.ignoreStat", "true".to_owned(), "tracked.txt"),
    ];
    for (at, (key, value, file)) in hiding.iter().enumerate() {
        repo.user(&["config", key, value]).await;
        let (spec, path) = repo.worktree(&format!("hidden-{at}"));
        repo.git.add_worktree(&spec).await.unwrap();
        fs::write(path.join(file), "work no commit holds\n").unwrap();
        let removed = repo.git.remove_worktree(&spec).await;
        let refused = matches!(removed, Err(GitError::Failed { step: "worktree remove", .. }));
        assert!(refused, "{key}: {removed:?}");
        let work = fs::read_to_string(path.join(file)).unwrap();
        assert_eq!(work, "work no commit holds\n", "{key}");

        // The control: the user's own git takes such work for nothing.
        let own = path.with_file_name("own");
        let there = own.to_str().unwrap();
        repo.user(&["worktree", "add", "--quiet", "--detach", there, "main"]).await;
        fs::write(own.join(file), "work no commit holds\n").unwrap();
        repo.user(&["worktree", "remove", there]).await;
        assert!(!own.exists(), "{key}");
        repo.user(&["config", "--unset", key]).await;
    }
}

/// Where the disk tells `A` from `a`, a setting can make git take a new file for a tracked one.
#[tokio::test]
async fn a_new_file_with_other_capitals_is_seen_where_the_disk_tells_them_apart() {
    let repo = Repo::new().await;
    repo.user(&["config", "core.ignoreCase", "true"]).await;
    let (spec, path) = repo.worktree("capitals");
    repo.git.add_worktree(&spec).await.unwrap();
    if path.join(".GIT").exists() {
        // One name for both, so nothing is hidden, and nothing stands in the way.
        repo.git.remove_worktree(&spec).await.unwrap();
        return;
    }
    let work = path.join("TRACKED.TXT");
    fs::write(&work, "work no commit holds\n").unwrap();
    let removed = repo.git.remove_worktree(&spec).await;
    let refused = matches!(removed, Err(GitError::Failed { step: "worktree remove", .. }));
    assert!(refused && work.exists(), "{removed:?}");
    repo.user(&["worktree", "remove", path.to_str().unwrap()]).await;
    assert!(!path.exists(), "the control");
}

/// Git is asked to forget a worktree whose folder is gone, and one of another name stays.
#[tokio::test]
async fn a_worktree_whose_name_differs_in_capitals_is_not_taken_for_one_that_is_gone() {
    let repo = Repo::new().await;
    repo.user(&["config", "core.ignoreCase", "true"]).await;
    let (mut spec, path) = repo.worktree("agent");
    repo.git.add_worktree(&spec).await.unwrap();
    let gone = path.with_file_name("AGENT");
    if gone.exists() {
        // One name for both.
        return;
    }
    spec.path = Personal::new(gone.to_str().unwrap().to_owned());
    let removed = repo.git.remove_worktree(&spec).await;
    let refused = matches!(removed, Err(GitError::Failed { step: "worktree remove", .. }));
    assert!(refused && path.exists(), "{removed:?}");
    repo.user(&["worktree", "remove", gone.to_str().unwrap()]).await;
    assert!(!path.exists(), "the control");
}

/// An edit that leaves a file as long as it was and as old shows only in the time that the disk
/// itself notes. Windows notes no such time.
#[cfg(unix)]
#[tokio::test]
async fn an_edit_that_leaves_a_file_as_long_and_as_old_is_seen() {
    let repo = Repo::new().await;
    for (at, (key, value)) in
        [("core.trustctime", "false"), ("core.checkStat", "minimal")].into_iter().enumerate()
    {
        repo.user(&["config", key, value]).await;
        let name = format!("same-{at}");
        let (spec, path) = repo.worktree(&name);
        repo.git.add_worktree(&spec).await.unwrap();
        let there = path.to_str().unwrap();
        let file = path.join("tracked.txt");
        let old = fs::metadata(&file).unwrap().modified().unwrap() - Duration::from_secs(3600);
        let write = |text: &str| {
            fs::write(&file, text).unwrap();
            fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
        };
        write("one\n");
        repo.user(&["-C", there, "update-index", "--refresh"]).await;
        // The edit comes in the same second, so the index is to have seen the file a second
        // earlier. An entry begins with that time, 62 bytes ahead of the name.
        let index = repo.path().join(".git/worktrees").join(&name).join("index");
        let mut entries = fs::read(&index).unwrap();
        let entry = entries.windows(11).position(|name| name == b"tracked.txt").unwrap() - 62;
        let seen: &mut [u8; 4] = (&mut entries[entry..entry + 4]).try_into().unwrap();
        *seen = (u32::from_be_bytes(*seen) - 1).to_be_bytes();
        fs::write(&index, entries).unwrap();
        write("two\n");

        let removed = repo.git.remove_worktree(&spec).await;
        let refused = matches!(removed, Err(GitError::Failed { step: "worktree remove", .. }));
        assert!(refused && file.exists(), "{key}: {removed:?}");
        repo.user(&["worktree", "remove", there]).await;
        assert!(!path.exists(), "{key}: the control");
        repo.user(&["config", "--unset", key]).await;
    }
}

/// Git says nothing of files in a folder that stands for a submodule nobody checked out.
#[tokio::test]
async fn a_worktree_with_work_in_the_folder_of_a_submodule_is_not_removed() {
    let repo = Repo::new().await;
    submodules(&repo).await;
    let (spec, path) = repo.worktree("inside");
    repo.git.add_worktree(&spec).await.unwrap();
    let work = path.join("outer").join("work.txt");
    fs::write(&work, "work no commit holds\n").unwrap();
    assert_eq!(repo.git.remove_worktree(&spec).await, Err(GitError::InSubmodule));
    assert!(work.exists());
    fs::remove_file(&work).unwrap();
    repo.git.remove_worktree(&spec).await.unwrap();
    assert!(!path.exists());

    let own = path.with_file_name("own");
    let there = own.to_str().unwrap();
    repo.user(&["worktree", "add", "--quiet", "--detach", there, "main"]).await;
    fs::write(own.join("outer").join("work.txt"), "work no commit holds\n").unwrap();
    repo.user(&["worktree", "remove", there]).await;
    assert!(!own.exists(), "the control");
}

/// Git removes a worktree by its own folder, wherever its settings say that its files are.
#[tokio::test]
async fn a_mark_is_seen_in_a_worktree_whose_settings_name_another_folder() {
    let repo = Repo::new().await;
    repo.user(&["config", "extensions.worktreeConfig", "true"]).await;
    let (spec, path) = repo.worktree("marked");
    repo.git.add_worktree(&spec).await.unwrap();
    let there = path.to_str().unwrap();
    repo.user(&["-C", there, "update-index", "--assume-unchanged", "tracked.txt"]).await;
    let above = slashes(path.parent().unwrap());
    repo.user(&["-C", there, "config", "--worktree", "core.worktree", &above]).await;
    fs::write(path.join("tracked.txt"), "work no commit holds\n").unwrap();
    assert_eq!(repo.git.remove_worktree(&spec).await, Err(GitError::AssumeUnchanged));
    assert!(path.join("tracked.txt").exists());
}

#[tokio::test]
async fn a_worktree_with_a_file_that_git_was_told_to_skip_is_not_removed() {
    let repo = Repo::new().await;
    for (mark, refused) in [
        ("--assume-unchanged", GitError::AssumeUnchanged),
        ("--skip-worktree", GitError::SkipWorktree),
    ] {
        let (spec, path) = repo.worktree(mark.trim_start_matches('-'));
        repo.git.add_worktree(&spec).await.unwrap();
        let there = path.to_str().unwrap();
        repo.user(&["-C", there, "update-index", mark, "tracked.txt"]).await;
        fs::write(path.join("tracked.txt"), "work no commit holds\n").unwrap();
        assert_eq!(repo.git.remove_worktree(&spec).await, Err(refused), "{mark}");
        assert!(path.join("tracked.txt").exists(), "{mark}");
        repo.user(&["worktree", "remove", there]).await;
        assert!(!path.exists(), "{mark}: the control");
    }
}

#[tokio::test]
async fn what_the_users_own_list_ignores_goes_with_the_worktree() {
    // The second is the one that git reads when no setting names one.
    for (list, is_named) in [("home/ignore.txt", true), ("home/git/ignore", false)] {
        let repo = Repo::new().await;
        let users = repo.scratch.file(list, ".DS_Store\n");
        if is_named {
            repo.user(&["config", "--global", "core.excludesFile", &slashes(&users)]).await;
        }
        let theirs = repo.scratch.file("ignored.txt", "work.txt\n");
        repo.user(&["config", "core.excludesFile", &slashes(&theirs)]).await;
        let (spec, path) = repo.worktree("ignored");
        repo.git.add_worktree(&spec).await.unwrap();
        fs::write(path.join(".DS_Store"), "of the system\n").unwrap();
        fs::write(path.join("work.txt"), "work no commit holds\n").unwrap();
        let removed = repo.git.remove_worktree(&spec).await;
        assert!(matches!(removed, Err(GitError::Failed { .. })), "{list}: {removed:?}");
        fs::remove_file(path.join("work.txt")).unwrap();
        repo.git.remove_worktree(&spec).await.unwrap();
        assert!(!path.exists(), "{list}");
    }
}

#[test]
fn the_users_list_is_where_git_looks_for_it() {
    let data = std::env::temp_dir();
    for (variables, list) in [
        (&[("HOME", "/h"), ("XDG_CONFIG_HOME", "/x")][..], "/x/git/ignore"),
        (&[("HOME", "/h"), ("XDG_CONFIG_HOME", "")], "/h/.config/git/ignore"),
        (&[("HOME", "/h")], "/h/.config/git/ignore"),
        (&[("USERPROFILE", "/u")], if cfg!(windows) { "/u/.config/git/ignore" } else { "" }),
        (&[], ""),
    ] {
        let env = variables.iter().map(|(name, value)| ((*name).into(), (*value).into()));
        let git = Git::new(data.join("git"), env.collect(), &data).unwrap();
        assert_eq!(git.default_list(), list, "{variables:?}");
    }
}
