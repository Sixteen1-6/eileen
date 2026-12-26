//! The runtime's class rule in Linux's form over real files, with [`LinuxPathProbe`]'s answers:
//! each way a path can be made to look like a job's own, and the class of what it reaches. The
//! rows as data, on every OS, are `eileen-runtime`'s (`paths::tests::linux`).

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::time::Duration;

use eileen_contracts::core_io::PathClass;
use eileen_platform::{Deadline, PathProbe};
use eileen_runtime::paths::{Located, PathForm, PathScope, classify};
use eileen_shell_linux::LinuxPathProbe;

use crate::paths::{Tree, as_mount, mount_line, recorded};

/// A deadline no walk here comes near.
const SOON: Deadline = Deadline::after(Duration::from_secs(10));

/// A home with the job's folder, the user's keys and Eileen's data folder.
fn home(test: &str) -> Tree {
    let tree = Tree::new(test);
    tree.folder("u/job/src").folder("u/.ssh").folder("u/.local/share/eileen");
    tree.file("u/job/src/a.rs").file("u/.ssh/id");
    tree
}

/// The scope of a job in the home's `u/job`.
fn scope(tree: &Tree) -> PathScope {
    PathScope {
        job_folders: vec![tree.at("u/job")],
        data_dirs: vec![tree.at("u/.local/share/eileen")],
        credentials: vec![tree.at("u/.ssh")],
        ..PathScope::default()
    }
}

/// The class of every name `written` reaches as `probe` answers, as placement reads them: its
/// final path, then each other name of a file that exists; what the probe refuses is `Unknown`.
fn reached(probe: &LinuxPathProbe, scope: &PathScope, written: &str) -> Vec<PathClass> {
    let class = |written: &str, final_path: &str| {
        let path = Located { written, final_path, under_git_dir: false };
        classify(path, scope, PathForm::Linux).class
    };
    let Ok(found) = probe.final_path(written, SOON) else { return vec![PathClass::Unknown] };
    let mut final_path = found.existing.trim_end_matches('/').to_owned();
    for part in &found.missing {
        final_path.push('/');
        final_path.push_str(part);
    }
    let mut classes = vec![class(written, &final_path)];
    if found.missing.is_empty() {
        match probe.link_names(&final_path, SOON) {
            Ok(names) => classes.extend(
                names.iter().filter(|name| **name != final_path).map(|name| class(name, name)),
            ),
            Err(_) => classes.push(PathClass::Unknown),
        }
    }
    classes
}

/// The probe over a table that gives the tree's mount a device of its own, so no other mount of
/// this machine (`WSLg`'s second mount of the root) adds a name, and `extra` lines.
fn probe(tree: &Tree, extra: &str) -> LinuxPathProbe {
    LinuxPathProbe::new(recorded(tree, as_mount("ext4", "/dev/x", "rw"), extra.as_bytes()))
}

