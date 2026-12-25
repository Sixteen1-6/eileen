//! The choice of the file, and files that are no ONNX Runtime. The library itself is here
//! only where `cargo xtask fetch-native` has run, as CI's test jobs do first. A process
//! opens one library at most, so a test opens one too: nextest gives each its own process.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{env, fs};

use super::{LIBRARY, LibraryError, NAMED, library, once, shipped};
use crate::models::tests::{read, with_abc};
use crate::onnx::{LoadError, open_file, session};

/// A file that is there under a full path, which each test here only names.
fn there() -> PathBuf {
    env::current_exe().unwrap()
}

#[test]
fn without_the_variable_only_the_file_beside_the_program_is_opened() {
    let missing = there().with_file_name("no-such-library.so");
    for unset in [None, Some(OsString::new())] {
        assert_eq!(library(unset.clone(), there()).unwrap(), there());
        let refused = library(unset, missing.clone()).unwrap_err();
        assert!(matches!(&refused, LibraryError::Missing(path) if *path == missing), "{refused}");
        assert!(refused.to_string().contains(missing.to_str().unwrap()), "{refused}");
    }
}

#[test]
fn the_variable_names_another_file_by_its_full_path() {
    let missing = there().with_file_name("no-such-library.so");
    let named = |path: &Path| library(Some(path.into()), missing.clone());
    assert_eq!(named(&there()).unwrap(), there());
    let gone = there().with_file_name("gone.so");
    let refused = named(&gone).unwrap_err();
    assert!(matches!(&refused, LibraryError::NamedMissing(path) if *path == gone), "{refused}");
    assert!(refused.to_string().contains(NAMED), "{refused}");
    let folder = there().parent().unwrap().to_owned();
    assert!(matches!(named(&folder), Err(LibraryError::NamedMissing(path)) if path == folder));
}

#[test]
fn a_path_that_is_not_full_never_reaches_the_loader() {
    // The last two are files of this crate's folder, where its tests run.
    for name in
        ["libonnxruntime.so", LIBRARY, "lib/libonnxruntime.so", "Cargo.toml", "./Cargo.toml"]
    {
        let refused = library(Some(name.into()), there()).unwrap_err();
        assert!(matches!(&refused, LibraryError::NotFull(path) if path == name), "{refused}");
        assert!(refused.to_string().contains(NAMED), "{refused}");
    }
}

/// The system's C library, which every program here has open already.
fn libc() -> String {
    if cfg!(windows) {
        let system = env::var("SystemRoot").unwrap();
        format!(r"{system}\System32\kernel32.dll")
    } else if cfg!(target_os = "macos") {
        "/usr/lib/libSystem.B.dylib".to_owned()
    } else {
        let maps = fs::read_to_string("/proc/self/maps").unwrap();
        let mut mapped = maps.lines().filter_map(|line| line.get(line.find('/')?..));
        mapped.find(|path| path.contains("/libc.so")).unwrap().to_owned()
    }
}

#[test]
fn a_library_that_is_not_onnx_runtime_is_refused_with_its_path() {
    let libc = libc();
    let libc = libc.as_str();
    let refused = once(|| Ok(libc.into())).unwrap_err();
    assert!(matches!(refused, LibraryError::NotOpened(_)), "{refused}");
    let said = refused.to_string();
    assert!(said.contains(libc) && said.contains("OrtGetApiBase"), "{said}");
}

/// `ort` would answer the second try with `Ok`, and the first call after it would read a handle
/// that nobody wrote.
#[test]
fn a_library_that_did_not_open_is_never_tried_again() {
    let text = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    for _ in 0..2 {
        let refused = once(|| Ok(text.into())).unwrap_err();
        assert!(matches!(refused, LibraryError::NotOpened(_)), "{refused}");
        let said = refused.to_string();
        // The second part is the loader's own reason, in parentheses.
        let reason = if cfg!(target_os = "linux") {
            "invalid ELF header"
        } else if cfg!(target_os = "macos") {
            "not valid mach-o file"
        } else {
            " ("
        };
        assert!(said.contains(text) && said.contains(reason), "{said}");
    }
    let model = session(&read(Some(b"abc")).unwrap(), 1, &["input"], &["output"]);
    assert!(matches!(model, Err(LoadError::Library(LibraryError::NotOpened(_)))), "{model:?}");
}

