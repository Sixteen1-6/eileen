//! Which repository git finds in a folder, whose it is and whether it has hooks, over an in-memory
//! disk in both forms of a path; and everything about which nobody can be sure, which gives no
//! fact. Repositories in real folders are in `paths::shell::tests::folders`.

use std::collections::BTreeMap;
use std::time::Duration;

use eileen_platform::{Deadline, PathForm};

use super::{Look, MAX_CONFIG, MAX_HOOKS, MAX_POINTER, NAMES_ONE, used_in};
use crate::paths::PathScope;
use crate::paths::place::{Ask, MAX_DEPTH, Place};
use crate::paths::tests::disk::{Disk, shown, spelled};

const DEADLINE: Deadline = Deadline::after(Duration::from_secs(1));

const FORMS: [PathForm; 2] = [PathForm::Windows, PathForm::Linux];

/// What is said of the job's own repository, and of a folder about which there is no fact.
const JOB: &str = "~/job/.git job";
const NONE: &str = "none";

/// A computer of one form with a job in `~/job`, whose own repository is `~/job/.git`.
struct Computer {
    disk: Disk,
    env: BTreeMap<String, String>,
    scope: PathScope,
}

impl Computer {
    fn new(form: PathForm) -> Self {
        let mut disk = Disk::new(form);
        disk.verbatim = form == PathForm::Windows;
        let scope = PathScope {
            job_folders: vec![spelled(form, "~/job")],
            job_temp: vec![spelled(form, "~/temp")],
            git_dirs: vec![spelled(form, "~/job/.git")],
            data_dirs: vec![spelled(form, "~/data")],
            ..PathScope::default()
        };
        let mut computer = Self { disk, env: BTreeMap::new(), scope };
        computer.repository("~/job/.git");
        computer
    }

    fn at(&self, path: &str) -> String {
        spelled(self.disk.form, path)
    }

    fn add(&mut self, path: &str) -> &mut Self {
        self.disk.add(&spelled(self.disk.form, path));
        self
    }

    fn write(&mut self, path: &str, text: impl AsRef<[u8]>) -> &mut Self {
        self.disk.write(&spelled(self.disk.form, path), text);
        self
    }

    fn link(&mut self, path: &str, target: &str) -> &mut Self {
        let form = self.disk.form;
        self.disk.link(&spelled(form, path), &spelled(form, target));
        self
    }

    fn lock(&mut self, path: &str) -> &mut Self {
        self.disk.locked.insert(spelled(self.disk.form, path));
        self
    }

    /// Makes `git_dir` a repository as `git init` leaves it.
    fn repository(&mut self, git_dir: &str) -> &mut Self {
        self.disk.git_dir(&spelled(self.disk.form, git_dir));
        self.write(&format!("{git_dir}/config"), "[core]\n\tbare = false\n")
            .write(&format!("{git_dir}/hooks/pre-commit.sample"), "exit 1\n")
    }

    /// Makes `folder` a worktree of the repository `~/main/.git`, as `git worktree add` does.
    fn worktree(&mut self, folder: &str) -> &mut Self {
        let git_dir = self.at("~/main/.git/worktrees/w").replace('\\', "/");
        self.repository("~/main/.git")
            .write(&format!("{folder}/.git"), format!("gitdir: {git_dir}\n"))
            .write("~/main/.git/worktrees/w/HEAD", "ref: refs/heads/w\n")
            .write("~/main/.git/worktrees/w/commondir", "../..\n")
    }

