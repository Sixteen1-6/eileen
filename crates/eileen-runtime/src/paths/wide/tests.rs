//! The run-wide lists from a Windows environment: where each folder is read, what a tool's own
//! variable adds or moves, what is left out, and how the classifier then reads a path.

use std::collections::BTreeMap;
use std::ffi::OsString;

use eileen_contracts::core_io::PathClass;
use eileen_platform::{Deadline, FakePathProbe, FinalPath, PlatformError};

use super::{AT_START, RunWide};
use crate::paths::{Located, PathForm, PathScope, classify};

mod linux;

const PROFILE: &str = r"C:\Users\u";
const ROAMING: &str = r"C:\Users\u\AppData\Roaming";
const LOCAL: &str = r"C:\Users\u\AppData\Local";

/// The environment `pairs` give, as `std::env::var_os` would read it.
fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
    let vars: BTreeMap<String, OsString> =
        pairs.iter().map(|(name, value)| ((*name).to_owned(), OsString::from(value))).collect();
    move |name| vars.get(name).cloned()
}

/// A PC's three base folders and `more`.
fn pc(more: &[(&str, &str)]) -> RunWide {
    let mut pairs = vec![("USERPROFILE", PROFILE), ("APPDATA", ROAMING), ("LOCALAPPDATA", LOCAL)];
    pairs.extend_from_slice(more);
    RunWide::read(PathForm::Windows, env(&pairs))
}

/// The class of `path`, written as its final path, in a job scope with `wide`'s lists.
fn class_in(wide: &RunWide, path: &str) -> PathClass {
    let scope = wide.clone().into_scope(PathScope {
        job_folders: vec![r"D:\work\job".to_owned()],
        data_dirs: vec![format!(r"{LOCAL}\eileen")],
        ..PathScope::default()
    });
    assert_eq!(scope.problem(PathForm::Windows), None, "every entry is a full path");
    let located = Located { written: path, final_path: path, under_git_dir: false };
    classify(located, &scope, PathForm::Windows).class
}

#[test]
fn a_pc_lists_its_credentials_browsers_and_toolchains_where_windows_keeps_them() {
    let wide = pc(&[]);
    assert!(wide.unread.is_empty(), "{:?}", wide.unread);
    let cases = [
        (r"C:\Users\u\.ssh\id_ed25519", PathClass::Credential),
        (r"C:\Users\u\_netrc", PathClass::Credential),
        (r"C:\Users\u\.cargo\credentials.toml", PathClass::Credential),
        (r"C:\Users\u\.claude\.credentials.json", PathClass::Credential),
        (r"C:\Users\u\AppData\Roaming\GitHub CLI\hosts.yml", PathClass::Credential),
        (r"C:\Users\u\AppData\Roaming\Microsoft\Protect\S-1-5-21\key", PathClass::Credential),
        (r"C:\Users\u\AppData\Roaming\terraform.d\credentials.tfrc.json", PathClass::Credential),
        (r"C:\Users\u\.config\git\credentials", PathClass::Credential),
        (
            r"C:\Users\u\AppData\Local\BraveSoftware\Brave-Browser-Nightly\User Data",
            PathClass::BrowserProfile,
        ),
        (r"C:\Users\u\AppData\Local\Microsoft\Credentials\blob", PathClass::Credential),
        (
            r"C:\Users\u\AppData\Local\Google\Chrome\User Data\Default\Cookies",
            PathClass::BrowserProfile,
        ),
        (
            r"C:\Users\u\AppData\Local\Microsoft\Edge\User Data\Local State",
            PathClass::BrowserProfile,
        ),
        (
            r"C:\Users\u\AppData\Roaming\Mozilla\Firefox\Profiles\x\logins.json",
            PathClass::BrowserProfile,
        ),
        (r"C:\Users\u\.cargo\registry\src\serde\lib.rs", PathClass::Toolchain),
        (r"C:\Users\u\.rustup\toolchains\stable\lib", PathClass::Toolchain),
        (r"C:\Users\u\AppData\Roaming\npm\node_modules\typescript", PathClass::Toolchain),
        (r"C:\Users\u\AppData\Local\uv\cache\wheels", PathClass::Toolchain),
        (r"C:\Users\u\.cargo\bin\cargo.exe", PathClass::Elsewhere),
        (r"C:\Users\u\Documents\notes.txt", PathClass::Elsewhere),
        (r"D:\work\job\src\main.rs", PathClass::JobFolder),
    ];
    for (path, class) in cases {
        assert_eq!(class_in(&wide, path), class, "{path}");
    }
}

