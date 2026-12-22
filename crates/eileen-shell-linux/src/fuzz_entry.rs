//! Entry points for the fuzz targets this crate owns (BUILD.md section 4.7): `linux_mountinfo`
//! (`/proc/self/mountinfo`, whose mount points, roots, FUSE sources and options users choose: a USB
//! stick's label names its folder, and the path probe reads a FUSE mount's `user_id`),
//! `linux_proc_status` (`/proc/<pid>/status`, whose process names users choose), `linux_tzif`
//! (`/etc/localtime`, which timedated, a package or an administrator writes), `linux_uevent`
//! (a message from the kernel's uevent socket, which a privileged process can also send to,
//! and whose fields carry names a device or its driver chose), `linux_mime_database`
//! (shared-mime-info's `globs2`, `aliases` and `subclasses` files, which packages and the user
//! write, and an extension, into the path probe's `handler`), `linux_mimeapps` (the
//! `mimeapps.list`, `defaults.list` and `mimeinfo.cache` files, which apps, packages and the user
//! write, and a MIME type, into `handler` too) and `linux_desktop_target` (a desktop entry, which
//! apps and users write, into the path probe's `shortcut_target` and `handler`). The seed corpora
//! under `fuzz/corpus/<target>/` replay through these functions as ordinary tests
//! (`it::fuzz_corpus`). Each returns `Ok` for every input that keeps the invariants it guards and
//! `Err` naming the broken one; it never panics. The test and the cargo-fuzz targets turn an `Err`
//! into a failure.
//!
//! Bytes are decoded lossily, as `uia_text` decodes them, so every input reaches the parser.
//! The cargo-fuzz targets themselves are `fuzz/fuzz_targets/<target>.rs`. This crate builds only
//! on Linux, so its corpora replay only there, which is where fuzzing runs.

use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::ids::WallTime;
use eileen_dbus_linux::keyfile::{self, KeyFile, Keys, list, parse_keys};
use eileen_platform::PlatformError;

use crate::disk::{Mount, parse_mountinfo, unescape};
use crate::paths::entry;
use crate::paths::handler::{ADDED, CACHE, DEFAULTS, REMOVED, group, ids};
use crate::paths::mime::{Database, Line, is_mime_type, line};
use crate::pressure::{Status, parse_status};
use crate::uevent::{MAX_MESSAGE, Uevent, write_uevent};
use crate::zone::{ZoneOffsets, offsets_of, window, write_tzif};

/// The years each `linux_tzif` input is read from: the calendar's first, the year before the
/// epoch, this one, the next (the third common year after a leap year), the last whole year of
/// 32-bit time and the next, and the last two years a `Date` holds. Each is read with the year
/// after it, and the two must agree.
const TZIF_YEARS: [u16; 7] = [1, 1969, 2026, 2027, 2037, 2038, 9998];

/// The most minutes east or west of UTC an offset of a `TZif` file can round to: 26 hours.
const TZIF_MAX_MINUTES: i32 = 26 * 60;

/// What the kernel escapes in a mount point, each as a backslash and three octal digits.
const POINT_ESCAPES: &[(char, &str)] =
    &[(' ', r"\040"), ('\t', r"\011"), ('\n', r"\012"), ('\\', r"\134")];

/// What it escapes in a file system type and a source (its `mangle`): the same and `#`.
const MANGLE_ESCAPES: &[(char, &str)] =
    &[(' ', r"\040"), ('\t', r"\011"), ('\n', r"\012"), ('\\', r"\134"), ('#', r"\043")];

/// The device the `linux_uevent` input names a field of: a USB device, as the kernel names one.
const USB_DEVICE: &[u8] = b"/devices/pci0000:00/0000:00:14.0/usb1/1-1";

/// What separates the parts of a `linux_mime_database` or `linux_mimeapps` input: NUL, which no
/// extension `handler` takes, no MIME type holds and no line of the files needs.
const MIME_PART: char = '\0';

/// The files of one data folder in a `linux_mime_database` input: `globs2`, `aliases` and
/// `subclasses`, in that order.
const MIME_FILES: usize = 3;

/// The pattern by which a `globs2` line deletes its type's globs, which is no glob.
const NO_GLOBS: &str = "__NOGLOBS__";

/// The groups `handler` reads from a `mimeapps.list`, a `defaults.list` and a `mimeinfo.cache`.
const LIST_GROUPS: [&str; 4] = [DEFAULTS, ADDED, REMOVED, CACHE];

/// What a key of a desktop entry may hold beside ASCII letters and digits.
const ENTRY_KEY: &str = "-";