    /// The repository that git uses in `folder`, with `job` when it is the job's and `hooks` when
    /// it has some.
    fn found(&self, folder: &str) -> String {
        let form = self.disk.form;
        let prefix = if self.disk.verbatim { r"\\?\" } else { "" };
        let (folder, cwd) = (format!("{prefix}{}", self.at(folder)), self.at("~/job"));
        let at = Place { form, cwd: &cwd, env: &self.env, scope: &self.scope };
        let ask = Ask { at, probe: &self.disk, deadline: DEADLINE };
        let Some(fact) = used_in(&folder, Look { ask, files: &self.disk }) else {
            return NONE.to_owned();
        };
        let job = if fact.job_repo { " job" } else { "" };
        let hooks = if fact.has_hooks { " hooks" } else { "" };
        format!("{}{job}{hooks}", shown(form, fact.git_dir.get()))
    }
}

#[test]
fn a_repository_is_looked_for_from_the_folder_upward() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        computer.add("~/job/sub/deep").add("~/other").add("~/job/odd/.git/x");
        computer.repository("~/job/nested/.git").add("~/job/nested/sub").repository("~/job/bare");
        for (folder, expected) in [
            ("~/job", JOB),
            ("~/job/sub/deep", JOB),
            ("~/job/nested/sub", "~/job/nested/.git"),
            // Git uses the git directory that it stands in, and one that has no other name.
            ("~/job/.git", JOB),
            ("~/job/.git/refs", JOB),
            ("~/job/bare", "~/job/bare"),
            ("~/job/bare/refs", "~/job/bare"),
            // A folder of that name which is no git directory is passed by.
            ("~/job/odd", JOB),
            ("~/other", NONE),
            ("~", NONE),
        ] {
            assert_eq!(computer.found(folder), expected, "{folder} in {form:?}");
        }
    }
}

#[test]
fn a_git_file_leads_to_the_repository_of_a_worktree_or_a_submodule() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        computer.worktree("~/job/tree").repository("~/job/.git/modules/sub");
        let worktree = "~/main/.git/worktrees/w";
        assert_eq!(computer.found("~/job/tree"), worktree, "a full path in {form:?}");
        let common = computer.at("~/main/.git").replace('\\', "/");
        computer.write(&format!("{worktree}/commondir"), common);
        assert_eq!(computer.found("~/job/tree"), worktree, "a full commondir in {form:?}");
        for end in ["\n", "\r\n", "", "\n\n"] {
            computer.write("~/job/sub/.git", format!("gitdir: ../.git/modules/sub{end}"));
            assert_eq!(computer.found("~/job/sub"), "~/job/.git/modules/sub", "{end:?}");
        }
    }
}

#[test]
fn a_git_file_that_leads_nowhere_for_certain_gives_no_fact() {
    let mut texts: Vec<Vec<u8>> = [
        "",
        "x\n",
        "gitdir:\n",
        "gitdir: \n",
        "gitdir:../nested/.git\n",
        " gitdir: ../nested/.git\n",
        "GITDIR: ../nested/.git\n",
        "gitdir: ../gone\n",
        "gitdir: ../sub\n",
        "gitdir: ../nested/.git/HEAD\n",
        "gitdir: ../nested/.git \n",
        "gitdir: ../nested/.git\nx\n",
        "gitdir: ../nested/.git\0\n",
        // The kernel and a shell take these two for different folders.
        "gitdir: ../link/../nested/.git\n",
    ]
    .map(|text| text.as_bytes().to_vec())
    .into();
    texts.push(b"gitdir: ../nested\xff/.git\n".to_vec());
    texts.push(format!("gitdir: {}../nested/.git\n", "./".repeat(MAX_POINTER / 2)).into_bytes());
    for form in FORMS {
        let mut computer = Computer::new(form);
        computer.repository("~/job/nested/.git").add("~/other/x").link("~/job/link", "~/other");
        computer.write("~/job/sub/.git", "gitdir: ../nested/.git\n");
        assert_eq!(computer.found("~/job/sub"), "~/job/nested/.git", "with nothing wrong");
        for text in &texts {
            // Git stops there with an error, and does not go on to the job's own.
            computer.write("~/job/sub/.git", text);
            let shown = String::from_utf8_lossy(text);
            assert_eq!(computer.found("~/job/sub"), NONE, "{shown:.60} in {form:?}");
        }
        computer.write("~/job/sub/.git", "gitdir: ../nested/.git\n").lock("~/job/sub/.git");
        assert_eq!(computer.found("~/job/sub"), NONE, "one that may not be read, in {form:?}");
    }
}

