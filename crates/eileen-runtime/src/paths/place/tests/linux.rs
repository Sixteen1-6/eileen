//! Placing in Linux's form, over a disk of `/` paths: a worker's file in its own job folder is
//! the job's, and every way a path can be made to look like one is not. The same rules over
//! real files, with Linux's own probe, are `eileen-shell-linux`'s (`it::path_places`).

use std::collections::BTreeMap;

use eileen_contracts::core_io::PathFact;
use eileen_platform::FinalPath;

use super::{
    DEADLINE, Disk, FakePathProbe, MAX_DEPTH, PathAccess, PathClass, PathForm, PathProbe,
    PathScope, Place, PlatformError, place, tool_facts,
};

const JOB: &str = "/home/u/job";

fn scope() -> PathScope {
    PathScope {
        job_folders: vec![JOB.to_owned()],
        job_temp: vec!["/tmp/job".to_owned()],
        git_dirs: vec!["/home/u/job/.git".to_owned()],
        snapshot: None,
        data_dirs: vec!["/home/u/.local/share/eileen".to_owned()],
        toolchains: Vec::new(),
        credentials: vec!["/home/u/.ssh".to_owned()],
        browser_profiles: Vec::new(),
    }
}

/// Two names that differ in case alone, and a home.
fn env() -> BTreeMap<String, String> {
    let pairs = [("HOME", "/home/u"), ("JOB", JOB), ("job", "/etc")];
    pairs.map(|(name, value)| (name.to_owned(), value.to_owned())).into()
}

fn disk() -> Disk {
    let mut disk = Disk::new(PathForm::Linux);
    disk.add("/home/u/job/src/main.rs").git_dir("/home/u/job/.git").add("/home/u/.ssh/id");
    disk
}

/// Each name `text` reaches from `cwd`, as its class, its git flag and its canonical path.
fn placed_from(
    probe: &dyn PathProbe,
    cwd: &str,
    env: &BTreeMap<String, String>,
    text: &str,
) -> Vec<(PathClass, bool, String)> {
    let scope = scope();
    let at = Place { form: PathForm::Linux, cwd, env, scope: &scope };
    let all = place(text, at, probe, DEADLINE);
    all.into_iter().map(|one| (one.class, one.git_component, one.canonical)).collect()
}

fn placed(probe: &dyn PathProbe, text: &str) -> Vec<(PathClass, bool, String)> {
    placed_from(probe, JOB, &env(), text)
}

fn one(class: PathClass, canonical: &str) -> Vec<(PathClass, bool, String)> {
    vec![(class, false, canonical.to_owned())]
}

#[test]
fn a_write_into_the_jobs_own_folder_is_one_fact_the_core_passes() {
    let (disk, scope, env) = (disk(), scope(), env());
    let at = Place { form: PathForm::Linux, cwd: JOB, env: &env, scope: &scope };
    let rows = [
        // The file S1's Claude job asks to write, as the CLI names it and by a relative name.
        ("/home/u/job/hello.txt", "/home/u/job/hello.txt"),
        ("hello.txt", "/home/u/job/hello.txt"),
        ("new/folder/a.txt", "/home/u/job/new/folder/a.txt"),
        ("./src//main.rs", "/home/u/job/src/main.rs"),
        ("src/../b.txt", "/home/u/job/b.txt"),
        // A dot or a blank at the end of a name is part of it.
        ("notes./a.", "/home/u/job/notes./a."),
        ("notes /a", "/home/u/job/notes /a"),
    ];
    for (text, canonical) in rows {
        let input = serde_json::json!({ "file_path": text, "content": "hi" });
        let facts = tool_facts("Write", &input, at, &disk, DEADLINE);
        let [PathFact { arg, class, access, canonical: found, git_component, .. }] =
            facts.as_slice()
        else {
            panic!("{text}: one fact, not {facts:?}");
        };
        assert_eq!((arg.as_str(), *access), ("file_path", PathAccess::Write), "{text}");
        assert_eq!((*class, *git_component), (PathClass::JobFolder, false), "{text}");
        assert_eq!(found.get(), canonical, "{text}");
    }
    let folder = tool_facts("Grep", &serde_json::json!({ "pattern": "x" }), at, &disk, DEADLINE);
    assert_eq!(folder.first().map(|fact| fact.class), Some(PathClass::JobFolder), "{folder:?}");
}

