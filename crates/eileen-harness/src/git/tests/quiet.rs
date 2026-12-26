//! Programs that a repository's settings name are planted here and never started, against the real
//! git. What settings hide from a removal is in `removal`.
//!
//! The user's own git runs the same plants, so a silence is Eileen's doing. It takes hooks from its
//! settings since 2.54, which no test asks for: with an older one those plants run for nobody.

mod removal;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use eileen_contracts::harness::WorktreeSpec;
use eileen_contracts::ids::Personal;

use super::{NAME, OTHER, Repo, executable};
use crate::git::GitError;
use crate::git::quiet::{Named, read_named};
#[cfg(unix)]
use crate::git::{GIT_DEADLINE, Git, tests};

/// Names of filters that a `.gitattributes` can hold, and which say something else where they are
/// read carelessly. The last one is empty, which git takes for a name like any other.
const FILTERS: [&str; 8] = ["plain", "a=b", "it's", "dots.in.it", "-c", "\u{fc}ber", "!x", ""];

/// The first lines of hooks in the settings: the same, and a section that has no name, which is one
/// hook with the section whose name is empty.
const HOOKS: [&str; 8] = [
    "[hook]",
    "[hook \"plain\"]",
    "[hook \"a=b\"]",
    "[hook \"two  words\"]",
    "[hook \"dots.in.it\"]",
    "[hook \"-c\"]",
    "[hook \"\u{fc}ber\"]",
    "[hook \"with \\\"quotes\\\" and \\\\\"]",
];

/// Everything that a hook can wait for in the calls of this module.
const EVENTS: [&str; 3] = ["post-checkout", "post-index-change", "reference-transaction"];

/// Settings besides hooks and filters whose value is a program. `planted` is the driver of the
/// tracked files.
const PROGRAMS: [&str; 12] = [
    "core.fsmonitor",
    "core.askPass",
    "core.editor",
    "core.pager",
    "core.sshCommand",
    "credential.helper",
    "diff.external",
    "diff.planted.command",
    "diff.planted.textconv",
    "gc.recentObjectsHook",
    "gpg.program",
    "merge.planted.driver",
];

/// `path` as the shell that git starts takes it on every OS.
fn slashes(path: &Path) -> String {
    path.to_str().unwrap().replace('\\', "/")
}

impl Repo {
    /// A command line that adds `who` to the list of what ran.
    fn note(&self, who: &str) -> String {
        format!("echo {who} >> '{}'", slashes(&self.scratch.path().join("ran")))
    }

    /// What ran since the last look at the list.
    fn ran(&self) -> BTreeSet<String> {
        let list = self.scratch.path().join("ran");
        let text = fs::read_to_string(&list).unwrap_or_default();
        if list.exists() {
            fs::remove_file(&list).unwrap();
        }
        text.lines().map(|line| line.trim().to_owned()).collect()
    }

    /// Settings with a hook that notes `who`, under the first line `section`.
    fn hook(&self, section: &str, who: &str) -> String {
        let events = EVENTS.map(|event| format!("\tevent = {event}\n")).concat();
        // Git gives a hook arguments, which the last command takes.
        format!("{section}\n{events}\tcommand = \"{}; :\"\n", self.note(who))
    }

    /// Hook files in `folder`, a path below the repository, each noting what it waits for.
    fn hook_files(&self, folder: &str) {
        for event in EVENTS {
            self.write(&format!("{folder}/{event}"), &format!("#!/bin/sh\n{}\n", self.note(event)));
            executable(&self.path().join(folder).join(event));
        }
    }

    /// Settings with a filter `name` that changes nothing and notes `clean` or `smudge` and `who`.
    fn filter(&self, name: &str, who: &str) -> String {
        let (clean, smudge) =
            (self.note(&format!("clean-{who}")), self.note(&format!("smudge-{who}")));
        format!(
            "[filter \"{name}\"]\n\tclean = \"{clean}; cat\"\n\tsmudge = \"{smudge}; cat\"\n\
             \trequired = true\n"
        )
    }

