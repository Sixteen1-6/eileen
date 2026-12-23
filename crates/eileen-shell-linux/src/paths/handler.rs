//! `handler` on Linux: the program and command line that opening a file of an extension runs,
//! read as the desktop finds them (docs/LINUX.md section 5). The extension's MIME type comes from
//! shared-mime-info's database (`mime`); its default application from the `mimeapps.list` files
//! (the MIME Applications Associations specification, version 1.0.1); and the answer from that
//! application's desktop entry, its `Exec` program and its `Exec` line as stored (`entry`).
//!
//! The `mimeapps.list` files are read in the specification's order: `XDG_CONFIG_HOME`, then
//! each of `XDG_CONFIG_DIRS`, then the `applications/` folder of `XDG_DATA_HOME` and of each of
//! `XDG_DATA_DIRS`, and in each folder the desktop's own files (`gnome-mimeapps.list`, one per
//! name in `XDG_CURRENT_DESKTOP`, for `Default Applications` alone) before `mimeapps.list`. A
//! data folder adds the two files `GLib` 2.80 reads there too, measured on 2026-12-17:
//! `defaults.list`, as defaults after `mimeapps.list`'s, and `mimeinfo.cache`, the desktop
//! entries' `MimeType` lines as `update-desktop-database` gathers them, which `GLib` reads in
//! their place. The type's associations are the `Added Associations` and the cache's lines, less
//! the `Removed Associations`, each folder's applying only to entries no earlier folder has. The
//! default is the first installed application of a `Default Applications` line, else the first
//! installed association; and the type's parents in `subclasses` are tried after it, in turn.
//! An extension with more than one possible type (`mime`'s Traps) is answered only when each
//! type opens with the same application.
//!
//! # Traps
//!
//! - `GLib` runs a default the type has no association with, where the specification passes
//!   over it; it passes over an entry whose `TryExec` or `Exec` program is not installed (in
//!   `PATH`, for a bare name), or that is not an application or `Hidden`, for another folder's
//!   entry of the same ID, where the specification takes the first entry as it is. Each such
//!   case is refused, so the answer is the one both read.
//! - `GLib` reads a data folder's `mimeinfo.cache` as that folder's additions, before its
//!   `Removed Associations`, so a data folder's `mimeapps.list` cannot remove its own cache's
//!   lines; and the IDs a type removes stay removed while it falls back to the type's parents.
//!   The specification reads a folder's removals before its desktop entries' `MimeType` lines,
//!   and each type's lines for that type. The associations are read both ways, and a type whose
//!   first installed association differs between them is refused.
//! - The folders and `PATH` are the core's own environment's ([`XdgFolders::from_env`]): a core
//!   started outside the login session, which sets `XDG_CURRENT_DESKTOP` and the data folders of
//!   Snap and Flatpak, reads the defaults the specifications give.
//! - Every file is reached by the walk under `final_path`'s rules and read as a desktop entry is
//!   (a regular file, at most 1 MiB); a missing one counts as empty, and any other that cannot
//!   be read refuses the call, as does a `mimeapps.list` the key file parser refuses, since
//!   `GLib` might read it. One call walks at most [`MAX_PATHS`] paths, all on the one thread
//!   and place it takes among the probe's walks, each read in its turn on its mount (`walks`).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::os::fd::OwnedFd;

use eileen_dbus_linux::keyfile::{KeyFile, Keys, list, parse_keys};
use eileen_platform::{FileHandler, PlatformError};
use rustix::fs::{AtFlags, FileType, StatxFlags};

use super::entry::{self, Application};
use super::existing;
use super::mime::Database;
use super::walk::Tables;
use super::walks::Walking;

/// The most paths one call walks: far more than a real desktop's lookups take (a few hundred),
/// so files that list thousands of applications cannot keep its thread, and its place among the
/// probe's walks, for long.
const MAX_PATHS: usize = 4096;
/// The longest extension, a file name's limit (`NAME_MAX`).
const MAX_EXTENSION: usize = 255;

pub(crate) const DEFAULTS: &str = "Default Applications";
pub(crate) const ADDED: &str = "Added Associations";
pub(crate) const REMOVED: &str = "Removed Associations";
pub(crate) const CACHE: &str = "MIME Cache";

/// What the refusals of the files name.
const DATABASE: &str = "MIME database";
const LISTS: &str = "mimeapps.list";
const ENTRY: &str = "desktop entry";

