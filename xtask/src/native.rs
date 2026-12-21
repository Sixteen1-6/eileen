//! `cargo xtask fetch-native` and the native table (BUILD.md section 4.1): the one pinned archive
//! each system Eileen ships on takes ONNX Runtime from, and the variable that points every cargo
//! run at the verified library.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use eileen_buildguard::samples;

use crate::cli::FetchNativeOptions;
use crate::machine::run_tool;
use crate::sha256;

/// An archive that holds ONNX Runtime, pinned by its size and hash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NativeArchive {
    /// The file name.
    pub(crate) file: &'static str,
    /// Where it is downloaded from.
    pub(crate) url: &'static str,
    /// Its size in bytes.
    pub(crate) size: u64,
    /// Its SHA-256, lowercase hex.
    pub(crate) sha256: &'static str,
    /// The folder the archive unpacks to.
    pub(crate) folder: &'static str,
    /// The library's name in that folder's `lib`.
    pub(crate) library: &'static str,
}

/// The native table (BUILD.md section 4.1) on Windows: sherpa-onnx's own archive, for the ONNX
/// Runtime 1.28.2 in it, which has the C runtime built in. Nothing else of it is used.
pub(crate) const WINDOWS_X64: NativeArchive = NativeArchive {
    file: "sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-lib.tar.bz2",
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.13.8/sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-lib.tar.bz2",
    size: 8_032_957,
    sha256: "b8eedf41bd6d3779218887b48367bb7a3ece5aaa7667f01f69ee823a12b0a9e7",
    folder: "sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-lib",
    library: "onnxruntime.dll",
};

/// The native table on a Mac with Apple silicon: Microsoft's own archive of ONNX Runtime 1.28.2.
pub(crate) const MACOS_ARM64: NativeArchive = NativeArchive {
    file: "onnxruntime-osx-arm64-1.28.2.tgz",
    url: "https://github.com/microsoft/onnxruntime/releases/download/v1.28.2/onnxruntime-osx-arm64-1.28.2.tgz",
    size: 32_093_967,
    sha256: "c4fceacfc53765d0869dc9180c31ec91054d149017a99d1e80ffe28dc79596de",
    folder: "onnxruntime-osx-arm64-1.28.2",
    library: "libonnxruntime.dylib",
};

/// How the archives of the native table are named, now and in older pins.
const ARCHIVE_PREFIXES: [&str; 2] = ["sherpa-onnx-", "onnxruntime-"];

/// The variable `ort`, and Eileen's debug builds, take ONNX Runtime's path from.
const ORT_DYLIB_PATH: &str = "ORT_DYLIB_PATH";

/// The marker `fetch-native` writes once an archive's hash checked out, holding that hash.
const VERIFIED_SUFFIX: &str = ".verified";

/// The file a `fetch-native` holds locked in the native folder, which every worktree of a
/// computer shares, so that no other one takes its download or its unpack for an older pin's.
const LOCK: &str = "fetch-native.lock";

/// An io error that names the step and the file it failed on.
fn at<'a>(step: &'a str, path: &'a Path) -> impl FnOnce(io::Error) -> io::Error + 'a {
    move |error| io::Error::new(error.kind(), format!("{step} {}: {error}", path.display()))
}

/// Where the native archives live: beside the machine-wide files, whatever `EILEEN_DATA_DIR`
/// says.
fn native_root() -> io::Result<PathBuf> {
    Ok(samples::machine_root()?.join("native"))
}

/// The archive the native table has for an operating system and processor, named as
/// `std::env::consts` names them.
pub(crate) fn archive_for(os: &str, arch: &str) -> Option<NativeArchive> {
    match (os, arch) {
        ("windows", "x86_64") => Some(WINDOWS_X64),
        ("macos", "aarch64") => Some(MACOS_ARM64),
        _ => None,
    }
}

fn archive_here() -> Option<NativeArchive> {
    archive_for(env::consts::OS, env::consts::ARCH)
}

/// The variables every cargo invocation `cargo xtask` makes gets: once `fetch-native` has
/// verified the archive, where ONNX Runtime is; otherwise none.
pub(crate) fn native_env() -> Vec<(String, String)> {
    let env = archive_here().and_then(|archive| env_for(&native_root().ok()?, &archive));
    env.into_iter().collect()
}

