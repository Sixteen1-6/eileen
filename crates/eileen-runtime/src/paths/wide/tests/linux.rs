//! The run-wide lists from a Linux environment, and a session's job folders as their final
//! paths. No file is read: the probe is a fake.

use eileen_contracts::core_io::PathClass;
use eileen_platform::{FakePathProbe, FinalPath, PathProbe, PlatformError};

use super::{AT_START, env};
use crate::paths::wide::RunWide;
use crate::paths::{Located, PathForm, PathScope, classify};

const HOME: &str = "/home/u";

/// A session with a home and `more`.
fn session(more: &[(&str, &str)]) -> RunWide {
    let mut pairs = vec![("HOME", HOME)];
    pairs.extend_from_slice(more);
    RunWide::read(PathForm::Linux, env(&pairs))
}

/// The class of `path`, written as its final path, in a job scope with `wide`'s lists.
fn class_in(wide: &RunWide, path: &str) -> PathClass {
    let scope = wide.clone().into_scope(job());
    assert_eq!(scope.problem(PathForm::Linux), None, "every entry is a full path");
    let located = Located { written: path, final_path: path, under_git_dir: false };
    classify(located, &scope, PathForm::Linux).class
}

fn job() -> PathScope {
    PathScope {
        job_folders: vec!["/home/u/job".to_owned()],
        data_dirs: vec!["/home/u/.local/share/eileen".to_owned()],
        ..PathScope::default()
    }
}

fn check(wide: &RunWide, cases: &[(&str, PathClass)]) {
    for (path, class) in cases {
        assert_eq!(class_in(wide, path), *class, "{path}");
    }
}

#[test]
fn a_home_lists_its_credentials_browsers_and_toolchains_where_linux_keeps_them() {
    use PathClass::{BrowserProfile, Credential, Elsewhere, JobFolder, Toolchain};

    let wide = session(&[]);
    assert!(wide.unread.is_empty(), "{:?}", wide.unread);
    check(
        &wide,
        &[
            ("/home/u/.ssh/id_ed25519", Credential),
            ("/home/u/.SSH/id_ed25519", Credential),
            ("/home/u/.git-credentials", Credential),
            ("/home/u/.config/git/credentials", Credential),
            ("/home/u/.config/gh/hosts.yml", Credential),
            ("/home/u/.config/op/config", Credential),
            ("/home/u/.config/bun/bunfig.toml", Credential),
            ("/home/u/.cargo/credentials.toml", Credential),
            ("/home/u/.claude/.credentials.json", Credential),
            ("/home/u/.password-store/mail.gpg", Credential),
            ("/home/u/.local/share/keyrings/login.keyring", Credential),
            ("/home/u/.local/share/kwalletd/kdewallet.kwl", Credential),
            ("/home/u/.mozilla/firefox/x/logins.json", BrowserProfile),
            ("/home/u/.config/google-chrome/Default/Cookies", BrowserProfile),
            ("/home/u/.config/google-chrome-beta/Default/Cookies", BrowserProfile),
            ("/home/u/.config/BraveSoftware/Brave-Browser/Default", BrowserProfile),
            ("/home/u/.cache/chromium/Default/Cache", BrowserProfile),
            ("/home/u/snap/firefox/common/.mozilla/firefox", BrowserProfile),
            ("/home/u/snap/brave/current/.config", BrowserProfile),
            ("/home/u/snap/opera/common", BrowserProfile),
            ("/home/u/snap/vivaldi/common", BrowserProfile),
            ("/home/u/.var/app/org.mozilla.firefox/.mozilla", BrowserProfile),
            ("/home/u/.var/app/com.google.ChromeDev/config", BrowserProfile),
            ("/home/u/.var/app/com.microsoft.EdgeDev/config", BrowserProfile),
            ("/home/u/.var/app/com.opera.Opera/config", BrowserProfile),
            ("/home/u/.var/app/com.vivaldi.Vivaldi/config", BrowserProfile),
            ("/home/u/.local/share/epiphany/history.db", BrowserProfile),
            ("/home/u/.cargo/registry/src/serde/lib.rs", Toolchain),
            ("/home/u/.cargo/git/checkouts/x", Toolchain),
            ("/home/u/.rustup/toolchains/stable/lib", Toolchain),
            ("/home/u/.cache/uv/wheels", Toolchain),
            // A folder that lowers a tier matches by its exact name.
            ("/home/u/.CARGO/registry/x", Elsewhere),
            ("/home/u/.cargo/bin/cargo", Elsewhere),
            ("/home/u/.config/nvim/init.lua", Elsewhere),
            ("/home/u/.var/app/org.gnome.Maps/data", Elsewhere),
            ("/home/u/snap/code/current", Elsewhere),
            ("/usr/lib/node_modules/npm", Elsewhere),
            ("/home/u/job/src/main.rs", JobFolder),
        ],
    );
}