const NOT_AN_EXTENSION: &str = "not a `.` and a name";
const MALFORMED: &str = "a file the key file parser refuses";
const UNASSOCIATED: &str = "a default the type has no association with";
const NOT_INSTALLED: &str = "an application whose program is not installed";
const PASSED_OVER: &str = "an entry GLib passes over for another folder's";
const TOO_MANY: &str = "more paths than one call walks";
const READ_OTHERWISE: &str = "associations GLib and the specification read otherwise";
const UNDECIDED: &str = "an extension whose possible types open with different applications";

/// A refusal of `what`, for `reason`.
const fn refused(what: &'static str, reason: &'static str) -> PlatformError {
    PlatformError::Refused { what, reason }
}

/// The folders `handler` reads and the names it needs, from the session's environment. Each
/// folder is an absolute path: a relative one is ignored, as the XDG base directory
/// specification asks, and a value that is not UTF-8 counts as unset.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XdgFolders {
    /// `XDG_CONFIG_HOME`, else `$HOME/.config`.
    pub config_home: Option<String>,
    /// `XDG_CONFIG_DIRS`, else `/etc/xdg`.
    pub config_dirs: Vec<String>,
    /// `XDG_DATA_HOME`, else `$HOME/.local/share`.
    pub data_home: Option<String>,
    /// `XDG_DATA_DIRS`, else `/usr/local/share` and `/usr/share`.
    pub data_dirs: Vec<String>,
    /// `XDG_CURRENT_DESKTOP`'s names in ASCII lower case (`ubuntu`, `gnome`), a name with a `/`
    /// left out.
    pub desktops: Vec<String>,
    /// `PATH`'s folders, else `/bin` and `/usr/bin`, where a bare program name is looked up.
    pub path: Vec<String>,
}

impl XdgFolders {
    /// No folders at all, so `handler` finds nothing registered.
    pub const NONE: Self = Self {
        config_home: None,
        config_dirs: Vec::new(),
        data_home: None,
        data_dirs: Vec::new(),
        desktops: Vec::new(),
        path: Vec::new(),
    };

    /// The folders of this process's environment.
    #[must_use]
    pub fn from_env() -> Self {
        Self::from_vars(|name| std::env::var_os(name))
    }

    /// The folders the variables give: `XDG_CONFIG_HOME`, `XDG_CONFIG_DIRS`, `XDG_DATA_HOME`,
    /// `XDG_DATA_DIRS`, `HOME`, `XDG_CURRENT_DESKTOP` and `PATH`.
    #[must_use]
    pub fn from_vars(var: impl Fn(&str) -> Option<OsString>) -> Self {
        let text = |name: &str| {
            var(name).and_then(|value| value.into_string().ok()).filter(|value| !value.is_empty())
        };
        let home = text("HOME").filter(|home| home.starts_with('/'));
        let folder = |name: &str, below_home: &str| {
            text(name)
                .filter(|folder| folder.starts_with('/'))
                .or_else(|| home.as_ref().map(|home| format!("{home}/{below_home}")))
        };
        let folders = |name: &str, fallback: &str| -> Vec<String> {
            let value = text(name).unwrap_or_else(|| fallback.to_owned());
            value.split(':').filter(|folder| folder.starts_with('/')).map(str::to_owned).collect()
        };
        let desktops = text("XDG_CURRENT_DESKTOP").unwrap_or_default();
        Self {
            config_home: folder("XDG_CONFIG_HOME", ".config"),
            config_dirs: folders("XDG_CONFIG_DIRS", "/etc/xdg"),
            data_home: folder("XDG_DATA_HOME", ".local/share"),
            data_dirs: folders("XDG_DATA_DIRS", "/usr/local/share:/usr/share"),
            desktops: desktops
                .split(':')
                .filter(|name| !name.is_empty() && !name.contains('/'))
                .map(str::to_ascii_lowercase)
                .collect(),
            path: folders("PATH", "/bin:/usr/bin"),
        }
    }

    /// The data folders, most important first.
    fn data(&self) -> impl Iterator<Item = &String> {
        self.data_home.iter().chain(&self.data_dirs)
    }
}