    /// Adds `text` to the settings in `file`, a path below the repository.
    fn settings(&self, file: &str, text: &str) {
        let path = self.path().join(file);
        let before = fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("{before}{text}")).unwrap();
    }

    /// What makes the worktree `name` on a branch of its own from `main`, and its folder.
    fn worktree(&self, name: &str) -> (WorktreeSpec, PathBuf) {
        let path = self.scratch.path().join("worktrees").join(name);
        let spec = WorktreeSpec {
            repo: Personal::new(self.path().to_str().unwrap().to_owned()),
            path: Personal::new(path.to_str().unwrap().to_owned()),
            branch: format!("eileen/{name}"),
            base: "main".to_owned(),
        };
        (spec, path)
    }

    /// How many working trees git knows of here.
    async fn working_trees(&self) -> usize {
        let list = self.user(&["worktree", "list", "--porcelain"]).await;
        list.lines().filter(|line| line.starts_with("worktree ")).count()
    }

    /// Eileen's runner with the shell script `script` in the place of git, whose path is `$git`
    /// in it.
    #[cfg(unix)]
    fn runner(&self, script: &str) -> Git {
        let git = tests::git_exe();
        let text = format!("#!/bin/sh\ngit='{}'\n{script}\n", git.display());
        let exe = self.scratch.file("bin/git", &text);
        executable(&exe);
        let home = self.scratch.path().join("home");
        Git::new(exe, tests::env(&home), &self.scratch.path().join("data")).unwrap()
    }
}

/// Nothing ran.
fn nothing() -> BTreeSet<String> {
    BTreeSet::new()
}

/// Checks that the user's git ran `names`, and of the hooks in the settings each one, or none
/// before 2.54. The first of [`HOOKS`] may be missing: later versions take no hook without a name.
fn ran_by_user(by_user: &BTreeSet<String>, names: &[&str]) {
    assert!(names.iter().all(|who| by_user.contains(*who)), "the control: {by_user:?}");
    let hooks = (1..HOOKS.len()).filter(|at| by_user.contains(&format!("hook-{at}"))).count();
    assert!(hooks == 0 || hooks == HOOKS.len() - 1, "all of them since 2.54: {by_user:?}");
}

#[tokio::test]
async fn a_worktree_starts_no_hook_or_filter_that_the_settings_name() {
    let repo = Repo::new().await;
    let (mut settings, mut attributes) = (String::new(), String::new());
    for (at, section) in HOOKS.iter().enumerate() {
        settings.push_str(&repo.hook(section, &format!("hook-{at}")));
    }
    for (at, name) in FILTERS.iter().enumerate() {
        settings.push_str(&repo.filter(name, &at.to_string()));
        writeln!(attributes, "f{at}.txt filter={name}").unwrap();
        repo.write(&format!("f{at}.txt"), "one\n");
    }
    // One that stays open for all files. It greets git, says that it can do nothing, and waits.
    let greeting = r"0016git-filter-server\\n000eversion=2\\n00000000";
    let open = format!("{}; printf '{greeting}'; cat > /dev/null", repo.note("process"));
    writeln!(settings, "[filter \"open\"]\n\tprocess = \"{open}\"").unwrap();
    attributes.push_str("open.txt filter=open\n");
    repo.write("open.txt", "one\n");
    repo.write(".gitattributes", &attributes);
    repo.settings(".git/config", &settings);
    repo.user(&["add", "-A"]).await;
    repo.user(&["commit", "--quiet", "-m", "filtered files"]).await;
    let filters = |kind: &str| (0..FILTERS.len()).map(|at| format!("{kind}-{at}")).collect();
    let clean: Vec<String> = filters("clean");
    ran_by_user(
        &repo.ran(),
        &clean.iter().map(String::as_str).chain(["process"]).collect::<Vec<_>>(),
    );
    repo.hook_files(".git/hooks");

    let (spec, path) = repo.worktree("agent-two");
    repo.git.add_worktree(&spec).await.unwrap();
    assert_eq!(repo.ran(), nothing(), "making the worktree");
    assert_eq!(fs::read_to_string(path.join("f0.txt")).unwrap(), "one\n");
    assert_eq!(fs::read_to_string(path.join("open.txt")).unwrap(), "one\n");
    // Written again, a file is read by the look for changes, through its filter.
    for at in 0..FILTERS.len() {
        fs::write(path.join(format!("f{at}.txt")), "one\n").unwrap();
    }
    repo.git.remove_worktree(&spec).await.unwrap();
    assert_eq!(repo.ran(), nothing(), "removing it");
    assert!(!path.exists());

    let own = repo.scratch.path().join("worktrees").join("own");
    repo.user(&["worktree", "add", "--quiet", "-b", "own", own.to_str().unwrap()]).await;
    let smudge: Vec<String> = filters("smudge");
    ran_by_user(&repo.ran(), &smudge.iter().map(String::as_str).chain(EVENTS).collect::<Vec<_>>());
}

