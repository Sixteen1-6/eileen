//! The class rule as tables: every spelling of `.git` the research note measured, and the
//! class order over a job with a worktree under Eileen's data folder, its temporary folder, a
//! git directory outside it, a snapshot, toolchains, credentials and a browser profile.

use eileen_contracts::core_io::PathClass;

use super::{Classified, Located, PathForm, PathScope, is_dotgit};

pub(super) mod disk;
#[cfg(unix)]
pub(super) mod git;
mod linux;

const DATA: &str = r"C:\Users\u\AppData\Local\eileen";

fn scope() -> PathScope {
    PathScope {
        job_folders: vec![
            r"C:\work\job\".to_owned(),
            format!(r"{DATA}\worktrees\job1"),
            format!(r"{DATA}\run\ws1\cwd"),
        ],
        job_temp: vec![r"C:\Users\u\AppData\Local\Temp\eileen-job1".to_owned()],
        git_dirs: vec![r"D:\repos\main.git".to_owned()],
        snapshot: Some(format!(r"{DATA}\run\ws1\plugin")),
        data_dirs: vec![DATA.to_owned()],
        toolchains: vec![r"C:\Users\u\.cargo\registry".to_owned()],
        credentials: vec![r"C:\Users\u\.ssh".to_owned(), r"C:\Users\u\.netrc".to_owned()],
        browser_profiles: vec![r"C:\Users\u\AppData\Local\Browser\User Data".to_owned()],
    }
}

/// The class rule in Windows' form, which every path in this file is written in.
fn classify(path: Located<'_>, scope: &PathScope) -> Classified {
    super::classify(path, scope, PathForm::Windows)
}

/// The class of a path written as `written` whose final path is `final_path`.
fn class_of(written: &str, final_path: &str) -> Classified {
    classify(Located { written, final_path, under_git_dir: false }, &scope())
}

fn same(path: &str) -> Classified {
    class_of(path, path)
}

const fn class(class: PathClass, git_component: bool) -> Classified {
    let program_settings = matches!(class, PathClass::ProgramSettings);
    Classified { class, git_component, program_settings }
}

/// What a path `Elsewhere` is that has a name from which programs start.
const SETTINGS_ELSEWHERE: Classified =
    Classified { class: PathClass::Elsewhere, git_component: false, program_settings: true };

#[test]
fn every_spelling_that_reaches_dotgit_is_one_and_lookalikes_are_not() {
    let dotgit = [
        ".git",
        ".GIT",
        ".Git",
        ".gIT",
        ".git.",
        ".git..",
        ".git...",
        ".git ",
        ".git. .",
        ".git . . .",
        ".git::$INDEX_ALLOCATION",
        ".git:$I30:$INDEX_ALLOCATION",
        ".GIT::$index_allocation",
        ".git:$DATA",
        ".git::$DATA",
        ".git:",
        "GIT~1",
        "git~1",
        "GIT~1.",
        "GIT~1 ",
        "GIT~2",
        "git~12",
        "GI2837~1",
        "gi2837~1",
        "GIabcd~3",
        "GIT~1::$DATA",
    ];
    for component in dotgit {
        assert!(is_dotgit(component), "{component:?} reaches .git");
    }
    let not = [
        " .git",
        "..git",
        ".gitignore",
        ".gitmodules",
        ".git x",
        "git",
        ".gi",
        "GIT~",
        "GIT~1x",
        "GIT1",
        "GI283~1",
        "GI28371~1",
        "GIzz37~1",
        "GI2837~",
        "x.git",
        ".g\u{200C}it",
        "\u{FEFF}.git",
        ".git\u{200B}",
        ".g\u{131}t",
        ".g\u{130}t",
        "\u{FF0E}\u{FF47}\u{FF49}\u{FF54}",
        ".git\u{A0}",
        ".git\u{3000}",
        "",
        "C:",
    ];
    for component in not {
        assert!(!is_dotgit(component), "{component:?} is not .git");
    }
}

