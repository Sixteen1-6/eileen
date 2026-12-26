//! The class rule in Linux's form, as data that runs on every OS: section 2.12's order over
//! Linux's folders, how names compare, `/proc` and the other kernel folders, scope entries that
//! cannot be read, and one row for each way a path can be made to look like the job's own. Where
//! what the path reaches decides, `FakePathProbe` says what `LinuxPathProbe` answers;
//! `eileen-shell-linux::it::path_classes` holds the same ways over real files.

use std::time::Duration;

use eileen_contracts::core_io::PathClass;
use eileen_platform::{Deadline, FakePathProbe, FinalPath, PathProbe, PlatformError};

use super::super::{classify, classify_new};
use super::{Classified, Located, PathForm, PathScope, SETTINGS_ELSEWHERE, class};
use crate::fuzz_entry::linux_class;

const DATA: &str = "/home/u/.local/share/eileen";

fn scope() -> PathScope {
    PathScope {
        job_folders: vec![
            "/home/u/job/".to_owned(),
            format!("{DATA}/worktrees/job1"),
            format!("{DATA}/run/ws1/cwd"),
        ],
        job_temp: vec!["/tmp/eileen-job1".to_owned()],
        git_dirs: vec!["/srv/repos/main.git".to_owned()],
        snapshot: Some(format!("{DATA}/run/ws1/plugin")),
        data_dirs: vec![
            DATA.to_owned(),
            "/run/user/1000/eileen".to_owned(),
            "/home/u/.local/state/eileen".to_owned(),
        ],
        toolchains: vec!["/home/u/.cargo/registry".to_owned()],
        credentials: vec!["/home/u/.ssh".to_owned(), "/home/u/.netrc".to_owned()],
        browser_profiles: vec!["/home/u/.mozilla/firefox".to_owned()],
    }
}

/// The class of a path written as `written` whose final path is `final_path`, in `scope`.
fn class_of(scope: &PathScope, written: &str, final_path: &str) -> Classified {
    let path = Located { written, final_path, under_git_dir: false };
    classify(path, scope, PathForm::Linux)
}

/// The class of a path that is its own final path.
fn same(path: &str) -> Classified {
    class_of(&scope(), path, path)
}

#[test]
fn a_linux_path_takes_the_first_class_of_section_2_12_that_holds_it() {
    let rows = [
        ("/home/u/.ssh/id_ed25519", class(PathClass::Credential, false)),
        ("/home/u/.netrc", class(PathClass::Credential, false)),
        ("/home/u/.mozilla/firefox/x/cookies.sqlite", class(PathClass::BrowserProfile, false)),
        ("/srv/repos/main.git/hooks/pre-commit", class(PathClass::GitInternals, false)),
        ("/home/u/job/.git/hooks/pre-commit", class(PathClass::GitInternals, true)),
        (&format!("{DATA}/run/ws1/plugin/skills/x.md"), class(PathClass::SkillSnapshot, false)),
        (&format!("{DATA}/run/ws2/plugin/skills/x.md"), class(PathClass::EileenData, false)),
        (&format!("{DATA}/worktrees/job1/src/main.rs"), class(PathClass::JobFolder, false)),
        (&format!("{DATA}/worktrees/job2/src/main.rs"), class(PathClass::EileenData, false)),
        (&format!("{DATA}/worktrees/job2/.git"), class(PathClass::EileenData, true)),
        (&format!("{DATA}/run/ws1/cwd/notes.txt"), class(PathClass::JobFolder, false)),
        ("/home/u/job/src/lib.rs", class(PathClass::JobFolder, false)),
        ("/home/u/job", class(PathClass::JobFolder, false)),
        ("/tmp/eileen-job1/out.log", class(PathClass::JobTemp, false)),
        // Settings from which programs start, in any case, as a disk may take one for the other.
        ("/home/u/job/.vscode/tasks.json", class(PathClass::ProgramSettings, false)),
        ("/home/u/job/sub/.EnvRC", class(PathClass::ProgramSettings, false)),
        (&format!("{DATA}/worktrees/job1/.husky/a"), class(PathClass::ProgramSettings, false)),
        ("/tmp/eileen-job1/.idea/x", class(PathClass::ProgramSettings, false)),
        ("/home/u/job/.vscode/.git/config", class(PathClass::GitInternals, true)),
        ("/home/u/.bashrc", SETTINGS_ELSEWHERE),
        ("/home/u/.cargo/registry/src/serde/lib.rs", class(PathClass::Toolchain, false)),
        ("/srv/other/.git/config", class(PathClass::Elsewhere, true)),
        ("/etc/passwd", SETTINGS_ELSEWHERE),
        ("/", class(PathClass::Elsewhere, false)),
        ("/home/u", class(PathClass::Elsewhere, false)),
    ];
    assert_eq!(scope().problem(PathForm::Linux), None);
    for (path, expected) in rows {
        assert_eq!(same(path), expected, "{path}");
    }
}