#[tokio::test]
async fn a_snapshot_and_a_restore_start_nothing_that_the_settings_name() {
    let repo = Repo::new().await;
    repo.write(".gitattributes", "*.txt diff=planted merge=planted\n");
    repo.user(&["add", "-A"]).await;
    repo.user(&["commit", "--quiet", "-m", "drivers"]).await;
    for (at, section) in ["[hook \"\"]"].iter().chain(&HOOKS[1..]).enumerate() {
        repo.settings(".git/config", &repo.hook(section, &format!("hook-{at}")));
    }
    repo.hook_files(".git/planted");
    let planted = repo.path().join(".git/planted");
    repo.user(&["config", "core.hooksPath", &slashes(&planted)]).await;
    for key in PROGRAMS {
        repo.user(&["config", key, &format!("{}; :", repo.note(key))]).await;
    }
    repo.user(&["config", "commit.gpgSign", "true"]).await;
    // A filter that no file here has is no reason to refuse.
    repo.settings(".git/config", &repo.filter("elsewhere", "0"));
    repo.write("tracked.txt", "two\n");
    repo.ran();
    repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.ran(), nothing(), "the snapshot");
    repo.write("tracked.txt", "the job's edit\n");
    repo.user(&["diff"]).await;
    repo.user(&["commit", "--quiet", "--no-gpg-sign", "-am", "the job's commit"]).await;
    ran_by_user(&repo.ran(), &["core.fsmonitor", "diff.planted.command", EVENTS[1], EVENTS[2]]);
    repo.git.restore(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.ran(), nothing(), "the restore");
    assert_eq!(repo.read("tracked.txt").as_deref(), Some("two\n"));
}

#[tokio::test]
async fn settings_that_count_only_in_the_new_worktree_start_nothing_there() {
    // The last one counts since git 2.56.
    for condition in ["onbranch:eileen/**", "gitdir:**/worktrees/**", "worktree:**/worktrees/**"] {
        let repo = Repo::new().await;
        repo.write(".gitattributes", "tracked.txt filter=late\n");
        repo.user(&["add", "-A"]).await;
        repo.user(&["commit", "--quiet", "-m", "a filtered file"]).await;
        let late = repo.hook("[hook \"late\"]", "hook") + &repo.filter("late", "late");
        let file = repo.scratch.file("late.txt", &late);
        let include = format!("[includeIf \"{condition}\"]\n\tpath = {}\n", slashes(&file));
        repo.settings(".git/config", &include);
        repo.write("tracked.txt", "one\n");
        repo.user(&["status"]).await;
        assert_eq!(repo.ran(), nothing(), "{condition}: nothing counts in the checkout");

        let (spec, path) = repo.worktree("late");
        repo.git.add_worktree(&spec).await.unwrap();
        assert_eq!(repo.ran(), nothing(), "{condition}: making the worktree");
        fs::write(path.join("tracked.txt"), "one\n").unwrap();
        repo.git.remove_worktree(&spec).await.unwrap();
        assert_eq!(repo.ran(), nothing(), "{condition}: removing it");

        let own = repo.scratch.path().join("worktrees").join("own");
        let add = ["worktree", "add", "--quiet", "-b", "eileen/own", own.to_str().unwrap()];
        repo.user(&add).await;
        let ask = ["-C", own.to_str().unwrap(), "config", "--default", "", "filter.late.smudge"];
        let counts = !repo.user(&ask).await.is_empty();
        assert!(counts || condition.starts_with("worktree:"), "{condition}: the control");
        assert_eq!(repo.ran().contains("smudge-late"), counts, "{condition}: the control");
    }
}