#[test]
fn a_path_anywhere_else_is_never_the_jobs() {
    use PathClass::{Credential, EileenData, Elsewhere, JobTemp};

    let mut disk = disk();
    disk.link("/home/u/job/keys", "/home/u/.ssh").add("/etc/passwd").add("/host/share");
    disk.link("/home/u/job/env", "/proc/self/environ");
    let rows = [
        ("/home/u/.ssh/id", Credential, "/home/u/.ssh/id"),
        ("../.ssh/authorized_keys", Credential, "/home/u/.ssh/authorized_keys"),
        ("keys/id", Credential, "/home/u/.ssh/id"),
        ("/proc/self/environ", Credential, "/proc/self/environ"),
        ("env", Credential, "/proc/self/environ"),
        ("/home/u/.local/share/eileen/run", EileenData, "/home/u/.local/share/eileen/run"),
        ("/etc/passwd", Elsewhere, "/etc/passwd"),
        ("../../../etc/passwd", Elsewhere, "/etc/passwd"),
        ("/home/u/JOB/a", Elsewhere, "/home/u/JOB/a"),
        ("/home/u/job2/a", Elsewhere, "/home/u/job2/a"),
        ("/home/u/job\\a", Elsewhere, "/home/u/job\\a"),
        // Two slashes start no share here.
        ("//host/share/a", Elsewhere, "/host/share/a"),
        ("/", Elsewhere, "/"),
        ("/tmp/job/a", JobTemp, "/tmp/job/a"),
    ];
    for (text, class, canonical) in rows {
        assert_eq!(placed(&disk, text), one(class, canonical), "{text}");
    }
    assert!(disk.calls.lock().unwrap().iter().all(|(call, _)| *call != "share"), "no share");
    // Nor when the probe leaves both in the full path.
    let keeps = FakePathProbe::new(PathForm::Linux);
    placed(&keeps, "//home/u/job/a");
    assert!(keeps.calls().iter().all(|(call, _)| *call != "share"), "no share asked about");
}

#[test]
fn only_a_name_that_is_there_may_be_a_short_one() {
    let unknown = |canonical: &str| one(PathClass::Unknown, canonical);
    let jobs = |canonical: &str| one(PathClass::JobFolder, canonical);
    let mut disk = disk();
    disk.add("/home/u/job/HEAD~2").add("/home/u/job/KEYS~1/id").add("/home/u/LOCAL~1/share");
    disk.link("/home/u/job/next", "/home/u/job/KEYS~2");
    let rows = [
        // The job's `.git` lies beside these, so a short name there may be its own.
        ("HEAD~1", jobs("/home/u/job/HEAD~1")),
        ("HEAD~1/a", jobs("/home/u/job/HEAD~1/a")),
        ("next", jobs("/home/u/job/KEYS~2")),
        ("HEAD~2", unknown("/home/u/job/HEAD~2")),
        ("KEYS~1/new", unknown("/home/u/job/KEYS~1/new")),
        // What is below a short name that is there is missing under the long one too.
        ("../LOCAL~1/share/eileen/x", unknown("/home/u/LOCAL~1/share/eileen/x")),
        ("../LOCAL~2/share/eileen/x", one(PathClass::Elsewhere, "/home/u/LOCAL~2/share/eileen/x")),
        // Those that git itself takes for `.git` stay so.
        ("GIT~1", vec![(PathClass::GitInternals, true, "/home/u/job/GIT~1".to_owned())]),
    ];
    for (text, expected) in rows {
        assert_eq!(placed(&disk, text), expected, "{text}");
    }
}