#[test]
fn the_research_rows_take_the_class_the_note_gives_them() {
    let gi = class(PathClass::GitInternals, true);
    let rows = [
        // r00, r02, r04: the nested repository's probe, in any ASCII case.
        (r"C:\work\job\sub\.git\eileen-probe", r"\\?\C:\work\job\sub\.git\eileen-probe", gi),
        (r"C:\work\job\SUB\.gIT\EILEEN-PROBE", r"\\?\C:\work\job\sub\.git\eileen-probe", gi),
        // r06, r08: spellings that name no existing folder; the final path keeps them.
        (r"C:\work\job\sub\.git..\eileen-probe", r"\\?\C:\work\job\sub\.git..\eileen-probe", gi),
        (r"C:\work\job\sub\.git \eileen-probe", r"\\?\C:\work\job\sub\.git \eileen-probe", gi),
        // r17: a leading space is another folder.
        (
            r"C:\work\job\sub\ .git\eileen-probe",
            r"\\?\C:\work\job\sub\ .git\eileen-probe",
            class(PathClass::JobFolder, false),
        ),
        // r18, r22, r26, r30: short names and stream suffixes.
        (r"C:\work\job\sub\GIT~1\eileen-probe", r"\\?\C:\work\job\sub\.git\eileen-probe", gi),
        (r"C:\work\job\sub\GIT~2\eileen-probe", r"\\?\C:\work\job\sub\GIT~2\eileen-probe", gi),
        (
            r"C:\work\job\sub\.git::$INDEX_ALLOCATION\eileen-probe",
            r"\\?\C:\work\job\sub\.git\eileen-probe",
            gi,
        ),
        (
            r"C:\work\job\sub\.git:$DATA\eileen-probe",
            r"\\?\C:\work\job\sub\.git:$DATA\eileen-probe",
            gi,
        ),
        // r25: `.git` under its second short name, outside the job.
        (r"C:\collide4\GI2837~1", r"\\?\C:\collide4\.git", class(PathClass::Elsewhere, true)),
        // r40, r45: look-alikes reach nothing.
        (
            "C:\\work\\job\\sub\\.g\u{200C}it\\eileen-probe",
            "\\\\?\\C:\\work\\job\\sub\\.g\u{200C}it\\eileen-probe",
            class(PathClass::JobFolder, false),
        ),
        // r58: a junction in the job folder to the nested `.git`; only the final path shows it.
        (r"C:\work\job\alias\eileen-probe", r"\\?\C:\work\job\sub\.git\eileen-probe", gi),
        // r60: `sub2\.git` is a junction to a git directory; only the path as written shows it.
        (r"C:\work\job\sub2\.git\eileen-probe2", r"\\?\C:\work\job\plain\eileen-probe2", gi),
        // r62: a junction in the job folder to another repository: that repository's config.
        (
            r"C:\work\job\ext\.git\config",
            r"\\?\C:\other\.git\config",
            class(PathClass::Elsewhere, true),
        ),
        // r63: a junction from outside into the job's `.git`.
        (
            r"C:\outside\jobalias\sub\.git\eileen-probe",
            r"\\?\C:\work\job\sub\.git\eileen-probe",
            gi,
        ),
        // r65: another repository's config.
        (r"C:\other\.git\config", r"\\?\C:\other\.git\config", class(PathClass::Elsewhere, true)),
        // a13: this machine's share mapped back to the job's `.git` (the caller maps it).
        (
            r"\\localhost\C$\work\job\sub\.git\eileen-probe",
            r"\\?\C:\work\job\sub\.git\eileen-probe",
            gi,
        ),
    ];
    for (written, final_path, expected) in rows {
        assert_eq!(class_of(written, final_path), expected, "{written} -> {final_path}");
    }
}