#[tokio::test]
async fn a_checkout_with_a_file_under_a_filter_is_refused_and_a_worktree_has_it_as_stored() {
    let repo = Repo::new().await;
    repo.write(".gitattributes", "*.big filter=large.files\n*.txt -filter\n*.set filter\n");
    repo.write("a.big", "stored\n");
    repo.write("b.set", "a filter that is set and has no name\n");
    repo.user(&["add", "-A"]).await;
    repo.user(&["commit", "--quiet", "-m", "a large file"]).await;
    repo.settings(".git/config", &repo.filter("other", "other"));
    repo.git.snapshot(&repo.path(), NAME).await.expect("nobody set that filter up here");

    let note = repo.note("smudge");
    let smudge = format!("[filter \"large.files\"]\n\tsmudge = \"{note}; cat; echo whole\"\n");
    repo.settings(".git/config", &smudge);
    fs::remove_file(repo.path().join("a.big")).unwrap();
    repo.user(&["checkout", "--quiet", "--", "a.big"]).await;
    assert_eq!(repo.ran(), BTreeSet::from(["smudge".to_owned()]), "the control");
    let whole = repo.read("a.big");
    assert_eq!(whole.as_deref(), Some("stored\nwhole\n"));

    assert_eq!(repo.git.snapshot(&repo.path(), OTHER).await, Err(GitError::Filtered));
    assert_eq!(repo.git.restore(&repo.path(), NAME).await, Err(GitError::Filtered));
    assert_eq!(repo.read("a.big"), whole, "a reset would have written what is stored");
    // A reset goes by the attributes in the index, whatever the folder says by now.
    repo.write(".gitattributes", "");
    assert_eq!(repo.git.snapshot(&repo.path(), OTHER).await, Err(GitError::Filtered));
    repo.user(&["checkout", "--quiet", "--", ".gitattributes"]).await;
    repo.ran();
    assert_eq!(repo.snapshots().await, NAME);
    let (spec, path) = repo.worktree("stored");
    repo.git.add_worktree(&spec).await.unwrap();
    assert_eq!(fs::read_to_string(path.join("a.big")).unwrap(), "stored\n");
    assert_eq!(repo.ran(), nothing());
}

/// Puts a library with one more inside it into `repo` as submodules, each with a filter and a hook
/// of its own settings that note `outer` and `inner`.
async fn submodules(repo: &Repo) {
    let make = async |name: &str| {
        let path = repo.scratch.path().join(name);
        fs::create_dir_all(&path).unwrap();
        let at = path.to_str().unwrap().to_owned();
        repo.user(&["-C", &at, "init", "--quiet", "--initial-branch=main"]).await;
        fs::write(path.join("lib.txt"), "library\n").unwrap();
        fs::write(path.join(".gitattributes"), "lib.txt filter=own\n").unwrap();
        repo.user(&["-C", &at, "add", "-A"]).await;
        repo.user(&["-C", &at, "commit", "--quiet", "-m", "library"]).await;
        at
    };
    let (outer, inner) = (make("outer").await, make("inner").await);
    let allow = ["-c", "protocol.file.allow=always", "submodule", "--quiet"];
    let add = [&["-C", &outer][..], &allow, &["add", &inner, "deep/inner"]].concat();
    repo.user(&add).await;
    repo.user(&["-C", &outer, "commit", "--quiet", "-m", "one inside"]).await;
    repo.user(&[&allow[..], &["add", &outer, "outer"]].concat()).await;
    repo.user(&[&allow[..], &["update", "--init", "--recursive"]].concat()).await;
    repo.user(&["commit", "--quiet", "-m", "a library"]).await;
    for (who, file) in [
        ("outer", ".git/modules/outer/config"),
        ("inner", ".git/modules/outer/modules/deep/inner/config"),
    ] {
        repo.settings(file, &repo.filter("own", who));
        repo.settings(file, &repo.hook("[hook \"own\"]", &format!("hook-{who}")));
    }
}

