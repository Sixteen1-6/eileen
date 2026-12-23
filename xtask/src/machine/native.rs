//! What both arms of `cargo xtask fetch-native` do alike, and the Linux x64 arm: ONNX Runtime
//! from Microsoft's own archive (BUILD.md section 4.1, decision D100).
//!
//! [`Library`] keeps the layout the Windows arm has in the machine's `native` folder: the
//! archive, its `.verified` marker, and a folder of the archive's name with `lib/` in it. Only
//! one file is kept of what the archive holds. Its bytes come through tar's standard output, so
//! no name, link or mode in an archive decides what is written, or where.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use super::{NativeArchive, VERIFIED_SUFFIX, note, run_tool, stale_entries, verify};
use crate::cli::FetchNativeOptions;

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
        fs::remove_file(&partial)?;
        note(
            options.print_env,
            out,
            "fetch-native: the download does not match the pinned size and hash",
        )?;
        return Ok(Some(ExitCode::from(crate::EXIT_FINDINGS)));
    }
    fs::rename(&partial, &path)?;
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
        if stale.is_dir() { fs::remove_dir_all(&stale)? } else { fs::remove_file(&stale)? }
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
    file: "libonnxruntime.so.1.28.2",
    size: 24_277_040,
};

/// The one file kept of a pinned `.tgz` archive.
#[derive(Debug, Clone, Copy)]
pub(super) struct Library {
    archive: NativeArchive,
    /// How the names of this archive and of its older pins start.
    prefix: &'static str,
    /// The file's name in the archive's `lib/`: the real file, not a link to it.
    file: &'static str,
    /// Its size in bytes.
    size: u64,
}

impl Library {
    /// The Linux arm of `fetch-native`, with the native folder `root` and `fetch` for the network.
    pub(super) fn fetch(
        &self,
        root: &Path,
        fetch: &mut Fetch<'_>,
        options: FetchNativeOptions,
        out: &mut dyn Write,
    ) -> io::Result<ExitCode> {
        fs::create_dir_all(root)?;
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
                fs::remove_dir_all(leftover)?;
            }
        }
        fs::create_dir_all(unpacking.join("lib"))?;
        let path = self.path(&unpacking);
        let mut tar = Command::new("tar");
        tar.args(["--extract", "--gzip", "--to-stdout", "--file"])
            .arg(root.join(self.archive.file))
            .args(["--", &self.member()])
            .stdout(fs::File::create_new(&path)?);
        // A link has no bytes of its own, so one in the library's place comes out empty.
        if !run_tool(&mut tar) || fs::metadata(&path)?.len() != self.size {
            fs::remove_dir_all(&unpacking)?;
            return Ok(false);
        }
        fs::rename(&unpacking, &folder)?;
        fs::write(self.marker(root), self.archive.sha256)?;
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