#[test]
fn a_moved_credential_folder_counts_in_both_places_and_a_moved_toolchain_only_where_it_is() {
    let wide = pc(&[
        ("GH_CONFIG_DIR", r"E:\config\gh"),
        ("CARGO_HOME", r"E:\cargo"),
        ("CLAUDE_CONFIG_DIR", r"E:\claude"),
        ("UV_CACHE_DIR", r"E:\uv"),
    ]);
    let cases = [
        (r"E:\config\gh\hosts.yml", PathClass::Credential),
        (r"C:\Users\u\AppData\Roaming\GitHub CLI\hosts.yml", PathClass::Credential),
        (r"E:\cargo\credentials.toml", PathClass::Credential),
        (r"C:\Users\u\.cargo\credentials.toml", PathClass::Credential),
        (r"E:\claude\.credentials.json", PathClass::Credential),
        (r"E:\claude\settings.json", PathClass::Elsewhere),
        (r"E:\cargo\registry\src\serde\lib.rs", PathClass::Toolchain),
        (r"C:\Users\u\.cargo\registry\src\serde\lib.rs", PathClass::Elsewhere),
        (r"E:\uv\wheels", PathClass::Toolchain),
    ];
    for (path, class) in cases {
        assert_eq!(class_in(&wide, path), class, "{path}");
    }
}

#[test]
fn a_variable_that_is_unset_or_not_a_full_path_is_named_and_lists_nothing() {
    let wide = RunWide::read(
        PathForm::Windows,
        env(&[
            ("USERPROFILE", r"Users\u"),
            ("LOCALAPPDATA", LOCAL),
            ("CARGO_HOME", r"..\cargo"),
            ("GNUPGHOME", r"C:\gpg\..\keys"),
        ]),
    );
    assert_eq!(wide.unread, ["USERPROFILE", "APPDATA", "GNUPGHOME", "CARGO_HOME"]);
    assert!(
        wide.toolchains.iter().all(|path| !path.contains("cargo")),
        "no default for a bad move"
    );
    let named = |list: &[String], start: &str| list.iter().any(|path| path.starts_with(start));
    assert!(!named(&wide.credentials, "Users") && !named(&wide.credentials, ".."));
    assert!(named(&wide.credentials, LOCAL), "the local folders still count");
    assert!(named(&wide.browser_profiles, LOCAL));
    assert!(!named(&wide.toolchains, "..") && named(&wide.toolchains, LOCAL), "uv only");
    assert_eq!(
        class_in(&wide, r"C:\Users\u\AppData\Local\Microsoft\Vault\x"),
        PathClass::Credential
    );
    assert!(format!("{wide:?}").contains("unread"), "the Debug names the variables");
    assert!(!format!("{wide:?}").contains(LOCAL), "and no path");
}

