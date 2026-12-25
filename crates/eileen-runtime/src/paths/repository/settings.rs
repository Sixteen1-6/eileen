//! A repository's settings (its `config` and `config.worktree`), read by name alone.
//!
//! What the settings say is not worked out. Git allows no escape in the name of a setting, and one
//! stands only at the start of a line or after the `]` of a section (`git_parse_source` in git's
//! `config.c`, git/git at dec13ab65fd1). So every such place is looked at, whatever stands around
//! it: a comment after a `]`, or a line on which a long value goes on, can be taken for a setting,
//! and no setting is missed. The section that a setting stands in is not known either, only its own
//! name, and its value only as it is written and as far as the line goes ([`is_as_written`]).

use std::iter;

use super::super::place::Unclear;
use super::Look;

/// The longest file of settings read, in bytes.
pub(super) const MAX_CONFIG: usize = 256 * 1024;

/// What stands in one file of settings.
pub(super) struct Settings(Vec<u8>);

impl Look<'_> {
    /// The settings in the file `name` of the git directory `dir`; none when there is no such file.
    /// One that is a link, too long or not to be read is unclear.
    pub(super) fn settings(self, dir: &str, name: &str) -> Result<Settings, Unclear> {
        let Some(file) = self.entry(dir, name)? else { return Ok(Settings(Vec::new())) };
        if file.linked {
            return Err(Unclear);
        }
        self.files.read(&file.path, MAX_CONFIG).map(Settings).map_err(|_| Unclear)
    }
}

impl Settings {
    /// The settings that have one of `names`, in which git ignores case: the name of each, and its
    /// value as it is written on that line.
    pub(super) fn named<'a>(
        &'a self,
        names: &'a [&str],
    ) -> impl Iterator<Item = (&'a [u8], &'a [u8])> {
        let one = |name: &[u8]| names.iter().any(|one| name.eq_ignore_ascii_case(one.as_bytes()));
        places(&self.0).filter(move |(name, _)| one(name)).map(|(name, rest)| {
            (name, trimmed(rest.trim_ascii_start().strip_prefix(b"=").unwrap_or_default()))
        })
    }
}

/// Every place in the settings `text` where one can stand, cut in two after the letters and digits
/// there: the name, and the rest of the line.
pub(super) fn places(text: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let lines = text.split(|byte| *byte == b'\n');
    let places = lines.flat_map(|line| {
        iter::successors(Some(line), |place| {
            let section = place.iter().position(|byte| *byte == b']')?;
            place.get(section + 1..)
        })
    });
    places.map(|place| {
        let place = place.trim_ascii_start();
        let name = place.iter().take_while(|byte| byte.is_ascii_alphanumeric()).count();
        place.split_at(name)
    })
}

/// `value` without the blanks at its ends that git takes off. A form feed is none of them.
fn trimmed(value: &[u8]) -> &[u8] {
    let is_kept = |byte: &u8| !matches!(byte, b' ' | b'\t' | b'\r');
    let first = value.iter().position(is_kept);
    let last = value.iter().rposition(is_kept);
    first.zip(last).and_then(|(first, last)| value.get(first..=last)).unwrap_or_default()
}

/// Whether git takes `value` as it is written (`parse_value` in its `config.c`). It joins a line
/// that ends in a `\` with the next one, leaves out quotes and what follows a `#` or a `;`, and
/// older ones make a blank of a tab.
pub(super) fn is_as_written(value: &str) -> bool {
    !value.contains(|c: char| c.is_ascii_control() || "\\\"#;".contains(c))
}

/// Whether `text` is made of nothing but letters, digits and the characters of `others`.
pub(super) fn holds_only(text: &[u8], others: &[u8]) -> bool {
    text.iter().all(|byte| byte.is_ascii_alphanumeric() || others.contains(byte))
}
