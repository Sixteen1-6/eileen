//! What only Windows' form has: how Git Bash spells a path and what its programs take one for, a
//! `:` that is no drive's, the endings that they try, their own names of three folders, and short
//! names.

use eileen_platform::{PathForm, ShareKind};

use super::{Computer, FORMS, HERE};
use crate::paths::shell::from_git_bash;
use crate::paths::tests::disk::spelled;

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
        ("'//localhost/C$/Users/u/job/sub/../a'", "JobFolder ~/job/a"),
        ("//localhost/docs/x", "Unknown //localhost/docs/x"),
        // Git's own mounts, and what Git Bash and Windows read as two paths.
        ("/tmp/x", "Unknown /tmp/x"),
        ("/usr/bin/x", "Unknown /usr/bin/x"),
        ("/", "Unknown /"),
        ("//server", "Unknown //server"),
        ("'/c/Users/u/job/it,s (x)'", "JobFolder ~/job/it,s (x)"),
        ("'/c/Users/u/job/[id]'", "Unknown /c/Users/u/job/[id]"),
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

/// Which words with a drive in front the runtime of Git Bash rewrites for a program of Windows'
/// (`find_path_start_and_type` in its `msys2_path_conv.cc`).
#[test]
fn a_drive_that_git_bash_leaves_as_it_is_leads_nowhere() {
    let computer = Computer::new(PathForm::Windows);
    let drive = |word: &str| from_git_bash(word, computer.place());
    for c in ' '..='~' {
        let word = format!("/c/x{c}y");
        let left = r#"\`'"*?[]:;<>|"#.contains(c);
        assert_eq!(drive(&word), (!left).then(|| format!(r"c:\/x{c}y")), "{word}");
    }
    for word in ["/c/a@@b", "/c/~", "/c/a/~b", "/c/caf\u{e9}", "/c/a\tb", "/cd/a", "/1/a", "/"] {
        assert_eq!(drive(word), None, "{word:?}");
    }
    for (word, expected) in [("/c", r"c:\"), ("/C/a~/b@c", r"C:\/a~/b@c")] {
        assert_eq!(drive(word).as_deref(), Some(expected), "{word}");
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
        "'xy:a=/c/z'",
        "\"it's/x:y\"",
        "'xy:a?'",
        "'sub.:x'",
        "'HEAD:./a'",
        "'caf\u{e9}:a'",
        // Of the two folders that the `..` would leave only one is there.
        r"'sub:y\..\a'",
    ];
    let mut computer = Computer::new(PathForm::Windows);
    let at = |path: &str| spelled(PathForm::Windows, path);
    for name in ["sub/keys", "my\u{f03a}keys"] {
        computer.disk.link(&at(&format!("~/job/{name}")), &at("~/.ssh"));
    }
    computer.disk.add(&at("~/job/sub\u{f03a}x"));
    computer.disk.link(&at("~/job/my\u{f03a}key.exe"), &at("~/.ssh/id"));
    for (word, windows, git_bash) in rows {
        let mut expected = vec![format!("Read {windows}"), format!("Read {git_bash}")];
        expected.sort();
        expected.dedup();
        let mut found = computer.paths(&format!("cat {word}")).split_off(1);
        found.sort();
        assert_eq!(found, expected, "{word}");
    }
    assert!(computer.paths("cat my:key").contains(&"Read Credential ~/.ssh/id".to_owned()));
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

/// Another program may take it for every name that it fits. Git does not, and what the shell opens
/// for git has other characters in its name on the disk.
#[test]
fn a_pattern_opens_nothing_for_git() {
    let rows: &[(&str, &[&str])] = &[
        ("'*.rs'", &["JobFolder ~/job/\u{f02a}.rs"]),
        ("'sub/a?.rs'", &["JobFolder ~/job/sub/a\u{f03f}.rs"]),
        ("'**/*.rs'", &["JobFolder ~/job/\u{f02a}\u{f02a}/\u{f02a}.rs"]),
        ("':!*.rs'", &["JobFolder ~/job", "JobFolder ~/job/\u{f03a}!\u{f02a}.rs"]),
        ("'../*'", &["Elsewhere ~/\u{f02a}"]),
        ("'keys/*'", &["Credential ~/.ssh/\u{f02a}"]),
        ("a > 'sub/*'", &["JobFolder ~/job/a", "JobFolder ~/job/sub/\u{f02a}"]),
        // Git Bash changes no pattern, though it would change `sub/a=b:c`.
        ("'sub/a=b:*'", &["JobFolder ~/job/sub/a=b", "JobFolder ~/job/sub/a=b\u{f03a}\u{f02a}"]),
        // What nobody can say of any word, nobody can say of a pattern.
        ("'/c/Users/u/job/*'", &["Unknown /c/Users/u/job/*"]),
        ("'C:/Users/u/job/*'", &["Unknown ~/job/*"]),
        ("'caf\u{e9}*'", &["Unknown caf\u{e9}*"]),
    ];
    let mut computer = Computer::new(PathForm::Windows);
    let at = |path: &str| spelled(PathForm::Windows, path);
    computer.disk.link(&at("~/job/keys"), &at("~/.ssh"));
    let classes = |line: &str| {
        let found = computer.paths(line).into_iter().skip(1);
        found.map(|fact| fact.split_once(' ').unwrap().1.to_owned()).collect::<Vec<_>>()
    };
    for (word, expected) in rows {
        let line = format!("git diff main {word}");
        assert_eq!(classes(&line)[1..], **expected, "{word}");
    }
    let another = "git status && cat '*.rs'";
    assert_eq!(computer.last_path(another), "Read Unknown *.rs", "another program");
    assert_eq!(classes("git -C 'a*' status"), [""; 0], "a folder of git's");
    let linux = Computer::new(PathForm::Linux);
    assert_eq!(linux.last_path("git diff main 'sub/*'"), "Read JobFolder ~/job/sub/*");
}

#[test]
fn a_name_that_nothing_has_stands_for_one_with_an_ending_to_git_bash() {
    let (id, keys) = ("Read Credential ~/.ssh/id", "Read Credential ~/.ssh");
    // The first is where the name leads for every program.
    let rows: &[(&str, &[&str])] = &[
        ("key", &["Read JobFolder ~/job/key", id]),
        ("note", &["Read JobFolder ~/job/note", id]),
        ("keys", &["Read JobFolder ~/job/keys", keys]),
        ("keys/id", &["Read JobFolder ~/job/keys/id", id]),
        // A link to nothing yet leads where it says, and there the same holds.
        ("gone", &["Read Elsewhere ~/other/gone"]),
        ("next", &["Read Elsewhere ~/other/key", id]),
        ("late", &["Read JobFolder ~/job/late", "Read Elsewhere ~/other/new"]),
        ("later", &["Read JobFolder ~/job/later", "Read JobFolder ~/job/soon", id]),
        (
            "two/keys/id",
            &["Read JobFolder ~/job/two/keys/id", "Read Elsewhere ~/other/keys/id", id],
        ),
        ("ring", &["Read JobFolder ~/job/ring", "Read JobFolder ~/job/round"]),
        // A plain file, and a shortcut, which tells where it leads.
        ("app", &["Read JobFolder ~/job/app", "Read JobFolder ~/job/app.exe"]),
        ("memo", &["Read JobFolder ~/job/memo", "Read JobFolder ~/job/memo.lnk", id]),
        // What has the name itself comes first, and with another ending it is another name.
        ("a", &["Read JobFolder ~/job/a"]),
        ("key.exe", &[id]),
        ("other", &["Read JobFolder ~/job/other"]),
    ];
    for form in FORMS {
        let mut computer = Computer::new(form);
        let at = |path: &str| spelled(form, path);
        for (link, target) in [
            ("~/job/key.exe", "~/.ssh/id"),
            ("~/job/note.lnk", "~/.ssh/id"),
            ("~/job/keys.lnk", "~/.ssh"),
            ("~/job/a.exe", "~/.ssh/id"),
            ("~/job/gone", "~/other/gone"),
            ("~/job/next", "~/other/key"),
            ("~/job/late.lnk", "~/other/new"),
            ("~/job/later.lnk", "~/job/soon"),
            ("~/job/soon.exe", "~/.ssh/id"),
            ("~/job/two.lnk", "~/other"),
            ("~/other/keys.lnk", "~/.ssh"),
            ("~/job/ring.lnk", "~/job/round"),
            ("~/job/round.lnk", "~/job/ring"),
            ("~/other/key.exe", "~/.ssh/id"),
            ("~/job/other.cmd", "~/.ssh/id"),
        ] {
            computer.disk.link(&at(link), &at(target));
        }
        computer.disk.add(&at("~/job/app.exe")).add(&at("~/job/memo.lnk"));
        let memo = format!(r"\\?\{}", at("~/job/memo.lnk"));
        computer.disk.shortcuts.insert(memo, at("~/.ssh/id"));
        for (word, expected) in rows {
            // Elsewhere a name is that name alone.
            let expected = if form == PathForm::Windows { expected } else { &expected[..1] };
            let mut expected = expected.to_vec();
            expected.sort_unstable();
            let mut found = computer.paths(&format!("cat {word}")).split_off(1);
            found.sort();
            assert_eq!(found, expected, "{word} in {form:?}");
        }
        // Whoever goes to such a folder may be in either of the two.
        let expected =
            if form == PathForm::Windows { "Unknown id" } else { "JobFolder ~/job/keys/id" };
        assert_eq!(computer.last_path("cd ./keys && cat id"), format!("Read {expected}"));
    }
}

#[test]
fn a_name_that_leads_through_more_links_than_are_followed_is_unknown() {
    let mut computer = Computer::new(PathForm::Windows);
    let at = |path: String| spelled(PathForm::Windows, &path);
    for n in 0..20 {
        computer.disk.link(&at(format!("~/job/n{n}.lnk")), &at(format!("~/job/n{}", n + 1)));
    }
    // The name itself and fifteen links.
    let found = computer.paths("cat n5");
    assert!(found.contains(&"Read JobFolder ~/job/n20".to_owned()), "{found:?}");
    assert!(!found.iter().any(|fact| fact.contains("Unknown")), "{found:?}");
    assert_eq!(computer.paths("cat n4"), [HERE, "Read Unknown n4"]);
}

#[test]
fn a_dot_dot_leaves_no_folder_that_has_a_name_of_its_own_in_git_bash() {
    let computer = |form: PathForm, names: &[(&str, &str)]| {
        let mut computer = Computer::new(form);
        for path in ["~/git/usr/bin/msys-2.0.dll", "~/job/tmp/x"] {
            computer.disk.add(&spelled(form, path));
        }
        computer.disk.link(&spelled(form, "~/TMP~1"), &spelled(form, "~/job/tmp"));
        for (name, path) in names {
            computer.set(name, &spelled(form, path));
        }
        computer
    };
    let rows = [
        // The folder that Git Bash is installed in, the one with its programs and the temporary
        // one.
        ("cd ~/git && cat c/x", "Elsewhere ~/git/c/x", false),
        ("cd ~/git/usr && cat ../c/x", "Elsewhere ~/git/c/x", false),
        ("cd ~/git/usr/bin && cat ../x", "Elsewhere ~/git/usr/x", false),
        ("cd ./tmp && cat ../a", "JobFolder ~/job/a", false),
        ("cd ./tmp/x && cat ../../a", "JobFolder ~/job/a", false),
        // A full path has no other name, and neither has what lies in those folders.
        ("cat ~/git/c/x", "Elsewhere ~/git/c/x", true),
        ("cd ~/git/usr && cat x", "Elsewhere ~/git/usr/x", true),
        ("cd ~/git/usr/bin && cat x", "Elsewhere ~/git/usr/bin/x", true),
        ("cd ./tmp/x && cat ../y", "JobFolder ~/job/tmp/y", true),
        ("cd ./sub && cat ../a", "JobFolder ~/job/a", true),
    ];
    let windows = computer(PathForm::Windows, &[("TMP", "~/job/tmp")]);
    let linux = computer(PathForm::Linux, &[("TMP", "~/job/tmp")]);
    for (line, there, is_known) in rows {
        let word = line.rsplit(' ').next().unwrap();
        let expected = if is_known { there.to_owned() } else { format!("Unknown {word}") };
        assert_eq!(windows.last_path(line), format!("Read {expected}"), "{line}");
        assert_eq!(linux.last_path(line), format!("Read {there}"), "{line}");
    }
    // Windows takes the first of the three that is set, and it may be another name of the folder.
    let (this, other) = ("~/job/tmp", "~/other");
    for (names, is_tmp) in [
        (&[("TEMP", this)][..], true),
        (&[("TEMP", "~/TMP~1")], true),
        (&[("USERPROFILE", this)], true),
        (&[("TMP", this), ("TEMP", other)], true),
        (&[("TMP", other), ("TEMP", this)], false),
        (&[("TEMP", other), ("USERPROFILE", this)], false),
        (&[], false),
    ] {
        let found = computer(PathForm::Windows, names).last_path("cd ./tmp && cat ../a");
        assert_eq!(found.contains("Unknown"), is_tmp, "{names:?}: {found}");
    }
    let mut odd = Computer::new(PathForm::Windows);
    odd.set("TMP", "tmp");
    assert_eq!(odd.last_path("cd ./sub && cat ../a"), "Read Unknown ../a", "one nobody can find");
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