#[test]
fn a_git_file_never_opens_a_share_or_a_device() {
    let windows = [
        "//server/share/x",
        r"\\server\share\x",
        r"\\?\UNC\server\share\x",
        r"\\.\pipe\x",
        r"\\?\GLOBALROOT\Device\x",
        "/c/Users/u/job/nested/.git",
        r"\Users\u\job\nested\.git",
        "C:x",
    ];
    for (form, paths) in
        [(PathForm::Windows, &windows[..]), (PathForm::Linux, &["/dev/fd/3", "/sys/x"])]
    {
        for path in paths {
            let mut computer = Computer::new(form);
            computer
                .repository("~/job/nested/.git")
                .write("~/job/sub/.git", format!("gitdir: {path}"));
            assert_eq!(computer.found("~/job/sub"), NONE, "{path}");
            computer.write("~/job/sub/.git", "gitdir: ../nested/.git");
            computer.write("~/job/nested/.git/commondir", path);
            assert_eq!(computer.found("~/job/sub"), NONE, "{path} as the common directory");
            let opened = computer.disk.opened();
            let stray = opened.iter().find(|path| !shown(form, path).starts_with("~/job"));
            assert_eq!(stray, None, "{path}");
        }
    }
}

#[test]
fn a_head_and_a_commondir_are_read_only_as_git_writes_them() {
    let (short, long) = ("0123456789".repeat(4), "0123456789abcdef".repeat(4));
    let one_less = short.clone().split_off(1);
    let heads = [
        ("ref: refs/heads/x/y\n", true),
        ("ref: refs/heads/x", true),
        (&short, true),
        (&long, true),
        (&format!("{long}\n"), true),
        ("", false),
        ("x\n", false),
        ("ref: x\n", false),
        ("ref:refs/heads/x\n", false),
        (&one_less, false),
        (&format!("{short}0"), false),
        (&"0".repeat(MAX_POINTER + 1), false),
    ];
    for form in FORMS {
        for (head, is_one) in &heads {
            let mut computer = Computer::new(form);
            computer.write("~/job/.git/HEAD", head);
            let expected = if *is_one { JOB } else { NONE };
            assert_eq!(computer.found("~/job"), expected, "{head:.60} in {form:?}");
        }
        for (common, is_one) in
            [("../..\n", true), ("", false), ("../../gone", false), ("..", false)]
        {
            let mut computer = Computer::new(form);
            computer.worktree("~/job/tree").write("~/main/.git/worktrees/w/commondir", common);
            let expected = if is_one { "~/main/.git/worktrees/w" } else { NONE };
            assert_eq!(computer.found("~/job/tree"), expected, "{common:?} in {form:?}");
        }
        for file in ["HEAD", "commondir"] {
            let mut computer = Computer::new(form);
            computer.worktree("~/job/tree").lock(&format!("~/main/.git/worktrees/w/{file}"));
            assert_eq!(computer.found("~/job/tree"), NONE, "{file} locked in {form:?}");
        }
    }
}

#[test]
fn a_git_that_is_a_link_is_followed_and_a_head_that_is_one_gives_no_fact() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        computer.repository("~/other/.git").repository("~/job/nested/.git");
        computer.link("~/job/folder/.git", "~/other/.git");
        assert_eq!(computer.found("~/job/folder"), "~/other/.git", "{form:?}");
        // What the file says is looked up where the link lies.
        computer.write("~/other/pointer", "gitdir: ../nested/.git\n");
        computer.link("~/job/file/.git", "~/other/pointer");
        assert_eq!(computer.found("~/job/file"), "~/job/nested/.git", "{form:?}");
        computer.link("~/job/nothing/.git", "~/gone");
        assert_eq!(computer.found("~/job/nothing"), NONE, "{form:?}");
        computer.link("~/job/nested/.git/HEAD", "~/other/.git/HEAD");
        assert_eq!(computer.found("~/job/nested"), NONE, "{form:?}");
    }
}