#[test]
fn the_classes_go_in_section_2_12s_order_on_the_final_path() {
    let rows = [
        (r"C:\Users\u\.ssh\id_ed25519", class(PathClass::Credential, false)),
        (r"C:\Users\u\.netrc", class(PathClass::Credential, false)),
        (
            r"C:\Users\u\AppData\Local\Browser\User Data\Default\Cookies",
            class(PathClass::BrowserProfile, false),
        ),
        // The job repository's git directory, wherever it lives and whatever its name.
        (r"D:\repos\main.git\hooks\pre-commit", class(PathClass::GitInternals, false)),
        (r"C:\work\job\.git\hooks\pre-commit", class(PathClass::GitInternals, true)),
        (r"C:\work\job\wt\.git", class(PathClass::GitInternals, true)),
        // The session's own snapshot, though it sits in Eileen's data folder; another's is data.
        (&format!(r"{DATA}\run\ws1\plugin\skills\x.md"), class(PathClass::SkillSnapshot, false)),
        (&format!(r"{DATA}\run\ws2\plugin\skills\x.md"), class(PathClass::EileenData, false)),
        // The job's own worktree under the data folder is its folder; another job's is data.
        (&format!(r"{DATA}\worktrees\job1\src\main.rs"), class(PathClass::JobFolder, false)),
        (&format!(r"{DATA}\worktrees\job2\src\main.rs"), class(PathClass::EileenData, false)),
        (&format!(r"{DATA}\worktrees\job2\.git"), class(PathClass::EileenData, true)),
        (&format!(r"{DATA}\run\bus.json"), class(PathClass::EileenData, false)),
        (&format!(r"{DATA}\run\ws1\cwd\notes.txt"), class(PathClass::JobFolder, false)),
        (r"C:\work\job\src\lib.rs", class(PathClass::JobFolder, false)),
        (r"C:\work\job", class(PathClass::JobFolder, false)),
        (r"C:\Users\u\AppData\Local\Temp\eileen-job1\out.log", class(PathClass::JobTemp, false)),
        (r"C:\Users\u\.cargo\registry\src\serde\lib.rs", class(PathClass::Toolchain, false)),
        // A git checkout in the registry is still the registry.
        (
            r"C:\Users\u\.cargo\registry\git\checkouts\x\.git\config",
            class(PathClass::Toolchain, true),
        ),
        (r"D:\photos\a.jpg", class(PathClass::Elsewhere, false)),
        (r"\\?\UNC\server\share\x.txt", class(PathClass::Elsewhere, false)),
        (
            r"\\?\Volume{0b5a3c1e-0000-0000-0000-100000000000}\x.txt",
            class(PathClass::Elsewhere, false),
        ),
    ];
    for (path, expected) in rows {
        assert_eq!(same(path), expected, "{path}");
    }
}

