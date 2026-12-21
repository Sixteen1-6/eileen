//! The run-wide lists from a Windows environment: where each folder is read, what a tool's own
//! variable adds or moves, what is left out, and how the classifier then reads a path.

use std::collections::BTreeMap;
use std::ffi::OsString;

use eileen_contracts::core_io::PathClass;
use eileen_platform::{Deadline, FakePathProbe, FinalPath, PlatformError};

use super::RunWide;
use crate::paths::{Located, PathScope, classify};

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
    RunWide::read(env(&pairs))
}

/// The class of `path`, written as its final path, in a job scope with `wide`'s lists.
fn class_in(wide: &RunWide, path: &str) -> PathClass {
    let scope = wide.clone().into_scope(PathScope {
        job_folders: vec![r"D:\work\job".to_owned()],
        data_dir: format!(r"{LOCAL}\eileen"),
        ..PathScope::default()
    });
    assert_eq!(scope.problem(), None, "every entry is a full path");
    classify(Located { written: path, final_path: path, under_git_dir: false }, &scope).class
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
    let wide = RunWide::read(env(&[
        ("USERPROFILE", r"Users\u"),
        ("LOCALAPPDATA", LOCAL),
        ("CARGO_HOME", r"..\cargo"),
        ("GNUPGHOME", r"C:\gpg\..\keys"),
    ]));
    assert_eq!(wide.unread, ["USERPROFILE", "APPDATA", "GNUPGHOME", "CARGO_HOME"]);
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
