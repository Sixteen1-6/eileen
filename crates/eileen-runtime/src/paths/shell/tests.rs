//! The facts of whole lines over an in-memory disk, by the same rows in both forms of a path: where
//! each path leads, where a line may start, how `cd`, `..` and `~` are followed, how Git Bash
//! spells a path, which repositories the git commands use, and the bound on a line. Real folders
//! are in `folders`.

use std::collections::BTreeMap;
use std::time::Duration;

use eileen_contracts::core_io::{GitFact, PathFact};
use eileen_core::shell::{MAX_MARKS, bash};
use eileen_platform::{Deadline, FakePathProbe, PathForm, PathProbe, PlatformError, ShareKind};

use super::{Facts, MAX_CALLS, line_facts};
use crate::paths::PathScope;
use crate::paths::place::Place;
use crate::paths::tests::disk::{Disk, shown, spelled};

mod folders;

const DEADLINE: Deadline = Deadline::after(Duration::from_secs(1));

const FORMS: [PathForm; 2] = [PathForm::Windows, PathForm::Linux];

/// The paths of `facts`, each as `Read JobFolder ~/job/a`, with `git` at the end for one inside a
/// git directory.
fn paths_of(facts: &Facts, form: PathForm) -> Vec<String> {
    let one = |fact: &PathFact| {
        let git = if fact.git_component { " git" } else { "" };
        let path = shown(form, fact.canonical.get());
        format!("{:?} {:?} {path}{git}", fact.access, fact.class)
    };
    facts.paths.iter().map(one).collect()
}

/// The repositories of `facts`, each as `0 ~/job/.git job hooks programs`: the command, the git
/// directory, whether it is the job's own, whether it has hooks and whether its settings may name
/// programs.
fn repositories_of(facts: &Facts, form: PathForm) -> Vec<String> {
    let one = |fact: &GitFact| {
        let job = if fact.job_repo { " job" } else { "" };
        let hooks = if fact.has_hooks { " hooks" } else { "" };
        let programs = if fact.names_programs { " programs" } else { "" };
        let git_dir = shown(form, fact.git_dir.get());
        format!("{}.{} {git_dir}{job}{hooks}{programs}", fact.command, fact.folder)
    };
    facts.git.iter().map(one).collect()
}

/// A computer of one form, and a session that works in `~/job` on it.
struct Computer {
    disk: Disk,
    cwd: String,
    env: BTreeMap<String, String>,
    scope: PathScope,
}

impl Computer {
    fn new(form: PathForm) -> Self {
        let at = |path: &str| spelled(form, path);
        let mut disk = Disk::new(form);
        disk.verbatim = form == PathForm::Windows;
        for path in ["~/job/a", "~/job/sub/deep/b", "~/other/x", "~/temp/c", "~/.ssh/id"] {
            disk.add(&at(path));
        }
        disk.git_dir(&at("~/job/.git"));
        disk.git_dir(&at("~/other/.git")).add(&at("~/other/.git/hooks/post-commit"));
        // A link out of the job's folder, one deeper into it, and one beside what it leads to.
        disk.link(&at("~/job/out"), &at("~/other"));
        disk.link(&at("~/job/in"), &at("~/job/sub/deep"));
        disk.link(&at("~/job/twin"), &at("~/job/sub"));
        let scope = PathScope {
            job_folders: vec![at("~/job")],
            job_temp: vec![at("~/temp")],
            git_dirs: vec![at("~/job/.git")],
            data_dirs: vec![at("~/data")],
            credentials: vec![at("~/.ssh")],
            ..PathScope::default()
        };
        let env = BTreeMap::from([("HOME".to_owned(), at("~"))]);
        Self { disk, cwd: at("~/job"), env, scope }
    }

    fn set(&mut self, name: &str, value: &str) -> &mut Self {
        self.env.insert(name.to_owned(), value.to_owned());
        self
    }

    /// The facts of `line` when the hook says that it starts in `cwd`, read through `probe`.
    fn facts(&self, line: &str, cwd: &str, probe: &dyn PathProbe) -> Facts {
        let form = self.disk.form;
        let at = Place { form, cwd: &self.cwd, env: &self.env, scope: &self.scope };
        line_facts(line, cwd, at, (probe, &self.disk), DEADLINE)
    }

