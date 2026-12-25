//! The facts of lines over real folders of the computer that the tests run on, with git's files
//! written by hand, as git writes them. Where a path leads is asked of `std`: each OS has a probe
//! of its own in a shell crate, which this crate does not know, and which that crate tests.

use std::collections::BTreeMap;
use std::fs;
use std::path::{MAIN_SEPARATOR_STR, PathBuf};

use eileen_platform::{
    Deadline, FileHandler, FinalPath, PathForm, PathProbe, PlatformError, ShareKind,
};

use super::{DEADLINE, line_facts, paths_of, repositories_of};
use crate::paths::PathScope;
use crate::paths::place::Place;
use crate::paths::repository::OsFiles;

/// The form in which this computer writes a path.
const FORM: PathForm = if cfg!(windows) { PathForm::Windows } else { PathForm::Linux };

struct Std;

impl PathProbe for Std {
    fn full_path(&self, path: &str) -> Result<String, PlatformError> {
        Ok(path.replace('/', MAIN_SEPARATOR_STR))
    }

    fn final_path(&self, path: &str, _deadline: Deadline) -> Result<FinalPath, PlatformError> {
        let (mut here, mut missing) = (PathBuf::from(path), Vec::new());
        loop {
            if let Ok(existing) = fs::canonicalize(&here) {
                missing.reverse();
                return Ok(FinalPath { existing: existing.to_str().unwrap().to_owned(), missing });
            }
            missing.push(here.file_name().unwrap().to_str().unwrap().to_owned());
            here.pop();
        }
    }

    fn link_names(&self, path: &str, _deadline: Deadline) -> Result<Vec<String>, PlatformError> {
        Ok(vec![path.to_owned()])
    }

    fn short_path(
        &self,
        _path: &str,
        _deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        Ok(None)
    }

    fn share(
        &self,
        _host: &str,
        _share: &str,
        _deadline: Deadline,
    ) -> Result<ShareKind, PlatformError> {
        Ok(ShareKind::NotThisMachine)
    }

    fn shortcut_target(
        &self,
        _path: &str,
        _deadline: Deadline,
    ) -> Result<Option<String>, PlatformError> {
        Ok(None)
    }

    fn handler(
        &self,
        _extension: &str,
        _deadline: Deadline,
    ) -> Result<Option<FileHandler>, PlatformError> {
        Ok(None)
    }
}