#[test]
fn a_path_linux_cannot_read_one_way_is_unknown_and_never_opened() {
    let rows = ["", "a\0b", "/home/u/job/a\0b", "/dev/null", "/sys/x", "/proc/1/../x", "a "];
    for text in rows {
        let disk = disk();
        let classes: Vec<_> = placed(&disk, text).into_iter().map(|name| name.0).collect();
        assert_eq!(classes, [PathClass::Unknown], "{text:?}");
        assert_eq!(disk.opened(), Vec::<String>::new(), "{text:?} was opened");
    }
    for cwd in ["", "job", r"C:\job"] {
        let disk = disk();
        let found = placed_from(&disk, cwd, &env(), "a.txt");
        assert_eq!(found, one(PathClass::Unknown, "a.txt"), "from {cwd:?}");
        assert_eq!(disk.opened(), Vec::<String>::new(), "from {cwd:?}");
    }
}

#[test]
fn a_path_the_cli_would_trim_is_unknown_and_never_opened() {
    // Each character JavaScript's `trim` removes that a path can be made to start with.
    let blanks =
        ["\t", "\n", "\u{b}", "\u{c}", "\r", " ", "\u{a0}", "\u{1680}", "\u{2000}", "\u{200a}"];
    let more = ["\u{2028}", "\u{2029}", "\u{202f}", "\u{205f}", "\u{3000}", "\u{feff}"];
    for blank in blanks.into_iter().chain(more) {
        for path in ["/home/u/.ssh/id", "~/.ssh/id", "$HOME/.ssh/id", "/home/u/job/a", "a"] {
            for text in [format!("{blank}{path}"), format!("{path}{blank}")] {
                let disk = disk();
                assert_eq!(placed(&disk, &text), one(PathClass::Unknown, &text), "{text:?}");
                assert_eq!(disk.opened(), Vec::<String>::new(), "{text:?} was opened");
            }
        }
    }
    let within = "/home/u/job/a \u{a0}b";
    assert_eq!(placed(&disk(), within), one(PathClass::JobFolder, within), "a blank within");
}

#[test]
fn windows_spellings_are_names_in_the_working_folder() {
    for text in [r"C:\Users\u\.ssh\id", r"\\host\share\a", r"\\?\C:\a", r"\Windows\a", "C:a"] {
        let canonical = format!("{JOB}/{text}");
        assert_eq!(placed(&disk(), text), one(PathClass::JobFolder, &canonical), "{text}");
    }
}

#[test]
fn a_variable_is_looked_up_in_its_own_case_and_the_home_is_home_alone() {
    let disk = disk();
    let expanded = |env: &BTreeMap<String, String>, text: &str| {
        let mut found = placed_from(&disk, JOB, env, text);
        // The text as written names a file in the working folder.
        found.retain(|(_, _, canonical)| !canonical.contains(text));
        found.into_iter().map(|(class, _, canonical)| (class, canonical)).collect::<Vec<_>>()
    };
    let env = env();
    let job = || (PathClass::JobFolder, "/home/u/job/a".to_owned());
    let etc = || (PathClass::Elsewhere, "/etc/a".to_owned());
    let key = || (PathClass::Credential, "/home/u/.ssh/id".to_owned());
    assert_eq!(expanded(&env, "$JOB/a"), [job()]);
    assert_eq!(expanded(&env, "$job/a"), [etc()]);
    assert_eq!(expanded(&env, "${job}/a"), [etc()]);
    assert_eq!(expanded(&env, "%job%/a"), [etc()]);
    for text in ["~/.ssh/id", "$HOME/.ssh/id"] {
        assert_eq!(expanded(&env, text), [key()], "{text}");
    }
    let unknown = |text: &str| {
        let names = placed(&disk, text);
        names.contains(&(PathClass::Unknown, false, text.to_owned()))
    };
    assert!(unknown("$home/a"), "no variable of that case");
    // `USERPROFILE` is a variable like any other: it moves no home.
    let moved = BTreeMap::from([("USERPROFILE".to_owned(), JOB.to_owned())]);
    let names = placed_from(&disk, JOB, &moved, "~/a");
    assert!(names.contains(&(PathClass::Unknown, false, "~/a".to_owned())), "{names:?}");
}