    fn paths_in(&self, cwd: &str, line: &str) -> Vec<String> {
        paths_of(&self.facts(line, cwd, &self.disk), self.disk.form)
    }

    fn paths(&self, line: &str) -> Vec<String> {
        self.paths_in(&self.cwd, line)
    }

    fn repositories(&self, line: &str) -> Vec<String> {
        repositories_of(&self.facts(line, &self.cwd, &self.disk), self.disk.form)
    }
}

/// The folder that a line starts in, as every first command that only looks at it has it.
const HERE: &str = "Read JobFolder ~/job";

#[test]
fn each_path_of_a_line_is_placed_where_it_leads() {
    let rows: &[(&str, &[&str])] = &[
        ("cat a", &[HERE, "Read JobFolder ~/job/a"]),
        ("cat new/b", &[HERE, "Read JobFolder ~/job/new/b"]),
        ("cat ./sub//deep/../b", &[HERE, "Read JobFolder ~/job/sub/b"]),
        ("cat ../temp/c", &[HERE, "Read JobTemp ~/temp/c"]),
        // Every folder the line may be in, and what is looked up in it.
        (
            "cd ./sub && cat ../a",
            &[
                HERE,
                "Read JobFolder ~/job/sub",
                "Read JobFolder ~/job/sub",
                "Read JobFolder ~/job/a",
            ],
        ),
        (
            "cd ./sub; cat b",
            &[
                HERE,
                "Read JobFolder ~/job/sub",
                "Read JobFolder ~/job/sub",
                "Read JobFolder ~/job/sub/b",
                HERE,
                "Read JobFolder ~/job/b",
            ],
        ),
        (
            "cd .. && cat other/x",
            &[HERE, "Read Elsewhere ~", "Read Elsewhere ~", "Read Elsewhere ~/other/x"],
        ),
        ("grep x ~/.ssh/id", &[HERE, "Read Credential ~/.ssh/id"]),
        (
            "cd ~ && cat .ssh/id",
            &[HERE, "Read Elsewhere ~", "Read Elsewhere ~", "Read Credential ~/.ssh/id"],
        ),
        // Links.
        ("cat out/x", &[HERE, "Read Elsewhere ~/other/x"]),
        (
            "cd ./out && cat x",
            &[HERE, "Read Elsewhere ~/other", "Read Elsewhere ~/other", "Read Elsewhere ~/other/x"],
        ),
        // What the command does with it.
        ("mkdir -p new", &["Write JobFolder ~/job", "Write JobFolder ~/job/new"]),
        ("cat a > out/x", &[HERE, "Read JobFolder ~/job/a", "Write Elsewhere ~/other/x"]),
        ("frobnicate a", &["Write JobFolder ~/job", "Write JobFolder ~/job/a"]),
        // Git's own files, wherever they are.
        (
            "echo x > .git/hooks/post-commit",
            &[HERE, "Write GitInternals ~/job/.git/hooks/post-commit git"],
        ),
        ("cat out/.git/config", &[HERE, "Read Elsewhere ~/other/.git/config git"]),
        ("git -C ../other status", &["Read Elsewhere ~/other"]),
        // A name that nothing can have.
        ("cat ''", &[HERE, "Read Unknown "]),
    ];
    for form in FORMS {
        let computer = Computer::new(form);
        for (line, expected) in rows {
            assert_eq!(computer.paths(line), *expected, "{line:?} in {form:?}");
        }
    }
}

