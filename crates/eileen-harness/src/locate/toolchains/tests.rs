//! The toolchain folders on a Unix host, in a scratch home folder, and that Windows gets none.

#![cfg(unix)]

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

use super::super::tests::{Scratch, npm_global};
use super::super::{ClaudeInstall, InstallKind};
use super::toolchain_dirs;
use crate::session::HostEnv;

/// A home folder at `home/` with `.cargo/bin` and `.local/bin` in it, each the user's alone to
/// write whatever the umask.
struct Machine(Scratch);

impl Machine {
    fn new() -> Self {
        let machine = Self(Scratch::new());
        machine.folder("home/.cargo/bin");
        machine.folder("home/.local/bin");
        machine
    }

    fn at(&self, relative: &str) -> PathBuf {
        self.0.path().join(relative)
    }

    fn text(&self, relative: &str) -> String {
        self.at(relative).to_str().unwrap().to_owned()
    }

    fn folder(&self, relative: &str) -> PathBuf {
        let folder = self.at(relative);
        fs::create_dir_all(&folder).unwrap();
        for path in folder.ancestors().take_while(|path| path.starts_with(self.0.path())) {
            mode(path, 0o755);
        }
        folder
    }

    /// The host as a run reads it: the home folder, and `vars` after it.
    fn host(&self, vars: &[(&str, &str)]) -> HostEnv {
        let home = self.text("home");
        let vars = [("HOME", home.as_str())].into_iter().chain(vars.iter().copied());
        HostEnv {
            vars: vars.map(|(name, value)| (name.to_owned(), value.to_owned())).collect(),
            ..HostEnv::default()
        }
    }

    /// The folders found with the CLI npm linked in `prefix`.
    fn with_npm(&self, prefix: &str) -> Vec<String> {
        let (shim, exe) = npm_global(&self.0, &self.at(prefix));
        toolchain_dirs(&self.host(&[]), Some(&install(InstallKind::NpmShim { shim }, exe)))
    }
}

fn install(kind: InstallKind, exe: PathBuf) -> ClaudeInstall {
    ClaudeInstall { kind, exe, version: None, skipped: Vec::new() }
}

fn mode(path: &Path, mode: u32) {
    fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

#[test]
fn cargos_folder_comes_first_then_the_users_own_then_npms() {
    let machine = Machine::new();

    let found = machine.with_npm("home/.nvm/versions/node/v26.15.0");

    let expected = ["home/.cargo/bin", "home/.local/bin", "home/.nvm/versions/node/v26.15.0/bin"];
    assert_eq!(found, expected.map(|dir| machine.text(dir)));
}

#[test]
fn a_folder_that_is_two_of_them_is_given_once() {
    let machine = Machine::new();

    let found = machine.with_npm("home/.local");

    assert_eq!(found, ["home/.cargo/bin", "home/.local/bin"].map(|dir| machine.text(dir)));
}

#[test]
fn a_native_claude_brings_no_folder_of_its_own() {
    let machine = Machine::new();
    let exe = machine.folder("home/.local/share/claude/versions").join("2.1.304");

    let found = toolchain_dirs(&machine.host(&[]), Some(&install(InstallKind::Native, exe)));

    assert_eq!(found, ["home/.cargo/bin", "home/.local/bin"].map(|dir| machine.text(dir)));
}

#[test]
fn cargo_home_names_cargos_folder_when_it_is_absolute() {
    let machine = Machine::new();
    machine.folder("cargo/bin");
    let moved = machine.text("cargo");
    let local = machine.text("home/.local/bin");

    for (cargo_home, expected) in
        [(moved.as_str(), "cargo/bin"), ("cargo", "home/.cargo/bin"), ("", "home/.cargo/bin")]
    {
        let found = toolchain_dirs(&machine.host(&[("CARGO_HOME", cargo_home)]), None);
        assert_eq!(found, [machine.text(expected), local.clone()], "CARGO_HOME={cargo_home:?}");
    }
}

#[test]
fn only_a_folder_that_exists_and_fits_in_path_is_given() {
    let machine = Machine::new();
    fs::remove_dir_all(machine.at("home/.local")).unwrap();
    let cargo = machine.text("home/.cargo/bin");
    assert_eq!(toolchain_dirs(&machine.host(&[]), None), [cargo], "no ~/.local/bin is there");

    fs::remove_dir(machine.at("home/.cargo/bin")).unwrap();
    machine.0.file("home/.cargo/bin", "");
    assert!(toolchain_dirs(&machine.host(&[]), None).is_empty(), "a file is no folder");

    machine.folder("two:parts/bin");
    let split = machine.host(&[("CARGO_HOME", &machine.text("two:parts"))]);
    assert!(toolchain_dirs(&split, None).is_empty(), "PATH would read two folders in it");

    let relative = HostEnv { vars: vec![("HOME".into(), ".".into())], ..HostEnv::default() };
    assert!(toolchain_dirs(&relative, None).is_empty(), "a home folder that is not absolute");
    let shim = PathBuf::from("src/claude");
    let linked = install(InstallKind::NpmShim { shim }, machine.at("claude.exe"));
    assert!(toolchain_dirs(&relative, Some(&linked)).is_empty(), "nor npm's, by a PATH's `src`");
}

#[test]
fn a_folder_another_user_could_put_a_program_in_is_left_out() {
    let machine = Machine::new();
    let store = machine.folder("store/bin");
    symlink(&store, machine.at("home/linked")).unwrap();
    fs::remove_dir(machine.at("home/.cargo/bin")).unwrap();
    symlink("../linked", machine.at("home/.cargo/bin")).unwrap();
    let both = ["home/.cargo/bin", "home/.local/bin"].map(|dir| machine.text(dir));
    let found = || toolchain_dirs(&machine.host(&[]), None);

    assert_eq!(found(), both, "a link to a folder of the user's");
    // The sticky bit keeps others from taking a name away, not from adding a `cargo`.
    for (open, as_mode) in
        [("store/bin", 0o757), ("store/bin", 0o1757), ("store", 0o757), ("home/.cargo", 0o757)]
    {
        mode(&machine.at(open), as_mode);
        assert_eq!(found(), both[1..], "{open} has mode {as_mode:o}");
        mode(&machine.at(open), 0o755);
    }
    mode(&machine.at("store"), 0o1757);
    assert_eq!(found(), both, "a sticky folder above it, as /tmp is");

    // By name this is `home/shared/bin`, the user's alone; the OS follows the link first.
    machine.folder("home/shared/bin");
    mode(&machine.folder("srv/shared/bin"), 0o777);
    symlink(machine.folder("srv/a"), machine.at("home/link")).unwrap();
    let past_a_link = machine.host(&[("CARGO_HOME", &machine.text("home/link/../shared"))]);
    assert_eq!(toolchain_dirs(&past_a_link, None), both[1..], "a `..` after a link");
}

#[test]
fn a_folder_under_claudes_own_is_left_out() {
    let machine = Machine::new();
    machine.folder("home/.claude/cargo/bin");
    let host = machine.host(&[("CARGO_HOME", &machine.text("home/.claude/cargo"))]);

    assert_eq!(toolchain_dirs(&host, None), [machine.text("home/.local/bin")]);
}

#[test]
fn windows_is_given_none() {
    let machine = Machine::new();
    let host = HostEnv { names_ignore_case: true, ..machine.host(&[]) };

    assert!(toolchain_dirs(&host, None).is_empty(), "its folders wait for the runtime's reader");
}