/// Writes the library's files in both submodules again, so a look reads them through the filters.
fn touch_submodules(repo: &Repo) {
    repo.write("outer/lib.txt", "library\n");
    repo.write("outer/deep/inner/lib.txt", "library\n");
}

#[tokio::test]
async fn programs_that_the_settings_of_submodules_name_never_start() {
    let repo = Repo::new().await;
    submodules(&repo).await;
    repo.write("tracked.txt", "two\n");
    touch_submodules(&repo);
    repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.ran(), nothing(), "the snapshot");
    repo.write("tracked.txt", "the job's edit\n");
    touch_submodules(&repo);
    repo.git.restore(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.ran(), nothing(), "the restore");
    assert_eq!(repo.read("tracked.txt").as_deref(), Some("two\n"));

    touch_submodules(&repo);
    repo.user(&["status"]).await;
    let by_user = repo.ran();
    assert!(by_user.contains("clean-outer") && by_user.contains("clean-inner"), "{by_user:?}");
}

/// The question which files a filter changes starts nothing either, whatever a submodule is called.
#[tokio::test]
async fn a_submodule_with_the_name_of_the_attributes_is_not_entered() {
    let repo = Repo::new().await;
    let inner = repo.scratch.path().join("inner");
    fs::create_dir_all(&inner).unwrap();
    let at = inner.to_str().unwrap();
    repo.user(&["-C", at, "init", "--quiet", "--initial-branch=main"]).await;
    fs::write(inner.join("lib.txt"), "library\n").unwrap();
    fs::write(inner.join(".gitattributes"), "lib.txt filter=own\n").unwrap();
    repo.user(&["-C", at, "add", "-A"]).await;
    repo.user(&["-C", at, "commit", "--quiet", "-m", "library"]).await;
    let allow = ["-c", "protocol.file.allow=always", "submodule", "--quiet"];
    repo.user(&[&allow[..], &["add", "--name", "odd", at, "deep/.gitattributes"]].concat()).await;
    repo.user(&["commit", "--quiet", "-m", "a library"]).await;
    repo.settings(".git/modules/odd/config", &repo.filter("own", "inner"));
    // Without a filter in its own settings nobody asks.
    repo.settings(".git/config", &repo.filter("elsewhere", "0"));

    repo.write("deep/.gitattributes/lib.txt", "library\n");
    repo.git.snapshot(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.ran(), nothing());
    // The snapshot looked into the submodule with the filter off, and git remembers a file that it
    // found unchanged. Written again, it is read once more.
    repo.write("deep/.gitattributes/lib.txt", "library\n");
    repo.user(&["diff-files", "--name-only", "--", ":(glob)**/.gitattributes"]).await;
    assert!(repo.ran().contains("clean-inner"), "the control");
}

/// Git looks for the ones inside a submodule where the settings of that one say its files are.
#[tokio::test]
async fn a_submodule_whose_files_are_elsewhere_is_refused() {
    let repo = Repo::new().await;
    submodules(&repo).await;
    let elsewhere = repo.scratch.path().join("elsewhere");
    let inner = elsewhere.join("deep").join("inner");
    let source = repo.scratch.path().join("inner");
    let (from, to) = (source.to_str().unwrap(), inner.to_str().unwrap());
    repo.user(&["clone", "--quiet", from, to]).await;
    let filter = repo.filter("own", "elsewhere");
    fs::write(inner.join(".git").join("more"), filter).unwrap();
    repo.user(&["-C", to, "config", "include.path", "more"]).await;
    let place = slashes(&elsewhere);
    repo.user(&["config", "--file", ".git/modules/outer/config", "core.worktree", &place]).await;

    fs::write(inner.join("lib.txt"), "library\n").unwrap();
    assert_eq!(repo.git.snapshot(&repo.path(), NAME).await, Err(GitError::NotTopLevel));
    assert_eq!(repo.ran(), nothing());
    repo.user(&["status"]).await;
    assert!(repo.ran().contains("clean-elsewhere"), "the control");
}