#[test]
fn a_real_path_made_to_look_like_the_jobs_own_takes_the_class_of_what_it_reaches() {
    use PathClass::{Credential, Elsewhere, GitInternals, JobFolder, ProgramSettings, Unknown};

    let tree = home("class-ways");
    tree.folder("u/JOB").folder("u/job\n").folder("u/job\\src").folder("u/job/.GIT");
    tree.link("u/job/keys", "../.ssh").link("u/job/new", &tree.at("u/.ssh/new"));
    tree.link("u/job/l", "src").link("u/job/env", "/proc/self/environ");
    tree.link("u/job/fd", "/dev/fd/0");
    tree.folder("u/job/.vscode").link("u/job/tasks", ".vscode").link("u/job/.idea", "src");
    tree.file("u/.ssh/other");
    fs::hard_link(tree.at("u/.ssh/other"), tree.at("u/job/hard")).unwrap();
    let latin1 = OsStr::from_bytes(b"caf\xe9");
    std::os::unix::fs::symlink(latin1, tree.at("u/job/latin1")).unwrap();
    let probe = probe(&tree, "");
    let scope = scope(&tree);
    let rows: [(&str, &[PathClass]); 19] = [
        ("u/job/src/a.rs", &[JobFolder]),
        // The file S1's Claude job asks to write.
        ("u/job/hello.txt", &[JobFolder]),
        ("/u/job///src//", &[JobFolder]),
        ("u/job/keys/id", &[Credential]),
        ("u/job/new", &[Credential]),
        ("u/job/hard", &[JobFolder, Unknown]),
        ("u/job/../.ssh/id", &[Credential]),
        ("u/job/none/../../.ssh/authorized_keys", &[Credential]),
        ("u/job/l/../src/a.rs", &[Unknown]),
        ("u/JOB/a.rs", &[Elsewhere]),
        ("u/job\n/a.rs", &[Elsewhere]),
        ("u/job\\src/a.rs", &[Elsewhere]),
        ("u/job/latin1", &[Unknown]),
        ("u/job/.GIT/config", &[GitInternals]),
        ("u/job/.VSCode/tasks.json", &[ProgramSettings]),
        ("u/job/tasks/tasks.json", &[ProgramSettings]),
        ("u/job/.idea/a.rs", &[ProgramSettings]),
        ("u/job/env", &[Credential]),
        ("u/job/fd", &[Unknown]),
    ];
    for (rel, expected) in rows {
        let written = format!("{}/{rel}", tree.root());
        assert_eq!(reached(&probe, &scope, &written), expected, "{rel:?}");
    }
    let through_self = format!("/proc/self/root{}", tree.at("u/job/src/a.rs"));
    assert_eq!(reached(&probe, &scope, &through_self), [Credential], "/proc/self/root");
    assert_eq!(reached(&probe, &scope, "/dev/fd/0"), [Unknown], "/dev/fd");
}

#[test]
fn a_mount_that_joins_the_jobs_folder_and_the_keys_never_lowers_them() {
    let tree = home("class-mount");
    tree.folder("u/job/keys").file("u/job/keys/id");
    let scope = scope(&tree);
    let fields = mount_line(&tree);
    let (root, point) = (fields[3].trim_end_matches('/'), fields[4].trim_end_matches('/'));
    // A bind mount of the job's `keys` at `~/.ssh`: one file with a name in each, from either
    // side, which is all the table can say of a mount no test makes without privilege.
    let keys = tree.at("u/job/keys");
    let bound = keys.strip_prefix(point).unwrap();
    let bind = format!("99999 1 0:999 {root}{bound} {} rw - ext4 /dev/x rw\n", tree.at("u/.ssh"));
    let both = reached(&probe(&tree, &bind), &scope, &tree.at("u/job/keys/id"));
    assert_eq!(both, [PathClass::JobFolder, PathClass::Credential]);
    let alone = reached(&probe(&tree, ""), &scope, &tree.at("u/job/keys/id"));
    assert_eq!(alone, [PathClass::JobFolder], "with no second mount");

    let fuse = as_mount("fuse.bindfs", "/home/u/.ssh", "rw,user_id=1000,group_id=1000");
    let probe = LinuxPathProbe::new(recorded(&tree, fuse, b""));
    let shown = reached(&probe, &scope, &tree.at("u/job/src/a.rs"));
    assert_eq!(shown, [PathClass::Unknown], "a FUSE mount a user made");
}

#[test]
fn a_job_folder_whose_name_is_not_utf8_never_lends_its_class_to_the_name_it_converts_to() {
    let tree = home("class-latin1");
    let latin1 = tree.0.join(OsStr::from_bytes(b"u/caf\xe9"));
    fs::create_dir_all(&latin1).unwrap();
    tree.folder("u/caf\u{FFFD}").file("u/caf\u{FFFD}/a.rs");
    let registered = latin1.to_string_lossy().into_owned();
    assert_eq!(registered, tree.at("u/caf\u{FFFD}"), "the two folders' names meet");
    let scope = PathScope { job_folders: vec![registered.clone()], ..scope(&tree) };
    assert_eq!(scope.problem(PathForm::Linux), Some(registered.as_str()));
    for rel in ["u/caf\u{FFFD}/a.rs", "u/caf\u{FFFD}/new.rs"] {
        let classes = reached(&probe(&tree, ""), &scope, &tree.at(rel));
        assert_eq!(classes, [PathClass::Unknown], "{rel}");
    }
}