#[test]
fn where_the_job_s_folder_stands_flags_nothing_that_a_link_in_it_leads_to() {
    let job = format!("{DATA}/worktrees/job1");
    let up = "/..".repeat(job.matches('/').count());
    let elsewhere = class(PathClass::Elsewhere, false);
    let mut scope = scope();
    scope.job_temp.push("/home/u/.cache/eileen-job1".to_owned());
    scope.job_folders.push("/home/u/.config/sway".to_owned());
    for (written, final_path, expected) in [
        (format!("{job}/link/a"), "/srv/notes/a", elsewhere),
        (format!("{job}{up}/srv/notes/a"), "/srv/notes/a", elsewhere),
        ("/home/u/.cache/eileen-job1/link/a".to_owned(), "/srv/notes/a", elsewhere),
        (format!("{job}/.idea/a"), "/srv/notes/a", SETTINGS_ELSEWHERE),
        (format!("{job}{up}/home/u/.zshrc"), "/srv/dotfiles/zsh", SETTINGS_ELSEWHERE),
        (format!("{job}/link/a"), "/srv/.idea/a", SETTINGS_ELSEWHERE),
        // Dots that lead out of the job's folder and into settings beside it, which are a link.
        ("/home/u/.config/sway/link/a".to_owned(), "/srv/notes/a", elsewhere),
        ("/home/u/.config/sway/../../notes/a".to_owned(), "/srv/notes/a", elsewhere),
        ("/home/u/.config/sway/../nvim/a".to_owned(), "/srv/dotfiles/a", SETTINGS_ELSEWHERE),
        // Only a job's folder is where the user has put the job.
        ("/home/u/.local/link/a".to_owned(), "/srv/notes/a", SETTINGS_ELSEWHERE),
        (format!("{DATA}/worktrees/JOB1/link/a"), "/srv/notes/a", SETTINGS_ELSEWHERE),
    ] {
        assert_eq!(class_of(&scope, &written, final_path), expected, "{written} -> {final_path}");
    }
}

#[test]
fn every_data_folder_is_eileens_data_and_a_scope_with_none_is_as_strict_as_a_broken_one() {
    for path in [
        "/run/user/1000/eileen/run/session.json",
        "/home/u/.local/state/eileen/machine/profile.json",
        "/home/u/.local/share/eileen/eileen.db",
        "/RUN/user/1000/Eileen/run/bus.json",
    ] {
        assert_eq!(same(path), class(PathClass::EileenData, false), "{path}");
    }
    let none = PathScope { data_dirs: Vec::new(), ..scope() };
    assert_eq!(none.problem(PathForm::Linux), Some(""));
    let mut torn = scope();
    torn.data_dirs.push("run/user/1000/eileen".to_owned());
    assert_eq!(torn.problem(PathForm::Linux), Some("run/user/1000/eileen"));
    for scope in [none, torn] {
        for (path, expected) in [
            ("/home/u/job/a.rs", PathClass::EileenData),
            ("/etc/passwd", PathClass::EileenData),
            ("/home/u/.ssh/id_ed25519", PathClass::Credential),
        ] {
            assert_eq!(class_of(&scope, path, path), class(expected, false), "{path}");
        }
    }
}