#[test]
fn a_repository_that_git_cannot_look_into_gives_no_fact() {
    // Git passes by it, and may come to one above the job's folder.
    for form in FORMS {
        for folder in ["objects", "refs"] {
            let path = format!("~/job/nested/.git/{folder}");
            let mut computer = Computer::new(form);
            computer.repository("~/job/nested/.git").write(&path, "");
            assert_eq!(computer.found("~/job/nested"), NONE, "{folder} is a file in {form:?}");
            let mut computer = Computer::new(form);
            computer.repository("~/job/nested/.git").disk.shut.insert(spelled(form, &path));
            assert_eq!(computer.found("~/job/nested"), NONE, "{folder} is shut in {form:?}");
        }
    }
}

#[test]
fn hooks_and_what_may_name_them_are_seen() {
    let hooks_path = "[core]\n\thooksPath = x\n";
    let rows = [
        ("hooks/post-commit.sample", "x", false),
        ("hooks/post-commit", "x", true),
        ("hooks/post-commit.sample.sh", "x", true),
        ("hooks/POST-COMMIT.SAMPLE", "x", true),
        ("config", "", false),
        ("config", "[core]\n\teditor = vi\n[remote \"origin\"]\n\turl = x\n", false),
        ("config", hooks_path, true),
        ("config", "[CORE]HOOKSPATH=x", true),
        ("config", "[include]\n\tpath = x\n", true),
        ("config", "[includeIf \"onbranch:x\"]\n\tpath = x\n", true),
        ("config", "[hook \"x\"]\n\tevent = pre-commit\n\tcommand = y\n", true),
        // The words are looked for, and nobody works out where they stand.
        ("config", "# hooksPath\n", true),
        ("config.worktree", "[core]\n\tsparseCheckout = true\n", false),
        ("config.worktree", hooks_path, true),
    ];
    for form in FORMS {
        for (file, text, some) in rows {
            let mut computer = Computer::new(form);
            computer.write(&format!("~/job/.git/{file}"), text);
            let expected = if some { "~/job/.git job hooks" } else { JOB };
            assert_eq!(computer.found("~/job"), expected, "{file} with {text:?} in {form:?}");
        }
        // Those of a worktree lie with its repository, and in a file of its own.
        for file in ["hooks/post-commit", "config", "worktrees/w/config.worktree"] {
            let mut computer = Computer::new(form);
            computer.worktree("~/job/tree").write(&format!("~/main/.git/{file}"), hooks_path);
            assert_eq!(computer.found("~/job/tree"), "~/main/.git/worktrees/w hooks", "{file}");
        }
    }
}

#[test]
fn hooks_that_nobody_can_rule_out_count_as_there() {
    let some = "~/job/.git job hooks";
    for form in FORMS {
        for path in ["~/job/.git/hooks", "~/job/.git/config"] {
            let mut computer = Computer::new(form);
            computer.lock(path);
            assert_eq!(computer.found("~/job"), some, "{path} locked in {form:?}");
            let mut computer = Computer::new(form);
            computer.repository("~/other/.git").link(path, &path.replace("job", "other"));
            assert_eq!(computer.found("~/job"), some, "{path} a link in {form:?}");
        }
        for (length, expected) in [(MAX_CONFIG, JOB), (MAX_CONFIG + 1, some)] {
            let mut computer = Computer::new(form);
            computer.write("~/job/.git/config", " ".repeat(length));
            assert_eq!(computer.found("~/job"), expected, "{length} bytes in {form:?}");
        }
        // With the one that is there already.
        for (more, expected) in [(MAX_HOOKS - 2, JOB), (MAX_HOOKS - 1, some)] {
            let mut computer = Computer::new(form);
            for n in 0..more {
                computer.write(&format!("~/job/.git/hooks/{n}.sample"), "x");
            }
            assert_eq!(computer.found("~/job"), expected, "{more} more samples in {form:?}");
        }
    }
}