#[test]
fn only_the_commit_eileen_ships_is_the_right_build() {
    let text = |branch: &str, commit: &str| {
        format!("ORT Build Info: git-branch={branch}, git-commit-id={commit}, build type=Release")
    };
    let path = Path::new("/lib/ort.so");
    // What the library's own bytes hold.
    shipped(path.into(), &text("HEAD", "33ca962823, fp8-kv-cache=1")).unwrap();
    for (branch, commit) in [("HEAD", "a83fc4d58c"), ("33ca962823", "a83fc4d58c"), ("HEAD", "")] {
        let build = text(branch, commit);
        let refused = shipped(path.into(), &build).unwrap_err();
        assert!(matches!(refused, LibraryError::OtherBuild { .. }), "{refused}");
        let said = refused.to_string();
        assert!(said.contains("/lib/ort.so") && said.contains(&build), "{said}");
    }
}

/// Reaching `ort` with no library open would panic, or open whichever one the loader finds.
#[test]
fn loading_a_model_opens_the_library_first_or_says_where_it_is_missing() {
    let no_model = read(Some(b"abc")).unwrap();
    opened_first(session(&no_model, 1, &["input"], &["output"]));
}

/// The same for a model ONNX Runtime reads by its path, the first way to `ort` of this process.
#[test]
fn opening_a_model_file_opens_the_library_first_or_says_where_it_is_missing() {
    opened_first(with_abc(Some(b"abc"), |model, models| {
        open_file(&model.check(models).unwrap(), 1, &["input"], &["output"])
    }));
}

/// That the first load of a process, which `loaded` is, opened the library before it reached
/// `ort`: the model is refused by the open library, or the library is missing beside the program.
/// With the library named, `ort` would open the same one by itself, so what shows it was asked
/// first is that [`once`] keeps an answer and does not look for a library again.
fn opened_first(loaded: Result<ort::session::Session, LoadError>) {
    let refused = loaded.unwrap_err();
    let asked = once(|| Err(LibraryError::NotFull("never asked".into())));
    assert!(!matches!(asked, Err(LibraryError::NotFull(_))), "the load did not open the library");
    if env::var_os(NAMED).is_some_and(|path| !path.is_empty()) {
        // `cargo xtask` gives its tests the library once `fetch-native` has run here.
        assert!(matches!(refused, LoadError::Model(_)), "{refused}");
    } else {
        let beside = there().with_file_name(LIBRARY);
        assert!(
            matches!(&refused, LoadError::Library(LibraryError::Missing(path)) if *path == beside),
            "{refused}"
        );
    }
}

/// `ort` turns ONNX Runtime's reports to its makers on by default on Windows, and no test can see
/// whether they are on. This holds the line that turns them off as the environment is made.
#[test]
fn the_environment_is_made_with_its_reports_off() {
    let source = include_str!("../library.rs");
    let line = "let _: bool = environment.with_telemetry(false).commit();";
    assert_eq!(source.matches(line).count(), 1, "start() makes the environment with telemetry off");
    assert_eq!(source.matches(".commit()").count(), 1, "and commits no other options");
}

/// Every test binary is a debug build, so no test sees what [`open`](super::open) does in a
/// release. This holds the one line that decides it: only a debug build reads the variable.
#[test]
fn only_a_debug_build_reads_the_variable() {
    let source = include_str!("../library.rs");
    let line = "let named = if cfg!(debug_assertions) { env::var_os(NAMED) } else { None };";
    assert_eq!(source.matches(line).count(), 1, "open() reads {NAMED} only in a debug build");
    assert_eq!(source.matches("env::var_os(").count(), 1, "and nothing else reads a variable");
}
