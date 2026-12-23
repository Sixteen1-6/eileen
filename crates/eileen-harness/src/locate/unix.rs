//! Where npm links `claude` on a Unix host whose `PATH`, as Eileen got it, lacks the folder. A
//! desktop session's `PATH` holds nothing a shell's start-up file adds, and nvm's folder is on
//! `PATH` only through one.
//!
//! These folders come after `PATH` and the native installer's `~/.local/bin`, so they change no
//! answer the search gave without them, in this order:
//!
//! 1. `<prefix>/bin`, for the global prefix `NPM_CONFIG_PREFIX` names. npm links a package's
//!    `bin` there, into `<prefix>/lib/node_modules`. A prefix set in `~/.npmrc` is not seen:
//!    that file can hold npm's tokens, so Eileen never opens it.
//! 2. `versions/node/<version>/bin` in nvm's folder, `NVM_DIR` or else `~/.nvm`: first the
//!    version nvm's `alias/default` leads to, which a new shell uses, then the others from the
//!    newest, [`MAX_NVM_VERSIONS`] in all. When `default` leads to no installed version, the
//!    newest comes first.
//!
//! What is found passes the same checks as on `PATH`, and one more. The user put a folder on
//! `PATH` to run what is in it; these Eileen adds. `~/.nvm` and a prefix in the home folder are
//! the user's to write and a system prefix is root's, but a variable can name a folder that
//! others write to as well, so [`unshared`] passes over a `claude` that another user could change
//! or put another in place of, and an alias another user could change counts as none.

use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};

use super::{ClaudeInstall, LocateEnv, Refusal, RefusalReason, read_small, resolve};

/// The most of nvm's node versions searched.
const MAX_NVM_VERSIONS: usize = 8;

/// The most entries read from nvm's folder of versions.
const MAX_NVM_ENTRIES: usize = 256;

/// The most of nvm's aliases followed. `nvm install --lts` makes a chain of three (`default`,
/// `lts/*`, `lts/<name>`); the fourth is for a name the user gave.
const MAX_ALIASES: usize = 4;

/// The folders npm may have linked `claude` into, each once, none for Windows. Reads nvm's folder
/// of versions and its aliases, and nothing else.
pub(super) fn npm_dirs(env: &LocateEnv) -> Vec<PathBuf> {
    if env.windows {
        return Vec::new();
    }
    let absolute = |dir: &Option<PathBuf>| dir.clone().filter(|dir| dir.is_absolute());
    let nvm = absolute(&env.nvm_dir).or_else(|| Some(absolute(&env.home)?.join(".nvm")));
    let mut dirs: Vec<PathBuf> =
        absolute(&env.npm_prefix).map(|prefix| prefix.join("bin")).into_iter().collect();
    for dir in nvm.iter().flat_map(|nvm| nvm_dirs(nvm, env.home.as_deref())) {
        // The prefix can be the folder of one of nvm's versions.
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs
}

/// The `bin` folders of nvm's node versions, in the order the module doc gives.
fn nvm_dirs(nvm: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let versions = nvm.join("versions").join("node");
    // The search refuses a folder under `.claude` by name, and says so.
    let Ok(folder) = resolve(&versions) else { return vec![versions] };
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    let mut installed = installed(entries.map(|entry| entry.ok().map(|entry| entry.file_name())));
    let default = default_version(nvm, home)
        .and_then(|wanted| installed.iter().position(|(version, _)| version.starts_with(&wanted)));
    if let Some(at) = default {
        let default = installed.remove(at);
        installed.insert(0, default);
    }
    installed
        .into_iter()
        .take(MAX_NVM_VERSIONS)
        .map(|(_, name)| versions.join(name).join("bin"))
        .collect()
}

/// The node versions among the first [`MAX_NVM_ENTRIES`] names of a folder, from the newest. A
/// name that could not be read is `None`.
fn installed(names: impl Iterator<Item = Option<OsString>>) -> Vec<(Vec<u32>, OsString)> {
    let mut installed: Vec<_> = names
        .take(MAX_NVM_ENTRIES)
        .filter_map(|name| {
            let name = name?;
            let version = numbers(name.to_str()?).filter(|version| version.len() == 3)?;
            Some((version, name))
        })
        .collect();
    installed.sort_unstable_by(|a, b| b.cmp(a));
    installed
}

/// The version nvm's `default` alias leads to, or the first numbers of one (`24` is the newest
/// 24 installed). `None` when it leads to none, as with `node` or `stable`, nvm's words for the
/// newest.
fn default_version(nvm: &Path, home: Option<&Path>) -> Option<Vec<u32>> {
    let aliases = resolve(&nvm.join("alias")).ok()?;
    let mut name = "default".to_owned();
    for _ in 0..MAX_ALIASES {
        let Some(next) = alias(&aliases, &name, home) else { break };
        name = next;
    }
    numbers(&name)
}

/// What the alias `name` stands for: the first line of its file that is not blank. A name that
/// leads out of `aliases`, a link, anything but a plain file (opening a FIFO would wait for a
/// writer) and a file another user could change count as no alias.
fn alias(aliases: &Path, name: &str, home: Option<&Path>) -> Option<String> {
    let relative = Path::new(name);
    if !relative.components().all(|part| matches!(part, Component::Normal(_))) {
        return None;
    }
    let file = aliases.join(relative);
    let plain = resolve(&file).is_ok_and(|real| real == file)
        && fs::symlink_metadata(&file).is_ok_and(|meta| meta.is_file())
        && !others_can_change(&file, home);
    if !plain {
        return None;
    }
    let text = String::from_utf8(read_small(&file).ok()?).ok()?;
    text.lines().map(str::trim).find(|line| !line.is_empty()).map(str::to_owned)
}

/// The numbers of a node version as nvm writes one, `v24.24.0`, or of the start of one, `24`.
fn numbers(text: &str) -> Option<Vec<u32>> {
    text.strip_prefix('v').unwrap_or(text).split('.').map(|part| part.parse().ok()).collect()
}

/// `install`, found in `dir`, unless a user other than the owner of `home` and root could change
/// its executable, a link that leads from `dir` to it, or a folder any of these lies in. Whoever
/// can change none of them can neither change the file Eileen starts nor lead it to another.
pub(super) fn unshared(
    install: ClaudeInstall,
    dir: &Path,
    home: Option<&Path>,
) -> Result<ClaudeInstall, Refusal> {
    let found = dir.join("claude");
    if others_can_change(&found, home) {
        return Err(Refusal { path: found, reason: RefusalReason::OthersCanChange });
    }
    Ok(install)
}

/// Whether another user could put a file in `folder`, which `dir` leads to, or another folder in
/// its place. Unlike the folders above it, it may not be a sticky one others write to: they can
/// take no name away there, and can add one.
#[cfg(unix)]
pub(super) fn others_can_add(dir: &Path, folder: &Path, home: Option<&Path>) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    let closed = fs::symlink_metadata(folder).is_ok_and(|meta| {
        only_the_users(meta.uid(), meta.gid(), meta.mode() & !STICKY, owner(home))
    });
    !closed || others_can_change(dir, home)
}