/// What a MIME type may hold beside ASCII letters and digits: RFC 6838's characters and the `/`.
const MIME_KEY: &str = "!#$&-^_.+/";

/// The IDs of the default that `linux_mimeapps` writes for its type.
const WRITTEN_IDS: [&str; 2] = ["written-first.desktop", "written-second.desktop"];

/// The group whose keys a desktop entry's target is read from.
const ENTRY_GROUP: &str = "Desktop Entry";

/// The keys of that group `handler` reads from a default application's entry.
const APPLICATION_KEYS: [&str; 4] = ["Type", "Exec", "TryExec", "Hidden"];

/// `/proc/self/mountinfo` text. Its mounts are bounded by the input: no more of them than it
/// has lines, and no more text than it holds. Resolving a field's escapes never makes it longer,
/// and only a backslash and three octal digits make an escape. And the kernel's escaping
/// round-trips: each mount read, and the input itself as a root, a mount point, a type, a source
/// and super options, written back as the kernel writes them, reads back unchanged, so no escape
/// is left unresolved or resolved twice.
pub fn linux_mountinfo(data: &[u8]) -> Result<(), &'static str> {
    let text = String::from_utf8_lossy(data).into_owned();
    let mounts = parse_mountinfo(&text);
    if mounts.len() > text.lines().count() {
        return Err("mountinfo gave more mounts than it has lines");
    }
    let kept: usize = mounts
        .iter()
        .map(|mount| {
            [&mount.device, &mount.root, &mount.point, &mount.fstype, &mount.source, &mount.options]
                .iter()
                .map(|field| field.len())
                .sum::<usize>()
        })
        .sum();
    if kept > text.len() {
        return Err("mountinfo's mounts hold more text than the input");
    }
    for field in text.lines().flat_map(|line| line.split(' ')) {
        let resolved = unescape(field);
        if resolved.len() > field.len() {
            return Err("resolving a field's escapes made it longer");
        }
        if resolved != field && !has_octal_escape(field) {
            return Err("a field without an octal escape changed when its escapes were resolved");
        }
    }
    for mount in &mounts {
        reads_back(mount)?;
    }
    reads_back(&Mount {
        id: 36,
        device: "0:50".to_owned(),
        root: text.clone(),
        point: text.clone(),
        fstype: escape(&text, MANGLE_ESCAPES),
        source: text.clone(),
        options: escape(&text, MANGLE_ESCAPES),
    })
}

/// `/proc/<pid>/status` text. A process read from it is named by one of its `Name` lines, so
/// its name is no longer than the input and holds no newline. And a name cannot change what else
/// the file says: the input as a process name, written as the kernel writes one, reads back as
/// written beside the parent and the resident size the file gives.
pub fn linux_proc_status(data: &[u8]) -> Result<(), &'static str> {
    let text = String::from_utf8_lossy(data).into_owned();
    if let Some(status) = parse_status(&text) {
        let named = text
            .lines()
            .filter_map(|line| line.strip_prefix("Name:"))
            .any(|name| name.trim() == status.name);
        if !named {
            return Err("a process's name is not what a Name line says");
        }
    }
    let name = kernel_name(&text);
    let file = format!(
        "Name:\t{name}\nUmask:\t0022\nState:\tS (sleeping)\nTgid:\t4300\nPid:\t4300\n\
         PPid:\t4120\nTracerPid:\t0\nVmRSS:\t  610000 kB\nThreads:\t1\n"
    );
    let expected = Status { name: name.trim().to_owned(), ppid: 4120, rss_kb: Some(610_000) };
    if parse_status(&file) == Some(expected) {
        Ok(())
    } else {
        Err("a process name changed what the rest of its status file says")
    }
}

/// `/etc/localtime`'s bytes, and the input as the `TZ` string of a file that has nothing else.
/// Whether a file reads does not depend on the year. Each read gives its changes in order,
/// within its two years, each a different offset from the one before and within 26 hours of
/// UTC, and no more of them than the file holds transitions and its rule can make. And two
/// consecutive years agree on the year they share: the same offset as it starts and the same
/// changes in it.
pub fn linux_tzif(data: &[u8]) -> Result<(), &'static str> {
    tzif_reads_alike(data)?;
    let rule: Vec<u8> = data.iter().copied().filter(|byte| *byte != b'\n').collect();
    tzif_reads_alike(&write_tzif(b'3', &[], &[(0, false)], &rule))
}

