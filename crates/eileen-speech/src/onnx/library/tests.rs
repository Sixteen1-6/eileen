//! The choice of the file, and files that are no ONNX Runtime. The library itself is not here
//! unless `cargo xtask fetch-native` has run, so CI meets every refusal and no model. A process
//! opens one library at most, so a test opens one too: nextest gives each its own process.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{env, fs, process};

use super::{LIBRARY, LibraryError, NAMED, library, once, shipped};
use crate::models::tests::read;
use crate::onnx::{LoadError, session};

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
    assert!(matches!(named(&gone), Err(LibraryError::Missing(path)) if path == gone));
    let folder = there().parent().unwrap().to_owned();
    assert!(matches!(named(&folder), Err(LibraryError::Missing(path)) if path == folder));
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

#[test]
fn a_library_that_is_not_onnx_runtime_is_refused_with_its_path() {
    // The C library this test runs on.
    let maps = fs::read_to_string("/proc/self/maps").unwrap();
    let mut mapped = maps.lines().filter_map(|line| Some(&line[line.find('/')?..]));
    let libc = mapped.find(|path| path.contains("/libc.so")).unwrap();
    let refused = once(|| Ok(libc.into())).unwrap_err();
    assert!(matches!(refused, LibraryError::NotOpened(_)), "{refused}");
    let said = refused.to_string();
    assert!(said.contains(libc) && said.contains("OrtGetApiBase"), "{said}");
}

/// `ort` would answer the second try with `Ok`, and the first call after it would read a handle
/// that nobody wrote.
#[test]
fn a_library_that_did_not_open_is_never_tried_again() {
    let text = env::temp_dir().join(format!("eileen-no-library-{}", process::id()));
    fs::write(&text, "not a library").unwrap();
    let first = once(|| Ok(text.clone()));
    let second = once(|| Ok(text.clone()));
    fs::remove_file(&text).unwrap();
    for refused in [first.unwrap_err(), second.unwrap_err()] {
        assert!(matches!(refused, LibraryError::NotOpened(_)), "{refused}");
        assert!(refused.to_string().contains(text.to_str().unwrap()), "{refused}");
    }
    let model = session(&read(Some(b"abc")).unwrap(), 1, &["input"], &["output"]);
    assert!(matches!(model, Err(LoadError::Library(LibraryError::NotOpened(_)))), "{model:?}");
}

#[test]
fn only_the_commit_eileen_ships_is_the_right_build() {
    let text = |branch: &str, commit: &str| {
        format!("ORT Build Info: git-branch={branch}, git-commit-id={commit}, build type=Release")
    };
    // What the library's own bytes hold.
    assert!(shipped(&text("HEAD", "33ca962823, fp8-kv-cache=1")));
    for (branch, commit) in [("HEAD", "a83fc4d58c"), ("33ca962823", "a83fc4d58c"), ("HEAD", "")] {
        assert!(!shipped(&text(branch, commit)), "{branch} {commit}");
    }
    let build = text("HEAD", "a83fc4d58c");
    let other = LibraryError::OtherBuild { path: "/lib/ort.so".into(), build: build.clone() };
    let said = other.to_string();
    assert!(said.contains("/lib/ort.so") && said.contains(&build), "{said}");
}

/// Reaching `ort` with no library open would panic, or open whichever one the loader finds.
#[test]
fn loading_a_model_opens_the_library_first_or_says_where_it_is_missing() {
    let no_model = read(Some(b"abc")).unwrap();
    let refused = session(&no_model, 1, &["input"], &["output"]).unwrap_err();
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