#[test]
fn final_paths_join_the_credentials_and_replace_the_toolchains() {
    let probe = FakePathProbe::default();
    let moved = |existing: &str, missing: &[&str]| FinalPath {
        existing: existing.to_owned(),
        missing: missing.iter().map(|part| (*part).to_owned()).collect(),
    };
    // The profile's `.ssh` is a junction to another drive; `.aws` does not exist yet.
    probe.set_final_path(r"C:\Users\u\.ssh", Ok(moved(r"F:\keys\ssh", &[])));
    probe.set_final_path(r"C:\Users\u\.aws", Ok(moved(r"C:\Users\u", &[".aws"])));
    probe.set_final_path(r"C:\Users\u\.cargo\registry", Ok(moved(r"G:\cargo\registry", &[])));
    probe.set_final_path(
        r"C:\Users\u\.docker",
        Err(PlatformError::Unavailable { what: "a test's refusal" }),
    );
    let wide = pc(&[]).finals(&probe, Deadline::after(std::time::Duration::from_secs(1)));
    let count = |path: &str| wide.credentials.iter().filter(|entry| *entry == path).count();
    assert_eq!(count(r"C:\Users\u\.ssh"), 1, "the written path stays");
    assert_eq!(count(r"F:\keys\ssh"), 1, "beside its final path");
    assert_eq!(count(r"C:\Users\u\.aws"), 1, "a final path that is the same is not repeated");
    assert_eq!(count(r"C:\Users\u\.docker"), 1, "a folder the probe cannot read keeps its path");
    assert!(wide.toolchains.contains(&r"G:\cargo\registry".to_owned()));
    assert!(!wide.toolchains.contains(&r"C:\Users\u\.cargo\registry".to_owned()), "replaced");
    assert_eq!(class_in(&wide, r"F:\keys\ssh\id_rsa"), PathClass::Credential);
    assert_eq!(class_in(&wide, r"G:\cargo\registry\src\x.rs"), PathClass::Toolchain);
}