/// Reads `file` for each of [`TZIF_YEARS`] and the year after, checking each read and each pair.
fn tzif_reads_alike(file: &[u8]) -> Result<(), &'static str> {
    let first = offsets_of(file, TZIF_YEARS[0]).is_ok();
    for year in TZIF_YEARS {
        let (this, next) = (offsets_of(file, year), offsets_of(file, year + 1));
        if this.is_ok() != first || next.is_ok() != first {
            return Err("a TZif file read for one year and not for another");
        }
        let (Ok(this), Ok(next)) = (this, next) else { continue };
        tzif_read_holds(&this, year, file.len())?;
        tzif_read_holds(&next, year + 1, file.len())?;
        let start = WallTime(window(year + 1).0 * 1_000_000);
        let until = WallTime(window(year).1 * 1_000_000);
        let at_start = this
            .changes
            .iter()
            .take_while(|(at, _)| *at < start)
            .last()
            .map_or(this.initial_min, |(_, offset)| *offset);
        if at_start != next.initial_min {
            return Err("two years disagree on the offset as the year they share starts");
        }
        let shared = this.changes.iter().filter(|(at, _)| *at >= start);
        if !shared.eq(next.changes.iter().filter(|(at, _)| *at < until)) {
            return Err("two years disagree on the changes in the year they share");
        }
    }
    Ok(())
}

/// The checks of one read of a file `length` bytes long, from `year`.
fn tzif_read_holds(read: &ZoneOffsets, year: u16, length: usize) -> Result<(), &'static str> {
    let (from, until) = window(year);
    let (from, until) = (WallTime(from * 1_000_000), WallTime(until * 1_000_000));
    // A transition takes at least five bytes of a file; a rule makes two changes a year, and a
    // change's time can bring one from each year on either side into the two.
    if read.changes.len() > length / 5 + 8 {
        return Err("a TZif file gave more changes than it can hold");
    }
    let mut previous = (None, read.initial_min);
    for &(at, offset) in &read.changes {
        if at < from || at >= until {
            return Err("a change is outside the two years read");
        }
        if previous.0.is_some_and(|before| at <= before) || offset == previous.1 {
            return Err("a change is out of order or changes nothing");
        }
        previous = (Some(at), offset);
    }
    let mut offsets =
        std::iter::once(read.initial_min).chain(read.changes.iter().map(|(_, offset)| *offset));
    if offsets.any(|offset| offset.abs() > TZIF_MAX_MINUTES) {
        return Err("an offset is more than 26 hours");
    }
    Ok(())
}

/// Writes `mount` as the kernel writes its line, with optional fields, and reads it back: it
/// must come back as the one mount it was.
fn reads_back(mount: &Mount) -> Result<(), &'static str> {
    let line = format!(
        "{} 25 {} {} {} rw,nosuid shared:7 master:2 - {} {} {}\n",
        mount.id,
        mount.device,
        escape(&mount.root, POINT_ESCAPES),
        escape(&mount.point, POINT_ESCAPES),
        mount.fstype,
        escape(&mount.source, MANGLE_ESCAPES),
        mount.options,
    );
    match parse_mountinfo(&line).as_slice() {
        [again] if again == mount => Ok(()),
        [_] => Err("a mount written as the kernel writes it read back different"),
        _ => Err("a mount written as the kernel writes it did not read back as one mount"),
    }
}

/// `field` as the kernel writes it in mountinfo, with `escapes`.
fn escape(field: &str, escapes: &[(char, &str)]) -> String {
    let mut out = String::with_capacity(field.len());
    for c in field.chars() {
        match escapes.iter().find(|(special, _)| *special == c) {
            Some((_, code)) => out.push_str(code),
            None => out.push(c),
        }
    }
    out
}

/// Whether `text` holds an octal escape: a backslash and three octal digits, up to `\377`.
fn has_octal_escape(text: &str) -> bool {
    text.split('\\')
        .skip(1)
        .any(|after| matches!(after.as_bytes(), [b'0'..=b'3', b'0'..=b'7', b'0'..=b'7', ..]))
}

/// `name` as the kernel writes it on a status file's `Name` line: a newline as `\n` and a
/// backslash as `\\`, the rest as it is.
fn kernel_name(name: &str) -> String {
    name.replace('\\', r"\\").replace('\n', r"\n")
}