#[test]
fn every_name_that_a_path_reaches_is_a_fact_of_its_mark() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        let at = |path: &str| {
            let prefix = if form == PathForm::Windows { r"\\?\" } else { "" };
            format!("{prefix}{}", spelled(form, path))
        };
        computer.disk.add(&spelled(form, "~/job/hard"));
        computer.disk.names.insert(at("~/job/hard"), vec![at("~/job/hard"), at("~/.ssh/id")]);
        let facts = computer.facts("cat hard a", &computer.cwd, &computer.disk);
        let expected = [
            HERE,
            "Read JobFolder ~/job/hard",
            "Read Credential ~/.ssh/id",
            "Read JobFolder ~/job/a",
        ];
        assert_eq!(paths_of(&facts, form), expected);
        let names: Vec<_> = facts.paths.iter().map(|fact| fact.arg.as_str()).collect();
        assert_eq!(names, ["command#0", "command#1", "command#1", "command#2"], "{form:?}");
        let marks: Vec<_> =
            bash("cat hard a").unwrap().marks().into_iter().map(|mark| mark.name).collect();
        assert_eq!(marks, ["command#0", "command#1", "command#2"], "the core's names");
    }
}

#[test]
fn a_line_that_only_a_shell_can_read_has_no_facts_and_is_not_looked_up() {
    for form in FORMS {
        for line in ["cd \"$X\" && cat a", "cat $(cat a)", "cat *.rs", "cat a &", "X=1", ""] {
            let computer = Computer::new(form);
            assert_eq!(computer.paths(line), [""; 0], "{line:?}");
            assert_eq!(computer.repositories(line), [""; 0], "{line:?}");
            assert_eq!(*computer.disk.calls.lock().unwrap(), Vec::new(), "{line:?}");
        }
    }
}

#[test]
fn a_dot_dot_is_followed_only_where_a_shell_and_the_kernel_agree() {
    let unknown = |path: &str| vec![HERE.to_owned(), format!("Read Unknown {path}")];
    for form in FORMS {
        let computer = Computer::new(form);
        // By name it is `~/job/a`, and in the folder that the link leads to another file. Some
        // programs of Windows leave the dot at the end of a name away, and others do not.
        for path in ["out/../a", "in/../a", "sub/../in/../a", "sub./../a"] {
            assert_eq!(computer.paths(&format!("cat {path}")), unknown(path), "{form:?}");
        }
        // The link lies beside what it leads to, so both say `~/job`.
        let followed = [HERE, "Read JobFolder ~/job/a"];
        assert_eq!(computer.paths("cat twin/../a"), followed, "{form:?}");
        assert_eq!(computer.paths("cat new/../a"), followed, "{form:?}");
        let there = "Read JobFolder ~/job/sub/deep";
        assert_eq!(
            computer.paths("cd ./in && cat ../b"),
            [HERE, there, there, "Read Unknown ../b"]
        );
    }
    let linux = Computer::new(PathForm::Linux);
    assert_eq!(linux.paths("cat /../home/u/job/a"), [HERE, "Read JobFolder ~/job/a"]);
    let windows = Computer::new(PathForm::Windows);
    assert_eq!(windows.paths("cat C:/../Users"), unknown("C:/../Users"));
}

/// After a link a shell goes up by the text of its path, or, as some users set it, by the disk.
#[test]
fn a_line_that_goes_up_after_a_link_is_followed_only_where_text_and_disk_agree() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        for path in ["~/job/x/secret", "~/secret", "~/other/y/a"] {
            computer.disk.add(&spelled(form, path));
        }
        for (link, target) in [("~/job/deep", "~/job/x/y/z"), ("~/job/away", "~/other/y/z")] {
            computer.disk.add(&spelled(form, target));
            computer.disk.link(&spelled(form, link), &spelled(form, target));
        }
        let (inside, outside) = ("Read JobFolder ~/job/x/y/z", "Read Elsewhere ~/other/y/z");
        for (link, there, up, file) in [
            // By the text it is `~/secret`, out of the job's folder, and by the disk a file in it.
            ("deep", inside, "../..", "secret"),
            // By the text it is the job's own `a`, and by the disk one of another folder.
            ("away", outside, "..", "a"),
            // By the disk it is the job's folder again.
            ("deep", inside, "../../..", "a"),
        ] {
            let lost = |word: &str| format!("Read Unknown {word}");
            let expected = [HERE, there, there].map(str::to_owned);
            let expected = expected.into_iter().chain([up, ".", file].map(lost));
            let line = format!("cd ./{link} && cd {up} && cat {file}");
            assert_eq!(computer.paths(&line), expected.collect::<Vec<_>>(), "{line} in {form:?}");
            let line = format!("cd ./{link} && cd {up} && git status");
            assert_eq!(computer.repositories(&line), [""; 0], "{line} in {form:?}");
            let line = format!("git -C {link}/{up} status");
            assert_eq!(computer.repositories(&line), [""; 0], "{line} in {form:?}");
        }
        // The link lies beside what it leads to, so both say `~/job`.
        let sub = "Read JobFolder ~/job/sub";
        let agreed = [HERE, sub, sub, HERE, HERE, "Read JobFolder ~/job/a"];
        assert_eq!(computer.paths("cd ./twin && cd .. && cat a"), agreed, "{form:?}");
    }
}