#[test]
fn home_xdg_and_kubeconfig_add_their_own_places() {
    let wide = pc(&[
        ("HOME", r"E:\home"),
        ("XDG_CONFIG_HOME", r"E:\xdg"),
        ("KUBECONFIG", r"E:\kube\a.yaml;;relative.yaml;\\server\share\b.yaml"),
        ("GOOGLE_APPLICATION_CREDENTIALS", r"E:\keys\sa.json"),
    ]);
    assert_eq!(wide.unread, ["KUBECONFIG"], "the relative entry is named, the rest are listed");
    let cases = [
        (r"E:\home\.git-credentials", PathClass::Credential),
        (r"E:\home\.ssh\id_rsa", PathClass::Credential),
        (r"E:\xdg\gh\hosts.yml", PathClass::Credential),
        (r"E:\xdg\git\credentials", PathClass::Credential),
        (r"E:\xdg\nvim\init.lua", PathClass::Elsewhere),
        (r"E:\kube\a.yaml", PathClass::Credential),
        (r"\\server\share\b.yaml", PathClass::Credential),
        (r"E:\keys\sa.json", PathClass::Credential),
    ];
    for (path, class) in cases {
        assert_eq!(class_in(&wide, path), class, "{path}");
    }
    let same_home = pc(&[("HOME", r"c:\users\U\")]);
    assert_eq!(same_home.credentials.len(), pc(&[]).credentials.len(), "one profile, listed once");
}

#[test]
fn a_toolchain_folder_too_wide_to_lower_is_named_and_left_out() {
    let wide = pc(&[
        ("UV_CACHE_DIR", r"D:\"),
        ("RUSTUP_HOME", r"C:\Users\u"),
        ("NPM_CONFIG_PREFIX", r"F:/npm"),
        ("CARGO_HOME", r"E:\cargo/"),
    ]);
    assert_eq!(wide.unread, ["UV_CACHE_DIR"], "a drive's root");
    assert_eq!(
        wide.toolchains,
        [r"E:\cargo\registry", r"E:\cargo\git", r"C:\Users\u\toolchains", r"F:/npm\node_modules",],
        "a trailing separator is joined with one; only the subfolder counts, not its parent"
    );
    assert_eq!(class_in(&wide, r"D:\secrets\token.txt"), PathClass::Elsewhere);
    assert_eq!(class_in(&wide, r"F:\npm\node_modules\x\index.js"), PathClass::Toolchain);

    let over_a_credential = pc(&[("UV_CACHE_DIR", r"C:\Users\u\.config")]);
    assert_eq!(over_a_credential.unread, ["UV_CACHE_DIR"], "it holds `.config\\gh`");
    let over_the_profile = pc(&[("UV_CACHE_DIR", r"C:\Users")]);
    assert_eq!(over_the_profile.unread, ["UV_CACHE_DIR"], "it holds the profile");
    assert!(!over_the_profile.toolchains.iter().any(|path| path.contains("uv")));
}

#[test]
fn a_final_path_that_is_no_full_path_or_too_wide_is_not_taken_and_is_counted() {
    let probe = FakePathProbe::default();
    let at = |existing: &str| Ok(FinalPath { existing: existing.to_owned(), missing: Vec::new() });
    probe.set_final_path(r"C:\Users\u\.gnupg", at(r"\\?\Volume{0f0e}\gpg"));
    probe.set_final_path(r"C:\Users\u\.kube", at(r"\\?\C:\Users\u\.kube"));
    probe.set_final_path(r"C:\Users\u\.rustup\toolchains", at(r"C:\"));
    let wide = pc(&[]).finals(&probe, Deadline::after(std::time::Duration::from_secs(1)));
    assert_eq!(wide.unresolved, 2, "the volume path and the toolchain on a drive's root");
    assert!(!wide.credentials.iter().any(|path| path.contains("Volume")));
    let kube = wide.credentials.iter().filter(|path| path.contains(r"u\.kube")).count();
    assert_eq!(kube, 1, "the same folder under the `\\\\?\\` prefix is not listed again");
    assert!(!wide.toolchains.iter().any(|path| path.contains("rustup")), "dropped");
    assert!(format!("{wide:?}").contains("unresolved: 2"));
}

#[test]
fn the_data_folder_is_its_final_path_or_as_written_and_counted() {
    let probe = FakePathProbe::default();
    let at = |existing: &str| Ok(FinalPath { existing: existing.to_owned(), missing: Vec::new() });
    probe.set_final_path(r"C:\Users\u\AppData\Local\eileen", at(r"E:\eileen"));
    probe.set_final_path(r"D:\data", Err(PlatformError::Unavailable { what: "a test's refusal" }));
    let mut wide = RunWide { form: PathForm::Windows, ..RunWide::default() };
    let data = r"C:\Users\u\AppData\Local\eileen".to_owned();
    assert_eq!(wide.final_folder(data, &probe, AT_START), r"E:\eileen");
    assert_eq!(wide.unresolved, 0);
    let unread = wide.final_folder(r"D:\data".to_owned(), &probe, AT_START);
    assert_eq!(unread, r"D:\data", "unread, as written");
    assert_eq!(wide.unresolved, 1, "and counted");
}

/// `eileen run` gives the harness its jobs folder so: Windows' scopes take a job's folder as it is
/// written, and a file's class compares its final path.
#[test]
fn a_jobs_folder_in_a_profile_that_is_a_junction_holds_the_jobs_files_by_its_final_path() {
    const JOB: &str = r"\2026-12-23-hello-txt";
    let probe = FakePathProbe::default();
    let written = r"C:\Users\u\.eileen\jobs";
    let missing = vec![".eileen".to_owned(), "jobs".to_owned()];
    let found = FinalPath { existing: r"\\?\D:\Profiles\u".to_owned(), missing };
    probe.set_final_path(written, Ok(found));
    let mut wide = pc(&[]);
    let jobs = wide.final_folder(written.to_owned(), &probe, AT_START);
    assert_eq!(jobs, r"\\?\D:\Profiles\u\.eileen\jobs", "with the parts still to be made");
    let class = |jobs: &str, file: &str| {
        let scope = wide.clone().into_scope(PathScope {
            job_folders: vec![format!("{jobs}{JOB}")],
            data_dirs: vec![format!(r"{LOCAL}\eileen")],
            ..PathScope::default()
        });
        let scope = wide.place_job(scope, &probe, AT_START);
        let located = Located { written: file, final_path: file, under_git_dir: false };
        classify(located, &scope, PathForm::Windows).class
    };
    let file = format!(r"\\?\D:\Profiles\u\.eileen\jobs{JOB}\hello.txt");
    assert_eq!(class(&jobs, &file), PathClass::JobFolder);
    assert_eq!(class(written, &file), PathClass::Elsewhere, "as it is written, it matches nothing");
    let other = r"\\?\D:\Profiles\u\.eileen\jobs\2026-12-23-other\hello.txt";
    assert_eq!(class(&jobs, other), PathClass::Elsewhere, "another job's folder");
}