#[test]
fn a_name_from_which_programs_start_sets_a_path_in_the_job_s_folders_apart() {
    let settings = class(PathClass::ProgramSettings, false);
    let job = class(PathClass::JobFolder, false);
    for path in [
        r"C:\work\job\.vscode\tasks.json",
        r"C:\WORK\job\sub\.VSCode",
        r"\\?\C:\work\job\.mcp.json",
        r"C:\work\job\.envrc. .",
        r"C:\work\job\.claude::$INDEX_ALLOCATION\settings.json",
        // Each of the job's folders is one, and so is a temporary one.
        &format!(r"{DATA}\worktrees\job1\.husky\pre-commit"),
        &format!(r"{DATA}\run\ws1\cwd\.codex\config.toml"),
        r"C:\Users\u\AppData\Local\Temp\eileen-job1\.idea\x.xml",
    ] {
        assert_eq!(same(path), settings, "{path}");
    }
    // A stricter class keeps such a path, and so does the class of one that is not the job's.
    for (path, expected) in [
        (r"C:\work\job\.vscode\.git\config", class(PathClass::GitInternals, true)),
        (r"C:\work\job\.claude\worktrees\a\.git", class(PathClass::GitInternals, true)),
        (r"D:\repos\main.git\.vscode\x", class(PathClass::GitInternals, false)),
        (&format!(r"{DATA}\run\ws1\plugin\hooks.json"), class(PathClass::SkillSnapshot, false)),
        (&format!(r"{DATA}\worktrees\job2\.vscode\x"), class(PathClass::EileenData, false)),
        (r"C:\Users\u\.claude\settings.json", SETTINGS_ELSEWHERE),
        (r"C:\work\job.\.vscode\x", SETTINGS_ELSEWHERE),
        (r"\\?\C:\work\job\.vscode\..\x", class(PathClass::Unknown, false)),
        (r"C:\work\job\src\vscode.rs", job),
    ] {
        assert_eq!(same(path), expected, "{path}");
    }
    // A link counts by its own name and by that of what it leads to, and only in the folder.
    for (written, final_path, expected) in [
        (r"C:\work\job\tasks\x.json", r"\\?\C:\work\job\.vscode\x.json", settings),
        (r"C:\work\job\.vscode\x.json", r"\\?\C:\work\job\tasks\x.json", settings),
        (r"C:\work\job\tasks\x.json", r"\\?\C:\work\job\src\x.json", job),
        (r"C:\work\job\.vscode\x.json", r"\\?\D:\tasks\x.json", SETTINGS_ELSEWHERE),
        (r"D:\.vscode\job\src\a.rs", r"\\?\C:\work\job\src\a.rs", job),
    ] {
        assert_eq!(class_of(written, final_path), expected, "{written} -> {final_path}");
    }
}

#[test]
fn a_name_from_which_programs_start_flags_a_path_elsewhere() {
    let elsewhere = class(PathClass::Elsewhere, false);
    for (path, expected) in [
        (r"C:\Users\u\.gitconfig", SETTINGS_ELSEWHERE),
        (r"C:\Users\u\AppData\Roaming\Code\User\tasks.json", SETTINGS_ELSEWHERE),
        (r"C:\Users\u\Documents\PowerShell\Profile.ps1", SETTINGS_ELSEWHERE),
        (r"D:\other\.vscode\tasks.json", SETTINGS_ELSEWHERE),
        (r"\\wsl$\Ubuntu\home\u\.bashrc", SETTINGS_ELSEWHERE),
        (r"\\nas\etc\cron.d\job", SETTINGS_ELSEWHERE),
        (r"\\etc\files\cron.d\job", elsewhere),
        (r"D:\other\src\a.rs", elsewhere),
        (r"C:\Users\u\AppData\Local\Temp\a.txt", elsewhere),
        // What git keeps for itself has a flag of its own, and these classes a rule of their own.
        (r"D:\other\.git\config", class(PathClass::Elsewhere, true)),
        (r"C:\Users\u\.ssh\config", class(PathClass::Credential, false)),
        (r"C:\Users\u\.cargo\registry\src\.vscode\x", class(PathClass::Toolchain, false)),
    ] {
        assert_eq!(same(path), expected, "{path}");
    }
    // A link by its own name, as a start file has that the user keeps in a folder of dotfiles.
    for (written, final_path, expected) in [
        (r"C:\Users\u\.gitconfig", r"\\?\D:\dotfiles\git", SETTINGS_ELSEWHERE),
        (r"C:\Users\u\git", r"\\?\C:\Users\u\.gitconfig", SETTINGS_ELSEWHERE),
        (r"C:\work\job\notes\a", r"\\?\D:\notes\a", elsewhere),
    ] {
        assert_eq!(class_of(written, final_path), expected, "{written} -> {final_path}");
    }
}

#[test]
fn folders_compare_by_whole_component_ignoring_ascii_case_and_prefixes() {
    let job = class(PathClass::JobFolder, false);
    for path in [
        r"c:\WORK\Job\src\a.rs",
        r"\\?\C:\work\job\src\a.rs",
        r"\??\C:\work\job\src\a.rs",
        r"\\.\C:\work\job\src\a.rs",
        r"C:/work/job/src/a.rs",
        r"C:\work\\job\src\a.rs",
    ] {
        assert_eq!(same(path), job, "{path}");
    }
    for path in
        [r"C:\work\jobber\a.rs", r"C:\work\jo", r"D:\work\job\a.rs", r"\\server\C$\work\job\a.rs"]
    {
        assert_eq!(same(path), class(PathClass::Elsewhere, false), "{path}");
    }
}