/// As [`others_can_change`] on such a host: every folder counts as others' to write.
#[cfg(not(unix))]
pub(super) const fn others_can_add(_dir: &Path, _folder: &Path, _home: Option<&Path>) -> bool {
    true
}

/// The user, as the owner of their home folder.
#[cfg(unix)]
fn owner(home: Option<&Path>) -> Option<u32> {
    use std::os::unix::fs::MetadataExt as _;

    home.and_then(|home| fs::metadata(home).ok()).map(|meta| meta.uid())
}

/// The mode bit of a folder whose names only their owners may take away.
#[cfg(unix)]
const STICKY: u32 = 0o1000;

/// Whether another user could write to the file `found` leads to, or put another in its place: a
/// link on the way, in any of its folders, counts with the folders above it, as the file and the
/// folders above that do. One whose owner and mode cannot be read counts as theirs. Follows the
/// links [`resolve`] follows, so `found` is a path that passed it.
#[cfg(unix)]
fn others_can_change(found: &Path, home: Option<&Path>) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    use super::{MAX_LINKS, first_link, lexical};

    let user = owner(home);
    let ours = |path: &Path| {
        fs::symlink_metadata(path)
            .is_ok_and(|meta| only_the_users(meta.uid(), meta.gid(), meta.mode(), user))
    };
    let mut current = lexical(found);
    for _ in 0..=MAX_LINKS {
        if !current.ancestors().all(ours) {
            return true;
        }
        match first_link(&current) {
            Some(next) => current = next,
            None => return false,
        }
    }
    true
}

/// A host without Unix owners and modes shows nothing, so nothing found there counts as the
/// user's alone. Only a test looks for Unix names on one.
#[cfg(not(unix))]
const fn others_can_change(_found: &Path, _home: Option<&Path>) -> bool {
    true
}

/// Whether a file, folder or link with this owner, group and mode is for `user` and root alone to
/// change. Its group may write when it has the owner's number, as the group Ubuntu gives each
/// user has, whose files `pam_umask` leaves writable to it. In a sticky folder such as `/tmp`
/// others can add names and cannot take the user's or root's away. A link's mode says nothing
/// (Linux gives each 0777), so its owner alone counts. An access ACL shows only as the group's
/// permissions, so a user that one names is not told from the owner's group.
#[cfg(unix)]
const fn only_the_users(owner: u32, group: u32, mode: u32, user: Option<u32>) -> bool {
    const FOLDER: u32 = 0o040_000;
    const LINK: u32 = 0o120_000;
    const FORMAT: u32 = 0o170_000;
    const GROUP_WRITES: u32 = 0o020;
    const OTHERS_WRITE: u32 = 0o002;
    let ours = owner == 0
        || match user {
            Some(user) => owner == user,
            None => false,
        };
    let sticky = mode & FORMAT == FOLDER && mode & STICKY != 0;
    let group_fits = mode & GROUP_WRITES == 0 || group == owner;
    ours && (mode & FORMAT == LINK || sticky || (group_fits && mode & OTHERS_WRITE == 0))
}

#[cfg(test)]
mod tests;