/// A message from the kernel's uevent socket. A message that reads is no longer than the kernel
/// sends and starts with its header; no field holds a NUL, and no key holds `=`; and written
/// back as the kernel writes it, it reads back the same. And a field cannot change what the
/// rest of its message says: the input as a field's value (its NULs left out) beside a
/// `SUBSYSTEM` reads back as written, the subsystem unchanged.
pub fn linux_uevent(data: &[u8]) -> Result<(), &'static str> {
    if let Some(event) = Uevent::parse(data) {
        uevent_reads_back(data, event)?;
    }
    let mut value: Vec<u8> = data.iter().copied().filter(|&byte| byte != 0).collect();
    value.truncate(MAX_MESSAGE / 2);
    let fields: [(&[u8], &[u8]); 2] = [(b"SUBSYSTEM", b"usb"), (b"NAME", &value)];
    let forged = write_uevent(b"add", USB_DEVICE, &fields);
    match Uevent::parse(&forged) {
        Some(read) if read.fields().eq(fields) && !read.is_drm() => Ok(()),
        _ => Err("a uevent field's value changed what the rest of its message says"),
    }
}

/// The checks of `event`, read from `data`.
fn uevent_reads_back(data: &[u8], event: Uevent<'_>) -> Result<(), &'static str> {
    let header = [event.action, &b"@"[..], event.devpath, &b"\0"[..]].concat();
    if data.len() > MAX_MESSAGE || !data.starts_with(&header) {
        return Err("a uevent read from more than the kernel sends, or not from its header");
    }
    let fields: Vec<(&[u8], &[u8])> = event.fields().collect();
    let broken = |&(key, value): &(&[u8], &[u8])| {
        key.contains(&b'=') || key.contains(&0) || value.contains(&0)
    };
    if fields.iter().any(broken) {
        return Err("a uevent field holds a NUL, or its key an equals sign");
    }
    let again = write_uevent(event.action, event.devpath, &fields);
    // A last field without its NUL gains one, which can take a message at the bound past it.
    if again.len() > MAX_MESSAGE {
        return Ok(());
    }
    match Uevent::parse(&again) {
        Some(read)
            if read.action == event.action
                && read.devpath == event.devpath
                && read.fields().eq(fields) =>
        {
            Ok(())
        }
        _ => Err("a uevent written as the kernel writes it read back different"),
    }
}

/// shared-mime-info's database and an extension, as the path probe's `handler` reads them: the
/// input's parts, split at each NUL, are the extension and then each data folder's `globs2`,
/// `aliases` and `subclasses` files in turn, the most important folder first. The extension's
/// types are at least one, sorted and each once, and each `Some` type (a `None` is a reading no
/// glob matches) is a MIME type a `globs2` line names. A glob of a `*` and plain text matches exactly the names that end in that text,
/// without ASCII case unless its `cs` flag says otherwise. Each type the input names has a
/// canonical type that is itself or the one an `aliases` line makes it, read in one step as
/// `GLib` reads it, so it is idempotent but where a line makes a canonical type an alias too.
/// And its lineage ends, starts at its canonical type, names each type once and names only the
/// canonical types of the parents `subclasses` lines give.
pub fn linux_mime_database(data: &[u8]) -> Result<(), &'static str> {
    let text = String::from_utf8_lossy(data);
    let mut parts = text.split(MIME_PART);
    let extension = parts.next().unwrap_or_default();
    let files: Vec<&str> = parts.collect();
    let mut database = Database::default();
    for folder in files.chunks(MIME_FILES) {
        database.add(folder.first().copied(), folder.get(1).copied(), folder.get(2).copied());
    }
    let lines = |kind: usize| files.iter().skip(kind).step_by(MIME_FILES).flat_map(|f| f.lines());
    let types = database.types_of(extension);
    mime_types_hold(&types, lines(0))?;
    literal_globs_hold(extension, lines(0))?;
    let pairs = |kind: usize| lines(kind).filter_map(|line| line.split_once(' '));
    let aliases: BTreeSet<(&str, &str)> = pairs(1).collect();
    let parents: BTreeSet<&str> = pairs(2).map(|(_, parent)| database.canonical(parent)).collect();
    let mut named: BTreeSet<&str> = types.iter().flatten().map(String::as_str).collect();
    named.insert(extension);
    named.extend(pairs(1).chain(pairs(2)).flat_map(|(first, second)| [first, second]));
    for mime in named {
        lineage_holds(&database, mime, &aliases, &parents)?;
    }
    Ok(())
}

/// The checks of `types`, an extension's types, against the `globs2` lines `globs`.
fn mime_types_hold<'t>(
    types: &[Option<String>],
    globs: impl Iterator<Item = &'t str>,
) -> Result<(), &'static str> {
    if types.is_empty() || !types.windows(2).all(|pair| matches!(pair, [a, b] if a < b)) {
        return Err("an extension's types are none, or not sorted and each once");
    }
    let globbed: BTreeSet<&str> = globs
        .filter_map(|text| {
            let mut fields = text.split(':').skip(1);
            let (mime, pattern) = (fields.next()?, fields.next()?);
            (!pattern.is_empty() && pattern != NO_GLOBS).then_some(mime)
        })
        .collect();
    if types.iter().flatten().any(|mime| !is_mime_type(mime) || !globbed.contains(mime.as_str())) {
        return Err("an extension's type is no MIME type, or no globs2 line's");
    }
    Ok(())
}