/// Passes an extension as `handler` takes it: a `.` and a name, with no `/` or NUL, at most
/// 255 bytes (`.py`, `.tar.gz`).
pub(super) fn extension(extension: &str) -> Result<(), PlatformError> {
    let name = extension.strip_prefix('.').unwrap_or_default();
    if name.is_empty() || name.contains(['/', '\0']) || extension.len() > MAX_EXTENSION {
        return Err(refused("file type", NOT_AN_EXTENSION));
    }
    Ok(())
}

/// What opening a file whose name ends in `extension` runs, under `folders`; `None` when
/// nothing is registered for its type or any type it is a subclass of.
pub(super) fn handler(
    extension: &str,
    folders: &XdgFolders,
    tables: &Tables,
    walking: &Walking,
) -> Result<Option<FileHandler>, PlatformError> {
    let (path, entries) = (&folders.path, BTreeMap::new());
    let mut reader = Reader { tables, walking, path, walks: 0, entries };
    let mut database = Database::default();
    for data in folders.data() {
        let globs2 = reader.text(&format!("{data}/mime/globs2"), DATABASE)?;
        let aliases = reader.text(&format!("{data}/mime/aliases"), DATABASE)?;
        let subclasses = reader.text(&format!("{data}/mime/subclasses"), DATABASE)?;
        database.add(globs2.as_deref(), aliases.as_deref(), subclasses.as_deref());
    }
    let types = database.types_of(extension);
    if types == [None] {
        return Ok(None);
    }
    let configs = (folders.config_home.iter().chain(&folders.config_dirs))
        .map(|folder| (folder.clone(), false));
    let datas = folders.data().map(|data| (format!("{data}/applications"), true));
    let mut levels = Vec::new();
    for (folder, apps) in configs.chain(datas) {
        levels.push(reader.level(folder, apps, &folders.desktops)?);
    }
    let mut answers = Vec::new();
    for mime in types {
        let opens = match mime {
            Some(mime) => opens_with(&mime, &levels, &database, &mut reader)?,
            None => None,
        };
        answers.push(opens.map(|app| FileHandler { program: app.program, command: app.command }));
    }
    match answers.split_first() {
        Some((first, rest)) if rest.iter().all(|other| other == first) => Ok(first.clone()),
        _ => Err(refused("file type", UNDECIDED)),
    }
}

/// The application a file of `mime` opens with: the type's default, else the first of its
/// parents' in turn.
fn opens_with(
    mime: &str,
    levels: &[Level],
    database: &Database,
    reader: &mut Reader<'_>,
) -> Result<Option<Application>, PlatformError> {
    let mut blocked = BTreeSet::new();
    for mime in database.lineage(mime) {
        let lookup = Lookup { levels, database, mime: &mime };
        let associated = lookup.associated(reader, Reading::Specification, &mut BTreeSet::new())?;
        let glib = lookup.associated(reader, Reading::Glib, &mut blocked)?;
        if let Some(app) = lookup.default(reader, &associated)? {
            return Ok(Some(app));
        }
        let first = lookup.first_installed(reader, &associated)?;
        if first != lookup.first_installed(reader, &glib)? {
            return Err(refused(LISTS, READ_OTHERWISE));
        }
        if first.is_some() {
            return Ok(first);
        }
    }
    Ok(None)
}

/// Whose rules a type's associations are read by (the module's Traps).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// The specification's: a data folder's removals apply to its own cached lines, and each
    /// type's removals to that type alone.
    Specification,
    /// `GLib`'s: a folder's cached lines are its additions, before its removals, and the IDs a
    /// type removes stay removed for the types it is a subclass of.
    Glib,
}

/// The lines of one folder's `mimeapps.list` files, each a MIME type (or an alias) and the
/// desktop file IDs it lists.
#[derive(Debug, Default)]
struct Level {
    /// The folder: a configuration folder, or a data folder's `applications/`.
    folder: String,
    /// Whether it holds desktop entries: a data folder's does, when it exists.
    apps: bool,
    defaults: Vec<(String, Vec<String>)>,
    added: Vec<(String, Vec<String>)>,
    removed: Vec<(String, Vec<String>)>,
    cached: Vec<(String, Vec<String>)>,
}