/// Whether the tests that open ONNX Runtime have none to open here, and so skip themselves.
pub(crate) fn runtime_missing() -> bool {
    archive_here().is_some() && native_env().is_empty() && env::var_os(ORT_DYLIB_PATH).is_none()
}

/// The variable for `archive` under `root`, when its verified marker and its library are there.
pub(crate) fn env_for(root: &Path, archive: &NativeArchive) -> Option<(String, String)> {
    let marker =
        fs::read_to_string(root.join(format!("{}{VERIFIED_SUFFIX}", archive.file))).ok()?;
    // Joined a part at a time: Windows' loader wants backslashes all through a full path.
    let library = root.join(archive.folder).join("lib").join(archive.library);
    (marker.trim() == archive.sha256 && library.is_file())
        .then(|| (ORT_DYLIB_PATH.to_owned(), library.display().to_string()))
}

/// Whether the file at `path` has `archive`'s size and hash.
pub(crate) fn verify(path: &Path, archive: &NativeArchive) -> io::Result<bool> {
    if fs::metadata(path).map_err(at("reading", path))?.len() != archive.size {
        return Ok(false);
    }
    let file = fs::File::open(path).map_err(at("opening", path))?;
    let digest = sha256::digest_reader(file).map_err(at("hashing", path))?;
    Ok(sha256::hex(&digest) == archive.sha256)
}

/// The entries of `root` an older pin left: anything named like an archive of the native table,
/// its folder or its marker that is not `archive`'s.
pub(crate) fn stale_entries(root: &Path, archive: &NativeArchive) -> io::Result<Vec<PathBuf>> {
    let keep = [
        archive.file.to_owned(),
        archive.folder.to_owned(),
        format!("{}{VERIFIED_SUFFIX}", archive.file),
    ];
    let mut stale = Vec::new();
    for entry in fs::read_dir(root).map_err(at("listing", root))? {
        let entry = entry.map_err(at("listing", root))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let native = ARCHIVE_PREFIXES.iter().any(|prefix| name.starts_with(prefix));
        if native && !keep.contains(&name) {
            stale.push(entry.path());
        }
    }
    stale.sort();
    Ok(stale)
}

/// Unpacks the verified `archive` in `root` and writes its marker; false when tar fails. The
/// marker is written only after a whole unpack, so a folder without it is what an interrupted
/// unpack left: it is removed, and the archive unpacks beside it and is renamed into place, so
/// no half folder is ever trusted.
fn unpack(root: &Path, archive: &NativeArchive) -> io::Result<bool> {
    let folder = root.join(archive.folder);
    let unpacking = root.join(format!("{}.unpacking", archive.folder));
    for leftover in [&folder, &unpacking] {
        if leftover.exists() {
            fs::remove_dir_all(leftover).map_err(at("removing", leftover))?;
        }
    }
    fs::create_dir_all(&unpacking).map_err(at("making", &unpacking))?;
    let mut tar = Command::new("tar");
    // Windows' and macOS's tar tell a bzip2 archive from a gzip one themselves.
    tar.arg("-xf").arg(root.join(archive.file)).arg("-C").arg(&unpacking);
    if !run_tool(&mut tar) {
        return Ok(false);
    }
    let unpacked = unpacked(&unpacking, archive.folder)?;
    fs::rename(&unpacked, &folder).map_err(at("moving into place", &unpacked))?;
    fs::remove_dir_all(&unpacking).map_err(at("removing", &unpacking))?;
    let marker = root.join(format!("{}{VERIFIED_SUFFIX}", archive.file));
    fs::write(&marker, archive.sha256).map_err(at("writing", &marker))?;
    Ok(true)
}

