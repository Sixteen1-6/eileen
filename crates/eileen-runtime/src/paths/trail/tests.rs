//! Paths followed by name, in both forms: what a full path is, what stays of its names and how many
//! it may have, where `..` may go, and the folder above a final path.

use std::collections::BTreeMap;
use std::time::Duration;

use eileen_platform::Deadline;

use super::{Trail, above};
use crate::paths::place::{Ask, MAX_DEPTH, Place, Unclear};
use crate::paths::tests::disk::{Disk, shown, spelled};
use crate::paths::{PathForm, PathScope};

const FORMS: [PathForm; 2] = [PathForm::Windows, PathForm::Linux];

/// A disk with `~/job/sub`, and `~/job/out`, a link to `~/other/sub`.
fn disk(form: PathForm) -> Disk {
    let mut disk = Disk::new(form);
    disk.verbatim = form == PathForm::Windows;
    disk.add(&spelled(form, "~/job/sub")).add(&spelled(form, "~/other/sub"));
    disk.link(&spelled(form, "~/job/out"), &spelled(form, "~/other/sub"));
    disk
}

/// Runs `with` with what a trail on `disk` is followed with.
fn asking<T>(disk: &Disk, with: impl FnOnce(Ask<'_>) -> T) -> T {
    let (env, scope) = (BTreeMap::new(), PathScope::default());
    let at = Place { form: disk.form, cwd: "", env: &env, scope: &scope };
    with(Ask { at, probe: disk, deadline: Deadline::after(Duration::from_secs(1)) })
}

#[test]
fn a_full_path_is_read_name_by_name() {
    for form in FORMS {
        let disk = disk(form);
        let path = |path: &str| {
            asking(&disk, |ask| Trail::of(path, ask).map(|trail| shown(form, &trail.path(form))))
        };
        for written in ["~", "~/job", "~/job//./sub/", "~/new/a b"] {
            let tidy = written.replace("//./", "/");
            let expected = tidy.trim_end_matches('/').to_owned();
            assert_eq!(path(&spelled(form, written)), Ok(expected), "{written} in {form:?}");
        }
        for relative in ["", "job", ".", "..", "C:", "C:job", "~"] {
            assert_eq!(path(relative), Err(Unclear), "{relative:?} in {form:?}");
        }
    }
    let disk = disk(PathForm::Windows);
    let path = |path: &str| {
        asking(&disk, |ask| Trail::of(path, ask).map(|trail| trail.path(PathForm::Windows)))
    };
    for (written, expected) in [
        ("c:/a/b", Ok(r"C:\a\b")),
        (r"\\?\c:\a", Ok(r"C:\a")),
        (r"\\host\share\a/b", Ok(r"\\host\share\a\b")),
        ("//host/share", Ok(r"\\host\share\")),
        (r"\a", Err(Unclear)),
        ("/a", Err(Unclear)),
        (r"\\host", Err(Unclear)),
        (r"\\.\pipe\a", Err(Unclear)),
        (r"\\?\Volume{1}\a", Err(Unclear)),
        ("C:/a:b", Err(Unclear)),
        ("C:/a*", Err(Unclear)),
        ("C:/a\tb", Err(Unclear)),
    ] {
        assert_eq!(path(written), expected.map(str::to_owned), "{written}");
    }
}

#[test]
fn a_path_has_at_most_as_many_names_as_are_walked() {
    for form in FORMS {
        let disk = disk(form);
        // The home is two of them.
        let deep = |names: usize| format!("~{}", "/d".repeat(names - 2));
        let is_read =
            |path: &str| asking(&disk, |ask| Trail::of(&spelled(form, path), ask).is_ok());
        assert!(is_read(&deep(MAX_DEPTH)), "{form:?}");
        assert!(!is_read(&deep(MAX_DEPTH + 1)), "{form:?}");
        // One that a `..` takes away counts no more.
        assert!(is_read(&format!("~/job{}", "/sub/..".repeat(MAX_DEPTH))), "{form:?}");
    }
}

#[test]
fn a_dot_dot_goes_only_where_both_readings_go() {
    for form in FORMS {
        let disk = disk(form);
        let from_job = |rest: &str, fixed: bool| -> Result<String, Unclear> {
            asking(&disk, |ask| {
                let mut trail = Trail::of(&spelled(form, "~/job"), ask)?;
                if fixed {
                    trail.fix();
                }
                trail.follow(rest, ask)?;
                Ok(shown(form, &trail.path(form)))
            })
        };
        for (rest, expected) in [
            ("..", Ok("~")),
            ("sub/..", Ok("~/job")),
            ("sub/../../other", Ok("~/other")),
            ("out/a", Ok("~/job/out/a")),
            ("out/..", Err(Unclear)),
            // A name that nothing has yet, which a program may make on its way.
            ("new/../a", Err(Unclear)),
            ("out/new/..", Err(Unclear)),
            ("out/new/../..", Err(Unclear)),
        ] {
            let expected = expected.map(str::to_owned);
            assert_eq!(from_job(rest, false), expected, "{rest} in {form:?}");
        }
        for (rest, expected) in
            [("sub/..", Ok("~/job")), ("..", Err(Unclear)), ("sub/../..", Err(Unclear))]
        {
            let expected = expected.map(str::to_owned);
            assert_eq!(from_job(rest, true), expected, "{rest} fixed in {form:?}");
        }
    }
}

#[test]
fn the_folder_above_a_final_path_ends_at_its_root() {
    let windows = [
        (r"C:\a\b", Some(r"C:\a")),
        (r"C:\a", Some(r"C:\")),
        (r"C:\", None),
        (r"\\?\C:\a\b", Some(r"\\?\C:\a")),
        (r"\\?\C:\a", Some(r"\\?\C:\")),
        (r"\\?\Volume{1}\a", Some(r"\\?\Volume{1}\")),
        (r"\\?\Volume{1}\", None),
        (r"\\host\share\a", None),
        ("a", None),
    ];
    let linux = [("/a/b", Some("/a")), ("/a", Some("/")), ("/", None), ("a", None)];
    for (form, rows) in [(PathForm::Windows, &windows[..]), (PathForm::Linux, &linux)] {
        for (path, expected) in rows {
            assert_eq!(above(path, form).as_deref(), *expected, "{path} in {form:?}");
        }
    }
}
