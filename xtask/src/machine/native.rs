//! `cargo xtask fetch-native` on each system BUILD.md section 4.1 pins an archive for: ONNX
//! Runtime 1.28.2 from Microsoft's own archives on macOS and Linux x64 (decisions D98 and D100),
//! and from sherpa-onnx's on Windows, whose build has the C runtime in it.
//!
//! [`Library`] keeps the same layout on every system in the machine's `native` folder: the
//! archive, its `.verified` marker, and a folder of the archive's name with `lib/` in it. Only
//! one file is kept of what the archive holds. Its bytes come through tar's standard output, so
//! no name, link or mode in an archive decides what is written, or where. A fetch holds
//! [`LOCK`] in that folder, which every worktree of a computer shares, and every file step that
//! fails names its file.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use super::{NativeArchive, VERIFIED_SUFFIX, note, run_tool, stale_entries, verify};
use crate::cli::FetchNativeOptions;

/// The file a `fetch-native` holds locked in the native folder, so that no fetch of another
/// worktree takes its download or its unpack for what an older pin left.
pub(super) const LOCK: &str = "fetch-native.lock";

/// An io error that names the step and the file it failed on.
pub(super) fn at<'a>(step: &'a str, path: &'a Path) -> impl FnOnce(io::Error) -> io::Error + 'a {
    move |error| io::Error::new(error.kind(), format!("{step} {}: {error}", path.display()))
}

/// Fetches a URL to a file, and says whether it could.
pub(super) type Fetch<'a> = dyn FnMut(&str, &Path) -> bool + 'a;

/// The [`Fetch`] that uses the network.
pub(super) fn curl(url: &str, to: &Path) -> bool {
    let mut curl = Command::new("curl");
    curl.args(["--fail", "--location", "--retry", "5", "--retry-all-errors"])
        .args(["--silent", "--show-error", "--output"])
        .arg(to)
        .arg(url);
    run_tool(&mut curl)
}

/// Downloads `archive` into `root` unless it is there already. It is fetched beside its place and
/// moved there only once its size and hash are the pinned ones. `Some` is the exit code when it
/// could not be had.
pub(super) fn download(
    root: &Path,
    archive: &NativeArchive,
    fetch: &mut Fetch<'_>,
    options: FetchNativeOptions,
    out: &mut dyn Write,
) -> io::Result<Option<ExitCode>> {
    let path = root.join(archive.file);
    if path.is_file() && verify(&path, archive)? {
        return Ok(None);
    }
    note(options.print_env, out, &format!("fetch-native: downloading {}", archive.url))?;
    let partial = root.join(format!("{}.partial", archive.file));
    if !fetch(archive.url, &partial) {
        note(options.print_env, out, "fetch-native: the download failed")?;
        return Ok(Some(ExitCode::from(crate::EXIT_ERROR)));
    }
    if !verify(&partial, archive)? {
        fs::remove_file(&partial).map_err(at("removing", &partial))?;
        note(
            options.print_env,
            out,
            "fetch-native: the download does not match the pinned size and hash",
        )?;
        return Ok(Some(ExitCode::from(crate::EXIT_FINDINGS)));
    }
    fs::rename(&partial, &path).map_err(at("moving into place", &partial))?;
    Ok(None)
}

/// Removes what [`stale_entries`] finds, and says so.
pub(super) fn remove_stale(
    root: &Path,
    archive: &NativeArchive,
    prefix: &str,
    options: FetchNativeOptions,
    out: &mut dyn Write,
) -> io::Result<()> {
    for stale in stale_entries(root, archive, prefix)? {
        note(
            options.print_env,
            out,
            &format!("fetch-native: removing {}, left by an older pin", stale.display()),
        )?;
        let removed =
            if stale.is_dir() { fs::remove_dir_all(&stale) } else { fs::remove_file(&stale) };
        removed.map_err(at("removing", &stale))?;
    }
    Ok(())
}

