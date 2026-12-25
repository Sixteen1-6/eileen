//! The names of git's settings, read by every git of this computer and found by
//! [`places`]: whatever git takes for a setting has to stand in a place that is looked at.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;
use tokio::time::timeout;

use crate::paths::repository::settings::places;

/// What a setting can have around it, in every spelling that git takes.
const SECTIONS: &[&str] = &[
    "[a]",
    "[A.b]",
    "[a \"b\"]",
    "[a\t \"]b = c\"]",
    "[a \"\\\"]b\\\\\"]",
    "[a] [b]",
    "[a] # ] b = c\n[b]",
];
const BEFORE: &[&str] = &["", " \t\r", "\n", "\r\n\t", " ; x ] y = z\n", "\n# x\n\n "];
const EQUALS: &[&str] = &[" = ", "=", " \t=\t"];
const VALUES: &[&str] =
    &["", "x", "x]y = z", "\"x # ] y = z\"", "x\\\ny = z", "\"x\\\n\\\"y\" = z\\\\"];
const ENDS: &[&str] = &["\n", "\r\n", " # x\n"];

#[tokio::test]
async fn every_setting_that_git_reads_stands_where_one_is_looked_for() {
    let (mut text, mut count) = (String::from("\u{feff}"), 0);
    for section in SECTIONS {
        for before in BEFORE {
            for (equals, value) in EQUALS.iter().flat_map(|e| VALUES.iter().map(move |v| (e, v))) {
                for end in ENDS {
                    // Each with a name of its own.
                    write!(text, "{section}{before}S{count}{equals}{value}{end}").unwrap();
                    count += 1;
                }
            }
        }
    }
    let name = |name: &[u8]| String::from_utf8_lossy(name).to_ascii_lowercase();
    let looked_at: BTreeSet<_> = places(text.as_bytes()).map(|(found, _)| name(found)).collect();
    let folder = std::env::temp_dir().join(format!("eileen-settings-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("settings"), &text).unwrap();
    let gits = gits();
    assert!(!gits.is_empty(), "this test needs git");
    for git in gits {
        let read = names_that_git_reads(&git, &folder).await;
        assert_eq!(read.len(), count, "{} takes every spelling", git.display());
        let missed: Vec<_> = read.iter().filter(|name| !looked_at.contains(*name)).collect();
        assert!(missed.is_empty(), "{} reads {missed:?}", git.display());
    }
    fs::remove_dir_all(folder).unwrap();
}

/// Every git that is found by its name.
fn gits() -> BTreeSet<PathBuf> {
    let folders = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&folders).filter_map(|at| at.join("git").canonicalize().ok()).collect()
}

/// The names, without their sections, of the settings that `git` reads in the file `settings` of
/// `folder`, and of no other.
async fn names_that_git_reads(git: &Path, folder: &Path) -> Vec<String> {
    let mut spec = ChildSpec::new("test.git", git)
        .args(["config", "--file", "settings", "--null", "--name-only", "--list"])
        .envs([("GIT_CONFIG_NOSYSTEM", "1"), ("GIT_CONFIG_GLOBAL", "/dev/null")])
        .class(ChildClass::Tool);
    spec.cwd = Some(folder.to_owned());
    let mut child = spawn(&spec).unwrap();
    let mut said = Vec::new();
    let hang = Duration::from_secs(25);
    let mut stdout = child.take_stdout().unwrap();
    timeout(hang, stdout.read_to_end(&mut said)).await.expect("git hung").unwrap();
    timeout(hang, child.wait()).await.expect("git did not exit").unwrap();
    let said = String::from_utf8(said).unwrap();
    let names = said.split_terminator('\0').map(|name| name.rsplit('.').next().unwrap());
    names.map(str::to_owned).collect()
}