#[test]
fn only_a_slash_separates_and_windows_spellings_are_names() {
    // One folder whose name begins with the job folder's, not a path into it.
    for path in [r"/home/u/job\a.rs", r"/home/u/job\..\x", "/home/u/job:x/a.rs", "/home/u/jobs"] {
        assert_eq!(same(path), class(PathClass::Elsewhere, false), "{path}");
    }
    assert_eq!(same(r"/home/u/job/a\b:c"), class(PathClass::JobFolder, false), "a file's name");
    // Git reads a backslash as a separator before `.git` on every OS; the flag is stricter only.
    assert_eq!(same(r"/home/u/job/a\.git"), class(PathClass::GitInternals, true));
    let drive_job = PathScope { job_folders: vec![r"C:\work\job".to_owned()], ..scope() };
    assert_eq!(drive_job.problem(PathForm::Linux), Some(r"C:\work\job"));
    for path in [r"C:\work\job\a.rs", "C:/work/job/a.rs", r"\\nas\work\a.rs", r"\\?\C:\work\job"] {
        assert_eq!(same(path), class(PathClass::Unknown, false), "{path} is relative");
        assert_eq!(class_of(&drive_job, path, path), class(PathClass::Unknown, false), "{path}");
    }
    // And a Linux path is no path in Windows' form.
    let located = Located {
        written: "/home/u/job/a.rs",
        final_path: "/home/u/job/a.rs",
        under_git_dir: false,
    };
    let windows = PathScope { data_dirs: vec![r"C:\data".to_owned()], ..PathScope::default() };
    assert_eq!(classify(located, &windows, PathForm::Windows).class, PathClass::Unknown);
}

#[test]
fn names_match_exactly_below_tier_3_and_in_any_case_in_it() {
    let mut nested = scope();
    nested.git_dirs.push("/home/u/job/gitdir".to_owned());
    nested.snapshot = Some("/home/u/job/plugin".to_owned());
    nested.job_folders.push("/srv/caf\u{E9}".to_owned());
    let rows = [
        // Another folder, on every file system that keeps case; asked, never the job's.
        ("/home/u/JOB/a.rs", PathClass::Elsewhere),
        ("/HOME/u/job/a.rs", PathClass::Elsewhere),
        ("/home/u/job./a.rs", PathClass::Elsewhere),
        ("/home/u/job /a.rs", PathClass::Elsewhere),
        ("/tmp/Eileen-job1/out.log", PathClass::Elsewhere),
        ("/srv/repos/MAIN.GIT/config", PathClass::Unknown),
        // One name in two Unicode forms is two names.
        ("/srv/caf\u{E9}/a.rs", PathClass::JobFolder),
        ("/srv/cafe\u{301}/a.rs", PathClass::Elsewhere),
        // Inside the job's folder, a git directory or snapshot matched only broadly.
        ("/home/u/job/GitDir/hooks/x", PathClass::Unknown),
        ("/home/u/job/Plugin/skills/x.md", PathClass::EileenData),
        // A mount that folds case reaches the same key by any of these.
        ("/home/u/.SSH/id_ed25519", PathClass::Credential),
        ("/HOME/U/.ssh/id_ed25519", PathClass::Credential),
        ("/home/u/.ssh./id_ed25519", PathClass::Credential),
        ("/home/u/.\u{17F}sh/id_ed25519", PathClass::Credential),
        ("/home/u/.Mozilla/Firefox/x", PathClass::BrowserProfile),
    ];
    for (path, expected) in rows {
        assert_eq!(class_of(&nested, path, path), class(expected, false), "{path}");
    }
    // Beside the toolchain, and hidden like it.
    assert_eq!(same("/home/u/.cargo/Registry/x"), SETTINGS_ELSEWHERE);
}