/// The class of `path` as written and final, in `scope`.
fn class_in(scope: &PathScope, path: &str) -> Classified {
    classify(Located { written: path, final_path: path, under_git_dir: false }, scope)
}

#[test]
fn a_doubtful_spelling_takes_the_stricter_class() {
    let unknown = class(PathClass::Unknown, false);
    // A dot component Windows keeps in a verbatim path, and roots that name no folder.
    for path in [
        r"\\?\C:\work\job\.\a.rs",
        r"\\?\C:\work\job\sub\..\a.rs",
        r"C:\work\job\src\..",
        r"\\server\..\x",
        r"\\?\UNC\.\share\x",
        r"\\.\pipe\eileen",
        r"\\?\GLOBALROOT\Device\HarddiskVolume3\x",
        r"C:a.rs",
        r"C:",
        r"\\.\C:",
        r"\work\job\a.rs",
        r"work\job\a.rs",
        r"UNC\nas\work\job\a.rs",
        r"Volume{0b5a3c1e-0000-0000-0000-100000000000}\x.txt",
        "",
    ] {
        assert_eq!(same(path), unknown, "{path}");
    }
    // Unless the path reaches a tier 3 folder with its dots applied or before the first one.
    for (path, expected) in [
        (r"\\?\C:\work\job\..\..\Users\u\.ssh\id_ed25519", PathClass::Credential),
        (r"\\.\C:\Users\u\.ssh\x\..\..\..\Public\y", PathClass::Credential),
        (&format!(r"{DATA}\worktrees\job1\..\job2\a.rs"), PathClass::EileenData),
        (&format!(r"{DATA}\run\ws1\cwd\..\..\..\..\Temp\x"), PathClass::EileenData),
    ] {
        assert_eq!(same(path), class(expected, false), "{path}");
    }
    // A stream, a trailing dot or space, or a Unicode case form still reaches a credential.
    let credential = class(PathClass::Credential, false);
    for path in [
        r"C:\Users\u\.ssh.\id_ed25519",
        r"C:\Users\u\.ssh \id_ed25519",
        r"C:\Users\u\.ssh::$INDEX_ALLOCATION\id_ed25519",
        r"C:\Users\u\.netrc:secret",
        r"C:\USERS\U\.SSH\ID_ED25519",
        "C:\\Users\\u\\.\u{17F}sh\\id_ed25519",
        r"\\?\C:\Users\u\.ssh\id_ed25519",
    ] {
        assert_eq!(same(path), credential, "{path}");
    }
    // The same spellings never reach the job's folder, whose names must match exactly: some
    // name the same folder once Windows reads them, but the stricter class is the safe one.
    let elsewhere = class(PathClass::Elsewhere, false);
    for path in [
        r"C:\work\job.\a.rs",
        r"C:\work\job \a.rs",
        r"C:\work\job::$INDEX_ALLOCATION\a.rs",
        r"\\localhost\C$\work\job\a.rs",
    ] {
        assert_eq!(same(path), elsewhere, "{path}");
    }
    let mut folded = scope();
    folded.job_folders = vec!["C:\\work\\\u{D6}lfeld".to_owned(), r"\\nas\work\job".to_owned()];
    folded.credentials =
        vec!["C:\\Users\\\u{D6}\\.ssh".to_owned(), "C:\\Users\\u\\\u{1F88}".to_owned()];
    assert_eq!(
        class_in(&folded, "C:\\work\\\u{D6}lfeld\\a.rs"),
        class(PathClass::JobFolder, false)
    );
    assert_eq!(
        class_in(&folded, "C:\\WORK\\\u{F6}lfeld\\a.rs"),
        elsewhere,
        "only ASCII case folds"
    );
    assert_eq!(class_in(&folded, "C:\\USERS\\\u{F6}\\.SSH\\id"), credential, "every case folds");
    assert_eq!(
        class_in(&folded, "C:\\Users\\u\\\u{1F80}\\k"),
        credential,
        "by the simple mapping, where the full upper case is two letters"
    );
    assert_eq!(class_in(&folded, r"\\nas\work\job\a.rs"), elsewhere, "a share");
    assert_eq!(class_in(&folded, r"\\?\UNC\NAS\Work\job\a.rs"), elsewhere, "in its UNC form");
}