#[test]
fn a_line_that_does_not_start_in_the_session_s_own_folder_has_no_facts() {
    for form in FORMS {
        let computer = Computer::new(form);
        for cwd in ["~/other", "~/job/sub", "~/job/missing", "~", "~/job/out", "job", ""] {
            let cwd = if cwd.starts_with('~') { spelled(form, cwd) } else { cwd.to_owned() };
            for line in ["cat a", "cat ~/.ssh/id", "git status"] {
                assert_eq!(computer.paths_in(&cwd, line), [""; 0], "{line:?} in {cwd:?}");
                let facts = computer.facts(line, &cwd, &computer.disk);
                assert_eq!(facts.git, Vec::new(), "{line:?} in {cwd:?}");
            }
        }
        // Another session's folder is missing now.
        let gone = Computer { cwd: spelled(form, "~/gone"), ..Computer::new(form) };
        assert_eq!(gone.paths("cat a"), [""; 0]);
    }
    let windows = Computer::new(PathForm::Windows);
    let same = "c:/Users/u/job/";
    assert_eq!(windows.paths_in(same, "cat ../temp/c"), [HERE, "Read JobTemp ~/temp/c"]);
}

#[test]
fn the_folder_above_the_start_is_unknown_when_the_start_has_another_name() {
    for form in FORMS {
        let here = spelled(form, "~/links/here");
        let mut computer = Computer::new(form);
        computer.disk.link(&here, &spelled(form, "~/job"));
        let inside = [HERE, "Read JobFolder ~/job/sub/b"];
        let above = [HERE, "Read Unknown ../temp/c"];
        assert_eq!(computer.paths_in(&here, "cat sub/../sub/b"), inside, "the hook's name");
        assert_eq!(computer.paths_in(&here, "cat ../temp/c"), above, "the hook's name");
        // Another name, as Git Bash spells it too, and one that nobody can read.
        let mut others = vec![here.clone(), "job".to_owned()];
        if form == PathForm::Windows {
            others.extend(["/c/Users/u/links/here", "/tmp"].map(str::to_owned));
        }
        for name in others {
            computer.set("PWD", &name);
            assert_eq!(computer.paths("cat sub/../sub/b"), inside, "PWD={name} in {form:?}");
            assert_eq!(computer.paths("cat ../temp/c"), above, "PWD={name} in {form:?}");
        }
        // Its own name, and that of some other folder, which the shell does not take over.
        for name in ["~/job", "~/other", "~/gone"] {
            computer.set("PWD", &spelled(form, name));
            let followed = [HERE, "Read JobTemp ~/temp/c"];
            assert_eq!(computer.paths("cat ../temp/c"), followed, "PWD={name} in {form:?}");
        }
        let computer = Computer { cwd: here.clone(), ..Computer::new(form) };
        assert_eq!(computer.paths_in(&spelled(form, "~/job"), "cat a"), [""; 0], "no such link");
    }
}

