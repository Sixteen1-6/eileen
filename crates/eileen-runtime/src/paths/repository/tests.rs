//! Which repository git finds in a folder and whose it is, over an in-memory disk in both forms of
//! a path; and everything about which nobody can be sure, which gives no fact. What git starts in
//! it by itself is in [`starts`], and repositories in real folders in
//! `paths::shell::tests::folders`.

use std::collections::BTreeMap;
#[cfg(unix)]
use std::fs;
use std::io::ErrorKind;
use std::time::Duration;

use eileen_platform::{Deadline, PathForm};
use eileen_supervisor::ipc::NotRead;

#[cfg(unix)]
use super::{GitFiles as _, OsFiles};
use super::{Look, MAX_POINTER, used_in};
use crate::paths::PathScope;
use crate::paths::place::{Ask, MAX_DEPTH, Place};
use crate::paths::tests::disk::{Disk, shown, spelled};

mod conflicts;
#[cfg(unix)]
mod real_git;
mod starts;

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

    /// The repository that git uses in `folder`, with `job` when it is the job's, `hooks` when it
    /// has some and `programs` when its settings may name some.
    fn found(&self, folder: &str) -> String {
        let form = self.disk.form;
        let prefix = if self.disk.verbatim { r"\\?\" } else { "" };
        let (folder, cwd) = (format!("{prefix}{}", self.at(folder)), self.at("~/job"));
        let at = Place { form, cwd: &cwd, env: &self.env, scope: &self.scope };
        let ask = Ask { at, probe: &self.disk, deadline: DEADLINE };
        let Some(fact) = used_in(&folder, Look { ask, files: &self.disk, written: &[] }) else {
            return NONE.to_owned();
        };
        let job = if fact.job_repo { " job" } else { "" };
        let hooks = if fact.has_hooks { " hooks" } else { "" };
        let programs = if fact.names_programs { " programs" } else { "" };
        format!("{}{job}{hooks}{programs}", shown(form, fact.git_dir.get()))
    }
}

