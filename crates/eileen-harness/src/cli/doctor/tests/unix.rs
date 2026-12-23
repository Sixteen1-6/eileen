//! The doctor on a host with no registry: whose `PATH` it names, the toolchain folders it adds as
//! a run does, `cc`, and the execute bit.

#![cfg(unix)]

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use super::{FakeRunner, exit, path_of};
use crate::cli::doctor::{DoctorInputs, DoctorReport, Linker, PathSource, doctor};
use crate::locate::tests::{Scratch, npm_global};
use crate::session::HostEnv;

/// A signed-in CLI in nvm's folder under `home/`, off a `PATH` of the one folder `system/`.
struct Machine(Scratch);

impl Machine {
    fn new() -> Self {
        let machine = Self(Scratch::new());
        npm_global(&machine.0, &machine.at("home/.nvm/versions/node/v26.15.0"));
        machine
    }

    fn at(&self, relative: &str) -> PathBuf {
        self.0.path().join(relative)
    }

    /// A file at `relative` with `mode`, in folders the user alone can write.
    fn program(&self, relative: &str, mode: u32) -> PathBuf {
        let file = self.0.file(relative, "");
        for folder in file.ancestors().skip(1).take_while(|dir| dir.starts_with(self.0.path())) {
            fs::set_permissions(folder, Permissions::from_mode(0o755)).unwrap();
        }
        fs::set_permissions(&file, Permissions::from_mode(mode)).unwrap();
        file
    }

    fn report(&self) -> DoctorReport {
        let vars = vec![
            ("HOME".to_owned(), self.at("home").to_str().unwrap().to_owned()),
            ("PATH".to_owned(), path_of(&[&self.at("system")])),
        ];
        let host = HostEnv { vars, ..HostEnv::default() };
        let inputs = DoctorInputs { host, windows: false, vswhere: None, running: None };
        doctor(&inputs, &mut FakeRunner::new([Ok(exit(0))])).unwrap()
    }
}

#[test]
fn a_host_with_no_registry_is_not_told_of_one() {
    let machine = Machine::new();
    let cargo = machine.program("home/.cargo/bin/cargo", 0o755);
    let node = machine.at("home/.nvm/versions/node/v26.15.0/bin");

    let report = machine.report();

    let added = [cargo.parent().unwrap(), &node].map(|dir| dir.to_str().unwrap().to_owned());
    assert_eq!(report.path, PathSource::NoRegistry { toolchain_dirs: added.to_vec() });
    let text = report.to_string();
    assert!(!text.contains("registry"), "there is none here: {text}");
    assert!(text.contains("a worker's is the one Eileen was started with"), "whose PATH: {text}");
    let last = format!("added last:  {}, where a coding job's PATH lacks them", added.join(", "));
    assert!(text.contains(&last), "the folders a worker gets besides: {text}");
}

#[test]
fn the_toolchains_are_found_in_the_folders_a_run_adds_and_never_before_paths_own() {
    let machine = Machine::new();
    let cargo = machine.program("home/.cargo/bin/cargo", 0o755);
    let system = machine.program("system/node", 0o755);
    machine.program("home/.cargo/bin/node", 0o755);

    let toolchains = machine.report().toolchains.unwrap();

    assert_eq!(toolchains.cargo, Some(cargo), "off PATH, in ~/.cargo/bin");
    assert_eq!(toolchains.node, Some(system), "PATH's own, not one planted in ~/.cargo/bin");
}

#[test]
fn cc_is_looked_for_as_what_cargo_links_with() {
    let machine = Machine::new();
    let without = machine.report();
    let cc = machine.program("system/cc", 0o755);
    let with = machine.report();

    assert_eq!(without.toolchains.as_ref().unwrap().linker, Linker::Cc(None));
    let text = without.to_string();
    assert!(
        text.contains("cc:          not on the worker's PATH, and cargo links with it"),
        "{text}"
    );
    assert!(text.contains("build-essential"), "and what to install on Ubuntu: {text}");
    assert_eq!(with.toolchains.as_ref().unwrap().linker, Linker::Cc(Some(cc.clone())));
    assert!(with.to_string().contains(&format!("cc:          {}", cc.display())), "{with}");
}

#[test]
fn a_file_without_an_execute_bit_is_passed_over_as_a_shell_does() {
    let machine = Machine::new();
    machine.program("system/cargo", 0o644);
    machine.program("system/node", 0o644);
    let cargo = machine.program("home/.cargo/bin/cargo", 0o755);

    let toolchains = machine.report().toolchains.unwrap();

    assert_eq!(toolchains.cargo, Some(cargo), "the next one on PATH that runs");
    assert_eq!(toolchains.node, None, "and none when no file does");
}