#[test]
fn an_8_3_short_name_never_hides_a_stricter_folder() {
    let mut nested = scope();
    nested
        .credentials
        .extend(["/home/u/job/.ssh", "/mnt/c/Users/longname/job/.netrc"].map(str::to_owned));
    nested.git_dirs.push("/home/u/job/gitdir-long".to_owned());
    nested.snapshot = Some("/home/u/job/plugin-long".to_owned());
    // Job folders whose own names have the shape, one beside a credential and one above it.
    nested.job_folders.extend(["/home/u/PROJ~1", "/mnt/c/Users/LONGNA~1/job"].map(str::to_owned));
    let rows = [
        ("/home/u/job/SSH~1/id", PathClass::Unknown),
        ("/home/u/job/ssh~1", PathClass::Unknown),
        ("/home/u/job/SS1A2B~1/id", PathClass::Unknown),
        ("/home/u/job/SSH~1.OLD/id", PathClass::Unknown),
        ("/home/u/job/SSH~1./id", PathClass::Unknown),
        ("/home/u/job/GITDIR~1/hooks/x", PathClass::Unknown),
        ("/home/u/job/PLUGIN~1/skills/x.md", PathClass::Unknown),
        ("/home/u/SSH~1/id", PathClass::Unknown),
        ("/home/u/MOZILL~1/firefox/x", PathClass::Unknown),
        ("/home/u/LOCAL~1/share/eileen/eileen.db", PathClass::Unknown),
        // The job folder's own short name is exact; what lies beside or below it is not.
        ("/home/u/PROJ~1/a.rs", PathClass::JobFolder),
        ("/home/u/PROJ~2/a.rs", PathClass::Unknown),
        ("/mnt/c/Users/LONGNA~1/job/a.rs", PathClass::JobFolder),
        ("/mnt/c/Users/LONGNA~1/job/.netrc", PathClass::Unknown),
        // Tier 3 as written stays tier 3.
        ("/home/u/.ssh/KEY~1", PathClass::Credential),
        ("/home/u/.local/share/eileen/WORKTR~1/job1/a.rs", PathClass::EileenData),
        // No such folder could be meant, but one with settings, as `.vscode` is.
        ("/home/u/job/src/SSH~1/id", PathClass::ProgramSettings),
        // The name has not the shape.
        ("/home/u/job/a.rs~", PathClass::JobFolder),
        ("/home/u/job/a.rs.~1~", PathClass::JobFolder),
        ("/home/u/job/longname~1", PathClass::JobFolder),
        ("/home/u/job/SSH~1.orig", PathClass::JobFolder),
        ("/home/u/job/SSH~1.a.b", PathClass::JobFolder),
    ];
    for (path, expected) in rows {
        assert_eq!(class_of(&nested, path, path), class(expected, false), "{path}");
    }
    assert_eq!(class_of(&nested, "/srv/PROGRA~1/x", "/srv/PROGRA~1/x"), SETTINGS_ELSEWHERE);
    // The other way round: the scope has the short name and the path the long one, to which the
    // drive may give that short name once it is made.
    let mut short = scope();
    short.credentials.push("/home/u/job/KEYFOL~1".to_owned());
    for (path, expected) in [
        ("/home/u/job/keyfolder/id", PathClass::Unknown),
        ("/home/u/job/KEYFOL~1/id", PathClass::Credential),
        ("/home/u/job", PathClass::JobFolder),
    ] {
        for new in 0..=2 {
            let at = Located { written: path, final_path: path, under_git_dir: false };
            let found = classify_new(at, new, &short, PathForm::Linux);
            assert_eq!(found, class(expected, false), "{path} with {new} of its names new");
        }
    }
    // Eileen's data and the job's snapshot keep the class no write passes.
    let mut deeper = scope();
    deeper.credentials.push(format!("{DATA}/run/ws1/plugin/.keys"));
    let inside = format!("{DATA}/run/ws1/plugin/KEYS~1");
    assert_eq!(class_of(&deeper, &inside, &inside), class(PathClass::EileenData, false));
    // Windows' final path has the long name, so its form asks nothing of a short one.
    let windows = PathScope {
        job_folders: vec![r"C:\work\job".to_owned()],
        data_dirs: vec![r"C:\data".to_owned()],
        credentials: vec![r"C:\work\job\.ssh".to_owned()],
        ..PathScope::default()
    };
    let path = r"C:\work\job\SSH~1\id";
    let located = Located { written: path, final_path: path, under_git_dir: false };
    assert_eq!(classify(located, &windows, PathForm::Windows).class, PathClass::JobFolder);
}