/// Says the variables cargo gets, or under `--print-env` prints them alone.
pub(super) fn say_env(
    env: &[(String, String)],
    options: FetchNativeOptions,
    out: &mut dyn Write,
) -> io::Result<ExitCode> {
    for (name, value) in env {
        if options.print_env {
            writeln!(out, "{name}={value}")?;
        } else {
            writeln!(out, "fetch-native: {name}={value}")?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The library section 4.1's table pins for this computer, if any.
pub(super) fn here() -> Option<Library> {
    for_system(std::env::consts::OS, std::env::consts::ARCH)
}

/// The library section 4.1's table pins for an operating system and processor, named as
/// `std::env::consts` names them.
pub(super) fn for_system(os: &str, arch: &str) -> Option<Library> {
    match (os, arch) {
        ("windows", "x86_64") => Some(WINDOWS_X64),
        ("macos", "aarch64") => Some(MACOS_ARM64),
        ("linux", "x86_64") => Some(ONNX_RUNTIME),
        _ => None,
    }
}

/// ONNX Runtime for Windows x64, from sherpa-onnx's archive, as section 4.1's table pins it.
/// Nothing else of the archive is kept, `sherpa-onnx-c-api.dll` and its espeak-ng least of all.
pub(super) const WINDOWS_X64: Library = Library {
    archive: NativeArchive {
        file: "sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-lib.tar.bz2",
        url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.13.8/sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-lib.tar.bz2",
        size: 8_032_957,
        sha256: "b8eedf41bd6d3779218887b48367bb7a3ece5aaa7667f01f69ee823a12b0a9e7",
        folder: "sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-lib",
    },
    prefix: "sherpa-onnx-",
    unzip: "--bzip2",
    file: "onnxruntime.dll",
    size: 17_799_168,
};

/// ONNX Runtime for macOS on Apple silicon, as section 4.1's table pins it. Its
/// `libonnxruntime.dylib` is a plain file, the same as `libonnxruntime.1.28.2.dylib` beside it.
pub(super) const MACOS_ARM64: Library = Library {
    archive: NativeArchive {
        file: "onnxruntime-osx-arm64-1.28.2.tgz",
        url: "https://github.com/microsoft/onnxruntime/releases/download/v1.28.2/onnxruntime-osx-arm64-1.28.2.tgz",
        size: 32_093_967,
        sha256: "c4fceacfc53765d0869dc9180c31ec91054d149017a99d1e80ffe28dc79596de",
        folder: "onnxruntime-osx-arm64-1.28.2",
    },
    prefix: "onnxruntime-osx-arm64-",
    unzip: "--gzip",
    file: "libonnxruntime.dylib",
    size: 39_332_040,
};

/// ONNX Runtime for Linux x64, as section 4.1's table pins it.
pub(super) const ONNX_RUNTIME: Library = Library {
    archive: NativeArchive {
        file: "onnxruntime-linux-x64-1.28.2.tgz",
        url: "https://github.com/microsoft/onnxruntime/releases/download/v1.28.2/onnxruntime-linux-x64-1.28.2.tgz",
        size: 9_128_991,
        sha256: "d7209b8751b27b862b0c76332c2e20e203396edb5dab700ecf4bb485cf147415",
        folder: "onnxruntime-linux-x64-1.28.2",
    },
    prefix: "onnxruntime-linux-x64-",
    unzip: "--gzip",
    file: "libonnxruntime.so.1.28.2",
    size: 24_277_040,
};

/// The one file kept of a pinned `.tgz` archive.
#[derive(Debug, Clone, Copy)]
pub(super) struct Library {
    archive: NativeArchive,
    /// How the names of this archive and of its older pins start.
    prefix: &'static str,
    /// tar's option for the archive's compression.
    unzip: &'static str,
    /// The file's name in the archive's `lib/`: the real file, not a link to it.
    file: &'static str,
    /// Its size in bytes.
    size: u64,
}

impl Library {
    /// `fetch-native`, with the native folder `root` and `fetch` for the network, holding
    /// [`LOCK`] throughout. A second fetch while one works stops at once and touches nothing.
    pub(super) fn fetch(
        &self,
        root: &Path,
        fetch: &mut Fetch<'_>,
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
                    "fetch-native: another `cargo xtask fetch-native` is working in {}, perhaps \
                     in another worktree; run it again once that one is done",
                    root.display()
                );
                note(options.print_env, out, &text)?;
                return Ok(super::exit_code(eileen_buildguard::EXIT_NO_SLOT));
            }
            Err(fs::TryLockError::Error(error)) => return Err(at("locking", &lock_path)(error)),
        }
        if let Some(failed) = download(root, &self.archive, fetch, options, out)? {
            return Ok(failed);
        }
        if self.env(root).is_none() && !self.unpack(root)? {
            let why = format!(
                "fetch-native: {} does not hold {}, a plain file of {} bytes",
                self.archive.file,
                self.member(),
                self.size
            );
            note(options.print_env, out, &why)?;
            return Ok(ExitCode::from(crate::EXIT_ERROR));
        }
        remove_stale(root, &self.archive, self.prefix, options, out)?;
        say_env(&self.env(root).unwrap_or_default(), options, out)
    }

    /// The variable that names the library to `ort`, once it was verified and is whole.
    pub(super) fn env(&self, root: &Path) -> Option<Vec<(String, String)>> {
        let marker = fs::read_to_string(self.marker(root)).ok()?;
        let path = self.path(&root.join(self.archive.folder));
        let whole =
            fs::symlink_metadata(&path).is_ok_and(|file| file.is_file() && file.len() == self.size);
        (marker.trim() == self.archive.sha256 && whole)
            .then(|| vec![("ORT_DYLIB_PATH".to_owned(), path.display().to_string())])
    }

    /// Unpacks the library from the verified archive in `root`, and writes the marker once it is
    /// in place; false, and nothing left of it, when the archive has no such file.
    fn unpack(&self, root: &Path) -> io::Result<bool> {
        let folder = root.join(self.archive.folder);
        let unpacking = root.join(format!("{}.unpacking", self.archive.folder));
        for leftover in [&folder, &unpacking] {
            if leftover.exists() {
                fs::remove_dir_all(leftover).map_err(at("removing", leftover))?;
            }
        }
        let lib = unpacking.join("lib");
        fs::create_dir_all(&lib).map_err(at("making", &lib))?;
        let path = self.path(&unpacking);
        let mut tar = Command::new("tar");
        tar.args(["--extract", self.unzip, "--to-stdout", "--file"])
            .arg(root.join(self.archive.file))
            .args(["--", &self.member()])
            .stdout(fs::File::create_new(&path).map_err(at("making", &path))?);
        // A link has no bytes of its own, so one in the library's place comes out empty.
        let size = |path: &Path| fs::metadata(path).map_err(at("reading", path)).map(|f| f.len());
        let ran = run_tool(&mut tar);
        // The command owns the open output file: Windows refuses to move or remove a folder
        // with a file open in it, so it is closed first.
        drop(tar);
        if !ran || size(&path)? != self.size {
            fs::remove_dir_all(&unpacking).map_err(at("removing", &unpacking))?;
            return Ok(false);
        }
        fs::rename(&unpacking, &folder).map_err(at("moving into place", &unpacking))?;
        let marker = self.marker(root);
        fs::write(&marker, self.archive.sha256).map_err(at("writing", &marker))?;
        Ok(true)
    }

    fn marker(&self, root: &Path) -> PathBuf {
        root.join(format!("{}{VERIFIED_SUFFIX}", self.archive.file))
    }

    /// The library in the unpacked `folder`.
    fn path(&self, folder: &Path) -> PathBuf {
        folder.join("lib").join(self.file)
    }

    /// The library's name in the archive.
    fn member(&self) -> String {
        format!("{}/lib/{}", self.archive.folder, self.file)
    }
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod tests;

#[cfg(test)]
mod tests_everywhere;
