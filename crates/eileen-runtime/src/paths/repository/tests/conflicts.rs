//! A repository with files in conflict, and the index that says so.

use super::{Computer, FORMS, JOB, NONE};
use crate::paths::PathForm;
use crate::paths::repository::Unclear;
use crate::paths::repository::conflicts::{MAX_CONFLICTS, MAX_NAME, in_conflict};

/// An index of `version`, as git writes it, with `entries`: the name of each, and which side of a
/// conflict it is, or 0.
fn index(version: u8, entries: &[(&str, u8)]) -> Vec<u8> {
    index_with(20, version, entries)
}

/// The same, with hashes of `hash` bytes.
fn index_with(hash: usize, version: u8, entries: &[(&str, u8)]) -> Vec<u8> {
    let count = u8::try_from(entries.len()).unwrap();
    let mut text = [&b"DIRC"[..], &[0, 0, 0, version, 0, 0, 0, count]].concat();
    let mut before = "";
    for (name, stage) in entries {
        let start = text.len();
        text.resize(start + 40 + hash, 7);
        let length = u16::try_from(name.len().min(0xfff)).unwrap();
        text.extend((u16::from(*stage) << 12 | length).to_be_bytes());
        if version == 4 {
            let same = before.bytes().zip(name.bytes()).take_while(|(a, b)| a == b).count();
            text.push(u8::try_from(before.len() - same).unwrap());
            text.extend(&name.as_bytes()[same..]);
            text.push(0);
        } else {
            text.extend(name.as_bytes());
            text.push(0);
            text.resize(start + (text.len() - start).next_multiple_of(8), 0);
        }
        before = name;
    }
    text.resize(text.len() + hash, 7);
    text
}

/// `text` with an extension of the name `name` in it.
fn with_extension(mut text: Vec<u8>, name: &str) -> Vec<u8> {
    let hash = text.split_off(text.len() - 20);
    text.extend(name.as_bytes());
    text.extend([0, 0, 0, 3, 1, 2, 3]);
    [text, hash].concat()
}

/// `git diff` opens it by its name, behind a link too.
#[test]
fn a_file_in_conflict_that_a_link_leads_away_from_gives_no_fact() {
    let rows: &[(&[(&str, u8)], &str)] = &[
        (&[], JOB),
        (&[("a", 0), ("keys/id", 0)], JOB),
        (&[("a", 1), ("a", 2), ("a", 3), ("sub/b", 2)], JOB),
        // Nothing has this name, so nothing is opened. Nor has anything that of a whole folder.
        (&[("sub/gone", 1), ("sub/gone", 3)], JOB),
        (&[("sub/gone/x", 1)], JOB),
        (&[("a", 1), ("keys/id", 2)], NONE),
        (&[("sub/keys/id", 2)], NONE),
        // A link that is itself in conflict, wherever it leads: git prints that, and opens nothing.
        (&[("inside", 1), ("outside", 1), ("sub/lost", 1)], JOB),
        // Another folder of the job's, and one below a folder whose name differs in capitals.
        (&[("other/b", 1)], NONE),
        (&[("DEEP/x", 1)], NONE),
        // A link to nothing.
        (&[("lost/x", 3)], NONE),
    ];
    for form in FORMS {
        for version in 2..=4 {
            let mut computer = Computer::new(form);
            computer.add("~/job/a").add("~/job/sub/b").add("~/.ssh/id");
            computer.link("~/job/keys", "~/.ssh").link("~/job/inside", "~/job/a");
            computer.link("~/job/sub/keys", "~/.ssh");
            computer.link("~/job/lost", "~/nothing").link("~/job/sub/lost", "~/nothing");
            computer.link("~/job/outside", "~/.ssh/id").link("~/job/other", "~/job/sub");
            computer.add("~/job/deep/er/x").link("~/job/DEEP", "~/job/deep/er");
            for (entries, expected) in rows {
                computer.write("~/job/.git/index", index(version, entries));
                assert_eq!(computer.found("~/job"), *expected, "{entries:?} in {form:?}");
            }
        }
    }
}

/// On the disk that is made up here, a link stands for the other spelling of a name too.
#[test]
fn a_folder_may_be_known_by_other_capitals_below_the_working_tree() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        computer.add("~/job/sub/b").link("~/job/SUB", "~/job/sub");
        computer.write("~/job/.git/index", index(2, &[("SUB/b", 1)]));
        assert_eq!(computer.found("~/job"), JOB, "{form:?}");
        // Above it, another folder has them on Linux.
        computer.add("~/JOB/up/b").link("~/job/up", "~/JOB/up");
        computer.write("~/job/.git/index", index(2, &[("up/b", 1)]));
        let expected = if form == PathForm::Windows { JOB } else { NONE };
        assert_eq!(computer.found("~/job"), expected, "{form:?}");
    }
}

/// How the repository is kept that the job started with is the user's choice, but then git opens
/// the names in that working tree.
#[test]
fn names_in_conflict_of_a_working_tree_elsewhere_give_no_fact() {
    for form in FORMS {
        for (config, value, expected) in [
            ("config", "..", JOB),
            ("config", "../../main", NONE),
            ("config.worktree", "..", JOB),
            ("config.worktree", "../../main", NONE),
        ] {
            let mut computer = Computer::new(form);
            computer.add("~/job/a").add("~/main/a");
            computer
                .write(&format!("~/job/.git/{config}"), format!("[core]\nworktree = {value}\n"));
            computer.write("~/job/.git/index", index(2, &[("a", 0)]));
            assert_eq!(computer.found("~/job"), JOB, "no conflict, {config} in {form:?}");
            computer.write("~/job/.git/index", index(2, &[("a", 1)]));
            assert_eq!(computer.found("~/job"), expected, "{value} in {config} in {form:?}");
        }
    }
}

