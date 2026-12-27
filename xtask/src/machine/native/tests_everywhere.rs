//! What `fetch-native` does alike on every system: the table, the lock and the errors that name
//! their file, and on macOS and Linux the whole fetch from an archive made here with the
//! system's own tar. Nothing here reaches the network.

use std::fs;
use std::path::Path;

use super::{LOCK, Library, MACOS_ARM64, ONNX_RUNTIME, WINDOWS_X64, for_system};
use crate::cli::FetchNativeOptions;
use crate::machine::NativeArchive;
use crate::repo::mem::ScratchGit;

/// A pin no server holds, of an archive with the three bytes `abc`.
const UNSERVED: Library = Library {
    archive: NativeArchive {
        file: "onnxruntime-t-9.tgz",
        url: "https://example.invalid/onnxruntime-t-9.tgz",
        size: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        folder: "onnxruntime-t-9",
    },
    prefix: "onnxruntime-t-",
    unzip: "--gzip",
    file: "libort.9",
    size: 1,
};

/// A network that must not be asked.
fn offline(url: &str, _: &Path) -> bool {
    panic!("asked the network for {url}")
}

#[test]
fn each_system_section_4_1_pins_has_its_own_library() {
    let pinned = |os, arch| for_system(os, arch).map(|library| library.archive.file);
    assert_eq!(pinned("windows", "x86_64"), Some(WINDOWS_X64.archive.file));
    assert_eq!(pinned("macos", "aarch64"), Some(MACOS_ARM64.archive.file));
    assert_eq!(pinned("linux", "x86_64"), Some(ONNX_RUNTIME.archive.file));
    for (os, arch) in [("linux", "aarch64"), ("macos", "x86_64"), ("windows", "aarch64")] {
        assert_eq!(pinned(os, arch), None, "{os} on {arch}");
    }
}

#[test]
fn the_windows_and_macos_pins_are_section_4_1s() {
    let build = fs::read_to_string(crate::repo_root().join("docs/BUILD.md")).unwrap();
    let grouped = |bytes: u64| {
        let digits = bytes.to_string();
        let groups: Vec<&str> =
            digits.as_bytes().rchunks(3).rev().map(|g| str::from_utf8(g).unwrap()).collect();
        format!("{} bytes", groups.join(","))
    };
    // Section 4.1 gives the size of the Windows library; the macOS one's, measured from the
    // archive, waits for an amendment of the table.
    for (row, library, sized) in
        [("| Windows x64 | ", WINDOWS_X64, true), ("| macOS arm64 | ", MACOS_ARM64, false)]
    {
        let line = build.lines().find(|line| line.starts_with(row)).unwrap();
        let Library { archive, prefix, file, size, .. } = library;
        for pinned in [archive.file, archive.sha256, file, &grouped(archive.size)] {
            assert!(line.contains(pinned), "{pinned}: {line}");
        }
        assert!(!sized || line.contains(&grouped(size)), "{}: {line}", grouped(size));
        assert!(archive.url.starts_with("https://github.com/"), "{}", archive.url);
        assert!(archive.url.ends_with(&format!("/{}", archive.file)), "{}", archive.url);
        assert!(archive.file.starts_with(archive.folder), "it unpacks to its folder");
        assert!(archive.file.starts_with(prefix), "{prefix}");
    }
}

#[test]
fn a_second_fetch_stops_at_once_and_touches_nothing() {
    let scratch = ScratchGit::new("native-lock");
    let root = scratch.path().join("native");
    // Another worktree's download, which looks like what an older pin left.
    scratch.write("native/onnxruntime-t-8.tgz.partial", "another fetch's download");
    let held = fs::File::create(root.join(LOCK)).unwrap();
    held.lock().unwrap();
    let mut out = Vec::new();
    let options = FetchNativeOptions::default();
    let ended = UNSERVED.fetch(&root, &mut offline, options, &mut out).unwrap();
    let said = String::from_utf8(out).unwrap();
    assert_eq!(ended, crate::machine::exit_code(eileen_buildguard::EXIT_NO_SLOT), "{said}");
    assert!(said.contains("another `cargo xtask fetch-native`"), "{said}");
    assert!(root.join("onnxruntime-t-8.tgz.partial").is_file(), "the other's download is kept");
}

#[test]
fn a_file_step_that_fails_names_its_file() {
    let scratch = ScratchGit::new("native-step");
    // A file where the native folder belongs.
    scratch.write("native", "not a folder");
    let root = scratch.path().join("native");
    let mut out = Vec::new();
    let options = FetchNativeOptions::default();
    let error = UNSERVED.fetch(&root, &mut offline, options, &mut out).unwrap_err().to_string();
    assert!(error.contains(&root.display().to_string()), "{error}");
}

/// The whole fetch through the system's own tar, which is bsdtar on macOS.
#[cfg(unix)]
#[test]
fn the_library_alone_comes_out_of_an_archive_of_this_systems_tar() {
    use std::process::{Command, ExitCode};

    let scratch = ScratchGit::new("native-tar");
    scratch.write("made/onnxruntime-t-9/lib/libort.9", "L");
    scratch.write("made/onnxruntime-t-9/include/ort.h", "a header");
    let packed = scratch.path().join("made.tgz");
    let mut tar = Command::new("tar");
    tar.args(["--create", "--gzip", "--file"]).arg(&packed);
    tar.arg("--directory").arg(scratch.path().join("made")).arg("onnxruntime-t-9");
    assert!(tar.status().unwrap().success(), "tar made no archive");
    let archive = fs::read(&packed).unwrap();
    let sha256 = crate::sha256::hex(&crate::sha256::digest_reader(archive.as_slice()).unwrap());
    let library = Library {
        archive: NativeArchive {
            size: archive.len().try_into().unwrap(),
            sha256: sha256.leak(),
            ..UNSERVED.archive
        },
        ..UNSERVED
    };
    let root = scratch.path().join("native");
    let mut network = |_: &str, to: &Path| fs::write(to, &archive).is_ok();
    let mut out = Vec::new();
    let options = FetchNativeOptions { print_env: true };
    let ended = library.fetch(&root, &mut network, options, &mut out).unwrap();
    let path = root.join("onnxruntime-t-9/lib/libort.9");
    let said = String::from_utf8(out).unwrap();
    assert_eq!((ended, said), (ExitCode::SUCCESS, format!("ORT_DYLIB_PATH={}\n", path.display())));
    assert_eq!(fs::read_to_string(&path).unwrap(), "L");
    assert!(!root.join("onnxruntime-t-9/include").exists(), "nothing else is kept");
}