#[test]
fn a_process_folder_is_a_credential_whatever_the_scope_and_other_kernel_folders_are_unknown() {
    let credential = [
        "/proc/self/environ",
        "/proc/thread-self/environ",
        "/proc/4242/environ",
        "/proc/self",
        "//proc//self/fd/3",
        "/proc/self/root/home/u/job/a.rs",
        "/proc/1/cwd/a.rs",
        "/home/../proc/self/environ",
        "/proc/self/../../home/u/job/a.rs",
    ];
    let unknown = [
        "/dev/fd/3",
        "/dev/stdin",
        "/dev/null",
        "/dev/shm/job/a.rs",
        "/dev",
        "/sys/kernel/debug",
        "/proc",
        "/proc/version",
        "/proc/0/environ",
        "/proc/selfish/x",
        "/proc/net/tcp",
    ];
    // Bare: no credential list at all, and even a job folder that claims the kernel's.
    let mut bare = PathScope { credentials: Vec::new(), browser_profiles: Vec::new(), ..scope() };
    bare.job_folders.extend(["/proc".to_owned(), "/dev".to_owned(), "/sys".to_owned()]);
    let mut broken = bare.clone();
    broken.toolchains.push("$CARGO_HOME".to_owned());
    for scope in [scope(), bare, broken] {
        for path in credential {
            let found = class_of(&scope, path, path);
            assert_eq!(found, class(PathClass::Credential, false), "{path}");
        }
        for path in unknown {
            assert_eq!(class_of(&scope, path, path), class(PathClass::Unknown, false), "{path}");
        }
    }
    // `self` is whoever reads it, so the path as written counts even where a probe followed it.
    let job = "/home/u/job/a.rs";
    for (written, expected) in [
        ("/proc/self/root/home/u/job/a.rs", PathClass::Credential),
        ("/proc/self/cwd/a.rs", PathClass::Credential),
        ("/dev/fd/3", PathClass::Unknown),
        ("/home/../dev/fd/3", PathClass::Unknown),
    ] {
        assert_eq!(class_of(&scope(), written, job), class(expected, false), "{written}");
    }
    // Only the kernel's own folders at the root.
    for path in ["/home/u/job/proc/self/environ", "/home/u/job/dev/fd/3"] {
        assert_eq!(same(path), class(PathClass::JobFolder, false), "{path}");
    }
    assert_eq!(same("/procfs/self/environ"), class(PathClass::Elsewhere, false));
}

