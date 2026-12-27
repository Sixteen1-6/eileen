//! Paths by their parts, in small letters, as Windows and macOS compare them. A `\` separates like
//! a `/`. A part may be a pattern, which stands for every name it fits.

use std::collections::BTreeSet;

/// Three names that no path here holds: a plain one, one with an ending, and a hidden one. A
/// pattern that fits one of them stands for all names of its kind.
const ANY_NAMES: &[&str] = &["\u{1}\u{1}\u{1}", "\u{1}\u{1}.\u{1}", ".\u{1}\u{1}\u{1}"];

/// A name that fits no pattern but one for all names.
pub(super) const SOMETHING: &str = "\u{2}";

/// The names of folders in which a system shows its disks and its other drives.
const PLACES: &[&str] = &["cygdrive", "dev", "media", "mnt", "run", "volumes"];

/// How the names of disks start in `/dev/`, and what they are called on Windows.
const DISKS: &[&str] = &[
    "disk", "dm-", "hd", "mapper", "md", "mmcblk", "nbd", "nvme", "rdisk", "sd", "vd", "xvd", "zd",
];
const PHYSICAL: &str = "physicaldrive";

/// `path` without what Windows starts it with when it has looked it up, or is to take it as it
/// stands, as in `\\?\C:\x`. Only where a drive is behind that.
pub(super) fn usual(path: &str) -> &str {
    const STARTS: &[&str] = &[r"\\?\", r"\\.\", r"\??\", "//?/", "//./"];
    let behind = STARTS.iter().find_map(|start| path.strip_prefix(start));
    behind.filter(|rest| split(rest).next().is_some_and(is_drive)).unwrap_or(path)
}

/// The parts of the full path `path`.
pub(super) fn parts(path: &str) -> Vec<String> {
    let mut at = Vec::new();
    for part in split(&usual(path).to_lowercase()) {
        step(&mut at, part);
    }
    at
}

pub(super) fn split(path: &str) -> impl Iterator<Item = &str> {
    path.split(['/', '\\'])
}

/// Goes on from `path` to `part`.
pub(super) fn step(path: &mut Vec<String>, part: &str) {
    match (part, path.as_slice()) {
        ("" | ".", _) => {}
        ("..", [root]) if is_drive(root) => {}
        ("..", _) => drop(path.pop()),
        _ => path.push(part.to_owned()),
    }
}

/// Whether `part` is a drive of Windows, as `c:`.
pub(super) fn is_drive(part: &str) -> bool {
    let mut chars = part.chars();
    chars.next().is_some_and(|char| char.is_ascii_alphabetic()) && chars.as_str() == ":"
}

/// How many parts of `path` name a drive: `c:`, or a folder where a system shows its other drives.
pub(super) fn drive(path: &[String]) -> usize {
    let part = |at| path.get(at).map(String::as_str);
    let deep = match (part(0), part(1)) {
        (Some("volumes" | "mnt" | "cygdrive"), _) => 2,
        (Some("media"), _) => 3,
        (Some("run"), Some("media")) => 4,
        (Some(root), _) if is_drive(root) => 1,
        _ => 0,
    };
    deep.min(path.len())
}

/// Whether `part` stands for everything in its folder, or for all that has an ending or is hidden.
pub(super) fn is_all(part: &str) -> bool {
    ANY_NAMES.iter().any(|name| fits(part, name))
}

/// Whether the pattern `part` may stand for `name`. A `[...]` counts as any character.
pub(super) fn fits(part: &str, name: &str) -> bool {
    // What may be left of the name behind what is read of the pattern.
    let mut left = vec![name];
    let mut pattern = part.chars();
    while let Some(char) = pattern.next() {
        if char == '*' {
            let longest = left.iter().max_by_key(|rest| rest.len()).copied().unwrap_or_default();
            let behind = longest.char_indices().filter_map(|(at, _)| longest.get(at..));
            left = behind.chain([""]).collect();
            continue;
        }
        if char == '[' {
            pattern.by_ref().find(|char| *char == ']');
        }
        left.retain_mut(|rest| {
            let mut chars = rest.chars();
            let next = chars.next();
            *rest = chars.as_str();
            next.is_some_and(|next| matches!(char, '?' | '[') || char == next)
        });
        if left.is_empty() {
            return false;
        }
    }
    left.contains(&"")
}

/// Whether `text`, in small letters, names a disk, by itself or behind a `=`.
pub(super) fn is_disk(text: &str) -> bool {
    let text = text.rsplit('=').next().unwrap_or_default();
    text.contains(PHYSICAL) || text.strip_prefix("/dev/").is_some_and(starts_a_disk)
}

fn starts_a_disk(name: &str) -> bool {
    DISKS.iter().any(|disk| name.starts_with(disk))
}

/// `text` with [`SOMETHING`] for each name in it that says nothing here: it is no piece of one of
/// `names`, nor does it name a disk or a folder with drives. So the names of a hundred files are
/// one value.
pub(super) fn plain(text: &str, names: &BTreeSet<String>) -> String {
    let is_name = |char: char| char.is_alphanumeric() || "_-.+@\u{2}".contains(char);
    let says = |name: &str| {
        // Dots lead somewhere.
        name.chars().all(|char| char == '.')
            || names
                .iter()
                .map(String::as_str)
                .chain(PLACES.iter().copied())
                .any(|own| own.contains(name))
            || starts_a_disk(name)
            || name.starts_with(PHYSICAL)
    };
    let mut plain = String::new();
    for run in text.split_inclusive(|char| !is_name(char)) {
        let name = run.trim_end_matches(|char| !is_name(char));
        plain.push_str(if says(&name.to_lowercase()) { name } else { SOMETHING });
        plain.push_str(run.get(name.len()..).unwrap_or_default());
    }
    plain
}