/// A folder of one test's own, which goes with what is in it. A session works in its `job`.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join(format!("eileen-lines-{}-{name}", std::process::id()));
        drop(fs::remove_dir_all(&base));
        fs::create_dir_all(base.join("job")).unwrap();
        // The temporary folder may lie behind a link, or have a short name.
        Self(fs::canonicalize(base).unwrap())
    }

    /// The full path of `rest`, as the CLI writes it.
    fn at(&self, rest: &str) -> String {
        let path = self.0.join(rest.replace('/', MAIN_SEPARATOR_STR));
        let path = path.to_str().unwrap();
        path.strip_prefix(r"\\?\").unwrap_or(path).to_owned()
    }

    fn write(&self, path: &str, text: &str) -> &Self {
        let path = PathBuf::from(self.at(path));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        self
    }

    /// Writes a repository without a commit, as `git init` leaves it.
    fn repository(&self, git_dir: &str) -> &Self {
        for folder in ["objects/info", "refs/heads"] {
            fs::create_dir_all(self.at(&format!("{git_dir}/{folder}"))).unwrap();
        }
        self.write(&format!("{git_dir}/HEAD"), "ref: refs/heads/main\n")
            .write(&format!("{git_dir}/config"), "[core]\n\tbare = false\n")
            .write(&format!("{git_dir}/hooks/pre-commit.sample"), "exit 1\n")
    }

    /// The facts of `line` in the job's folder, whose own repository has its files in `git_dirs`:
    /// the paths and the repositories, each written from the scratch folder.
    fn facts(&self, line: &str, git_dirs: &[&str]) -> (Vec<String>, Vec<String>) {
        let scope = PathScope {
            job_folders: vec![self.at("job")],
            git_dirs: git_dirs.iter().map(|path| self.at(path)).collect(),
            data_dirs: vec![self.at("data")],
            ..PathScope::default()
        };
        let (cwd, env) = (self.at("job"), BTreeMap::new());
        let at = Place { form: FORM, cwd: &cwd, env: &env, scope: &scope };
        let facts = line_facts(line, &cwd, at, (&Std, &OsFiles), DEADLINE);
        let root = self.at("job").replace('\\', "/");
        let root = root.strip_suffix("job").unwrap();
        let from_here = |facts: Vec<String>| {
            facts.into_iter().map(|fact| fact.replace(root, "")).collect::<Vec<_>>()
        };
        (from_here(paths_of(&facts, FORM)), from_here(repositories_of(&facts, FORM)))
    }

    fn repositories(&self, line: &str, git_dirs: &[&str]) -> Vec<String> {
        self.facts(line, git_dirs).1
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

#[test]
fn the_paths_of_a_line_and_the_job_s_own_repository_are_found() {
    let scratch = Scratch::new("own");
    scratch.repository("job/.git").write("job/sub/a", "x").write("other/x", "x");
    let (paths, repositories) =
        scratch.facts("cd ./sub && cat ../sub/a ../../other/x new && git status", &["job/.git"]);
    let expected = [
        "Read JobFolder job",
        "Read JobFolder job/sub",
        "Read JobFolder job/sub",
        "Read JobFolder job/sub/a",
        "Read Elsewhere other/x",
        "Read JobFolder job/sub/new",
        "Read JobFolder job/sub",
    ];
    assert_eq!(paths, expected);
    assert_eq!(repositories, ["2.0 job/.git job"]);
    let (paths, _) = scratch.facts("echo x > .git/hooks/post-commit", &["job/.git"]);
    let hook = "Write GitInternals job/.git/hooks/post-commit git";
    assert_eq!(paths, ["Read JobFolder job", hook]);
    assert_eq!(scratch.repositories("git status", &[]), ["0.0 job/.git"], "one it was not told of");
}

#[test]
fn a_repository_above_the_job_s_folder_is_found_and_is_not_the_job_s() {
    let scratch = Scratch::new("above");
    scratch.repository(".git").write("job/sub/a", "x");
    assert_eq!(scratch.repositories("git status", &[]), ["0.0 .git"]);
    assert_eq!(scratch.repositories("cd ./sub && git status", &[]), ["1.0 .git"]);
    // A folder of that name with nothing in it is no repository, so git goes on upward.
    fs::create_dir_all(scratch.at("job/.git")).unwrap();
    assert_eq!(scratch.repositories("git status", &[]), ["0.0 .git"]);
    scratch.repository("job/sub/.git");
    assert_eq!(scratch.repositories("git -C sub status", &[]), ["0.0 job/sub/.git"]);
    assert_eq!(scratch.repositories("git -C .. status", &[".git"]), ["0.0 .git job"]);
}

#[test]
fn the_git_files_of_a_worktree_and_of_a_submodule_are_followed() {
    let scratch = Scratch::new("pointers");
    let slashes = |path: &str| scratch.at(path).replace('\\', "/");
    scratch.repository("main/.git").write("main/.git/hooks/post-commit", "x");
    // As `git worktree add` writes them.
    let worktree = "main/.git/worktrees/job";
    scratch
        .write("job/.git", &format!("gitdir: {}\n", slashes(worktree)))
        .write(&format!("{worktree}/HEAD"), "ref: refs/heads/job\n")
        .write(&format!("{worktree}/commondir"), "../..\n")
        .write(&format!("{worktree}/gitdir"), &format!("{}\n", slashes("job/.git")));
    let fact = |more: &str| vec![format!("0.0 {worktree}{more} hooks")];
    assert_eq!(scratch.repositories("git status", &[]), fact(""));
    assert_eq!(scratch.repositories("git status", &[worktree, "main/.git"]), fact(" job"));
    assert_eq!(scratch.repositories("git status", &["main/.git"]), fact(" job"));
    assert_eq!(scratch.repositories("git status", &[worktree]), [""; 0], "half of it");
    // As `git submodule add` writes it, but for the name of the folder.
    scratch.repository("job/modules/sub").write("job/sub/.git", "gitdir: ../modules/sub\n");
    assert_eq!(scratch.repositories("git -C sub status", &[]), ["0.0 job/modules/sub"]);
    // Git stops with an error where such a file leads nowhere, and so does the search.
    scratch.write("job/sub/.git", "gitdir: ../gone\n");
    assert_eq!(scratch.repositories("git -C sub status", &[]), [""; 0]);
}

/// Git's own submodules, in a repository that the job works in and in a worktree of one.
#[cfg(unix)]
#[tokio::test]
async fn a_submodule_that_git_made_is_the_job_s() {
    use crate::paths::tests::git::{gits, said};

    let add = "-c protocol.file.allow=always submodule --quiet add ../origin libs/sub";
    for git in gits() {
        let scratch = Scratch::new("made");
        fs::create_dir_all(scratch.at("main")).unwrap();
        fs::create_dir_all(scratch.at("origin")).unwrap();
        let run = |folder: &str, words| {
            let (git, folder) = (git.clone(), PathBuf::from(scratch.at(folder)));
            async move { said(&git, words, &folder).await }
        };
        run("origin", "init --quiet").await;
        run("origin", "commit --quiet --allow-empty -m x").await;
        run("main", "init --quiet").await;
        run("main", add).await;
        run("main", "commit --quiet -m x").await;
        run("main", "worktree add --quiet ../job").await;
        run("job", "-c protocol.file.allow=always submodule --quiet update --init").await;
        let worktree = "main/.git/worktrees/job";
        let git_dir = format!("{worktree}/modules/libs/sub");
        let found = run("job/libs/sub", "rev-parse --absolute-git-dir").await;
        assert_eq!(found.trim_end(), scratch.at(&git_dir), "{}", git.display());
        let line = "git status && git -C libs/sub status";
        let expected = [format!("0.0 {worktree} job"), format!("1.0 {git_dir} job")];
        assert_eq!(scratch.repositories(line, &[worktree, "main/.git"]), expected);

        fs::remove_dir_all(scratch.at("job")).unwrap();
        fs::rename(scratch.at("main"), scratch.at("job")).unwrap();
        // Git writes where the two are from each other, so they move together.
        let expected = ["0.0 job/.git job", "1.0 job/.git/modules/libs/sub job"];
        assert_eq!(scratch.repositories(line, &["job/.git"]), expected);
        let found = run("job/libs/sub", "rev-parse --absolute-git-dir").await;
        assert_eq!(found.trim_end(), scratch.at("job/.git/modules/libs/sub"), "{}", git.display());
    }
}

/// Whatever is found here, git may see it differently: this repository asks for something that no
/// git knows, and so git uses none. What it then compares has been looked up all the same.
#[cfg(unix)]
#[tokio::test]
async fn what_git_compares_without_a_repository_has_been_looked_up() {
    use crate::paths::tests::git::{gits, ran};

    let scratch = Scratch::new("none");
    let unheard_of = "[core]\n\trepositoryformatversion = 1\n[extensions]\n\tunheard = of\n";
    scratch.repository("job/.git").write("job/.git/config", unheard_of);
    scratch.write("job/a", "the job's\n").write("other/a", "the user's\n");
    std::os::unix::fs::symlink("../other", scratch.at("job/keys")).unwrap();
    let (paths, repositories) = scratch.facts("git diff a keys", &["job/.git"]);
    assert_eq!(paths, ["Read JobFolder job", "Read JobFolder job/a", "Read Elsewhere other"]);
    assert_eq!(repositories, ["0.0 job/.git job"]);
    for git in gits() {
        let (said, _) = ran(&git, "diff a keys", &PathBuf::from(scratch.at("job"))).await;
        assert!(said.contains("+the user's"), "{}: {said}", git.display());
    }
}

#[test]
fn what_git_starts_by_itself_is_found_in_its_folders_and_in_its_settings() {
    let with = |name: &str, path: &str, text: &str| {
        let scratch = Scratch::new(name);
        scratch.repository("job/.git").write(path, text);
        scratch.repositories("git status", &["job/.git"])
    };
    let (none, some) = (["0.0 job/.git job"], ["0.0 job/.git job hooks"]);
    let (program, both) = (["0.0 job/.git job programs"], ["0.0 job/.git job hooks programs"]);
    assert_eq!(with("sample", "job/.git/hooks/post-commit.sample", "x"), none);
    assert_eq!(with("hook", "job/.git/hooks/post-commit", "x"), some);
    let config = "job/.git/config";
    assert_eq!(with("harmless", config, "[core]\n\tpager = less\n"), none);
    assert_eq!(with("path", config, "[core]\n\thooksPath = ../hooks\n"), some);
    assert_eq!(with("include", config, "[include]\n\tpath = ../more\n"), both);
    let filter = "[filter \"nbstripout\"]\n\tclean = python3 -m nbstripout\n";
    assert_eq!(with("filter", config, filter), program);
    assert_eq!(with("lfs", "job/.lfsconfig", "[lfs]\n\turl = https://example.com\n"), none);
    let scratch = Scratch::new("submodule");
    scratch.repository("job/.git").repository("job/.git/modules/libs/sub");
    assert_eq!(scratch.repositories("git status", &["job/.git"]), none);
    scratch.write("job/.git/modules/libs/sub/config", filter);
    assert_eq!(scratch.repositories("git status", &["job/.git"]), program);
}

#[test]
fn a_repository_of_plain_files_is_not_the_job_s_own() {
    let scratch = Scratch::new("plain");
    scratch.repository("job/.git").write("job/x/HEAD", "ref: refs/heads/main\n");
    scratch.write("job/x/objects/a", "").write("job/x/refs/a", "");
    scratch.write("job/x/config", "[diff]\n\texternal = ./y\n");
    // Git uses none that it merely finds, and this one where a `.git` leads to it.
    assert_eq!(scratch.repositories("git -C x diff", &["job/.git"]), [""; 0]);
    scratch.write("job/sub/.git", "gitdir: ../x\n");
    let expected = ["0.0 job/x programs"];
    assert_eq!(scratch.repositories("git -C sub diff", &["job/.git"]), expected);
}

#[test]
fn settings_that_start_programs_are_found_by_every_name_that_opens_them() {
    let scratch = Scratch::new("settings");
    scratch.write("job/.vscode/tasks.json", "{}").write("job/sub/a", "x");
    let last = |line: &str| {
        let fact = scratch.facts(line, &[]).0.pop().unwrap();
        fact.rsplit_once(' ').unwrap().0.to_owned()
    };
    assert_eq!(last("cat .vscode/tasks.json"), "Read ProgramSettings");
    // Many a disk opens the same file by this name.
    assert_eq!(last("echo x > .VSCode/tasks.json"), "Write ProgramSettings");
    assert_eq!(last("echo x > sub/.envrc"), "Write ProgramSettings");
    assert_eq!(last("echo x > sub/envrc"), "Write JobFolder");
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        symlink(".vscode", scratch.at("job/tasks")).unwrap();
        symlink("sub", scratch.at("job/.idea")).unwrap();
        assert_eq!(last("echo x > tasks/new.json"), "Write ProgramSettings");
        assert_eq!(last("echo x > .idea/a"), "Write ProgramSettings");
    }
}

#[cfg(unix)]
#[test]
fn a_link_is_followed_to_where_it_leads() {
    use std::os::unix::fs::symlink;

    let scratch = Scratch::new("links");
    scratch.repository("job/.git").repository("other/.git").write("other/a", "x");
    symlink(scratch.at("other"), scratch.at("job/out")).unwrap();
    symlink("../../other/a", scratch.at("job/.git/a")).unwrap();
    let (paths, repositories) = scratch.facts("cd ./out && cat a && git log", &["job/.git"]);
    let there = "Read Elsewhere other";
    assert_eq!(paths, ["Read JobFolder job", there, there, "Read Elsewhere other/a", there]);
    assert_eq!(repositories, ["2.0 other/.git"]);
    let (paths, _) = scratch.facts("cat .git/a out/../a", &["job/.git"]);
    let expected = ["Read JobFolder job", "Read Elsewhere other/a git", "Read Unknown out/../a"];
    assert_eq!(paths, expected);
    // By the text of the path it is a file above the job's folder, by the disk one in it.
    scratch.write("secret", "x").write("job/x/secret", "x").write("job/x/y/z/a", "x");
    symlink("x/y/z", scratch.at("job/deep")).unwrap();
    let (paths, _) = scratch.facts("cd ./deep && cd ../.. && cat secret", &["job/.git"]);
    assert_eq!(paths[3..], ["Read Unknown ../..", "Read Unknown .", "Read Unknown secret"]);
    // Hooks that lie where the worker may write are no samples that git laid out.
    let hooks = scratch.at("job/.git/hooks");
    fs::remove_dir_all(&hooks).unwrap();
    assert_eq!(scratch.repositories("git log", &["job/.git"]), ["0.0 job/.git job"]);
    fs::create_dir_all(scratch.at("job/hooks")).unwrap();
    symlink("../hooks", hooks).unwrap();
    assert_eq!(scratch.repositories("git log", &["job/.git"]), ["0.0 job/.git job hooks"]);
}