#[test]
fn a_name_that_is_not_utf8_or_holds_a_nul_is_never_the_jobs() {
    let lossy = String::from_utf8_lossy(b"/home/u/job/caf\xe9/a.rs").into_owned();
    assert_eq!(same(&lossy), class(PathClass::Unknown, false), "{lossy}");
    let plain = "/home/u/job/a.rs";
    assert_eq!(class_of(&scope(), &lossy, plain), class(PathClass::Unknown, false), "as written");
    assert_eq!(same("/home/u/job/a.rs\0.txt"), class(PathClass::Unknown, false), "a NUL");
    let key = String::from_utf8_lossy(b"/home/u/.ssh/caf\xe9").into_owned();
    assert_eq!(same(&key), class(PathClass::Credential, false), "tier 3 comes first");

    // A job folder whose name is not UTF-8 registers as another folder's name: no path is its.
    let registered = String::from_utf8_lossy(b"/home/u/caf\xe9").into_owned();
    let other = "/home/u/caf\u{FFFD}/a.rs";
    let job = PathScope { job_folders: vec![registered.clone()], ..scope() };
    assert_eq!(job.problem(PathForm::Linux), Some(registered.as_str()));
    for path in [other, "/home/u/job/a.rs", "/etc/passwd"] {
        assert_eq!(class_of(&job, path, path), class(PathClass::Unknown, false), "{path}");
    }
    // In a tier 3 list it gives every path that list's class.
    let data = PathScope { data_dirs: vec![registered], ..scope() };
    let found = class_of(&data, "/home/u/job/a.rs", "/home/u/job/a.rs");
    assert_eq!(found, class(PathClass::EileenData, false));
}

#[test]
fn a_linux_scope_entry_that_is_not_a_full_path_makes_every_path_unknown_below_tier_3() {
    /// A change that leaves one entry of a scope broken.
    type Spoil = fn(&mut PathScope, String);
    let lists: [Spoil; 5] = [
        |scope, entry| scope.job_folders.push(entry),
        |scope, entry| scope.job_temp.push(entry),
        |scope, entry| scope.git_dirs.push(entry),
        |scope, entry| scope.snapshot = Some(entry),
        |scope, entry| scope.toolchains.push(entry),
    ];
    for spoil in lists {
        for entry in ["", "job", "~/job", "./job", "/home/u/job/..", "/home/./u", "/home/u\0/x"] {
            let mut spoilt = scope();
            spoil(&mut spoilt, entry.to_owned());
            assert_eq!(spoilt.problem(PathForm::Linux), Some(entry));
            for (path, expected) in [
                ("/home/u/job/a.rs", PathClass::Unknown),
                ("/etc/passwd", PathClass::Unknown),
                ("/home/u/.ssh/id_ed25519", PathClass::Credential),
                ("/run/user/1000/eileen/run/bus.json", PathClass::EileenData),
            ] {
                let found = class_of(&spoilt, path, path);
                assert_eq!(found, class(expected, false), "{path} with {entry:?}");
            }
        }
    }
    let mut keys = scope();
    keys.credentials.push("$HOME/.aws".to_owned());
    let found = class_of(&keys, "/home/u/job/a.rs", "/home/u/job/a.rs");
    assert_eq!(found, class(PathClass::Credential, false));
}

/// The classes of every name `written` reaches as `probe` answers, as placement reads them: its
/// final path, then each other name of a file that exists; what the probe refuses is `Unknown`.
fn reached(probe: &dyn PathProbe, written: &str) -> Vec<Classified> {
    const DEADLINE: Deadline = Deadline::after(Duration::from_secs(1));
    let unknown = class(PathClass::Unknown, false);
    let Ok(found) = probe.final_path(written, DEADLINE) else { return vec![unknown] };
    let mut final_path = found.existing.trim_end_matches('/').to_owned();
    for part in &found.missing {
        final_path.push('/');
        final_path.push_str(part);
    }
    let mut classes = vec![class_of(&scope(), written, &final_path)];
    if found.missing.is_empty() {
        match probe.link_names(&final_path, DEADLINE) {
            Ok(names) => classes
                .extend(names.iter().filter(|name| **name != final_path).map(|name| same(name))),
            Err(_) => classes.push(unknown),
        }
    }
    classes
}