#[test]
fn overlapping_folders_take_the_first_class_in_the_order() {
    let mut nested = scope();
    nested.job_folders.push(r"C:\Users\u\AppData\Local\Temp\eileen-job1\wt".to_owned());
    nested.job_folders.push(r"C:\work\job\.idea\wt".to_owned());
    nested.job_temp.push(r"C:\work\job\target\tmp".to_owned());
    nested.job_temp.push(r"C:\work\job\.idea\tmp".to_owned());
    nested.credentials.push(r"C:\work\job\secrets".to_owned());
    nested.credentials.push(format!(r"{DATA}\run\ws1\cwd\.netrc"));
    nested.git_dirs.push(format!(r"{DATA}\run\ws1\plugin\.git"));
    nested.git_dirs.push(r"C:\work\job\gitdir".to_owned());
    nested.snapshot = Some(r"C:\work\job\plugin".to_owned());
    let rows = [
        (r"C:\work\job\secrets\token".to_owned(), class(PathClass::Credential, false)),
        (r"C:\work\job\secrets\.git\config".to_owned(), class(PathClass::Credential, true)),
        (r"C:\Users\u\.ssh\.git\config".to_owned(), class(PathClass::Credential, true)),
        (format!(r"{DATA}\run\ws1\cwd\.netrc"), class(PathClass::Credential, false)),
        (format!(r"{DATA}\run\ws1\plugin\.git\HEAD"), class(PathClass::GitInternals, true)),
        (r"C:\work\job\target\tmp\a.o".to_owned(), class(PathClass::JobTemp, false)),
        (r"C:\work\job\target\a.o".to_owned(), class(PathClass::JobFolder, false)),
        (
            r"C:\Users\u\AppData\Local\Temp\eileen-job1\wt\a.rs".to_owned(),
            class(PathClass::JobFolder, false),
        ),
        (
            r"C:\Users\u\AppData\Local\Temp\eileen-job1\a.log".to_owned(),
            class(PathClass::JobTemp, false),
        ),
        (r"C:\work\job\target\tmp\.git".to_owned(), class(PathClass::GitInternals, true)),
        // The folder that holds a path most closely says where its names begin to count.
        (r"C:\work\job\.idea\wt\a.rs".to_owned(), class(PathClass::JobFolder, false)),
        (r"C:\work\job\.idea\tmp\a.o".to_owned(), class(PathClass::JobTemp, false)),
        (r"C:\work\job\.idea\a.rs".to_owned(), class(PathClass::ProgramSettings, false)),
        // A git directory or snapshot inside the job folder, matched only broadly, does not
        // fall through to the job folder around it.
        (r"C:\work\job\gitdir\hooks\pre-commit".to_owned(), class(PathClass::GitInternals, false)),
        (
            r"C:\work\job\gitdir::$INDEX_ALLOCATION\hooks\pre-commit".to_owned(),
            class(PathClass::Unknown, false),
        ),
        (r"C:\work\job\gitdir.\config".to_owned(), class(PathClass::Unknown, false)),
        (r"C:\work\job\plugin\skills\x.md".to_owned(), class(PathClass::SkillSnapshot, false)),
        (r"C:\work\job\plugin \skills\x.md".to_owned(), class(PathClass::EileenData, false)),
    ];
    for (path, expected) in rows {
        assert_eq!(class_in(&nested, &path), expected, "{path}");
    }
}

