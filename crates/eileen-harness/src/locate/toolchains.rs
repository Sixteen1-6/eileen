//! The user's toolchain folders for a coding worker's `PATH`, off Windows.
//!
//! Linux has no registry to read the user's `PATH` from, so a worker gets the one Eileen was
//! started with. A run started at sign-in can lack there what only a shell's start-up file adds,
//! which is how rustup and nvm put their folders on `PATH`. In this order, each once:
//!
//! 1. `$CARGO_HOME/bin`, or else `~/.cargo/bin`: rustup's `cargo`, and what `cargo install` puts
//!    there.
//! 2. `~/.local/bin`: uv's, pipx's and the claude CLI's own installer's.
//! 3. The folder npm linked `claude` into, when that is how the CLI was found: with nvm it holds
//!    `node` and `npm` too.
//!
//! The harness puts those the worker's `PATH` lacks last on it, where nothing planted in one runs
//! in place of a system tool (`with_toolchains` in `session/env.rs` says why); one already there
//! keeps its place. A folder counts only when it is absolute, has no `..` in it, exists and is
//! this user's or root's alone to write.

use std::path::{Component, Path, PathBuf};

use super::{ClaudeInstall, InstallKind, resolve, unix};
use crate::session::HostEnv;

/// The toolchain folders to give `host`'s workers, with `install` the CLI found there; none on
/// Windows, whose folders are not read yet.
#[must_use]
pub fn toolchain_dirs(host: &HostEnv, install: Option<&ClaudeInstall>) -> Vec<String> {
    if host.names_ignore_case {
        return Vec::new();
    }
    let folder = |wanted: &str| {
        let (_, value) = host.vars.iter().rev().find(|(name, _)| name == wanted)?;
        Some(PathBuf::from(value)).filter(|folder| folder.is_absolute())
    };
    let home = folder("HOME");
    let cargo = folder("CARGO_HOME").or_else(|| Some(home.as_ref()?.join(".cargo")));
    let npm = install.and_then(|install| match &install.kind {
        InstallKind::NpmShim { shim } => shim.parent().map(Path::to_path_buf),
        InstallKind::Native => None,
    });
    let mut dirs = Vec::new();
    for dir in [
        cargo.map(|cargo| cargo.join("bin")),
        home.as_ref().map(|home| home.join(".local").join("bin")),
        npm,
    ]
    .into_iter()
    .flatten()
    {
        if let Some(dir) = usable(&dir, home.as_deref())
            && !dirs.contains(&dir)
        {
            dirs.push(dir);
        }
    }
    dirs
}

/// `dir` as `PATH` would hold it, when it fits there. A `:` in its name would make two folders of
/// it, the second a relative one, which is looked up in whatever folder a command runs in. After
/// a link, a `..` leads elsewhere for the OS than by name, as the checks below read it, so a
/// folder with one is left out.
fn usable(dir: &Path, home: Option<&Path>) -> Option<String> {
    let text = dir.to_str().filter(|text| dir.is_absolute() && !text.contains(':'))?;
    if dir.components().any(|part| part == Component::ParentDir) {
        return None;
    }
    let folder = resolve(dir).ok().filter(|folder| folder.is_dir())?;
    (!unix::others_can_add(dir, &folder, home)).then(|| text.to_owned())
}

#[cfg(test)]
mod tests;