/// The check of each glob of the `globs2` lines `globs` that is a `*` and plain text, against
/// the extension and the extension with that text after it, each as written and in either
/// ASCII case: it decides a name exactly when the name ends in its text, ASCII case aside
/// unless its `cs` flag is set.
fn literal_globs_hold<'t>(
    extension: &str,
    globs: impl Iterator<Item = &'t str>,
) -> Result<(), &'static str> {
    for read in globs.filter_map(line) {
        let Line::Glob(glob) = read else { continue };
        let Some(text) = glob.suffix() else { continue };
        for base in [extension.to_owned(), format!("{extension}{text}")] {
            for name in [base.to_ascii_lowercase(), base.to_ascii_uppercase(), base] {
                let ends = if glob.case_sensitive {
                    name.ends_with(text)
                } else {
                    name.to_ascii_lowercase().ends_with(&text.to_ascii_lowercase())
                };
                if glob.decides(&name) != ends {
                    return Err("a glob of a star and plain text does not match exactly the \
                                names that end in its text, in the case its flag says");
                }
            }
        }
    }
    Ok(())
}

/// The checks of `mime`'s canonical type and lineage in `database`, against the pairs of the
/// input's `aliases` lines and the canonical types of its `subclasses` lines' parents.
fn lineage_holds(
    database: &Database,
    mime: &str,
    aliases: &BTreeSet<(&str, &str)>,
    parents: &BTreeSet<&str>,
) -> Result<(), &'static str> {
    let canonical = database.canonical(mime);
    if canonical != mime && !aliases.contains(&(mime, canonical)) {
        return Err("a type's canonical type is neither itself nor what an aliases line makes it");
    }
    let lineage = database.lineage(mime);
    if lineage.first().map(String::as_str) != Some(canonical) {
        return Err("a lineage does not start at its type's canonical type");
    }
    let distinct: BTreeSet<&str> = lineage.iter().map(String::as_str).collect();
    if distinct.len() != lineage.len() {
        return Err("a lineage names a type twice");
    }
    if lineage.iter().skip(1).any(|parent| !parents.contains(parent.as_str())) {
        return Err("a lineage names a type that no subclasses line makes a parent");
    }
    Ok(())
}

/// The files that say which application opens a type, as the path probe's `handler` reads them:
/// the input's parts, split at each NUL, are a MIME type, an `aliases` file, and then each a
/// `mimeapps.list`, `defaults.list` or `mimeinfo.cache` (where the probe refuses one that is not
/// UTF-8, the bytes are decoded lossily, above). A file reads with keys of a MIME type's
/// characters alone, each line but the blank ones and the comments as the group, or the key and
/// value, it writes, so a malformed line refuses the file. It reads as a desktop entry too, with
/// the same groups, exactly when each of its keys may be one's; and written again from its groups
/// it reads back the same. Each group `handler` reads gives each key once, with its last line's
/// list. The desktop file IDs listed for the type, or for the type it is an alias of, are those
/// of each line of that type or of an alias of it, in the lines' order. And a default for the
/// type, written after all that a file says, among a comment, blanks and a localized key, leaves
/// the file readable, is what the key then lists, and is listed for the type in its order.
pub fn linux_mimeapps(data: &[u8]) -> Result<(), &'static str> {
    let text = String::from_utf8_lossy(data);
    let mut parts = text.split(MIME_PART);
    let mime = parts.next().unwrap_or_default();
    let aliases = parts.next().unwrap_or_default();
    let mut database = Database::default();
    database.add(None, Some(aliases), None);
    let mut canonical: BTreeMap<&str, &str> = BTreeMap::new();
    let pairs = aliases.lines().filter_map(|line| line.split_once(' '));
    for (alias, of) in pairs.filter(|(alias, of)| is_mime_type(alias) && is_mime_type(of)) {
        canonical.entry(alias).or_insert(of);
    }
    written_default_holds("", mime, &database)?;
    for text in parts {
        let Some(file) = lists_read(text)? else { continue };
        for name in LIST_GROUPS {
            let lines = group(&file, name);
            group_holds(&file, name, &lines)?;
            for wanted in [mime, database.canonical(mime)] {
                ids_hold(&lines, &database, wanted, &canonical)?;
            }
        }
        written_default_holds(text, mime, &database)?;
    }
    Ok(())
}