#[test]
fn a_repository_is_looked_for_from_the_folder_upward() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        computer.add("~/job/sub/deep").add("~/other").add("~/job/odd/.git/x");
        computer.repository("~/job/nested/.git").add("~/job/nested/sub");
        for (folder, expected) in [
            ("~/job", JOB),
            ("~/job/sub/deep", JOB),
            ("~/job/nested/sub", "~/job/nested/.git"),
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
fn a_git_directory_that_no_dot_git_leads_to_gives_no_fact() {
    // Every worker's environment tells git to use none of them, though since version 2.44 it uses
    // the `.git` that it works inside. It goes no further up from any.
    for form in FORMS {
        let mut computer = Computer::new(form);
        computer.repository("~/job/bare").add("~/job/bare/sub").worktree("~/job/tree");
        let folders = ["~/job/bare", "~/job/bare/sub", "~/job/.git", "~/job/.git/refs"];
        for folder in folders.into_iter().chain(["~/main/.git/worktrees/w"]) {
            assert_eq!(computer.found(folder), NONE, "{folder} in {form:?}");
        }
        // A `.git` beside it leads to it.
        computer.write("~/job/hub/.git", "gitdir: ../bare\n");
        assert_eq!(computer.found("~/job/hub"), "~/job/bare", "{form:?}");
    }
}

#[test]
fn a_repository_that_belongs_to_somebody_else_gives_no_fact() {
    let git_dir = "~/main/.git/worktrees/w";
    for form in FORMS {
        let with = |path: &str, says| {
            let mut computer = Computer::new(form);
            computer.worktree("~/job/tree").add("~/job/tree/sub");
            computer.disk.owners.insert(spelled(form, path), says);
            computer
        };
        for path in ["~/job/tree", "~/job/tree/.git", git_dir] {
            // Nor one of which nobody can say whose it is.
            for says in [Ok(false), Err(NotRead::Os(ErrorKind::PermissionDenied))] {
                let computer = with(path, says);
                for folder in ["~/job/tree", "~/job/tree/sub"] {
                    assert_eq!(computer.found(folder), NONE, "{path}, {says:?} in {form:?}");
                }
                assert_eq!(computer.found("~/job"), JOB, "another repository in {form:?}");
            }
        }
        // Git asks about nothing else.
        for path in ["~", "~/job", "~/job/tree/sub", "~/main", "~/main/.git"] {
            let computer = with(path, Ok(false));
            assert_eq!(computer.found("~/job/tree/sub"), git_dir, "{path} in {form:?}");
        }
        // Of a `.git` that is a link it asks about the link, and here about both.
        for (target, git_dir) in [("~/main/.git", "~/main/.git"), ("~/job/tree/.git", git_dir)] {
            for path in ["~/job/linked/.git", target, git_dir] {
                let mut computer = with("~/other", Ok(false));
                computer.link("~/job/linked/.git", target);
                assert_eq!(computer.found("~/job/linked"), git_dir, "{form:?}");
                computer.disk.owners.insert(spelled(form, path), Ok(false));
                assert_eq!(computer.found("~/job/linked"), NONE, "{path} in {form:?}");
            }
        }
    }
}

/// The disk of the tests above is made up. This is the computer's, whose `/` is the system's and
/// whose `/dev` is a disk of its own.
#[cfg(unix)]
#[test]
fn whose_a_folder_is_and_on_which_disk_the_computer_says() {
    use std::os::unix::fs::MetadataExt as _;

    let own = std::env::temp_dir().join(format!("eileen-whose-{}", std::process::id()));
    let sub = own.join("sub");
    fs::create_dir_all(&sub).unwrap();
    let is_the_system = fs::metadata(&own).unwrap().uid() == fs::metadata("/").unwrap().uid();
    let [own, sub] = [&own, &sub].map(|path| path.to_str().unwrap());
    assert_eq!(OsFiles.is_ours(own), Ok(true));
    assert_eq!(OsFiles.is_ours("/"), Ok(is_the_system));
    assert_eq!(OsFiles.disk(own), OsFiles.disk(sub));
    assert_ne!(OsFiles.disk("/").unwrap(), OsFiles.disk("/dev").unwrap());
    fs::remove_dir_all(own).unwrap();
    assert_eq!(OsFiles.is_ours(own), Err(NotRead::Missing));
    assert_eq!(OsFiles.disk(own), Err(NotRead::Missing));
}

#[test]
fn nothing_is_looked_for_on_another_disk_or_above_a_folder_that_git_is_told() {
    for form in FORMS {
        // Where another disk begins, and what is found from `~/job` and from `~/job/sub/deep`.
        for (mount, expected) in [
            ("~/job/sub/deep", [JOB, NONE]),
            ("~/job/sub", [JOB, NONE]),
            // The whole repository is on it, or no more than its git directory.
            ("~/job", [JOB, JOB]),
            ("~/job/.git", [JOB, JOB]),
            ("~/job/sub/deep/er", [JOB, JOB]),
        ] {
            let mut computer = Computer::new(form);
            computer.add("~/job/sub/deep/er").disk.mounts.insert(spelled(form, mount), Ok(1));
            let found = ["~/job", "~/job/sub/deep"].map(|folder| computer.found(folder));
            assert_eq!(found, expected, "{mount} in {form:?}");
        }
        // Nor where nobody can say which disk a folder is on. In the first folder it never matters.
        let mut unknown = Computer::new(form);
        let late = Err(NotRead::Os(ErrorKind::TimedOut));
        unknown.add("~/job/sub").disk.mounts.insert(spelled(form, "~/job"), late);
        let mut told = Computer::new(form);
        told.add("~/job/sub").env.insert("GIT_CEILING_DIRECTORIES".to_owned(), String::new());
        for computer in [unknown, told] {
            let found = ["~/job", "~/job/sub"].map(|folder| computer.found(folder));
            assert_eq!(found, [JOB, NONE], "{form:?}");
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
            assert_eq!(computer.found("~/job/sub"), "~/job/.git/modules/sub job", "{end:?}");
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
        ("ref: refs/heads/x\0\n", false),
        (&one_less, false),
        (&format!("{short}0"), false),
        (&format!("ref: refs/heads/{}", "x".repeat(MAX_POINTER)), false),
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
        for common in ["", "../gone"] {
            // Of a `.git` that is a folder, and nothing above it is taken in its place.
            let mut computer = Computer::new(form);
            computer.repository("~/job/nested/.git").write("~/job/nested/.git/commondir", common);
            assert_eq!(computer.found("~/job/nested"), NONE, "{common:?} in {form:?}");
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
fn a_repository_of_the_job_s_folders_that_reads_other_folders_gives_no_fact() {
    let change = |computer: &mut Computer, git_dir: &str, how: &str| {
        let common = if how == "commondir" { "~/main/.git" } else { "~/main/.git/objects" };
        let there = computer.at(common).replace('\\', "/");
        computer.repository("~/main/.git").repository(git_dir);
        match how {
            "alternates" => computer.write(&format!("{git_dir}/objects/info/alternates"), there),
            "commondir" => computer.write(&format!("{git_dir}/commondir"), there),
            "refStorage" | "objectStorage" => {
                let elsewhere = format!("[extensions]\n\t{how} = files://{there}\n");
                computer.write(&format!("{git_dir}/config"), elsewhere)
            }
            "config" | "config.worktree" => {
                let elsewhere = "[core]\n\tworktree = ../../../main\n";
                computer.write(&format!("{git_dir}/{how}"), elsewhere)
            }
            _ => computer.link(&format!("{git_dir}/{how}"), &format!("~/main/.git/{how}")),
        };
    };
    for form in FORMS {
        let settings = ["refStorage", "objectStorage", "config", "config.worktree"];
        for how in ["alternates", "commondir", "objects", "refs"].into_iter().chain(settings) {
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
        // How a repository keeps its own branches is all the same, and a submodule's settings say
        // where its files are.
        let config = "[extensions]\n\trefstorage = reftable\n\tobjectStorage = files\n\
                      [core]\n\tworktree = ../../../sub\n";
        let git_dir = "~/job/.git/modules/sub";
        let mut computer = Computer::new(form);
        computer.repository(git_dir).write(&format!("{git_dir}/config"), config);
        computer.write("~/job/sub/.git", "gitdir: ../.git/modules/sub");
        assert_eq!(computer.found("~/job/sub"), format!("{git_dir} job"), "{form:?}");
        // From another folder that leads to it, its files are elsewhere.
        computer.write("~/job/other/.git", "gitdir: ../.git/modules/sub");
        assert_eq!(computer.found("~/job/other"), NONE, "{form:?}");
        // Git reads none of these as it is written: `../../../..#/../sub` is the folder above the
        // job's to it.
        for (value, folder) in [
            ("../../../..#/../sub", "..#"),
            ("../../../..;/../sub", "..;"),
            ("../../../\"a\"/../sub", "\"a\""),
            ("../../../a\tb/../sub", "a\tb"),
            (r"../../../sub/\", "sub"),
        ] {
            let mut computer = Computer::new(form);
            computer.repository(git_dir).add(&format!("~/job/{folder}"));
            computer.write("~/job/sub/.git", "gitdir: ../.git/modules/sub");
            let value = format!("[core]\n\tworktree = {value}\n/../..\n");
            computer.write(&format!("{git_dir}/config"), value);
            assert_eq!(computer.found("~/job/sub"), NONE, "{folder} in {form:?}");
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
        let own = format!("{worktree} job");
        for (git_dirs, expected) in [
            (&[worktree, "~/main/.git"][..], own.as_str()),
            // One that the job did not start with is another worktree of its own repository.
            (&["~/main/.git"], &own),
            // The job does not know where the other half of it is.
            (&[worktree], NONE),
            (&["~/main/.git/worktrees", "~/main/.git/objects"], NONE),
            (&["~/main/.git/worktrees/w/x", "~/main/.git/worktrees/w2", "~/main/.gi"], worktree),
            (&[], worktree),
        ] {
            computer.scope.git_dirs = git_dirs.iter().map(|path| computer.at(path)).collect();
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

/// Makes `~/job/sub` a submodule whose repository is `git_dir`. Each names the other by its full
/// path, which git takes as well as the paths from where they are that it writes itself.
fn submodule(computer: &mut Computer, git_dir: &str) {
    let full = |computer: &Computer, path: &str| computer.at(path).replace('\\', "/");
    let (there, here) = (full(computer, git_dir), full(computer, "~/job/sub"));
    computer
        .repository(git_dir)
        .write(&format!("{git_dir}/config"), format!("[core]\n\tworktree = {here}\n"))
        .write("~/job/sub/.git", format!("gitdir: {there}\n"));
}

#[test]
fn the_repository_of_a_submodule_is_the_job_s_and_has_what_it_names_itself() {
    let program = "[diff]\n\texternal = x\n";
    for form in FORMS {
        let sub = "~/job/.git/modules/sub";
        let deep = "~/job/.git/modules/libs/sub/modules/deep";
        for git_dir in [sub, deep] {
            let mut computer = Computer::new(form);
            submodule(&mut computer, git_dir);
            computer.add("~/job/sub/a");
            for folder in ["~/job/sub", "~/job/sub/a"] {
                assert_eq!(
                    computer.found(folder),
                    format!("{git_dir} job"),
                    "{folder} in {form:?}"
                );
            }
            // What the repository around it names, git does not run in the submodule.
            computer.write("~/job/.git/hooks/post-commit", "x").write("~/job/.git/config", program);
            assert_eq!(computer.found("~/job"), format!("{JOB} hooks programs"), "{form:?}");
            assert_eq!(computer.found("~/job/sub"), format!("{git_dir} job"), "{form:?}");
            computer.write(&format!("{git_dir}/hooks/post-commit"), "x");
            assert_eq!(computer.found("~/job/sub"), format!("{git_dir} job hooks"), "{form:?}");
            computer.write(&format!("{git_dir}/config.worktree"), program);
            let all = format!("{git_dir} job hooks programs");
            assert_eq!(computer.found("~/job/sub"), all, "{form:?}");
        }
        // One whose git directory is in its own folder is a repository like any other.
        let mut computer = Computer::new(form);
        computer.repository("~/job/sub/.git");
        assert_eq!(computer.found("~/job/sub"), "~/job/sub/.git", "{form:?}");
        // The job works in a worktree, whose git directories lie outside its folders.
        let git_dir = "~/main/.git/worktrees/w/modules/sub";
        let mut computer = Computer::new(form);
        computer.worktree("~/job");
        computer.scope.git_dirs =
            ["~/main/.git/worktrees/w", "~/main/.git"].map(|path| spelled(form, path)).into();
        submodule(&mut computer, git_dir);
        assert_eq!(computer.found("~/job/sub"), format!("{git_dir} job"), "{form:?}");
    }
}

#[test]
fn a_submodule_that_leads_out_of_the_job_s_repository_is_not_the_job_s() {
    for form in FORMS {
        for (starts_with, git_dir) in [
            (&["~/job/.git"][..], "~/job/.git/modules/sub"),
            (&["~/main/.git/worktrees/w", "~/main/.git"], "~/main/.git/worktrees/w/modules/sub"),
        ] {
            let computer = || {
                let mut computer = Computer::new(form);
                computer.scope.git_dirs = starts_with.iter().map(|at| spelled(form, at)).collect();
                computer.repository("~/other/.git");
                submodule(&mut computer, git_dir);
                computer
            };
            // By its text the file names a folder in the job's repository, and it is a link.
            let mut linked = computer();
            linked.link(&format!("{git_dir}/out"), "~/other/.git");
            let there = linked.at(&format!("{git_dir}/out")).replace('\\', "/");
            linked.write("~/job/sub/.git", format!("gitdir: {there}\n"));
            assert_eq!(linked.found("~/job/sub"), "~/other/.git", "{git_dir} in {form:?}");
            // So may the link be the folder that git made for the submodule.
            let mut moved = Computer::new(form);
            moved.scope.git_dirs = starts_with.iter().map(|at| spelled(form, at)).collect();
            moved.repository("~/other/.git").link(git_dir, "~/other/.git");
            let there = moved.at(git_dir).replace('\\', "/");
            moved.write("~/job/sub/.git", format!("gitdir: {there}\n"));
            assert_eq!(moved.found("~/job/sub"), "~/other/.git", "{git_dir} in {form:?}");
            // What it keeps somewhere else is not the job's.
            for (file, text) in [
                ("commondir", "~/other/.git"),
                ("objects/info/alternates", "~/other/.git/objects"),
                ("config", "[core]\n\tworktree = ~/other\n"),
                ("config.worktree", "[core]\n\tworktree = ~/other\n"),
                ("config", "[extensions]\n\trefStorage = files://x\n"),
            ] {
                let mut kept = computer();
                let home = kept.at("~").replace('\\', "/");
                kept.write(&format!("{git_dir}/{file}"), text.replace('~', &home));
                assert_eq!(kept.found("~/job/sub"), NONE, "{git_dir}/{file} in {form:?}");
            }
            for folder in ["objects", "refs"] {
                let mut kept = computer();
                kept.link(&format!("{git_dir}/{folder}"), &format!("~/other/.git/{folder}"));
                assert_eq!(kept.found("~/job/sub"), NONE, "{git_dir}/{folder} in {form:?}");
            }
        }
    }
}

#[test]
fn a_worker_s_environment_that_names_a_repository_gives_no_fact() {
    let names = [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_REFERENCE_BACKEND",
        "GIT_REF_STORAGE_FORMAT",
        "GIT_OBJECT_STORAGE_FORMAT",
        "GIT_TEST_ASSUME_DIFFERENT_OWNER",
    ];
    for form in FORMS {
        for name in names {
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