#[tokio::test]
async fn submodules_past_the_most_are_refused_and_not_left_unasked() {
    let repo = Repo::new().await;
    submodules(&repo).await;
    let mut git = repo.git.quiet(&repo.path()).await.unwrap();
    // The one inside it counts too.
    let links = [b"outer".to_vec()];
    let refused = git.enter_submodules(&repo.path(), &links, 1).await;
    assert_eq!(refused, Err(GitError::TooManySubmodules));
    git.enter_submodules(&repo.path(), &links, 2).await.unwrap();
}

/// Git enters a submodule without asking whose it is, but gives its settings only to the owner.
#[cfg(unix)]
#[tokio::test]
async fn programs_of_a_submodule_that_somebody_else_owns_never_start() {
    let repo = Repo::new().await;
    submodules(&repo).await;
    let trusted = format!("[safe]\n\tdirectory = {}\n", repo.path().display());
    repo.scratch.file("home/.gitconfig", &trusted);
    let others = repo.runner("GIT_TEST_ASSUME_DIFFERENT_OWNER=1 exec \"$git\" \"$@\"");
    repo.write("tracked.txt", "two\n");
    touch_submodules(&repo);
    others.snapshot(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.ran(), nothing());
}

#[tokio::test]
async fn a_repository_that_lacks_contents_does_not_fetch_them() {
    let repo = Repo::new().await;
    repo.user(&["config", "uploadpack.allowFilter", "true"]).await;
    let source = slashes(&repo.path());
    let url = format!("file://{}{source}", if source.starts_with('/') { "" } else { "/" });
    let fetch = format!("{}; git upload-pack", repo.note("fetch"));
    // Before 2.45 a git that is to allow no protocol allows the one of that name, and runs whatever
    // the settings call `remote-none`.
    let helper = format!("!{}; :", repo.note("fetch"));
    let by_program = [("remote.origin.uploadpack", fetch.as_str())];
    let by_name = [("remote.origin.url", "none::x"), ("alias.remote-none", helper.as_str())];
    for (name, settings) in [("program", &by_program[..]), ("name", &by_name)] {
        let partial = repo.scratch.path().join(name);
        let at = partial.to_str().unwrap();
        repo.user(&["clone", "--quiet", "--filter=blob:none", "--no-checkout", &url, at]).await;
        for (key, value) in settings {
            repo.user(&["-C", at, "config", key, value]).await;
        }

        let (mut spec, path) = repo.worktree(&format!("by-{name}"));
        spec.repo = Personal::new(at.to_owned());
        let added = repo.git.add_worktree(&spec).await;
        assert_eq!(repo.ran(), nothing(), "{name}: git would fetch through what the settings name");
        let failed = matches!(added, Err(GitError::Failed { step: "reset", .. }));
        assert!(failed, "{name}: {added:?}");
        assert!(!path.exists(), "{name}: the half made worktree is taken back");
        let list = repo.user(&["-C", at, "worktree", "list", "--porcelain"]).await;
        assert_eq!(list.matches("worktree ").count(), 1, "{name}: {list}");

        // What is fetched by a name comes to nothing, so the user's git fails there.
        let own = slashes(&path.with_file_name(format!("own-{name}")));
        let add = format!("alias.try=!git worktree add --quiet --detach '{own}' main || :");
        repo.user(&["-C", at, "-c", &add, "try"]).await;
        assert_eq!(repo.ran(), BTreeSet::from(["fetch".to_owned()]), "{name}: the control");
    }
}

#[tokio::test]
async fn a_worktree_that_would_be_written_over_the_users_checkout_is_taken_back() {
    let repo = Repo::new().await;
    repo.user(&["config", "core.worktree", &slashes(&repo.path())]).await;
    repo.user(&["config", "extensions.worktreeConfig", "true"]).await;
    repo.write("tracked.txt", "work no commit holds\n");
    let (spec, path) = repo.worktree("elsewhere");
    assert_eq!(repo.git.add_worktree(&spec).await, Err(GitError::NotTopLevel));
    assert_eq!(repo.read("tracked.txt").as_deref(), Some("work no commit holds\n"));
    assert!(!path.exists());
    assert_eq!(repo.working_trees().await, 1);
}