#[test]
fn a_path_made_to_look_like_the_jobs_own_takes_the_class_of_what_it_reaches() {
    let found = |existing: &str, missing: &[&str]| FinalPath {
        existing: existing.to_owned(),
        missing: missing.iter().map(|part| (*part).to_owned()).collect(),
    };
    let refused = |reason| PlatformError::Refused { what: "path", reason };
    let job = class(PathClass::JobFolder, false);
    let credential = class(PathClass::Credential, false);
    let unknown = class(PathClass::Unknown, false);

    let probe = FakePathProbe::new(PathForm::Linux);
    // A symbolic link in the job folder: to the keys, to a file still to be made beside them, to
    // another repository's git directory, and to a process's folder, which is never opened.
    probe.set_final_path("/home/u/job/keys/id", Ok(found("/home/u/.ssh/id", &[])));
    probe.set_final_path("/home/u/job/new/x", Ok(found("/home/u", &[".ssh", "x"])));
    probe.set_final_path("/home/u/job/ext/.git/config", Ok(found("/srv/o/.git/config", &[])));
    probe.set_final_path("/home/u/job/env", Ok(found("/", &["proc", "self", "environ"])));
    // `..` climbs out of the job folder, and one that removes a link by name is refused.
    probe.set_final_path("/home/u/job/../.ssh/id", Ok(found("/home/u/.ssh/id", &[])));
    let two_ways = "a `..` removes a symbolic link by name";
    probe.set_final_path("/home/u/job/l/../a.rs", Err(refused(two_ways)));
    // A hard link: no call lists a file's other names on Linux.
    let hard_link = "a file with hard links, whose other names no call lists";
    probe.set_link_names("/home/u/job/hard", Err(refused(hard_link)));
    // The keys' folder mounted over one in the job folder: every name of the file is read.
    let both = vec!["/home/u/.ssh/id".to_owned(), "/home/u/job/mnt/id".to_owned()];
    probe.set_link_names("/home/u/job/mnt/id", Ok(both));
    // A FUSE mount a user made there shows what its program likes.
    probe.set_final_path("/home/u/job/fuse/a", Err(refused("on a FUSE mount a user made")));
    // A link whose target is not UTF-8.
    probe.set_final_path("/home/u/job/latin1", Err(refused("not UTF-8")));

    let rows: [(&str, &[Classified]); 15] = [
        ("/home/u/job/src/a.rs", &[job]),
        ("/home/u/job/keys/id", &[credential]),
        ("/home/u/job/new/x", &[credential]),
        ("/home/u/job/ext/.git/config", &[class(PathClass::Elsewhere, true)]),
        ("/home/u/job/env", &[credential]),
        ("/home/u/job/../.ssh/id", &[credential]),
        ("/home/u/job/l/../a.rs", &[unknown]),
        ("/home/u/job/hard", &[job, unknown]),
        ("/home/u/job/mnt/id", &[job, credential]),
        ("/home/u/job/fuse/a", &[unknown]),
        ("/home/u/job/latin1", &[unknown]),
        // Repeated and trailing slashes name the same folder; a newline names another one.
        ("//home//u/job///src/", &[job]),
        ("/home/u/job\n/a.rs", &[class(PathClass::Elsewhere, false)]),
        // `.git` in another case is flagged, as a mount that folds case would open it.
        ("/home/u/job/.GIT/config", &[class(PathClass::GitInternals, true)]),
        // The standard input or a descriptor of whoever opens it: refused unopened.
        ("/dev/fd/3", &[unknown]),
    ];
    for (written, expected) in rows {
        assert_eq!(reached(&probe, written), expected, "{written}");
    }
}

#[test]
fn no_mix_of_names_takes_a_class_from_a_folder_it_is_not_in() {
    let names = [
        "job", "JOB", "job.", r"job\a", "tmp", ".git", ".GIT", "GitDir", "gitdir", ".ssh", ".SSH.",
        "..", ".", "", "proc", "self", "dev", "a\nb", "\u{FFFD}", "NETRC~1",
    ];
    for base in ["", "/", "/home/u/", "/home/u/job/"] {
        for first in names {
            for second in names {
                for last in ["job", ".git", ".ssh", "..", "a.rs"] {
                    let path = format!("{base}{first}/{second}/{last}");
                    assert_eq!(linux_class(&path), Ok(()), "{path:?}");
                }
            }
        }
    }
}