#[test]
fn a_moved_folder_counts_in_both_places_for_tier_3_and_only_where_it_is_for_a_toolchain() {
    use PathClass::{BrowserProfile, Credential, Elsewhere, Toolchain};

    let wide = session(&[
        ("XDG_CONFIG_HOME", "/data/config"),
        ("XDG_DATA_HOME", "/data/share"),
        ("XDG_CACHE_HOME", "/data/cache"),
        ("CARGO_HOME", "/opt/cargo"),
        ("NPM_CONFIG_PREFIX", "/home/u/.npm-global"),
        ("PASSWORD_STORE_DIR", "/data/pass"),
        ("KUBECONFIG", "/data/kube/a.yaml::relative.yaml:/data/kube/b;c.yaml"),
        ("USERPROFILE", r"C:\Users\u"),
    ]);
    assert_eq!(wide.unread, ["KUBECONFIG"], "the relative entry is named, the rest are listed");
    check(
        &wide,
        &[
            ("/data/config/gh/hosts.yml", Credential),
            ("/home/u/.config/gh/hosts.yml", Credential),
            ("/data/config/op/config", Credential),
            ("/data/share/keyrings/login.keyring", Credential),
            ("/home/u/.local/share/keyrings/login.keyring", Credential),
            ("/data/pass/mail.gpg", Credential),
            ("/data/kube/a.yaml", Credential),
            // A semicolon is part of a name here.
            ("/data/kube/b;c.yaml", Credential),
            ("/opt/cargo/credentials.toml", Credential),
            ("/home/u/.cargo/credentials.toml", Credential),
            ("/data/config/chromium/Default", BrowserProfile),
            ("/home/u/.config/chromium/Default", BrowserProfile),
            ("/data/cache/mozilla/firefox", BrowserProfile),
            ("/data/config/nvim/init.lua", Elsewhere),
            ("/opt/cargo/registry/src/x.rs", Toolchain),
            ("/home/u/.cargo/registry/src/x.rs", Elsewhere),
            ("/home/u/.npm-global/lib/node_modules/typescript", Toolchain),
            ("/home/u/.npm-global/bin/tsc", Elsewhere),
            ("/data/cache/uv/wheels", Toolchain),
            ("/home/u/.cache/uv/wheels", Elsewhere),
        ],
    );
}

#[test]
fn a_variable_linux_cannot_use_is_named_and_an_empty_one_is_unset() {
    let wide = session(&[
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_CACHE_HOME", ""),
        ("CARGO_HOME", r"C:\cargo"),
        ("RUSTUP_HOME", ""),
        ("UV_CACHE_DIR", "/"),
        ("NPM_CONFIG_PREFIX", "/home/u/../v"),
    ]);
    let unread = ["XDG_CONFIG_HOME", "CARGO_HOME", "NPM_CONFIG_PREFIX", "UV_CACHE_DIR"];
    assert_eq!(wide.unread, unread);
    assert_eq!(wide.toolchains, ["/home/u/.rustup/toolchains"], "no default for a bad move");
    let gh = "/home/u/.config/gh/hosts.yml";
    assert_eq!(class_in(&wide, gh), PathClass::Credential, "a relative base is the default's");

    // A home in Windows' variables alone is no home here.
    let homeless = RunWide::read(PathForm::Linux, env(&[("USERPROFILE", HOME)]));
    assert_eq!(homeless.unread, ["HOME"]);
    let lists = [&homeless.credentials, &homeless.browser_profiles, &homeless.toolchains];
    assert_eq!(lists.map(Vec::len), [0; 3]);
}

#[test]
fn a_toolchain_folder_that_holds_the_home_or_a_tier_3_entry_is_left_out() {
    let holds = ["/home", HOME, "/home/u/.config", "/home/u/.local", "/data/keys"];
    for folder in holds {
        let wide = session(&[("UV_CACHE_DIR", folder), ("GNUPGHOME", "/data/keys/gpg")]);
        assert_eq!(wide.unread, ["UV_CACHE_DIR"], "{folder}");
        assert!(!wide.toolchains.iter().any(|path| path == folder), "{folder}");
    }
}

fn found(existing: &str, missing: &[&str]) -> FinalPath {
    let missing = missing.iter().map(|part| (*part).to_owned()).collect();
    FinalPath { existing: existing.to_owned(), missing }
}

#[test]
fn final_paths_are_joined_as_linux_writes_them() {
    let probe = FakePathProbe::new(PathForm::Linux);
    probe.set_final_path("/home/u/.ssh", Ok(found("/srv/keys", &[])));
    probe.set_final_path("/home/u/.cargo/registry", Ok(found("/srv/cargo", &["registry"])));
    probe.set_final_path("/home/u/.aws", Ok(found("/home/u", &[".aws"])));
    probe.set_final_path("/home/u/.rustup/toolchains", Ok(found("/home/u", &[])));
    let wide = session(&[]).finals(&probe, AT_START);
    assert_eq!(wide.unresolved, 1, "a toolchain that leads to the home is dropped");
    assert_eq!(class_in(&wide, "/srv/keys/id"), PathClass::Credential);
    assert_eq!(class_in(&wide, "/home/u/.ssh/id"), PathClass::Credential, "and as written");
    assert_eq!(class_in(&wide, "/srv/cargo/registry/x.rs"), PathClass::Toolchain);
    let aws = wide.credentials.iter().filter(|path| path.ends_with("/.aws")).count();
    assert_eq!(aws, 1, "a final path that is the same is not repeated");
}

