//! Whether a file in conflict lies where git's index says it does.
//!
//! `git diff` opens such a file by its name, behind a link too. Where a disk takes capitals and
//! small letters for one name, a merge can leave the link `keys` where git knows `KEYS/id` (seen with
//! git 2.54 on a Mac), and then git prints a file that lies outside. So the folder that each of the
//! names is in has to be the working tree's own. What has the name itself may be a link: of one git
//! prints where it leads, and opens nothing (`show_patch_diff` in its `combine-diff.c`).
//!
//! The index is read as `Documentation/gitformat-index.adoc` in git/git at dec13ab65fd1 describes it,
//! as far as the names in conflict go. What it does not say plainly is unclear: a version that nobody
//! knows, an index in two files, or a repository whose hashes are neither SHA-1 nor SHA-256. So is a
//! name longer than any path that git makes, of which a made-up index could ask for gigabytes, and
//! in Windows' form one with a `\` in it, which git keeps for a character and Windows for the end of
//! a folder.
//!
//! How long a hash is, only the settings say. Where they cannot be read (`super::settings`) an index
//! is unclear as well. They are read by name alone, so an `objectFormat` that is none of git's own
//! counts too. Whatever it says, an index that is read with the wrong length does not end where it
//! should: behind its last extension 20 bytes are left where 32 have to be, or the other way round.

use super::super::{Match, Parsed, PathForm};
use super::settings::Settings;
use super::{Look, Repository, Unclear};

/// The longest index read, in bytes. One of the Linux kernel, with some 90,000 files, has 10 MB.
pub(super) const MAX_INDEX: usize = 64 * 1024 * 1024;
/// The most names in conflict that are looked up.
pub(super) const MAX_CONFLICTS: usize = 64;

/// The longest name read, in bytes: `PATH_MAX`, the longest path that Linux opens.
pub(super) const MAX_NAME: usize = 4096;

/// What stands in an entry ahead of the hash of its file.
const BEFORE_HASH: usize = 40;
/// Of an entry's flags: that there are two more bytes of them, and the bits that are 0 in a file
/// without a conflict.
const EXTENDED: u16 = 0x4000;
const STAGE: u16 = 0x3000;