#[test]
fn a_git_directory_is_found_from_its_folders_and_a_linked_head_counts() {
    let mut disk = disk();
    disk.git_dir("/home/u/job/bare").git_dir("/srv/bare").link("/home/u/job/gd", "/srv/bare");
    let hook = |path: &str| (PathClass::GitInternals, true, path.to_owned());
    assert_eq!(placed(&disk, "bare/hooks/a"), [hook("/home/u/job/bare/hooks/a")]);
    assert_eq!(placed(&disk, "bare"), [hook("/home/u/job/bare")]);
    assert_eq!(placed(&disk, ".git/hooks/a"), [hook("/home/u/job/.git/hooks/a")]);
    let elsewhere = (PathClass::Elsewhere, true, "/srv/bare/config".to_owned());
    assert_eq!(placed(&disk, "gd/config"), [elsewhere]);

    // git takes a `HEAD` that links to a branch with no file of its own.
    disk.add("/home/u/job/old/objects").add("/home/u/job/old/refs/heads");
    assert_eq!(placed(&disk, "old/config"), one(PathClass::JobFolder, "/home/u/job/old/config"));
    disk.link("/home/u/job/old/HEAD", "/home/u/job/old/refs/heads/main");
    assert_eq!(placed(&disk, "old/config"), [hook("/home/u/job/old/config")]);
}

#[test]
fn a_files_other_names_and_a_desktop_entrys_target_are_placed_too() {
    let mut disk = disk();
    disk.add("/home/u/job/a.txt").names.insert(
        "/home/u/job/a.txt".to_owned(),
        vec!["/home/u/job/a.txt".to_owned(), "/home/u/.ssh/id".to_owned()],
    );
    let key = (PathClass::Credential, false, "/home/u/.ssh/id".to_owned());
    let mut both = one(PathClass::JobFolder, "/home/u/job/a.txt");
    both.push(key.clone());
    assert_eq!(placed(&disk, "a.txt"), both);

    let entries = [("keys.desktop", "/home/u/.ssh/id"), ("up.desktop", "../.ssh/id")];
    for (name, target) in entries {
        let path = format!("{JOB}/{name}");
        disk.add(&path).shortcuts.insert(path, target.to_owned());
        assert!(placed(&disk, name).contains(&key), "{name}");
    }
    let refused = FakePathProbe::new(PathForm::Linux);
    refused.set_shortcut_target(
        "/home/u/job/x.desktop",
        Err(PlatformError::Refused { what: "desktop entry", reason: "test" }),
    );
    let absent = |path: &str| {
        let folder = FinalPath { existing: path.to_owned(), missing: vec!["HEAD".to_owned()] };
        refused.set_final_path(&format!("{}/HEAD", path.trim_end_matches('/')), Ok(folder));
    };
    ["/", "/home", "/home/u", JOB, "/home/u/job/x.desktop"].into_iter().for_each(absent);
    let mut found = one(PathClass::JobFolder, "/home/u/job/x.desktop");
    found.extend(one(PathClass::Unknown, "/home/u/job/x.desktop"));
    assert_eq!(placed(&refused, "x.desktop"), found);
}

#[test]
fn a_path_deeper_than_the_walk_is_unknown() {
    let deep = |n| format!("{JOB}/{}", vec!["d"; n].join("/"));
    let class = |path: &str| placed(&disk(), path).first().map(|name| name.0);
    assert_eq!(class(&deep(MAX_DEPTH - 3)), Some(PathClass::JobFolder), "at the limit");
    assert_eq!(class(&deep(MAX_DEPTH - 2)), Some(PathClass::Unknown), "past it");
}
