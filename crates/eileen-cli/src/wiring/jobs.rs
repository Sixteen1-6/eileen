//! The user's jobs folder of a run: `.eileen/jobs` in the home, where each general job gets a
//! folder of its own (BUILD.md section 2.15).
//!
//! - **Only beside the usual data folder.** A run given another data folder, by `--data-dir` or
//!   `EILEEN_DATA_DIR`, is a test's or somebody's second Eileen, and makes nothing in the home.
//!   Until the setting `jobs.folder` is read, it has no jobs folder.
//! - **A home that cannot be used** (none, or one that is no full path or no text) gives none
//!   either, and a `harness.unset` warning says which, never the path.
//! - Without a jobs folder a general job works in `run/<session>/cwd` of the data folder, as every
//!   other session does.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use eileen_runtime::cli::RunArgs;
use eileen_trace::names;

/// The variable that names the user's home on this OS.
const HOME: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

/// The jobs folder of a run with these arguments, in the environment `var` reads.
#[must_use]
pub fn folder(args: &RunArgs, var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |name| var(name).filter(|value| !value.is_empty());
    if args.data_dir.is_some() || set("EILEEN_DATA_DIR").is_some() {
        return None;
    }
    let error = match set(HOME).map(OsString::into_string) {
        Some(Ok(home)) if Path::new(&home).is_absolute() => {
            return Some(Path::new(&home).join(".eileen").join("jobs"));
        }
        Some(Ok(_)) => "the home is no full path",
        Some(Err(_)) => "the home's path is no text",
        None => "no home is set",
    };
    tracing::warn!(name: names::HARNESS_UNSET, part = "jobs folder", error);
    None
}

/// The final path `path` without the `\\?\` Windows spells one with, when it is on a drive: a job's
/// shell starts in its folder, and `cmd` starts in none that is spelled so.
#[must_use]
pub fn plain(path: &str) -> &str {
    let drive = |rest: &&str| matches!(rest.as_bytes(), [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic());
    path.strip_prefix(r"\\?\").filter(drive).unwrap_or(path)
}

#[cfg(test)]
mod tests;
