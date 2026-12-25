//! The names of git's settings, read by every git of this computer and found by
//! [`places`]: whatever git takes for a setting has to stand in a place that is looked at.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;

use crate::paths::repository::settings::places;
use crate::paths::tests::git::{gits, said};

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