#[test]
fn the_settings_say_how_long_a_hash_is() {
    for form in FORMS {
        for (settings, hash, inside, outside) in [
            ("", 20, JOB, NONE),
            ("", 32, NONE, NONE),
            ("objectFormat = sha1", 20, JOB, NONE),
            ("objectformat = sha256", 32, JOB, NONE),
            ("objectformat = sha256", 20, NONE, NONE),
            // Git takes the last one. Nobody here knows which that is.
            ("objectFormat = sha1\nobjectFormat = sha256", 32, NONE, NONE),
            ("objectFormat = sha512", 20, NONE, NONE),
        ] {
            let mut computer = Computer::new(form);
            computer.add("~/job/sub/b").add("~/.ssh/id").link("~/job/keys", "~/.ssh");
            computer.write("~/job/.git/config", format!("[extensions]\n{settings}\n"));
            for (name, expected) in [("sub/b", inside), ("keys/id", outside)] {
                let entries = [("a", 0), (name, 1), (name, 2)];
                computer.write("~/job/.git/index", index_with(hash, 2, &entries));
                assert_eq!(computer.found("~/job"), expected, "{name}, {settings:?} in {form:?}");
            }
        }
    }
}

/// Nobody knows how to read the index then, whoever's choice it is that they are a link.
#[test]
fn settings_that_nobody_can_read_leave_an_index_unclear() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        computer.add("~/job/a").add("~/settings").link("~/job/.git/config", "~/settings");
        assert_ne!(computer.found("~/job"), NONE, "no index, in {form:?}");
        computer.write("~/job/.git/index", index(2, &[("a", 0)]));
        assert_eq!(computer.found("~/job"), NONE, "{form:?}");
    }
}

/// A character of the name to git, and a folder's end to Windows.
#[test]
fn a_backslash_in_a_name_in_conflict_is_unclear_in_windows_form() {
    for form in FORMS {
        let mut computer = Computer::new(form);
        computer.add("~/job/a").add("~/.ssh/id").link("~/job/keys", "~/.ssh");
        for (stage, windows) in [(0, JOB), (1, NONE)] {
            computer.write("~/job/.git/index", index(2, &[("keys\\id", stage)]));
            let expected = if form == PathForm::Windows { windows } else { JOB };
            assert_eq!(computer.found("~/job"), expected, "stage {stage} in {form:?}");
        }
    }
}

#[test]
fn an_index_that_nobody_can_read_gives_no_fact() {
    let one = index(2, &[("a", 1)]);
    let many: Vec<_> = (0..=MAX_CONFLICTS).map(|n| format!("a{n:03}")).collect();
    let many: Vec<_> = many.iter().map(|name| (name.as_str(), 1)).collect();
    for form in FORMS {
        let mut computer = Computer::new(form);
        computer.add("~/job/a");
        for (text, expected) in [
            (index(2, &many[1..]), JOB),
            (index(2, &many), NONE),
            (with_extension(one.clone(), "TREE"), JOB),
            // The rest of it is in another file.
            (with_extension(one.clone(), "link"), NONE),
            (index(5, &[]), NONE),
            (b"CRID".iter().chain(&one[4..]).copied().collect(), NONE),
            (Vec::new(), NONE),
        ] {
            computer.write("~/job/.git/index", &text);
            assert_eq!(computer.found("~/job"), expected, "{:?} in {form:?}", text.get(..8));
        }
        computer.write("~/job/.git/index", &one);
        assert_eq!(computer.found("~/job"), JOB);
        computer.lock("~/job/.git/index");
        assert_eq!(computer.found("~/job"), NONE, "{form:?}");
    }
}

/// Git writes the whole of it or nothing.
#[test]
fn an_index_that_ends_early_is_unclear() {
    for version in 2..=4 {
        let text = index(version, &[("a", 0), ("keys/id", 1), ("keys/id", 2), ("keys/x", 3)]);
        let found = in_conflict(&with_extension(text.clone(), "TREE"), 20).unwrap();
        assert_eq!(found, ["keys/id", "keys/x"], "version {version}");
        for end in 0..text.len() {
            assert!(matches!(in_conflict(&text[..end], 20), Err(Unclear)), "{end} of {version}");
        }
    }
}

#[test]
fn a_name_that_is_no_text_is_unclear() {
    let mut text = index(2, &[("a", 1)]);
    let at = text.iter().position(|byte| *byte == b'a').unwrap();
    text[at] = 0xe9;
    assert!(in_conflict(&text, 20).is_err());
    // Without a conflict it is nobody's concern.
    let flags = at - 2;
    text[flags] = 0;
    assert_eq!(in_conflict(&text, 20).unwrap(), [""; 0]);
}

/// One of version 4 says of each name only how it goes on from the one before it, so a short index
/// could ask for a great deal of memory.
#[test]
fn a_name_longer_than_any_path_is_unclear() {
    let long = "a".repeat(MAX_NAME);
    assert_eq!(in_conflict(&index(2, &[(&long, 1)]), 20).unwrap(), [long.as_str()]);
    for stage in [0, 1] {
        let longer = [long.as_str(), "a"].concat();
        assert!(in_conflict(&index(2, &[(&longer, stage)]), 20).is_err(), "stage {stage}");
    }
}