/// `text` as `handler` parses it, `None` when it is refused, with the checks of that parse.
fn lists_read(text: &str) -> Result<Option<KeyFile>, &'static str> {
    let entry = keyfile::parse(text);
    let Some(file) = parse_keys(text, Keys::MimeTypes) else {
        return match entry {
            Some(_) => Err("a file that reads as a desktop entry does not read as a list"),
            None => Ok(None),
        };
    };
    let lines = || file.groups.iter().flat_map(|(_, lines)| lines);
    let keys_of = |others: &str| {
        lines().all(|line| {
            let allowed = |c: char| c.is_ascii_alphanumeric() || others.contains(c);
            !line.key.is_empty() && line.key.chars().all(allowed)
        })
    };
    if !keys_of(MIME_KEY) {
        return Err("a key is empty or holds a character no MIME type has");
    }
    if entry.is_some() != keys_of(ENTRY_KEY) || entry.is_some_and(|entry| entry != file) {
        return Err("a file reads as a desktop entry otherwise than as a list of the same keys");
    }
    if !line_for_line(text, &file) {
        return Err("a file was read otherwise than line for line as it is written");
    }
    if parse_keys(&list_text(&file), Keys::MimeTypes).as_ref() != Some(&file) {
        return Err("a list written again from its groups read back different");
    }
    Ok(Some(file))
}

/// `file` as a key file's text. Each line ends in a carriage return and a newline, which the
/// parser takes off together, so a value that ends in a carriage return keeps it.
fn list_text(file: &KeyFile) -> String {
    let mut out = String::new();
    for (name, lines) in &file.groups {
        out.extend(["[", name, "]\r\n"]);
        for line in lines {
            out.extend([&key_text(line), "=", &line.raw, "\r\n"]);
        }
    }
    out
}

/// `line`'s key as a key file writes it, with its locale.
fn key_text(line: &keyfile::Line) -> String {
    let locale = line.locale.as_ref().map(|locale| format!("[{locale}]"));
    line.key.clone() + &locale.unwrap_or_default()
}

/// Whether `text`'s lines but the blank ones and the comments are `file`'s, one for one and in
/// order: a group's header, or a key, `=` and all the value after it but the blanks around each.
fn line_for_line(text: &str, file: &KeyFile) -> bool {
    let mut written = text
        .lines()
        .map(str::trim_ascii_start)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    let key_reads = |written: &str, read: &keyfile::Line| {
        let before = written.strip_suffix(read.raw.as_str()).map(str::trim_ascii_end);
        let key = before.and_then(|before| before.strip_suffix('='));
        key.is_some_and(|key| key.trim_ascii_end() == key_text(read))
    };
    file.groups.iter().all(|(name, lines)| {
        written.next().is_some_and(|line| line.trim_ascii_end() == format!("[{name}]"))
            && lines.iter().all(|read| written.next().is_some_and(|line| key_reads(line, read)))
    }) && written.next().is_none()
}

/// The check of `lines`, what `group` gives for `file`'s groups called `name`: each key of an
/// unlocalized line once, with the list of its last such line.
fn group_holds(
    file: &KeyFile,
    name: &str,
    lines: &[(String, Vec<String>)],
) -> Result<(), &'static str> {
    let mut last: BTreeMap<&str, &str> = BTreeMap::new();
    for (_, written) in file.groups.iter().filter(|(group, _)| group == name) {
        for line in written.iter().filter(|line| line.locale.is_none()) {
            last.insert(&line.key, &line.raw);
        }
    }
    let mut keys = BTreeSet::new();
    let each_once = lines.iter().all(|(key, _)| keys.insert(key.as_str()));
    if !each_once || !keys.iter().eq(last.keys()) {
        return Err("a group gives a key twice, or other keys than its lines have");
    }
    if lines.iter().any(|(key, ids)| last.get(key.as_str()).is_none_or(|raw| list(raw) != *ids)) {
        return Err("a group gives a key another list than its last line's");
    }
    Ok(())
}

/// The check of the desktop file IDs `lines` list for the type `mime`: those of every line whose
/// key is the type, or an alias whose first `aliases` line makes it the type, in the lines'
/// order. `canonical` holds that type of each alias.
fn ids_hold(
    lines: &[(String, Vec<String>)],
    database: &Database,
    mime: &str,
    canonical: &BTreeMap<&str, &str>,
) -> Result<(), &'static str> {
    let of_type = |key: &str| canonical.get(key).copied().unwrap_or(key) == mime;
    let listed = lines.iter().filter(|(key, _)| of_type(key)).flat_map(|(_, ids)| ids);
    if !ids(lines, database, mime).iter().eq(listed) {
        return Err("a type is given other IDs than its lines and its aliases' list, in order");
    }
    Ok(())
}