/// The core lets no line with such a `cd` pass, and can say so only when the rest of it has facts.
#[test]
fn a_cd_to_a_bare_name_is_followed_as_it_is_meant() {
    for form in FORMS {
        let computer = Computer::new(form);
        let (sub, a) = ("Read JobFolder ~/job/sub", "Read JobFolder ~/job/sub/a");
        for folder in ["sub", "./sub", "../job/sub", "~/job/sub"] {
            let line = format!("cd {folder} && cat a");
            assert_eq!(computer.paths(&line), [HERE, sub, sub, a], "{line} in {form:?}");
            let line = format!("cd {folder} && git status");
            assert_eq!(computer.repositories(&line), ["1.0 ~/job/.git job"], "{line} in {form:?}");
        }
    }
    // The core takes this one for a drive. Outside Windows it is a bare name, so nobody can say what
    // comes after it.
    let line = "cd C:/Users && cat a";
    let there = "Read Elsewhere C:/Users";
    let windows = Computer::new(PathForm::Windows);
    assert_eq!(windows.paths(line), [HERE, there, there, "Read Elsewhere C:/Users/a"]);
    let linux = Computer::new(PathForm::Linux);
    let named = "Read JobFolder ~/job/C:/Users";
    assert_eq!(linux.paths(line), [HERE, named, "Read Unknown .", "Read Unknown a"]);
}