/// The lines of every group called `name` in `file`, each key once with the IDs of its last
/// line, as `GLib` reads a key written twice; a localized key is not one of them.
pub(crate) fn group(file: &KeyFile, name: &str) -> Vec<(String, Vec<String>)> {
    let mut lines: Vec<(String, Vec<String>)> = Vec::new();
    let mut places: BTreeMap<&str, usize> = BTreeMap::new();
    let found = file.groups.iter().filter(|(group, _)| group == name).flat_map(|(_, lines)| lines);
    for line in found.filter(|line| line.locale.is_none()) {
        let ids = list(&line.raw);
        if let Some((_, known)) = places.get(line.key.as_str()).and_then(|at| lines.get_mut(*at)) {
            *known = ids;
        } else {
            places.insert(&line.key, lines.len());
            lines.push((line.key.clone(), ids));
        }
    }
    lines
}

/// The IDs `lines` list for `mime`, whose keys may be its aliases.
pub(crate) fn ids(lines: &[(String, Vec<String>)], database: &Database, mime: &str) -> Vec<String> {
    let matching = lines.iter().filter(|(key, _)| database.canonical(key) == mime);
    matching.flat_map(|(_, ids)| ids.iter().cloned()).collect()
}

/// The text of the regular file the walk opened as `fd`, on the mount `mount`, read in its turn
/// on that mount (`entry::read`), named `what` in its refusals.
pub(super) fn file_text(
    fd: &OwnedFd,
    mount: u64,
    walking: &Walking,
    what: &'static str,
) -> Result<String, PlatformError> {
    walking.on(mount, || entry::read(fd, what))
}

/// The type and permission bits of the file the walk opened as `fd`, on the mount `mount`, read
/// in its turn on that mount: read anew, so a network file system asks its server.
pub(super) fn file_kind(
    fd: &OwnedFd,
    mount: u64,
    walking: &Walking,
) -> Result<(FileType, u32), PlatformError> {
    let flags = AtFlags::EMPTY_PATH | AtFlags::SYMLINK_NOFOLLOW | AtFlags::NO_AUTOMOUNT;
    let stat = walking.on(mount, || {
        rustix::fs::statx(fd, "", flags, StatxFlags::TYPE | StatxFlags::MODE)
            .map_err(|errno| entry::os("statx", errno))
    })?;
    let mode = u32::from(stat.stx_mode);
    Ok((FileType::from_raw_mode(mode), mode & 0o7777))
}

/// The walks and reads of one call.
struct Reader<'c> {
    tables: &'c Tables,
    walking: &'c Walking,
    path: &'c [String],
    walks: usize,
    /// Each level's entry for a desktop file ID, by the level's place and the ID.
    entries: BTreeMap<(usize, String), Option<String>>,
}

