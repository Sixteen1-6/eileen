//! The folders npm links `claude` into on Unix, in the layout `npm_global` makes. Under nvm
//! 0.40.3 npm's prefix is the node version's own folder.

#![cfg(unix)]

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

use super::super::tests::{Scratch, npm_global};
use super::super::{
    ClaudeInstall, ClaudeVersion, InstallKind, LocateEnv, LocateError, Refusal, RefusalReason,
    locate_claude,
};
use super::{MAX_NVM_ENTRIES, MAX_NVM_VERSIONS, installed, only_the_users};

/// A home folder at `home/`, an npm prefix and an nvm folder, whatever the umask, with an empty
/// folder on `PATH`.
struct Machine(Scratch);

impl Machine {
    fn new() -> Self {
        let machine = Self(Scratch::new());
        for folder in ["home", "path"] {
            fs::create_dir_all(machine.at(folder)).unwrap();
        }
        machine
    }

    fn at(&self, relative: &str) -> PathBuf {
        self.0.path().join(relative)
    }

    /// npm's global layout under the machine's folder `prefix`.
    fn npm_global(&self, prefix: &str) -> (PathBuf, PathBuf) {
        npm_global(&self.0, &self.at(prefix))
    }

    /// The home folder's nvm, with a claude under each of `versions`.
    fn nvm(&self, versions: &[&str]) {
        for version in versions {
            self.npm_global(&format!("home/.nvm/versions/node/{version}"));
        }
    }

    fn alias(&self, name: &str, text: &str) {
        self.0.file(&format!("home/.nvm/alias/{name}"), text);
    }

    /// What Eileen started at sign-in sees: the home folder and a `PATH` without npm's folder.
    fn env(&self) -> LocateEnv {
        LocateEnv {
            path_dirs: vec![self.at("path")],
            home: Some(self.at("home")),
            ..LocateEnv::default()
        }
    }

    /// The node version whose claude is found.
    fn node_version(&self) -> String {
        let install = locate_claude(&self.env()).unwrap();
        let versions = self.at("home/.nvm/versions/node");
        let below = install.exe.strip_prefix(&versions).unwrap();
        below.iter().next().unwrap().to_str().unwrap().to_owned()
    }
}