/// The checks of a default for `mime` written after all that `text`, a file that reads, says, as
/// a desktop's settings write one: the file still reads, the key lists what this last line of it
/// lists, and those IDs are listed in their order for the type, or for the one it is an alias of.
/// It is written in the forms the format allows, among a comment, a blank line, blanks around the
/// header, the key and the value, and a localized key, so a parser that refuses one of those in
/// every mode, which `lists_read` takes for a malformed file, is found out. A type that starts
/// with `#` has no line, since its line is a comment.
fn written_default_holds(text: &str, mime: &str, database: &Database) -> Result<(), &'static str> {
    if !is_mime_type(mime) || mime.starts_with('#') {
        return Ok(());
    }
    let [first, second] = WRITTEN_IDS;
    let text = format!(
        "{text}\n# a comment\n \t\n[{DEFAULTS}] \t\n {mime} \t= {first};{second};\n\
         {mime}[de]=localized.desktop;\n"
    );
    let Some(file) = parse_keys(&text, Keys::MimeTypes) else {
        return Err("a default written for a MIME type makes its file malformed");
    };
    let lines = group(&file, DEFAULTS);
    if !lines.iter().any(|(key, ids)| key == mime && *ids == WRITTEN_IDS) {
        return Err("a default written last is not what its key lists");
    }
    let given = ids(&lines, database, database.canonical(mime));
    if !given.windows(WRITTEN_IDS.len()).any(|pair| *pair == WRITTEN_IDS) {
        return Err("a default written for a type is not listed for it in its order");
    }
    Ok(())
}

/// A desktop entry, as the path probe's `shortcut_target` reads one once the walk has read the
/// file (where the probe refuses one that is not UTF-8, the bytes are decoded lossily, above),
/// and as `handler` reads a default application's. The target is no longer than the entry and
/// holds no NUL. A `Link` names its `URL` with the string escapes resolved, and a `file:` URL
/// the path plain percent-decoding gives, absolute, from a URL of no other host than
/// `localhost` and with no query, fragment or escaped `/` or NUL. An `Application` names the
/// first argument of its `Exec` as the launcher's reader splits it, when that reader takes the
/// line, and never a relative program with a `/`. Nothing else names a target, and nothing
/// whose `Type`, `URL` or `Exec` starts with a space `GLib` keeps. An entry whose group is
/// written twice, or its `Type`, or the `URL` or `Exec` its type reads, names none; and one
/// whose group, `Type`, `Exec`, `TryExec` or `Hidden` is gives `handler` no application.
/// `handler`'s reading of an application names the program the target names, holds no NUL and
/// no relative `TryExec` with a `/`. A reading that fails refuses the entry, never with an OS
/// or I/O error.
pub fn linux_desktop_target(data: &[u8]) -> Result<(), &'static str> {
    let text = String::from_utf8_lossy(data);
    let (named, app) = (entry::target(&text), entry::application(&text));
    let refusals = [named.as_ref().err(), app.as_ref().err()];
    let refusal = |error: &PlatformError| {
        matches!(error, PlatformError::Refused { what: "desktop entry", .. })
    };
    if !refusals.into_iter().flatten().all(refusal) {
        return Err("a desktop entry's reading failed otherwise than by refusing the entry");
    }
    if let Ok(Some(app)) = &app {
        let program = named.as_ref().ok().and_then(Option::as_deref);
        let held = [Some(&app.command), app.try_exec.as_ref()];
        if program != Some(app.program.as_str())
            || held.into_iter().flatten().any(|value| value.contains('\0'))
            || app.try_exec.as_deref().is_some_and(relative)
        {
            return Err("handler's application names another program than the target, a NUL \
                        or a relative TryExec");
        }
    }
    let Some(file) = keyfile::parse(&text) else {
        return match named {
            Ok(_) => Err("a file that is no key file named a target"),
            Err(_) => Ok(()),
        };
    };
    if written_twice(&file, target_keys(&file)) && named.is_ok() {
        return Err("an entry whose group or a key its target needs is written twice was read");
    }
    if matches!(app, Ok(Some(_))) && written_twice(&file, &APPLICATION_KEYS) {
        return Err("an entry whose group or a key handler reads is written twice gave an \
                    application");
    }
    let Ok(Some(target)) = named else { return Ok(()) };
    if target.contains('\0') || target.len() > text.len() {
        return Err("a target holds a NUL or is longer than its entry");
    }
    target_is_stored(&file, &target)
}