impl Reader<'_> {
    /// The descriptor of the file at `path`, walked, and its mount's id; `None` when part of it
    /// does not exist.
    fn open(&mut self, path: &str) -> Result<Option<(OwnedFd, u64)>, PlatformError> {
        self.walks += 1;
        if self.walks > MAX_PATHS {
            return Err(refused("path", TOO_MANY));
        }
        match existing(path, self.tables, self.walking) {
            Ok((fd, _, mount)) => Ok(Some((fd, mount))),
            Err(PlatformError::NotFound { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The text of the regular file at `path`, named `what` in its refusals; `None` when part
    /// of it does not exist.
    fn text(&mut self, path: &str, what: &'static str) -> Result<Option<String>, PlatformError> {
        let Some((fd, mount)) = self.open(path)? else { return Ok(None) };
        file_text(&fd, mount, self.walking, what).map(Some)
    }

    /// The type and permission bits of the file at `path`; `None` when it does not exist.
    fn kind(&mut self, path: &str) -> Result<Option<(FileType, u32)>, PlatformError> {
        let Some((fd, mount)) = self.open(path)? else { return Ok(None) };
        file_kind(&fd, mount, self.walking).map(Some)
    }

    /// The `mimeapps.list` files of `folder` that the specification and `GLib` read, the
    /// desktop's own first.
    fn level(
        &mut self,
        folder: String,
        apps: bool,
        desktops: &[String],
    ) -> Result<Level, PlatformError> {
        let apps = apps && matches!(self.kind(&folder)?, Some((FileType::Directory, _)));
        let mut level = Level { apps, ..Level::default() };
        for desktop in desktops {
            if let Some(file) = self.lists(&format!("{folder}/{desktop}-mimeapps.list"))? {
                level.defaults.extend(group(&file, DEFAULTS));
            }
        }
        if let Some(file) = self.lists(&format!("{folder}/mimeapps.list"))? {
            level.defaults.extend(group(&file, DEFAULTS));
            level.added = group(&file, ADDED);
            level.removed = group(&file, REMOVED);
        }
        if level.apps {
            if let Some(file) = self.lists(&format!("{folder}/defaults.list"))? {
                level.defaults.extend(group(&file, DEFAULTS));
            }
            if let Some(file) = self.lists(&format!("{folder}/mimeinfo.cache"))? {
                level.cached = group(&file, CACHE);
            }
        }
        level.folder = folder;
        Ok(level)
    }

    /// The `mimeapps.list` file at `path`, parsed with MIME types for keys.
    fn lists(&mut self, path: &str) -> Result<Option<KeyFile>, PlatformError> {
        let Some(text) = self.text(path, LISTS)? else { return Ok(None) };
        parse_keys(&text, Keys::MimeTypes).map(Some).ok_or(refused(LISTS, MALFORMED))
    }

    /// The entry of desktop file ID `id` in the level at `at` of `levels`, by its path.
    fn entry(
        &mut self,
        levels: &[Level],
        at: usize,
        id: &str,
    ) -> Result<Option<String>, PlatformError> {
        if let Some(known) = self.entries.get(&(at, id.to_owned())) {
            return Ok(known.clone());
        }
        let found = match levels.get(at) {
            Some(level) if level.apps && id.ends_with(".desktop") && !id.contains('/') => {
                self.resolve(&level.folder, id)?
            }
            _ => None,
        };
        self.entries.insert((at, id.to_owned()), found.clone());
        Ok(found)
    }

    /// The path of `id` under `folder`: `folder/id`, else, at a `-` whose start names a folder,
    /// the rest of the ID in it (`kde-k.desktop` as `kde/k.desktop`), as the specification
    /// makes an ID of a path below `applications/`. A folder `GLib`'s scan never enters, `.` or
    /// `..`, makes no ID, so `..-x.desktop` names nothing above `applications/`.
    fn resolve(&mut self, folder: &str, id: &str) -> Result<Option<String>, PlatformError> {
        let path = format!("{folder}/{id}");
        if matches!(self.kind(&path)?, Some((FileType::RegularFile, _))) {
            return Ok(Some(path));
        }
        for (at, _) in id.match_indices('-') {
            let (Some(sub), Some(rest)) = (id.get(..at), id.get(at + 1..)) else { continue };
            let below = format!("{folder}/{sub}");
            let scanned = !matches!(sub, "" | "." | "..");
            if !scanned || !matches!(self.kind(&below)?, Some((FileType::Directory, _))) {
                continue;
            }
            if let Some(found) = self.resolve(&below, rest)? {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    /// The application of `id`: its entry in the first data folder with one, when both readers
    /// take it (the module's Traps); `None` when no folder has an entry that is one.
    fn installed(
        &mut self,
        levels: &[Level],
        id: &str,
    ) -> Result<Option<Application>, PlatformError> {
        let Some((at, path)) = self.first_entry(levels, id, 0)? else { return Ok(None) };
        let Some(text) = self.text(&path, ENTRY)? else { return Ok(None) };
        match entry::application(&text)? {
            Some(app) if self.runnable(&app)? => Ok(Some(app)),
            Some(_) => Err(refused(ENTRY, NOT_INSTALLED)),
            None if self.first_entry(levels, id, at + 1)?.is_some() => {
                Err(refused(ENTRY, PASSED_OVER))
            }
            None => Ok(None),
        }
    }

    /// The first level from `from` with an entry for `id`, and that entry's path.
    fn first_entry(
        &mut self,
        levels: &[Level],
        id: &str,
        from: usize,
    ) -> Result<Option<(usize, String)>, PlatformError> {
        for at in from..levels.len() {
            if let Some(path) = self.entry(levels, at, id)? {
                return Ok(Some((at, path)));
            }
        }
        Ok(None)
    }

    /// Whether `GLib` takes `app` as installed: its `TryExec` and its program each installed.
    fn runnable(&mut self, app: &Application) -> Result<bool, PlatformError> {
        for program in app.try_exec.iter().chain([&app.program]) {
            if !self.installed_program(program)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether `program` is an executable regular file: an absolute path as it is, a bare name
    /// in one of `PATH`'s folders, as `GLib`'s `g_find_program_for_path` looks it up.
    fn installed_program(&mut self, program: &str) -> Result<bool, PlatformError> {
        let candidates: Vec<String> = if program.starts_with('/') {
            vec![program.to_owned()]
        } else {
            self.path.iter().map(|folder| format!("{folder}/{program}")).collect()
        };
        for candidate in candidates {
            let kind = self.kind(&candidate)?;
            if matches!(kind, Some((FileType::RegularFile, mode)) if mode & 0o111 != 0) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// One type's default, over the levels.
struct Lookup<'l> {
    levels: &'l [Level],
    database: &'l Database,
    mime: &'l str,
}

impl Lookup<'_> {
    /// The default application: the first installed one a `Default Applications` line lists,
    /// which must be among the type's `associated` IDs, as the specification reads them.
    fn default(
        &self,
        reader: &mut Reader<'_>,
        associated: &[String],
    ) -> Result<Option<Application>, PlatformError> {
        let defaults =
            self.levels.iter().flat_map(|level| ids(&level.defaults, self.database, self.mime));
        for id in defaults {
            if let Some(app) = reader.installed(self.levels, &id)? {
                return if associated.contains(&id) {
                    Ok(Some(app))
                } else {
                    Err(refused(LISTS, UNASSOCIATED))
                };
            }
        }
        Ok(None)
    }

    /// The first installed application of `ids`.
    fn first_installed(
        &self,
        reader: &mut Reader<'_>,
        ids: &[String],
    ) -> Result<Option<Application>, PlatformError> {
        for id in ids {
            if let Some(app) = reader.installed(self.levels, id)? {
                return Ok(Some(app));
            }
        }
        Ok(None)
    }

    /// The IDs associated with the type under `reading`, most preferred first: each level's
    /// added ones and its cached ones, less the ones in `blocked` and the ones a level removes
    /// (which join `blocked`), none of them an ID whose entry an earlier level has.
    fn associated(
        &self,
        reader: &mut Reader<'_>,
        reading: Reading,
        blocked: &mut BTreeSet<String>,
    ) -> Result<Vec<String>, PlatformError> {
        let (mut hits, mut seen) = (Vec::new(), BTreeSet::new());
        for (at, level) in self.levels.iter().enumerate() {
            let lines = |lines, adds| {
                let found = ids(lines, self.database, self.mime);
                found.into_iter().map(move |id| (id, adds))
            };
            let (added, removed) = (lines(&level.added, true), lines(&level.removed, false));
            let all: Vec<(String, bool)> = match reading {
                Reading::Specification => added.chain(removed).chain(lines(&level.cached, true)),
                Reading::Glib => added.chain(lines(&level.cached, true)).chain(removed),
            }
            .collect();
            for (id, adds) in all {
                if seen.contains(&id) || (adds && blocked.contains(&id)) {
                    continue;
                }
                if self.masked(reader, at, &id)? {
                    continue;
                }
                if adds {
                    seen.insert(id.clone());
                    hits.push(id);
                } else {
                    blocked.insert(id);
                }
            }
        }
        Ok(hits)
    }

    /// Whether a level before the one at `at` has an entry for `id`, which the level's lines
    /// then do not reach.
    fn masked(&self, reader: &mut Reader<'_>, at: usize, id: &str) -> Result<bool, PlatformError> {
        for earlier in 0..at {
            if reader.entry(self.levels, earlier, id)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::ffi::OsString;

    use eileen_dbus_linux::keyfile::{Keys, parse_keys};
    use eileen_platform::PlatformError;
    use proptest::prelude::*;

    use super::{Database, XdgFolders, extension, group, ids};

    fn folders(vars: &[(&str, &str)]) -> XdgFolders {
        let vars: BTreeMap<&str, OsString> =
            vars.iter().map(|(name, value)| (*name, OsString::from(value))).collect();
        XdgFolders::from_vars(|name| vars.get(name).cloned())
    }

    #[test]
    fn the_folders_follow_the_base_directory_specification() {
        let set = folders(&[
            ("HOME", "/home/u"),
            ("XDG_CONFIG_HOME", "/cfg"),
            ("XDG_CONFIG_DIRS", "/etc/xdg/xdg-ubuntu:/etc/xdg"),
            ("XDG_DATA_HOME", "/data"),
            ("XDG_DATA_DIRS", "/usr/share/ubuntu:rel/share:/usr/share:/var/lib/snapd/desktop"),
            ("XDG_CURRENT_DESKTOP", "ubuntu:GNOME::a/b"),
            ("PATH", "/usr/local/bin:bin:/usr/bin"),
        ]);
        let expected = XdgFolders {
            config_home: Some("/cfg".to_owned()),
            config_dirs: vec!["/etc/xdg/xdg-ubuntu".to_owned(), "/etc/xdg".to_owned()],
            data_home: Some("/data".to_owned()),
            data_dirs: ["/usr/share/ubuntu", "/usr/share", "/var/lib/snapd/desktop"]
                .map(str::to_owned)
                .to_vec(),
            desktops: vec!["ubuntu".to_owned(), "gnome".to_owned()],
            path: vec!["/usr/local/bin".to_owned(), "/usr/bin".to_owned()],
        };
        assert_eq!(set, expected, "relative folders and a name with a slash left out");
        let defaults = folders(&[("HOME", "/home/u"), ("XDG_DATA_HOME", "rel"), ("PATH", "")]);
        let expected = XdgFolders {
            config_home: Some("/home/u/.config".to_owned()),
            config_dirs: vec!["/etc/xdg".to_owned()],
            data_home: Some("/home/u/.local/share".to_owned()),
            data_dirs: vec!["/usr/local/share".to_owned(), "/usr/share".to_owned()],
            desktops: vec![],
            path: vec!["/bin".to_owned(), "/usr/bin".to_owned()],
        };
        assert_eq!(defaults, expected, "unset, empty or relative: the defaults");
        let homeless = folders(&[("HOME", "home/u")]);
        assert_eq!((homeless.config_home, homeless.data_home), (None, None), "no home folders");
    }

    #[test]
    fn an_extension_is_a_dot_and_a_name() {
        for good in [".py", ".tar.gz", ".C", ".caf\u{e9}"] {
            assert_eq!(extension(good), Ok(()), "{good}");
        }
        let refused =
            Err(PlatformError::Refused { what: "file type", reason: "not a `.` and a name" });
        for bad in ["py", ".", "", ".a/b", "./", ".a\0"] {
            assert_eq!(extension(bad), refused, "{bad:?}");
        }
        assert_eq!(extension(&format!(".{}", "x".repeat(254))), Ok(()), "255 bytes");
        assert_eq!(extension(&format!(".{}", "x".repeat(255))), refused, "256 bytes");
    }

    #[test]
    fn a_key_written_twice_reads_as_its_last_line_and_aliases_count() {
        let text = "[Default Applications]\ntext/plain=a.desktop;\ntext/x-alias=c.desktop\n\
                    text/plain[de]=d.desktop\n[Added Associations]\ntext/plain=x.desktop\n\
                    [Default Applications]\ntext/plain=b.desktop;e.desktop\n";
        let file = parse_keys(text, Keys::MimeTypes).unwrap();
        let lines = group(&file, "Default Applications");
        let keys: Vec<&str> = lines.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys, ["text/plain", "text/x-alias"], "each key once, localized left out");
        let mut database = Database::default();
        database.add(None, Some("text/x-alias text/plain\n"), None);
        assert_eq!(ids(&lines, &database, "text/plain"), ["b.desktop", "e.desktop", "c.desktop"]);
    }

    proptest! {
        #[test]
        fn reading_any_text_as_a_mimeapps_list_never_panics(text in any::<String>()) {
            if let Some(file) = parse_keys(&text, Keys::MimeTypes) {
                for name in ["Default Applications", "Added Associations", "MIME Cache"] {
                    let lines = group(&file, name);
                    let _ignored = ids(&lines, &Database::default(), "text/plain");
                }
            }
        }

        #[test]
        fn any_variables_give_absolute_folders(
            values in prop::collection::vec(any::<String>(), 7),
        ) {
            let names = [
                "HOME", "XDG_CONFIG_HOME", "XDG_CONFIG_DIRS", "XDG_DATA_HOME", "XDG_DATA_DIRS",
                "XDG_CURRENT_DESKTOP", "PATH",
            ];
            let vars: Vec<(&str, &str)> =
                names.iter().copied().zip(values.iter().map(String::as_str)).collect();
            let set = folders(&vars);
            let configs = set.config_home.iter().chain(&set.config_dirs);
            let all = configs.chain(set.data()).chain(&set.path);
            for folder in all {
                prop_assert!(folder.starts_with('/'), "{}", folder);
            }
            prop_assert!(set.desktops.iter().all(|name| !name.is_empty() && !name.contains('/')));
        }
    }
}