fn mode(path: &Path, mode: u32) {
    fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

fn passed_over(path: PathBuf, reason: RefusalReason) -> Result<ClaudeInstall, LocateError> {
    Err(LocateError::NoUsableCli { refused: vec![Refusal { path, reason }], windows: false })
}

#[test]
fn the_prefix_the_environment_names_is_searched() {
    let machine = Machine::new();
    let (shim, exe) = machine.npm_global("npm-global");
    let env = LocateEnv { npm_prefix: Some(machine.at("npm-global")), ..machine.env() };

    let found = locate_claude(&env);

    assert_eq!(
        found,
        Ok(ClaudeInstall {
            kind: InstallKind::NpmShim { shim },
            exe,
            version: ClaudeVersion::parse("2.1.304"),
            skipped: Vec::new(),
        }),
        "npm's link in <prefix>/bin leads to the package's binary, off PATH"
    );
}

#[test]
fn nvms_default_version_is_searched_first() {
    for (default, expected) in [
        ("v22.24.0", "v22.24.0"),
        ("22.3\n", "v22.3.1"),
        ("22", "v22.24.0"),
        ("\n  lts/*  \n", "v24.24.0"),
        ("work", "v24.24.0"),
    ] {
        let machine = Machine::new();
        machine.nvm(&["v22.3.1", "v22.24.0", "v24.24.0", "v26.15.0"]);
        machine.alias("work", "lts/*");
        machine.alias("lts/*", "lts/krypton");
        machine.alias("lts/krypton", "v24.24.0");
        machine.alias("default", default);

        assert_eq!(machine.node_version(), expected, "nvm's default is {default:?}");
    }
}

#[test]
fn with_no_default_that_is_installed_nvms_newest_version_is_searched_first() {
    let machine = Machine::new();
    machine.nvm(&["v9.11.2", "v22.24.0", "v26.15.0"]);
    assert_eq!(machine.node_version(), "v26.15.0", "nvm has no default");

    machine.alias("loop", "default");
    machine.0.file("home/.nvm/outside", "v22.24.0");
    let outside = machine.at("home/.nvm/outside").to_str().unwrap().to_owned();
    for default in
        ["node", "system", "v24.24.0", "loop", "../outside", &outside, "lts/none", "", "22.x"]
    {
        machine.alias("default", default);
        assert_eq!(machine.node_version(), "v26.15.0", "nvm's default is {default:?}");
    }

    let default = machine.at("home/.nvm/alias/default");
    fs::remove_file(&default).unwrap();
    symlink("../outside", &default).unwrap();
    assert_eq!(machine.node_version(), "v26.15.0", "an alias that is a link is not followed");
}

#[test]
fn nvms_other_versions_follow_from_the_newest_and_stop_at_the_bound() {
    let machine = Machine::new();
    for version in ["v4.9.1", "v6.17.1", "v8.17.0", "v9.11.2", "v10.24.1", "v22.24.0"] {
        fs::create_dir_all(machine.at(&format!("home/.nvm/versions/node/{version}"))).unwrap();
    }
    for other in ["v24.24.0", "v26.14.0", "v26.15.0", ".cache", "v27", "24.1.0.1"] {
        machine.0.file(&format!("home/.nvm/versions/node/{other}/bin/node"), "");
    }
    machine.alias("default", "v10.24.1");

    let found = locate_claude(&machine.env());

    let node = |version: &str| machine.at(&format!("home/.nvm/versions/node/{version}/bin"));
    let mut searched = vec![machine.at("path"), machine.at("home/.local/bin")];
    searched.extend(
        ["v10.24.1", "v26.15.0", "v26.14.0", "v24.24.0", "v22.24.0", "v9.11.2", "v8.17.0"]
            .map(node),
    );
    searched.push(node("v6.17.1"));
    assert_eq!(searched.len(), 2 + MAX_NVM_VERSIONS, "the bound leaves v4.9.1 out");
    assert_eq!(found, Err(LocateError::NotFound { searched, windows: false }), "by number");
}

#[test]
fn a_bounded_number_of_names_is_read_from_nvms_folder() {
    let names = |before: usize| {
        let others = (0..before).map(|n| Some(format!("other-{n}").into()));
        others.chain([Some("v26.15.0".into())])
    };
    assert_eq!(installed(names(MAX_NVM_ENTRIES - 1)).len(), 1, "the last name read");
    assert_eq!(installed(names(MAX_NVM_ENTRIES)), Vec::new(), "the first name left unread");
}

#[test]
fn an_nvm_alias_another_user_could_change_counts_as_none() {
    let machine = Machine::new();
    machine.nvm(&["v22.24.0", "v26.15.0"]);
    machine.alias("default", "v22.24.0");
    let aliases = machine.at("home/.nvm/alias");
    mode(&aliases.join("default"), 0o644);

    for (folder, expected) in [(0o755, "v22.24.0"), (0o757, "v26.15.0")] {
        mode(&aliases, folder);
        assert_eq!(machine.node_version(), expected, "nvm's alias folder has mode {folder:o}");
    }
}

#[test]
fn a_version_without_a_claude_gives_way_to_the_next() {
    let machine = Machine::new();
    machine.nvm(&["v22.24.0"]);
    machine.0.file("home/.nvm/versions/node/v26.15.0/bin/node", "");
    machine.alias("default", "v26.15.0");

    assert_eq!(machine.node_version(), "v22.24.0", "the default version has none");
}

#[test]
fn nvm_dir_names_nvms_folder_in_place_of_the_home_folders() {
    let machine = Machine::new();
    machine.nvm(&["v26.15.0"]);
    let (_, exe) = machine.npm_global("nvm/versions/node/v24.24.0");
    let env = LocateEnv { nvm_dir: Some(machine.at("nvm")), ..machine.env() };

    assert_eq!(locate_claude(&env).unwrap().exe, exe, "NVM_DIR's, not ~/.nvm's");
}

#[test]
fn path_and_the_native_folder_come_before_the_prefix_and_the_prefix_before_nvm() {
    let machine = Machine::new();
    machine.nvm(&["v26.15.0"]);
    let (_, in_nvm) = machine.npm_global("home/.nvm/versions/node/v26.15.1");
    let (_, in_prefix) = machine.npm_global("npm-global");
    let prefix = Some(machine.at("npm-global"));
    let env = LocateEnv { npm_prefix: prefix, ..machine.env() };
    let found = |env: &LocateEnv| locate_claude(env).unwrap().exe;

    assert_eq!(found(&machine.env()), in_nvm, "nvm's alone");
    assert_eq!(found(&env), in_prefix, "the prefix before nvm");
    let native = machine.0.file("home/.local/bin/claude", "binary");
    assert_eq!(found(&env), native, "the native installer's before both");
    let (_, on_path) = machine.npm_global("path-prefix");
    let env = LocateEnv { path_dirs: vec![machine.at("path-prefix/bin")], ..env };
    assert_eq!(found(&env), on_path, "and PATH before all");
}

#[test]
fn a_folder_on_path_is_searched_once() {
    let machine = Machine::new();
    let bin = machine.at("npm-global/bin");
    let env = LocateEnv {
        path_dirs: vec![bin.clone()],
        npm_prefix: Some(machine.at("npm-global")),
        ..machine.env()
    };

    let searched = vec![bin, machine.at("home/.local/bin")];
    assert_eq!(locate_claude(&env), Err(LocateError::NotFound { searched, windows: false }));
}

#[test]
fn a_prefix_that_is_one_of_nvms_versions_is_searched_once() {
    let machine = Machine::new();
    let version = machine.at("home/.nvm/versions/node/v26.15.0");
    fs::create_dir_all(&version).unwrap();
    let env = LocateEnv { npm_prefix: Some(version.clone()), ..machine.env() };

    let searched = vec![machine.at("path"), machine.at("home/.local/bin"), version.join("bin")];
    assert_eq!(locate_claude(&env), Err(LocateError::NotFound { searched, windows: false }));
}

#[test]
fn a_variable_that_names_no_absolute_folder_is_not_searched() {
    let machine = Machine::new();
    let relative = |name: &str| Some(PathBuf::from(name));
    for (npm_prefix, nvm_dir) in [(relative("npm-global"), relative("nvm")), (relative(""), None)] {
        let env = LocateEnv { npm_prefix, nvm_dir, ..machine.env() };

        let searched = vec![machine.at("path"), machine.at("home/.local/bin")];
        assert_eq!(locate_claude(&env), Err(LocateError::NotFound { searched, windows: false }));
    }
    machine.nvm(&["v26.15.0"]);
    let env = LocateEnv { nvm_dir: relative("nvm"), ..machine.env() };
    let nvm = machine.at("home/.nvm");
    assert!(locate_claude(&env).unwrap().exe.starts_with(nvm), "~/.nvm, as with no NVM_DIR");

    // The same home folder, named from the folder the test runs in.
    let up: PathBuf = std::env::current_dir().unwrap().iter().skip(1).map(|_| "..").collect();
    let home = up.join(machine.at("home").strip_prefix("/").unwrap());
    assert!(home.join(".nvm").is_dir(), "{} leads to the home folder", home.display());
    let env = LocateEnv { home: Some(home.clone()), ..machine.env() };
    let searched = vec![machine.at("path"), home.join(".local/bin")];
    let missing = Err(LocateError::NotFound { searched, windows: false });
    assert_eq!(locate_claude(&env), missing, "nor is ~/.nvm in a home folder that is not absolute");
}

#[test]
fn what_is_found_off_path_is_held_to_the_same_layouts() {
    let machine = Machine::new();
    machine.nvm(&["v26.15.0"]);
    let stray = machine.0.file("npm-global/bin/claude", "#!/bin/sh\n");
    let env = LocateEnv { npm_prefix: Some(machine.at("npm-global")), ..machine.env() };

    let install = locate_claude(&env).unwrap();

    assert!(install.exe.starts_with(machine.at("home/.nvm")), "the search goes on to nvm");
    let reason = RefusalReason::UnknownInstall;
    assert_eq!(install.skipped, vec![Refusal { path: stray, reason }], "neither layout");
}

#[test]
fn nothing_under_a_claude_folder_is_listed_or_searched() {
    let machine = Machine::new();
    machine.npm_global("home/.claude/nvm/versions/node/v26.15.0");
    machine.npm_global("home/.claude/npm");
    symlink(machine.at("home/.claude/nvm"), machine.at("home/.nvm")).unwrap();
    let reason = RefusalReason::UnderClaudeFolder;

    let versions = machine.at("home/.nvm/versions/node");
    assert_eq!(locate_claude(&machine.env()), passed_over(versions, reason), "nvm's, by its link");

    fs::remove_file(machine.at("home/.nvm")).unwrap();
    let env = LocateEnv { npm_prefix: Some(machine.at("home/.claude/npm")), ..machine.env() };
    let bin = machine.at("home/.claude/npm/bin");
    assert_eq!(locate_claude(&env), passed_over(bin, reason), "the prefix's");
}

#[test]
fn a_claude_another_user_could_change_is_passed_over_off_path_alone() {
    let machine = Machine::new();
    let (shim, exe) = machine.npm_global("npm-global");
    let env = LocateEnv { npm_prefix: Some(machine.at("npm-global")), ..machine.env() };

    // The last is the folder of npm's link, which whoever writes there can lead elsewhere.
    let folder = exe.parent().unwrap().to_path_buf();
    for open in [exe.clone(), folder, machine.at("npm-global/lib"), machine.at("npm-global/bin")] {
        mode(&open, 0o757);
        let found = locate_claude(&env);
        let refused = passed_over(shim.clone(), RefusalReason::OthersCanChange);
        assert_eq!(found, refused, "{} is open to all", open.display());

        let on_path = LocateEnv { path_dirs: vec![machine.at("npm-global/bin")], ..env.clone() };
        assert_eq!(locate_claude(&on_path).unwrap().exe, exe, "the user's PATH stays theirs");
        mode(&open, 0o755);
    }
    assert_eq!(locate_claude(&env).unwrap().exe, exe, "and it is found once it is the user's");
}

#[test]
fn every_folder_with_a_link_on_the_way_is_held_to_the_same_check() {
    let machine = Machine::new();
    // The version's folder in nvm's is a link to a link to the one that holds npm's files.
    let (_, exe) = machine.npm_global("store/node");
    for folder in ["links", "nvm/versions/node"] {
        fs::create_dir_all(machine.at(folder)).unwrap();
        mode(&machine.at(folder), 0o755);
    }
    symlink(machine.at("links/node"), machine.at("nvm/versions/node/v26.15.0")).unwrap();
    symlink(machine.at("store/node"), machine.at("links/node")).unwrap();
    let env = LocateEnv { nvm_dir: Some(machine.at("nvm")), ..machine.env() };
    let link = machine.at("nvm/versions/node/v26.15.0/bin/claude");

    for open in ["nvm/versions/node", "links", "store/node/bin", "store"] {
        assert_eq!(locate_claude(&env).unwrap().exe, exe, "with {open} the user's alone");
        mode(&machine.at(open), 0o757);
        let refused = passed_over(link.clone(), RefusalReason::OthersCanChange);
        assert_eq!(locate_claude(&env), refused, "{open} is open to all");
        mode(&machine.at(open), 0o755);
    }
}

#[test]
fn only_the_user_and_root_may_be_able_to_change_what_is_found_off_path() {
    const FOLDER: u32 = 0o040_000;
    const FILE: u32 = 0o100_000;
    const LINK: u32 = 0o120_000;
    let user = Some(1000);
    for (owner, group, mode, fits, why) in [
        (1000, 1000, FILE | 0o755, true, "the user's"),
        (0, 0, FOLDER | 0o755, true, "root's"),
        (1000, 1000, FOLDER | 0o775, true, "the user's own group, as Ubuntu's umask leaves it"),
        (1000, 100, FOLDER | 0o775, false, "a group of others may write"),
        (0, 50, FOLDER | 0o2775, false, "root's, with a group that may write"),
        (1000, 1000, FILE | 0o757, false, "everyone may write"),
        (0, 0, FOLDER | 0o1777, true, "sticky, as /tmp"),
        (0, 0, FILE | 0o1777, false, "sticky means nothing on a file"),
        (1000, 1000, LINK | 0o777, true, "the user's link, whose mode says nothing"),
        (1001, 1001, LINK | 0o777, false, "another user's link"),
        (1001, 1001, FILE | 0o755, false, "another user's"),
        (1001, 1001, FOLDER | 0o1755, false, "another user's, sticky"),
    ] {
        assert_eq!(
            only_the_users(owner, group, mode, user),
            fits,
            "{owner}:{group} {mode:o}, {why}"
        );
    }
    assert!(!only_the_users(1000, 1000, FILE | 0o755, None), "with no home folder, root's alone");
}

#[test]
fn windows_searches_none_of_these_folders() {
    let machine = Machine::new();
    machine.nvm(&["v26.15.0"]);
    let prefix = Some(machine.at("npm-global"));
    let env = LocateEnv { npm_prefix: prefix, windows: true, ..machine.env() };

    let searched = vec![machine.at("path"), machine.at("home/.local/bin")];
    assert_eq!(locate_claude(&env), Err(LocateError::NotFound { searched, windows: true }));
}