#[test]
fn a_word_of_git_bash_is_read_as_git_bash_and_windows_both_read_it() {
    let rows = [
        ("/c/Users/u/.ssh/id", "Credential ~/.ssh/id"),
        ("/C/Users/u/job/a", "JobFolder ~/job/a"),
        ("C:/Users/u/.ssh/id", "Credential ~/.ssh/id"),
        (r"'c:\Users\u\.ssh\id'", "Credential ~/.ssh/id"),
        (r"'sub\deep\b'", "JobFolder ~/job/sub/deep/b"),
        ("/c", "Elsewhere C:/"),
        // Another computer's folder is never opened, and this one's drives are drives.
        ("//server/share/x", "Elsewhere //server/share/x"),
        ("'//localhost/C$/Users/u/.ssh/id'", "Credential ~/.ssh/id"),
        ("//localhost/docs/x", "Unknown //localhost/docs/x"),
        // Git's own mounts, and what Git Bash and Windows read as two paths.
        ("/tmp/x", "Unknown /tmp/x"),
        ("/usr/bin/x", "Unknown /usr/bin/x"),
        ("/", "Unknown /"),
        ("//server", "Unknown //server"),
        ("'/c/Users/u/job/it,s'", "Unknown /c/Users/u/job/it,s"),
        (r"'\Users\u\job\a'", r"Unknown \Users\u\job\a"),
        (r"'\\server\share\x'", r"Unknown \\server\share\x"),
        ("C:a", "Unknown C:a"),
        ("'a?'", "Unknown a?"),
        ("'a|b'", "Unknown a|b"),
        ("sub./a", "Unknown ~/job/sub./a"),
        ("'sub /a'", "Unknown ~/job/sub /a"),
        // The code page may make a dot of the first, a backslash of the second, and a program that
        // knows no code page something else of any.
        ("'sub/\u{ff0e}git/config'", "Unknown sub/\u{ff0e}git/config"),
        ("'sub\u{ff3c}a'", "Unknown sub\u{ff3c}a"),
        ("'caf\u{e9}'", "Unknown caf\u{e9}"),
    ];
    let mut computer = Computer::new(PathForm::Windows);
    let shares = &mut computer.disk.shares;
    shares.insert(r"\\localhost\c$".to_owned(), ShareKind::AdminDrive('C'));
    shares.insert(r"\\localhost\docs".to_owned(), ShareKind::OtherShare);
    for (word, expected) in rows {
        let expected = format!("Read {expected}").replace('\\', "/");
        assert_eq!(computer.paths(&format!("cat {word}")), [HERE, &expected], "{word}");
    }
    let opened = computer.disk.opened();
    let elsewhere: Vec<_> = opened.iter().filter(|path| !path.contains(r"C:\")).collect();
    assert_eq!(elsewhere, Vec::<&String>::new(), "opened off the drive");

    // With the rewriting off, a program of Windows' looks for `/c/x` on the drive it is on.
    for name in ["MSYS_NO_PATHCONV", "MSYS2_ARG_CONV_EXCL"] {
        let mut computer = Computer::new(PathForm::Windows);
        computer.set(name, "1");
        assert_eq!(computer.paths("cat /c/x"), [HERE, "Read Unknown /c/x"], "{name}");
        assert_eq!(computer.paths("cat C:/Users/u/job/a"), [HERE, "Read JobFolder ~/job/a"]);
    }
}

#[test]
fn a_colon_in_a_word_of_git_bash_is_read_both_ways() {
    // Where each of these leads for a program of Windows', and for one of Git Bash's.
    let rows = [
        (
            "HEAD:sub/deep/b",
            "JobFolder ~/job/HEAD/deep/b",
            "JobFolder ~/job/HEAD\u{f03a}sub/deep/b",
        ),
        ("main:a", "JobFolder ~/job/main", "JobFolder ~/job/main\u{f03a}a"),
        ("xy::z", "JobFolder ~/job/xy", "JobFolder ~/job/xy\u{f03a}\u{f03a}z"),
        ("HEAD:.ci/a", "JobFolder ~/job/HEAD/a", "JobFolder ~/job/HEAD\u{f03a}.ci/a"),
        (
            "HEAD:/a/b::c",
            "JobFolder ~/job/HEAD/a/b",
            "JobFolder ~/job/HEAD\u{f03a}/a/b\u{f03a}\u{f03a}c",
        ),
        ("_x/y:z", "JobFolder ~/job/_x/y", "JobFolder ~/job/_x/y\u{f03a}z"),
        (
            "origin/x:sub/a:b",
            "JobFolder ~/job/origin/x/a",
            "JobFolder ~/job/origin/x\u{f03a}sub/a\u{f03a}b",
        ),
        (r"'sub:x\..\a'", "JobFolder ~/job/a", "JobFolder ~/job/a"),
        (":a", "JobFolder ~/job", "JobFolder ~/job/\u{f03a}a"),
        // A stream of a file is that file, wherever a link takes it.
        ("out:x", "Elsewhere ~/other", "JobFolder ~/job/out\u{f03a}x"),
        ("sub/keys:x/id", "Credential ~/.ssh/id", "JobFolder ~/job/sub/keys\u{f03a}x/id"),
        ("my:keys/id", "JobFolder ~/job/my/id", "Credential ~/.ssh/id"),
        (
            ".git:x/config",
            "GitInternals ~/job/.git/config git",
            "JobFolder ~/job/.git\u{f03a}x/config",
        ),
        ("..:x/other/y", "Elsewhere ~/other/y", "JobFolder ~/job/..\u{f03a}x/other/y"),
    ];
    // Git Bash may hand these on as something else, or one of the two readings cannot be known.
    let unknown = [
        "'C:a'",
        "'C:a:b'",
        "'x/y:/z'",
        "'x/y:.z'",
        r"'x\y:/z'",
        "'..:/z'",
        "'_.:/z'",
        "'_/c:y'",
        "'+-x:y/z'",
        "'/c/Users/u/job/x:y'",
        r"'\Users\u\job\x:y'",
        "~/x:y",
        "'x:a=/c/y'",
        "\"it's/x:y\"",
        "'x:a?'",
        "'sub.:x'",
        "'HEAD:./a'",
        "'caf\u{e9}:a'",
    ];
    let mut computer = Computer::new(PathForm::Windows);
    let at = |path: &str| spelled(PathForm::Windows, path);
    for name in ["sub/keys", "my\u{f03a}keys"] {
        computer.disk.link(&at(&format!("~/job/{name}")), &at("~/.ssh"));
    }
    for (word, windows, git_bash) in rows {
        let mut expected = vec![format!("Read {windows}"), format!("Read {git_bash}")];
        expected.sort();
        expected.dedup();
        let mut found = computer.paths(&format!("cat {word}")).split_off(1);
        found.sort();
        assert_eq!(found, expected, "{word}");
    }
    let is_unknown = |fact: &String| fact.starts_with("Read Unknown ");
    for word in unknown {
        let found = computer.paths(&format!("cat a {word}"));
        assert!(found[2..].iter().any(is_unknown), "{word}: {found:?}");
    }
    // An option after a file may be a file too, and Git Bash changes none that has no separator.
    assert_eq!(computer.paths("cut a -d: -f1").iter().filter(|fact| is_unknown(fact)).count(), 0);
    assert!(computer.paths("cut a -d: -fx/y:z").iter().any(is_unknown));
    // A folder that is spelled so stays unknown.
    for line in ["cd ./my:keys && cat a", "git -C my:keys log"] {
        assert!(computer.paths(line).iter().any(is_unknown), "{line}");
    }
}

#[test]
fn a_word_of_linux_is_the_path_itself() {
    let rows = [
        ("/tmp/x", "Elsewhere /tmp/x"),
        ("//server/share/x", "Elsewhere /server/share/x"),
        ("C:/x", "JobFolder ~/job/C:/x"),
        (r"'sub\deep'", r"JobFolder ~/job/sub\deep"),
        ("'caf\u{e9}'", "JobFolder ~/job/caf\u{e9}"),
        ("'a|b'", "JobFolder ~/job/a|b"),
        ("/dev/fd/3", "Unknown /dev/fd/3"),
        ("sub./a", "Unknown ~/job/sub./a"),
    ];
    let computer = Computer::new(PathForm::Linux);
    for (word, expected) in rows {
        let expected = format!("Read {expected}");
        assert_eq!(computer.paths(&format!("cat {word}")), [HERE, &expected], "{word}");
    }
    assert!(!computer.disk.opened().iter().any(|path| path.starts_with("/dev")), "a device opened");
}

#[test]
fn a_short_name_of_windows_is_placed_by_the_long_one() {
    let mut computer = Computer::new(PathForm::Windows);
    let at = |path: &str| spelled(PathForm::Windows, path);
    computer.disk.link(&at("~/SSH~1"), &at("~/.ssh")).link(&at("~/job/GIT~1"), &at("~/job/.git"));
    assert_eq!(computer.paths("cat ../SSH~1/id"), [HERE, "Read Credential ~/.ssh/id"]);
    let config = "Read GitInternals ~/job/.git/config git";
    assert_eq!(computer.paths("cat GIT~1/config"), [HERE, config]);
}

#[test]
fn the_home_is_the_one_that_the_shell_takes() {
    let key = [HERE, "Read Credential ~/.ssh/id"];
    let unknown = [HERE, "Read Unknown ~/.ssh/id"];
    let windows = |pairs: &[(&str, &str)]| {
        let mut computer = Computer::new(PathForm::Windows);
        computer.env.clear();
        for (name, value) in pairs {
            computer.set(name, value);
        }
        computer.paths("cat ~/.ssh/id")
    };
    let user = r"C:\Users\u";
    for pairs in [
        &[("HOME", user), ("USERPROFILE", r"D:\x")][..],
        &[("HOME", "/c/Users/u")],
        &[("USERPROFILE", user)],
        &[("HOMEDRIVE", "C:"), ("HOMEPATH", r"\Users\u")],
        &[("HOMEDRIVE", "C:"), ("HOMEPATH", r"\Users\u"), ("USERPROFILE", r"c:\users\U")],
    ] {
        assert_eq!(windows(pairs), key, "{pairs:?}");
    }
    for pairs in [
        &[][..],
        &[("HOME", r"Users\u")],
        &[("HOME", "C:")],
        &[("HOME", "/home/u")],
        &[("HOME", "C:\\Users\\\u{fc}")],
        &[("HOMEDRIVE", "C:")],
        // Git Bash's programs do not agree on which of the two it is.
        &[("HOMEDRIVE", "D:"), ("HOMEPATH", r"\"), ("USERPROFILE", user)],
    ] {
        assert_eq!(windows(pairs), unknown, "{pairs:?}");
    }
    let mut linux = Computer::new(PathForm::Linux);
    assert_eq!(linux.paths("cat ~/.ssh/id"), key);
    linux.set("HOME", "home/u");
    assert_eq!(linux.paths("cat ~/.ssh/id"), unknown, "a home that is no full path");
    linux.env.clear();
    assert_eq!(linux.paths("cat ~/.ssh/id"), unknown, "no home");
}

#[test]
fn each_git_command_has_the_repository_of_every_folder_it_may_run_in() {
    let (job, other) = ("~/job/.git job", "~/other/.git hooks");
    let rows: &[(&str, &[(&str, &str)])] = &[
        ("git status", &[("0.0", job)]),
        ("cd ./sub/deep && git log", &[("1.0", job)]),
        ("git -C ../other status", &[("0.0", other)]),
        ("git -C out status", &[("0.0", other)]),
        ("cd ./out; git status", &[("1.0", other), ("1.1", job)]),
        ("cd ./sub; git status", &[("1.0", job), ("1.1", job)]),
        // The first of the two folders has no repository.
        ("cd ../temp; git status", &[("1.1", job)]),
        ("git log && git -C ../other log", &[("0.0", job), ("1.0", other)]),
        ("git -C .git/objects log", &[("0.0", job)]),
        // No repository, a folder that is not there yet, and one that nobody can say.
        ("git -C ../temp status", &[]),
        ("git -C new status", &[]),
        ("git -C out/.. status", &[]),
        ("cat a", &[]),
    ];
    for form in FORMS {
        let computer = Computer::new(form);
        for (line, expected) in rows {
            let expected: Vec<_> =
                expected.iter().map(|(folder, there)| format!("{folder} {there}")).collect();
            assert_eq!(computer.repositories(line), expected, "{line:?} in {form:?}");
        }
    }
}

#[test]
fn a_probe_that_fails_gives_no_facts_or_unknown() {
    let refused = || PlatformError::Refused { what: "path", reason: "test" };
    for form in FORMS {
        let computer = Computer::new(form);
        let facts = |probe: &FakePathProbe| computer.facts("cat a", &computer.cwd, probe);
        let probe = FakePathProbe::new(form);
        probe.set_final_path(&spelled(form, "~/job/a"), Err(refused()));
        assert_eq!(paths_of(&facts(&probe), form)[1..], ["Read Unknown ~/job/a"], "one path");
        let probe = FakePathProbe::new(form);
        probe.set_final_path(&computer.cwd, Err(refused()));
        assert_eq!(paths_of(&facts(&probe), form), [""; 0], "where it starts");
        let slow = FakePathProbe::new(form);
        slow.set_file_time(Duration::from_secs(2));
        assert_eq!(paths_of(&facts(&slow), form), [""; 0], "past every deadline");
    }
}

#[test]
fn a_line_with_the_most_marks_asks_once_for_each_folder() {
    for form in FORMS {
        let computer = Computer::new(form);
        let names: Vec<_> = (1..MAX_MARKS).map(|n| format!("sub/deep/f{n}")).collect();
        let facts = computer.paths(&format!("cat {}", names.join(" ")));
        assert_eq!(facts.len(), MAX_MARKS);
        let placed = facts.iter().filter(|fact| fact.starts_with("Read JobFolder")).count();
        assert_eq!(placed, MAX_MARKS, "{form:?}");
        let calls = computer.disk.calls.lock().unwrap().clone();
        // None of these files is there, and one that is not takes two calls: its full path and
        // where that leads. What is left is for the folders, once for the line.
        assert!(calls.len() < 2 * MAX_MARKS + 40, "{} calls in {form:?}", calls.len());
        let mut finals: Vec<_> = calls.iter().filter(|(call, _)| *call == "final_path").collect();
        let asked = finals.len();
        finals.sort();
        finals.dedup();
        assert_eq!(finals.len(), asked, "a path was asked for twice in {form:?}");
    }
}

#[test]
fn what_a_line_asks_past_its_calls_is_unknown() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        // Each has folders of its own, and each folder may be a git directory.
        let deep: Vec<_> = (1..MAX_MARKS).map(|n| format!("n{n}{}", "/d".repeat(27))).collect();
        for path in &deep {
            computer.disk.add(&spelled(form, &format!("~/job/{path}")));
        }
        let facts = computer.paths(&format!("cat {}", deep.join(" ")));
        assert_eq!(facts[1], format!("Read JobFolder ~/job/{}", deep[0]), "{form:?}");
        let last = facts.last().unwrap();
        assert!(last.starts_with("Read Unknown"), "{last} in {form:?}");
        assert_eq!(computer.disk.calls.lock().unwrap().len(), MAX_CALLS, "{form:?}");
    }
}