/// A session's scope through [`RunWide::place_job`], with `folder` for its job's.
fn placed_job(wide: &RunWide, probe: &dyn PathProbe, folder: &str) -> PathScope {
    let scope = PathScope { job_folders: vec![folder.to_owned()], ..job() };
    wide.place_job(scope, probe, AT_START)
}

#[test]
fn a_sessions_own_folders_register_as_their_final_paths() {
    let probe = FakePathProbe::new(PathForm::Linux);
    probe.set_final_path("/home/u/job", Ok(found("/var/home/u/job", &[])));
    probe.set_final_path("/tmp/job", Ok(found("/var/tmp", &["job"])));
    probe.set_final_path("/home/u/repo/.git", Ok(found("/srv/repo.git", &[])));
    probe.set_final_path("/run/plugin", Ok(found("/srv/plugin", &[])));
    let wide = session(&[]);
    let scope = PathScope {
        job_temp: vec!["/tmp/job".to_owned()],
        git_dirs: vec!["/home/u/repo/.git".to_owned()],
        snapshot: Some("/run/plugin".to_owned()),
        ..job()
    };
    let placed = wide.place_job(scope, &probe, AT_START);
    let expected = PathScope {
        job_folders: vec!["/var/home/u/job".to_owned()],
        job_temp: vec!["/var/tmp/job".to_owned()],
        git_dirs: vec!["/srv/repo.git".to_owned()],
        snapshot: Some("/srv/plugin".to_owned()),
        ..job()
    };
    assert_eq!(placed, expected);
}

#[test]
fn a_job_folder_that_cannot_be_read_or_leads_too_far_stays_as_written() {
    let probe = FakePathProbe::new(PathForm::Linux);
    let refused = PlatformError::Refused { what: "path", reason: "test" };
    let own = "/home/u/.local/share/eileen/run/s/cwd";
    let rows = [
        ("/home/u/unread", Err(refused)),
        ("/home/u/root", Ok(found("/", &[]))),
        ("/home/u/homes", Ok(found("/home", &[]))),
        ("/home/u/me", Ok(found(HOME, &[]))),
        ("/home/u/settings", Ok(found("/home/u/.config", &[]))),
        // A folder Eileen made is a final path already: a link there replaced one.
        (own, Ok(found("/home/u/other", &[]))),
        // The folder of another session, or all of them, is no job's.
        ("/home/u/stash", Ok(found("/home/u/.local/share/eileen/run/s2/cwd", &[]))),
        ("/home/u/data", Ok(found("/home/u/.local/share/eileen", &[]))),
    ];
    let wide = session(&[]);
    for (folder, answer) in rows {
        probe.set_final_path(folder, answer);
        assert_eq!(placed_job(&wide, &probe, folder).job_folders, [folder], "{folder}");
    }
    let linked = placed_job(&wide, &probe, "/home/u/job");
    assert_eq!(linked.job_folders, ["/home/u/job"], "a folder that is its own final path");
}

#[test]
fn a_job_folder_that_leads_to_the_homes_final_path_or_above_eileens_data_stays_as_written() {
    let probe = FakePathProbe::new(PathForm::Linux);
    // `/home` is a link itself, as on an ostree system.
    probe.set_final_path(HOME, Ok(found("/var/home/u", &[])));
    probe.set_final_path("/home/u/me", Ok(found("/var/home/u", &[])));
    let wide = session(&[]).finals(&probe, AT_START);
    assert_eq!(placed_job(&wide, &probe, "/home/u/me").job_folders, ["/home/u/me"]);

    probe.set_final_path("/home/u/disk", Ok(found("/srv", &[])));
    let scope = PathScope {
        job_folders: vec!["/home/u/disk".to_owned()],
        data_dirs: vec!["/srv/eileen".to_owned()],
        ..PathScope::default()
    };
    let placed = wide.place_job(scope, &probe, AT_START);
    assert_eq!(placed.job_folders, ["/home/u/disk"], "it holds Eileen's data");
}

#[test]
fn windows_job_folders_stay_as_written_and_unread() {
    let probe = FakePathProbe::default();
    probe.set_final_path(r"D:\job", Ok(found(r"E:\job", &[])));
    let wide = RunWide { form: PathForm::Windows, ..RunWide::default() };
    let placed = placed_job(&wide, &probe, r"D:\job");
    assert_eq!(placed.job_folders, [r"D:\job"]);
    assert_eq!(probe.calls(), [], "no probe call");
}