/// The check that `target`, which the entry `file` names, is what the key its `Type` reads
/// stores, read from no value that starts with a space `GLib` keeps (the parser trimmed the
/// ASCII blanks it trims).
fn target_is_stored(file: &KeyFile, target: &str) -> Result<(), &'static str> {
    let spaced = |key: &&str| {
        entry_values(file, key).first().is_some_and(|raw| raw.starts_with(char::is_whitespace))
    };
    if target_keys(file).iter().any(spaced) {
        return Err(
            "an entry whose Type, URL or Exec starts with a space GLib keeps named a target",
        );
    }
    let value = |key| entry_values(file, key).first().map(|raw| keyfile::unescape(raw));
    match entry_values(file, "Type").as_slice() {
        ["Link"] => {
            let url = value("URL").unwrap_or_default();
            match url.split_once(':') {
                Some((scheme, rest)) if scheme.eq_ignore_ascii_case("file") => {
                    file_target_holds(rest, target)
                }
                _ if url == target => Ok(()),
                _ => Err("a link names other than its URL as stored"),
            }
        }
        ["Application"] if relative(target) => {
            Err("an application names a relative program with a slash")
        }
        ["Application"] => match keyfile::exec_args(&value("Exec").unwrap_or_default()) {
            Ok(args) if args.first().map(|arg| arg.text.as_str()) != Some(target) => {
                Err("an application names other than the first argument of its Exec")
            }
            _ => Ok(()),
        },
        _ => Err("an entry that is neither a link nor an application named a target"),
    }
}

/// The checks of `target`, named by a `file:` URL whose text after its scheme is `rest`.
fn file_target_holds(rest: &str, target: &str) -> Result<(), &'static str> {
    let escapes = rest.to_ascii_lowercase();
    if !target.starts_with('/')
        || rest.contains(['?', '#'])
        || escapes.contains("%2f")
        || escapes.contains("%00")
    {
        return Err("a file URL with a query, a fragment or an escaped slash or NUL named a \
                    path, or one that is not absolute");
    }
    let path = match rest.strip_prefix("//") {
        Some(named) => {
            let (host, path) = named.split_at(named.find('/').unwrap_or(named.len()));
            if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                return Err("a file URL of another host than localhost named a path");
            }
            path
        }
        None => rest,
    };
    if percent_decoded(path).as_deref() != Some(target) {
        return Err("a file URL names other than the path plain percent-decoding gives");
    }
    Ok(())
}

/// `text` with each `%` and the two hex digits after it decoded to their byte, read as UTF-8;
/// `None` where a `%` has no two hex digits after it, or the bytes are not UTF-8.
fn percent_decoded(text: &str) -> Option<String> {
    let mut pieces = text.split('%');
    let mut bytes = pieces.next().unwrap_or_default().as_bytes().to_vec();
    for piece in pieces {
        let digits =
            piece.get(..2).filter(|digits| digits.bytes().all(|b| b.is_ascii_hexdigit()))?;
        bytes.push(u8::from_str_radix(digits, 16).ok()?);
        bytes.extend_from_slice(piece.get(2..)?.as_bytes());
    }
    String::from_utf8(bytes).ok()
}

/// Whether `file` writes its `Desktop Entry` group twice, or in it any of `keys`.
fn written_twice(file: &KeyFile, keys: &[&str]) -> bool {
    file.groups.iter().filter(|(name, _)| name == ENTRY_GROUP).count() > 1
        || keys.iter().any(|key| entry_values(file, key).len() > 1)
}

/// The keys `shortcut_target` reads from `file`: the `Type`, and the `URL` of a `Link` or the
/// `Exec` of an `Application`.
fn target_keys(file: &KeyFile) -> &'static [&'static str] {
    match entry_values(file, "Type").as_slice() {
        ["Link"] => &["Type", "URL"],
        ["Application"] => &["Type", "Exec"],
        _ => &["Type"],
    }
}

/// Whether `program` is a relative path with a `/`, which a launcher runs from a folder the
/// answer cannot name.
fn relative(program: &str) -> bool {
    program.contains('/') && !program.starts_with('/')
}

/// The values, as written, of the unlocalized `key` lines of `file`'s first `Desktop Entry`
/// group.
fn entry_values<'f>(file: &'f KeyFile, key: &str) -> Vec<&'f str> {
    let lines = file.group(ENTRY_GROUP).unwrap_or_default();
    let unlocalized = lines.iter().filter(|line| line.key == key && line.locale.is_none());
    unlocalized.map(|line| line.raw.as_str()).collect()
}