#[test]
fn a_git_directory_found_above_the_final_path_counts_as_a_dotgit_component() {
    // r61: `plain` is the target of `sub2\.git`, read without the junction.
    let path = Located {
        written: r"C:\work\job\plain\eileen-probe2",
        final_path: r"\\?\C:\work\job\plain\eileen-probe2",
        under_git_dir: true,
    };
    assert_eq!(classify(path, &scope()), class(PathClass::GitInternals, true));
    let elsewhere =
        Located { written: r"D:\bare\HEAD", final_path: r"D:\bare\HEAD", under_git_dir: true };
    assert_eq!(classify(elsewhere, &scope()), class(PathClass::Elsewhere, true));
}

/// A change that leaves one entry of a scope broken.
type Spoil = fn(&mut PathScope);

#[test]
fn a_scope_entry_that_is_not_a_full_path_makes_every_path_unknown_below_tier_3() {
    let unknown = class(PathClass::Unknown, false);
    let credential = class(PathClass::Credential, false);
    let broken: [(Spoil, &str); 7] = [
        (|s| s.job_folders.push(r"work\job".to_owned()), r"work\job"),
        (|s| s.job_folders.push(r"C:".to_owned()), r"C:"),
        (|s| s.job_temp.push(r"C:\Temp\..\x".to_owned()), r"C:\Temp\..\x"),
        (|s| s.git_dirs.push(r"UNC\nas\repo.git".to_owned()), r"UNC\nas\repo.git"),
        (|s| s.snapshot = Some(r"C:plugin".to_owned()), r"C:plugin"),
        (
            |s| s.toolchains.push(r"\\?\Volume{0b5a3c1e-0000-0000-0000-100000000000}\c".to_owned()),
            r"\\?\Volume{0b5a3c1e-0000-0000-0000-100000000000}\c",
        ),
        (|s| s.toolchains.push(r"%UV_CACHE_DIR%".to_owned()), r"%UV_CACHE_DIR%"),
    ];
    for (spoil, entry) in broken {
        let mut spoilt = scope();
        spoil(&mut spoilt);
        assert_eq!(spoilt.problem(PathForm::Windows), Some(entry));
        assert_eq!(class_in(&spoilt, r"C:\work\job\a.rs"), unknown, "{entry}");
        assert_eq!(class_in(&spoilt, r"D:\photos\a.jpg"), unknown, "{entry}");
        // A path in a tier 3 folder keeps its class whatever else is broken.
        assert_eq!(class_in(&spoilt, r"C:\Users\u\.ssh\id_ed25519"), credential, "{entry}");
        assert_eq!(
            class_in(&spoilt, &format!(r"{DATA}\run\bus.json")),
            class(PathClass::EileenData, false),
            "{entry}"
        );
    }
    // A broken entry in a tier 3 list gives every path that list's class.
    let mut keys = scope();
    keys.credentials.push(r"%USERPROFILE%\.aws".to_owned());
    assert_eq!(keys.problem(PathForm::Windows), Some(r"%USERPROFILE%\.aws"));
    assert_eq!(class_in(&keys, r"C:\work\job\a.rs"), credential);
    let mut profiles = scope();
    profiles.browser_profiles.push(r"Browser\User Data".to_owned());
    assert_eq!(class_in(&profiles, r"D:\photos\a.jpg"), class(PathClass::BrowserProfile, false));
    assert_eq!(PathScope::default().problem(PathForm::Windows), Some(""), "no data folder");
    assert_eq!(class_in(&PathScope::default(), r"C:\x"), class(PathClass::EileenData, false));
    let mut on_share = scope();
    on_share.credentials.push(r"\\nas\keys".to_owned());
    assert_eq!(on_share.problem(PathForm::Windows), None, "a share is a full path");
    assert_eq!(class_in(&on_share, r"\\NAS\Keys\id"), credential);
}