impl Look<'_> {
    /// Whether each file in conflict in the working tree of `found` is in the folder there that its
    /// name says.
    pub(super) fn conflicts_lie_there(self, found: &Repository) -> Result<bool, Unclear> {
        let Some(index) = self.entry(&found.git_dir, "index")? else { return Ok(true) };
        let index = self.files.read(&index.path, MAX_INDEX).map_err(|_| Unclear)?;
        let shared = self.settings(&found.common_dir, "config")?;
        let names = in_conflict(&index, hash_length(&shared)?)?;
        if names.is_empty() {
            return Ok(true);
        }
        let own = self.settings(&found.git_dir, "config.worktree")?;
        // Git opens the names in the working tree that the settings name.
        if ![shared, own].iter().all(|settings| self.works_in(found, settings)) {
            return Ok(false);
        }
        let form = self.ask.at.form;
        let root = Parsed::new(&found.work_tree, form);
        for name in names {
            if form == PathForm::Windows && name.contains('\\') {
                return Err(Unclear);
            }
            let Some((folder, _)) = name.rsplit_once('/') else { continue };
            let folder = match form {
                PathForm::Windows => folder.replace('/', "\\"),
                PathForm::Linux => folder.to_owned(),
            };
            // What is not there is not opened.
            let Some(there) = self.entry(&found.work_tree, &folder)? else { continue };
            let there = Parsed::new(&there.path, form);
            let asked = Parsed::new(&self.child(&found.work_tree, &folder), form);
            // Below the root the disk may know a folder by other capitals than git does.
            let is_it = there.parts.len() == asked.parts.len()
                && there.within(&root, Match::Strict)
                && there.within(&asked, Match::Broad);
            if !is_it {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// How many bytes a hash has in a repository with the settings `shared`.
fn hash_length(shared: &Settings) -> Result<usize, Unclear> {
    let mut length = None;
    for (_, value) in shared.named(&["objectFormat"]) {
        let this = match value {
            b"sha1" => 20,
            b"sha256" => 32,
            _ => return Err(Unclear),
        };
        if *length.get_or_insert(this) != this {
            return Err(Unclear);
        }
    }
    Ok(length.unwrap_or(20))
}

/// The names in conflict in the text of an index with hashes of `hash` bytes, each once.
pub(super) fn in_conflict(index: &[u8], hash: usize) -> Result<Vec<String>, Unclear> {
    let mut rest = index;
    let (b"DIRC", version @ 2..=4) = (take(&mut rest, 4)?, number(&mut rest)?) else {
        return Err(Unclear);
    };
    let mut names: Vec<String> = Vec::new();
    let mut name: Vec<u8> = Vec::new();
    for _ in 0..number(&mut rest)? {
        let entry = rest.len();
        take(&mut rest, BEFORE_HASH + hash)?;
        let flags = short(&mut rest)?;
        if flags & EXTENDED != 0 {
            take(&mut rest, 2)?;
        }
        if version == 4 {
            // It begins as the one before it, but for as many bytes at the end.
            let kept = name.len().checked_sub(varint(&mut rest)?).ok_or(Unclear)?;
            name.truncate(kept);
        } else {
            name.clear();
        }
        let end = rest.iter().position(|byte| *byte == 0).ok_or(Unclear)?;
        name.extend(take(&mut rest, end)?);
        if name.len() > MAX_NAME {
            return Err(Unclear);
        }
        // One NUL ends it, and more fill up the entry to a multiple of 8 bytes.
        let filled = if version == 4 { 1 } else { 8 - (entry - rest.len()) % 8 };
        take(&mut rest, filled)?;
        if flags & STAGE == 0 {
            continue;
        }
        // Its sides follow each other.
        if names.last().is_none_or(|last| last.as_bytes() != name) {
            if names.len() == MAX_CONFLICTS {
                return Err(Unclear);
            }
            names.push(str::from_utf8(&name).map_err(|_| Unclear)?.to_owned());
        }
    }
    // Behind the entries stand extensions, and a hash of it all.
    while rest.len() > hash {
        // The rest of this index is in another file.
        if take(&mut rest, 4)? == b"link" {
            return Err(Unclear);
        }
        let length = usize::try_from(number(&mut rest)?).map_err(|_| Unclear)?;
        take(&mut rest, length)?;
    }
    if rest.len() == hash { Ok(names) } else { Err(Unclear) }
}

/// The first `count` bytes of `rest`, which then begins behind them.
fn take<'a>(rest: &mut &'a [u8], count: usize) -> Result<&'a [u8], Unclear> {
    let (first, behind) = rest.split_at_checked(count).ok_or(Unclear)?;
    *rest = behind;
    Ok(first)
}

fn number(rest: &mut &[u8]) -> Result<u32, Unclear> {
    let bytes = take(rest, 4)?.try_into().map_err(|_| Unclear)?;
    Ok(u32::from_be_bytes(bytes))
}

fn short(rest: &mut &[u8]) -> Result<u16, Unclear> {
    let bytes = take(rest, 2)?.try_into().map_err(|_| Unclear)?;
    Ok(u16::from_be_bytes(bytes))
}

/// A number of any length, as `decode_varint` in git's `varint.c` reads it.
fn varint(rest: &mut &[u8]) -> Result<usize, Unclear> {
    let mut value = 0_usize;
    loop {
        let [byte] = *take(rest, 1)? else { return Err(Unclear) };
        value = value.checked_mul(128).ok_or(Unclear)?.saturating_add(usize::from(byte & 0x7f));
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        value = value.saturating_add(1);
    }
}