/// The folder `folder` that tar made in `unpacking`, or an error that names what it made instead.
fn unpacked(unpacking: &Path, folder: &str) -> io::Result<PathBuf> {
    let unpacked = unpacking.join(folder);
    if unpacked.is_dir() {
        return Ok(unpacked);
    }
    let mut made = Vec::new();
    for entry in fs::read_dir(unpacking).map_err(at("listing", unpacking))? {
        made.push(
            entry.map_err(at("listing", unpacking))?.file_name().to_string_lossy().into_owned(),
        );
    }
    made.sort();
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("the archive holds no folder {folder}, but [{}]", made.join(", ")),
    ))
}

/// `cargo xtask fetch-native`: downloads the pinned archive for this computer with curl when it
/// is missing or wrong, checks its size and hash, unpacks it with tar, removes what older pins
/// left, and says (or with `--print-env` prints) the variable cargo gets. Where the native table
/// has no archive there is nothing to fetch, and nothing that needs it.
pub(crate) fn fetch_native(
    options: FetchNativeOptions,
    out: &mut dyn Write,
) -> io::Result<ExitCode> {
    let Some(archive) = archive_here() else {
        let text = "fetch-native: nothing to fetch: Eileen ships ONNX Runtime for Windows on x64 \
                    and macOS on Apple silicon (BUILD.md section 4.1)";
        note(options.print_env, out, text)?;
        return Ok(ExitCode::SUCCESS);
    };
    match native_root().and_then(|root| fetch_in(&root, &archive, options, out)) {
        Ok(code) => Ok(code),
        Err(error) => {
            // A failed write of the report fails this note too, and so reaches `run`.
            note(options.print_env, out, &format!("fetch-native: {error}"))?;
            Ok(ExitCode::from(crate::EXIT_ERROR))
        }
    }
}

/// [`fetch_native`] of `archive` in the native folder `root`, holding [`LOCK`] throughout. Any
/// error but a failed report names its file.
fn fetch_in(
    root: &Path,
    archive: &NativeArchive,
    options: FetchNativeOptions,
    out: &mut dyn Write,
) -> io::Result<ExitCode> {
    fs::create_dir_all(root).map_err(at("making", root))?;
    let lock_path = root.join(LOCK);
    let lock = fs::File::create(&lock_path).map_err(at("making", &lock_path))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => {
            let text = format!(
                "fetch-native: another `cargo xtask fetch-native` is working in {}, perhaps in \
                 another worktree; run it again once that one is done",
                root.display()
            );
            note(options.print_env, out, &text)?;
            return Ok(crate::machine::exit_code(eileen_buildguard::EXIT_NO_SLOT));
        }
        Err(fs::TryLockError::Error(error)) => return Err(at("locking", &lock_path)(error)),
    }
    let path = root.join(archive.file);
    if !path.is_file() || !verify(&path, archive)? {
        note(options.print_env, out, &format!("fetch-native: downloading {}", archive.url))?;
        let partial = root.join(format!("{}.partial", archive.file));
        let mut curl = Command::new("curl");
        curl.args(["--fail", "--location", "--retry", "5", "--retry-all-errors"])
            .args(["--silent", "--show-error", "--output"])
            .arg(&partial)
            .arg(archive.url);
        if !run_tool(&mut curl) {
            note(options.print_env, out, "fetch-native: the download failed")?;
            return Ok(ExitCode::from(crate::EXIT_ERROR));
        }
        if !verify(&partial, archive)? {
            fs::remove_file(&partial).map_err(at("removing", &partial))?;
            note(
                options.print_env,
                out,
                "fetch-native: the download does not match the pinned size and hash",
            )?;
            return Ok(ExitCode::from(crate::EXIT_FINDINGS));
        }
        fs::rename(&partial, &path).map_err(at("moving into place", &partial))?;
    }
    if env_for(root, archive).is_none() && !unpack(root, archive)? {
        note(options.print_env, out, &format!("fetch-native: unpacking {} failed", archive.file))?;
        return Ok(ExitCode::from(crate::EXIT_ERROR));
    }
    for stale in stale_entries(root, archive)? {
        note(
            options.print_env,
            out,
            &format!("fetch-native: removing {}, left by an older pin", stale.display()),
        )?;
        let removed =
            if stale.is_dir() { fs::remove_dir_all(&stale) } else { fs::remove_file(&stale) };
        removed.map_err(at("removing", &stale))?;
    }
    let Some((name, value)) = env_for(root, archive) else {
        note(
            options.print_env,
            out,
            &format!("fetch-native: the archive has no {}/lib/{}", archive.folder, archive.library),
        )?;
        return Ok(ExitCode::from(crate::EXIT_ERROR));
    };
    if options.print_env {
        writeln!(out, "{name}={value}")?;
    } else {
        writeln!(out, "fetch-native: {name}={value}")?;
    }
    Ok(ExitCode::SUCCESS)
}