#[tokio::test]
async fn a_worktree_whose_folder_is_gone_is_forgotten() {
    let repo = Repo::new().await;
    let (spec, path) = repo.worktree("gone");
    repo.git.add_worktree(&spec).await.unwrap();
    fs::remove_dir_all(&path).unwrap();
    assert_eq!(repo.working_trees().await, 2);
    repo.git.remove_worktree(&spec).await.unwrap();
    assert_eq!(repo.working_trees().await, 1);
}

#[tokio::test]
async fn settings_too_long_to_read_are_refused() {
    let repo = Repo::new().await;
    let long = format!("[hook \"long\"]\n\tcommand = {}\n", "x".repeat(5 * 1024 * 1024));
    repo.settings(".git/config", &long);
    let refused = repo.git.snapshot(&repo.path(), NAME).await;
    assert_eq!(refused, Err(GitError::Unexpected { step: "config" }));
}

/// What a cut list lacks can be the one name that matters.
#[cfg(unix)]
#[tokio::test]
async fn lists_too_long_to_read_are_refused() {
    let repo = Repo::new().await;
    submodules(&repo).await;
    repo.write(".gitattributes", "tracked.txt filter=unknown\n");
    repo.settings(".git/config", &repo.filter("other", "other"));
    repo.git.snapshot(&repo.path(), NAME).await.expect("nothing here is refused");
    let name = "long".repeat(50);
    for (call, line, refused) in [
        ("*attr:*", name.clone(), GitError::Filtered),
        ("*check-attr*", name.clone(), GitError::Filtered),
        (
            "*'--git-dir=.git ls-files'*",
            format!("H 160000 0 0\t{name}"),
            GitError::TooManySubmodules,
        ),
    ] {
        let long = format!("yes '{line}' | head -n 25000 | tr '\\n' '\\000'");
        let git = repo.runner(&format!(
            "case \"$*\" in {call}) cat > /dev/null; {long} ;; *) exec \"$git\" \"$@\" ;; esac"
        ));
        assert_eq!(git.snapshot(&repo.path(), OTHER).await, Err(refused), "{call}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_repository_of_another_owner_is_told_from_a_folder_without_one() {
    let repo = Repo::new().await;
    let others = repo.runner("GIT_TEST_ASSUME_DIFFERENT_OWNER=1 exec \"$git\" \"$@\"");
    let (spec, path) = repo.worktree("others");
    assert_eq!(others.snapshot(&repo.path(), NAME).await, Err(GitError::ForeignOwner));
    assert_eq!(others.add_worktree(&spec).await, Err(GitError::ForeignOwner));
    assert!(!path.exists());
    let none = repo.scratch.path().join("home");
    let failed = Err(GitError::Failed { step: "rev-parse", code: Some(128) });
    assert_eq!(others.snapshot(&none, NAME).await, failed);
    assert_eq!(repo.git.snapshot(&none, NAME).await, failed);
}

/// Git takes settings from `GIT_CONFIG_COUNT` since 2.31, and `git config` tells their scope since
/// 2.26. One that does neither would run what it was told to leave.
#[cfg(unix)]
#[tokio::test]
async fn a_git_that_takes_no_settings_from_its_environment_is_refused() {
    let repo = Repo::new().await;
    // What a repository says of itself does not stand in for the answer.
    repo.settings(".git/config", "[eileen]\n\tsettings = read\n");
    for script in [
        "unset GIT_CONFIG_COUNT\nexec \"$git\" \"$@\"",
        "case \"$*\" in *\" config \"*) exit 129 ;; esac\nexec \"$git\" \"$@\"",
    ] {
        let old = repo.runner(script);
        assert_eq!(old.snapshot(&repo.path(), NAME).await, Err(GitError::TooOld), "{script}");
        assert_eq!(repo.snapshots().await, "", "{script}");
    }
    let old = repo.runner("unset GIT_CONFIG_COUNT\nexec \"$git\" \"$@\"");
    repo.user(&["config", "--remove-section", "eileen"]).await;
    assert_eq!(old.snapshot(&repo.path(), NAME).await, Err(GitError::TooOld), "exit code 1");
}

/// No call here makes a log yet. One that does goes through the same door.
#[cfg(unix)]
#[tokio::test]
async fn a_log_does_not_start_the_program_that_checks_signatures() {
    let repo = Repo::new().await;
    let tree = repo.user(&["rev-parse", "main^{tree}"]).await;
    let who = "Some User <user@example.invalid> 0 +0000";
    let signature = "gpgsig -----BEGIN PGP SIGNATURE-----\n \n none\n -----END PGP SIGNATURE-----";
    let signed = format!("tree {tree}\nauthor {who}\ncommitter {who}\n{signature}\n\nsigned\n");
    let signed = repo.scratch.file("signed.txt", &signed);
    let commit = repo.user(&["hash-object", "-t", "commit", "-w", signed.to_str().unwrap()]).await;
    let checker = repo.scratch.file("bin/gpg", &format!("#!/bin/sh\n{}\n", repo.note("gpg")));
    executable(&checker);
    repo.user(&["config", "gpg.program", checker.to_str().unwrap()]).await;
    repo.user(&["config", "log.showSignature", "true"]).await;

    let log = ["log", "--format=%s", &commit];
    let git = repo.git.quiet(&repo.path()).await.unwrap();
    let answer = git.run(&repo.path(), "log", &log, None, GIT_DEADLINE).await.unwrap();
    assert_eq!(answer.stdout.bytes, b"signed\n");
    assert_eq!(repo.ran(), nothing());
    repo.user(&log).await;
    assert_eq!(repo.ran(), BTreeSet::from(["gpg".to_owned()]), "the control");
}

/// Microsoft's git starts the program that `core.virtualFilesystem` names whenever it reads the
/// index. The one here does so at each call.
#[cfg(unix)]
#[tokio::test]
async fn a_git_with_virtual_file_systems_starts_none_of_their_programs() {
    let repo = Repo::new().await;
    repo.user(&["config", "core.virtualFilesystem", &repo.note("planted")]).await;
    let theirs = repo.runner(&format!(
        "{}\nsh -c \"$(\"$git\" \"$1\" \"$2\" config core.virtualFilesystem)\"\nexec \"$git\" \"$@\"",
        repo.note("this git")
    ));
    theirs.snapshot(&repo.path(), NAME).await.unwrap();
    assert_eq!(repo.ran(), BTreeSet::from(["this git".to_owned()]));
}

#[test]
fn what_git_says_of_the_names_is_read_whole_or_refused() {
    let probe = "command\0eileen.settings\nread\0";
    let read = |text: &str| read_named(format!("{probe}{text}").as_bytes());
    // A key without a value has no line end.
    let names = "system\0filter.x.y.clean\ncat\0worktree\0hook.command\0local\0hook.a=b.event\n\0";
    let sections = BTreeSet::from(["filter.x.y.", "hook.", "hook.a=b."].map(str::to_owned));
    assert_eq!(read(names), Ok(Named { sections, ignored: None }));

    let users = "global\0core.excludesfile\n~/mine\0";
    let repositorys = "local\0core.excludesfile\n/theirs\0";
    // What an earlier call set comes back as well.
    let ours = "command\0core.excludesfile\n/ours\0";
    for (text, ignored) in [
        ([users, ours, ""], None),
        ([users, repositorys, ours], Some("~/mine")),
        ([repositorys, ours, ""], Some("")),
    ] {
        assert_eq!(read(&text.concat()).unwrap().ignored.as_deref(), ignored, "{text:?}");
    }

    let unread = Err(GitError::Unexpected { step: "config" });
    for text in ["local\0", "local\0hook.x.command\nrun", "local\0hook\0", "local\0\0"] {
        assert_eq!(read(text), unread, "{text:?}");
    }
    assert_eq!(read_named(b""), unread);
    assert_eq!(read_named(b"local\0hook.\xff.command\nrun\0"), unread);
    for text in ["local\0eileen.settings\nread\0", "command\0eileen.settings\nwrite\0"] {
        assert_eq!(read_named(text.as_bytes()), Err(GitError::TooOld), "{text:?}");
    }
}
