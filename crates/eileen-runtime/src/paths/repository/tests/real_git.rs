//! What every git of this computer makes of its files, held against what is read of them here:
//! whatever it takes for a setting has to stand in a place that is looked at ([`places`]), and what
//! it says is in conflict is what its index says ([`in_conflict`]).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;

use crate::paths::repository::conflicts::in_conflict;
use crate::paths::repository::settings::places;
use crate::paths::tests::git::{gits, ran, said};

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
    for git in gits() {
        let list = "config --file settings --null --name-only --list";
        let list = said(&git, list, &folder).await;
        // Without the sections that they stand in.
        let read = list.split_terminator('\0').map(|name| name.rsplit('.').next().unwrap());
        let read: Vec<_> = read.map(str::to_owned).collect();
        assert_eq!(read.len(), count, "{} takes every spelling", git.display());
        let missed: Vec<_> = read.iter().filter(|name| !looked_at.contains(*name)).collect();
        assert!(missed.is_empty(), "{} reads {missed:?}", git.display());
    }
    fs::remove_dir_all(folder).unwrap();
}

#[tokio::test]
async fn git_and_the_index_that_is_read_here_name_the_same_files_in_conflict() {
    let folder = std::env::temp_dir().join(format!("eileen-conflicts-{}", std::process::id()));
    let hashes = [("sha1", 20), ("sha256", 32)];
    for (git, (format, hash)) in gits().iter().flat_map(|git| hashes.map(|hash| (git, hash))) {
        fs::create_dir_all(folder.join("sub")).unwrap();
        let write = |text: &str| {
            for name in ["a", "sub/a-long-name-in-a-folder", "sub/b", "z"] {
                fs::write(folder.join(name), text).unwrap();
            }
        };
        let init = format!("init --quiet --initial-branch=one --object-format={format}");
        said(git, &init, &folder).await;
        for (branch, text) in [("one", "1"), ("two", "2"), ("one", "3")] {
            if text != "1" {
                let make =
                    if branch == "two" { "switch --quiet -c two" } else { "switch --quiet one" };
                said(git, make, &folder).await;
            }
            write(text);
            fs::write(folder.join(format!("only-{text}")), text).unwrap();
            said(git, "add .", &folder).await;
            said(git, "commit --quiet -m x", &folder).await;
        }
        let conflicts = || {
            let index = fs::read(folder.join(".git/index")).unwrap();
            in_conflict(&index, hash).unwrap()
        };
        assert_eq!(conflicts(), [""; 0], "{}", git.display());
        assert!(!ran(git, "merge --quiet two", &folder).await.1.success());
        // With this, a file that is only going to be added has more flags.
        fs::write(folder.join("later"), "x").unwrap();
        said(git, "add --intent-to-add later", &folder).await;
        for version in ["2", "3", "4"] {
            said(git, &format!("update-index --index-version {version}"), &folder).await;
            let list = said(git, "diff --name-only --diff-filter=U -z", &folder).await;
            let list: Vec<_> = list.split_terminator('\0').collect();
            assert_eq!(list.len(), 4, "{} has all of them", git.display());
            assert_eq!(conflicts(), list, "{} and version {version}", git.display());
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