#[test]
fn a_repository_of_the_job_s_folders_that_reads_other_folders_gives_no_fact() {
    let change = |computer: &mut Computer, git_dir: &str, how: &str| {
        let common = if how == "commondir" { "~/main/.git" } else { "~/main/.git/objects" };
        let there = computer.at(common).replace('\\', "/");
        computer.repository("~/main/.git").repository(git_dir);
        match how {
            "alternates" => computer.write(&format!("{git_dir}/objects/info/alternates"), there),
            "commondir" => computer.write(&format!("{git_dir}/commondir"), there),
            _ => computer.link(&format!("{git_dir}/{how}"), &format!("~/main/.git/{how}")),
        };
    };
    for form in FORMS {
        for how in ["alternates", "commondir", "objects", "refs"] {
            for folder in ["~/job/nested", "~/temp/nested"] {
                let mut computer = Computer::new(form);
                computer.repository(&format!("{folder}/.git"));
                assert_eq!(computer.found(folder), format!("{folder}/.git"), "with nothing wrong");
                change(&mut computer, &format!("{folder}/.git"), how);
                assert_eq!(computer.found(folder), NONE, "{how} in {folder} in {form:?}");
            }
            // One that is not in the job's folders is asked about anyway.
            let mut computer = Computer::new(form);
            change(&mut computer, "~/other/.git", how);
            assert_eq!(computer.found("~/other"), "~/other/.git", "{how} in {form:?}");
        }
        // The user's own repository may borrow objects.
        let mut computer = Computer::new(form);
        change(&mut computer, "~/job/.git", "alternates");
        assert_eq!(computer.found("~/job"), JOB, "{form:?}");
    }
}

#[test]
fn a_repository_is_the_job_s_only_with_both_of_its_folders() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        computer.worktree("~/job/tree");
        let worktree = "~/main/.git/worktrees/w";
        for (git_dirs, job) in [
            (&[worktree, "~/main/.git"][..], true),
            (&[worktree], false),
            (&["~/main/.git"], false),
            (&["~/main", "~/main/.git/worktrees/w/x"], false),
            (&[], false),
        ] {
            computer.scope.git_dirs = git_dirs.iter().map(|path| computer.at(path)).collect();
            let expected = if job { format!("{worktree} job") } else { worktree.to_owned() };
            assert_eq!(computer.found("~/job/tree"), expected, "{git_dirs:?} in {form:?}");
        }
        // With a folder in it that nobody can read, a scope says nothing for certain.
        let mut computer = Computer::new(form);
        computer.scope.credentials = vec!["x".to_owned()];
        assert_eq!(computer.found("~/job"), "~/job/.git", "{form:?}");
        // Windows' names have no case.
        let mut computer = Computer::new(form);
        computer.scope.git_dirs = vec![computer.at("~/job/.git").replace("job", "JOB")];
        let expected = if form == PathForm::Windows { JOB } else { "~/job/.git" };
        assert_eq!(computer.found("~/job"), expected, "{form:?}");
    }
}

#[test]
fn a_worker_s_environment_that_names_a_repository_gives_no_fact() {
    for form in FORMS {
        for name in NAMES_ONE {
            let mut computer = Computer::new(form);
            computer.env.insert(name.to_owned(), "x".to_owned());
            assert_eq!(computer.found("~/job"), NONE, "{name} in {form:?}");
        }
        let mut computer = Computer::new(form);
        computer.env.insert("GIT_EDITOR".to_owned(), "x".to_owned());
        assert_eq!(computer.found("~/job"), JOB, "{form:?}");
    }
}

#[test]
fn a_folder_too_deep_to_walk_up_from_has_no_fact() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        // The job's folder is the last that the walk comes to, or one past it.
        for (depth, expected) in [(MAX_DEPTH - 1, JOB), (MAX_DEPTH, NONE)] {
            let folder = format!("~/job{}", "/d".repeat(depth));
            computer.add(&folder);
            assert_eq!(computer.found(&folder), expected, "{depth} in {form:?}");
        }
    }
}
