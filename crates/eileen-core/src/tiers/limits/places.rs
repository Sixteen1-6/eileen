//! Paths by their parts, in small letters, as Windows and macOS compare them. A `\` separates like
//! a `/`. A part may be a pattern, which stands for every name it fits.

/// Three names that no path here holds: a plain one, one with an ending, and a hidden one. A
/// pattern that fits one of them stands for all names of its kind.
const ANY_NAMES: &[&str] = &["\u{1}\u{1}\u{1}", "\u{1}\u{1}.\u{1}", ".\u{1}\u{1}\u{1}"];

/// The parts of the full path `path`.
pub(super) fn parts(path: &str) -> Vec<String> {
    let mut at = Vec::new();
    for part in split(&path.to_lowercase()) {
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