/// Progress of `fetch-native`: on standard error under `--print-env`, whose standard output is
/// for the variable alone, else on `out`.
fn note(print_env: bool, out: &mut dyn Write, text: &str) -> io::Result<()> {
    if print_env { writeln!(io::stderr().lock(), "{text}") } else { writeln!(out, "{text}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::mem::ScratchGit;

    #[test]
    fn a_verified_archive_gives_the_librarys_path() {
        let scratch = ScratchGit::new("native-env");
        let root = scratch.path();
        let archive = NativeArchive {
            file: "onnxruntime-test-9.tgz",
            url: "https://example.invalid/archive",
            size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            folder: "onnxruntime-test-9",
            library: "libonnxruntime.dylib",
        };
        assert_eq!(env_for(root, &archive), None, "nothing until it is verified and unpacked");
        scratch.write(archive.file, "abc");
        assert!(verify(&root.join(archive.file), &archive).unwrap(), "the size and hash match");
        let marker = format!("{}{VERIFIED_SUFFIX}", archive.file);
        scratch.write(&marker, archive.sha256);
        scratch.write("onnxruntime-test-9/lib/other", "x");
        assert_eq!(env_for(root, &archive), None, "nothing without the library itself");
        scratch.write("onnxruntime-test-9/lib/libonnxruntime.dylib", "dylib");
        let library = root.join("onnxruntime-test-9").join("lib").join("libonnxruntime.dylib");
        assert_eq!(
            env_for(root, &archive),
            Some(("ORT_DYLIB_PATH".to_owned(), library.display().to_string())),
            "the variable section 4.1 names, with the library's full path"
        );
        scratch.write(&marker, "another pin's hash");
        assert_eq!(env_for(root, &archive), None, "nothing for a file of another pin");
        scratch.write(archive.file, "abd");
        assert!(!verify(&root.join(archive.file), &archive).unwrap(), "a changed byte fails");
    }

    #[test]
    fn what_an_older_pin_left_is_stale_and_the_current_pin_is_kept() {
        for current in [WINDOWS_X64, MACOS_ARM64] {
            let scratch = ScratchGit::new("native-stale");
            scratch.write(current.file, "x");
            scratch.write(&format!("{}{VERIFIED_SUFFIX}", current.file), "x");
            scratch.write(&format!("{}/lib/a.dll", current.folder), "x");
            let left = [
                "onnxruntime-osx-arm64-1.28.1",
                "onnxruntime-osx-arm64-1.28.1.tgz.verified",
                "sherpa-onnx-v1.13.7-win-x64-shared-MT-Release-lib",
                "sherpa-onnx-v1.13.7-win-x64-shared-MT-Release-lib.tar.bz2",
            ];
            for name in left {
                scratch
                    .write(&format!("{name}{}", if name.contains(".t") { "" } else { "/a" }), "");
            }
            scratch.write("buildguard.toml", "not native");
            let stale = stale_entries(scratch.path(), &current).unwrap();
            let names: Vec<_> = stale.iter().filter_map(|path| path.file_name()).collect();
            assert_eq!(names, left, "only what the older pins left");
        }
    }

    /// An archive of a pin that no server holds.
    const UNSERVED: NativeArchive = NativeArchive {
        file: "onnxruntime-test-9.tgz",
        url: "https://example.invalid/onnxruntime-test-9.tgz",
        size: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        folder: "onnxruntime-test-9",
        library: "libonnxruntime.dylib",
    };

    #[test]
    fn a_file_step_that_fails_names_its_path() {
        let scratch = ScratchGit::new("native-step");
        // A file where the folder belongs, so removing that folder fails.
        scratch.write(UNSERVED.folder, "not a folder");
        let error = unpack(scratch.path(), &UNSERVED).unwrap_err().to_string();
        let folder = scratch.path().join(UNSERVED.folder).display().to_string();
        assert!(error.contains(&folder), "the error names {folder}: {error}");
    }

    #[test]
    fn an_archive_of_another_folder_says_what_it_holds() {
        let scratch = ScratchGit::new("native-folder");
        scratch.write("onnxruntime-osx-arm64-1.28.2-renamed/lib/libonnxruntime.dylib", "x");
        let error = unpacked(scratch.path(), "onnxruntime-osx-arm64-1.28.2").unwrap_err();
        let text = error.to_string();
        assert!(
            text.contains("onnxruntime-osx-arm64-1.28.2-renamed"),
            "what tar made is named: {text}"
        );
        scratch.write("onnxruntime-osx-arm64-1.28.2/lib/libonnxruntime.dylib", "x");
        assert_eq!(
            unpacked(scratch.path(), "onnxruntime-osx-arm64-1.28.2").unwrap(),
            scratch.path().join("onnxruntime-osx-arm64-1.28.2"),
            "the folder the pin names"
        );
    }

    #[test]
    fn a_second_fetch_waits_for_none_and_touches_nothing() {
        let scratch = ScratchGit::new("native-lock");
        // The archive is there and verified, so the fetch needs no network, and the download of
        // another worktree's fetch looks like an older pin's leftover.
        scratch.write(UNSERVED.file, "abc");
        scratch.write(&format!("{}{VERIFIED_SUFFIX}", UNSERVED.file), UNSERVED.sha256);
        scratch.write(&format!("{}/lib/{}", UNSERVED.folder, UNSERVED.library), "x");
        scratch.write(&format!("{}.partial", UNSERVED.file), "another fetch's download");
        let held = fs::File::create(scratch.path().join(LOCK)).unwrap();
        held.lock().unwrap();
        let mut out = Vec::new();
        let code = fetch_in(scratch.path(), &UNSERVED, FetchNativeOptions::default(), &mut out);
        let text = String::from_utf8(out).unwrap();
        assert_eq!(
            code.unwrap(),
            crate::machine::exit_code(eileen_buildguard::EXIT_NO_SLOT),
            "try again later: {text}"
        );
        assert!(text.contains("another `cargo xtask fetch-native`"), "{text}");
        assert!(
            scratch.path().join(format!("{}.partial", UNSERVED.file)).is_file(),
            "the other fetch's download is left alone"
        );
    }

    #[test]
    fn the_pinned_archives_are_section_4_1s() {
        let build = fs::read_to_string(crate::repo_root().join("docs/BUILD.md")).unwrap();
        for (archive, size) in [(WINDOWS_X64, "8,032,957"), (MACOS_ARM64, "32,093,967")] {
            assert_eq!(archive.size.to_string(), size.replace(',', ""), "{}", archive.file);
            let row = format!("{size} bytes, `{}` | `{}` 1.28.2", archive.sha256, archive.library);
            assert!(
                build.lines().any(|line| line.contains(archive.file) && line.contains(&row)),
                "a row of section 4.1's table holds {} and {row}",
                archive.file
            );
            assert!(archive.url.starts_with("https://github.com/"), "{}", archive.url);
            assert!(archive.url.ends_with(archive.file), "the URL names the file");
            assert!(archive.file.starts_with(archive.folder), "it unpacks to its folder");
            assert!(
                ARCHIVE_PREFIXES.iter().any(|prefix| archive.file.starts_with(prefix)),
                "the pin after it removes {}",
                archive.file
            );
        }
    }

    #[test]
    fn each_system_eileen_ships_on_has_its_own_archive() {
        assert_eq!(archive_for("windows", "x86_64"), Some(WINDOWS_X64));
        assert_eq!(archive_for("macos", "aarch64"), Some(MACOS_ARM64));
        for (os, arch) in [("linux", "x86_64"), ("macos", "x86_64"), ("windows", "aarch64")] {
            assert_eq!(archive_for(os, arch), None, "{os} on {arch}");
        }
    }
}
