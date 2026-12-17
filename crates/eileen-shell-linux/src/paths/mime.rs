//! An extension's MIME type, for `handler`, from shared-mime-info's database (the Shared
//! MIME-info Database specification, version 0.21): the `globs2`, `aliases` and `subclasses`
//! files of each data folder's `mime/`, read most important folder first (`XDG_DATA_HOME`, then
//! `XDG_DATA_DIRS` in order).
//!
//! A glob decides an extension only when it starts with `*`: it then matches every name that
//! ends in the extension, where a literal (`Makefile`) or any other glob (`README*`) names some
//! names and not others. The specification matches globs without ASCII case, unless their `cs`
//! flag says otherwise, and keeps the matches of the biggest weight, then those of the longest
//! pattern. More than one type left is settled by the file's first bytes, which an extension
//! does not have, so each is a type the file may have.
//!
//! # Traps
//!
//! - `GLib` 2.80 (its `xdgmime`) reads otherwise, measured on 2026-12-17: it matches a pattern
//!   as written against the name as written and, unless `cs`, in lower case, so an unflagged
//!   `*.Z` takes `x.Z` and not `x.z`; it takes the longest suffix before the weight (`*.tar.bz`
//!   at 50 over `*.bz` at 60); and it ignores a more important folder's `__NOGLOBS__` line for
//!   a less important folder's globs. Both readings' types are the file's possible types, so
//!   `handler` answers only what all of them open with.
//! - shared-mime-info 2.4 writes each case-sensitive glob twice, flagged and not
//!   (`50:text/x-csrc:*.c:cs`, then `50:text/x-csrc:*.c`). A pattern written again for the same
//!   type counts once, with its first line's weight and flag, as `xdgmime` keeps it, so `.c`
//!   is C and `.C` is C++, as on Ubuntu 24.04.
//! - A malformed line (no weight, no type, an empty pattern) is skipped, as `xdgmime` skips it;
//!   POSIX classes in brackets (`[[:alpha:]]`) are read as their characters, which no glob that
//!   shared-mime-info ships uses.

use std::collections::{BTreeMap, BTreeSet};

/// The pattern by which a `globs2` line deletes the globs of its type in less important folders.
const NO_GLOBS: &str = "__NOGLOBS__";

/// Whose rules a glob is read by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reading {
    /// The specification's: without ASCII case unless `cs`, the biggest weight first.
    Specification,
    /// `xdgmime`'s: the pattern as written, unless `cs` against the name in lower case too, the
    /// longest pattern first.
    Glib,
}

/// One glob of a `globs2` line.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Glob {
    weight: u32,
    mime: String,
    pattern: String,
    case_sensitive: bool,
}

impl Glob {
    /// Whether the glob, read by `reading`, matches every name that ends in `extension`.
    fn decides(&self, extension: &str, reading: Reading) -> bool {
        if !self.pattern.starts_with('*') {
            return false;
        }
        let lower = || extension.to_ascii_lowercase();
        match (reading, self.case_sensitive) {
            (_, true) => matches(&self.pattern, extension),
            (Reading::Specification, false) => {
                matches(&self.pattern.to_ascii_lowercase(), &lower())
            }
            (Reading::Glib, false) => {
                matches(&self.pattern, extension) || matches(&self.pattern, &lower())
            }
        }
    }

    /// The pattern's length, by which the longest match wins.
    fn length(&self) -> usize {
        self.pattern.chars().count()
    }
}

/// What one `globs2` line says.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Line {
    Glob(Glob),
    /// `__NOGLOBS__`: the type's globs in less important folders are deleted.
    DeleteAll(String),
}

/// One `globs2` line (`weight:type:pattern[:flags[:...]]`); `None` for a comment, a blank line
/// or a malformed one. Flags are comma-separated, and `cs` the one known; further fields are
/// ignored, as the specification asks.
fn line(text: &str) -> Option<Line> {
    if text.starts_with('#') {
        return None;
    }
    let mut fields = text.split(':');
    let weight = fields.next()?.parse().ok()?;
    let mime = fields.next().filter(|mime| is_mime_type(mime))?.to_owned();
    let pattern = fields.next().filter(|pattern| !pattern.is_empty())?.to_owned();
    let case_sensitive = fields.next().is_some_and(|flags| flags.split(',').any(|f| f == "cs"));
    Some(if pattern == NO_GLOBS {
        Line::DeleteAll(mime)
    } else {
        Line::Glob(Glob { weight, mime, pattern, case_sensitive })
    })
}

/// Whether `text` has a MIME type's form, `media/subtype`, in the characters RFC 6838 allows.
fn is_mime_type(text: &str) -> bool {
    let name = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
    };
    text.split_once('/').is_some_and(|(media, subtype)| name(media) && name(subtype))
}

/// The database as the folders' files give it.
#[derive(Debug, Default)]
pub(super) struct Database {
    globs: Vec<Glob>,
    /// Globs a more important folder's `__NOGLOBS__` deleted, which `GLib` still reads.
    deleted: Vec<Glob>,
    /// Each pattern and type read so far, which a later line of both does not change.
    known: BTreeSet<(String, String)>,
    /// The types whose globs the folders read so far delete in the folders after them.
    deleting: BTreeSet<String>,
    /// Each alias's canonical type, the most important folder's first.
    aliases: BTreeMap<String, String>,
    /// Each type's parents, in the folders' order.
    parents: BTreeMap<String, Vec<String>>,
}

impl Database {
    /// Adds one folder's `globs2`, `aliases` and `subclasses` files, any of them missing. The
    /// folders are added most important first.
    pub(super) fn add(
        &mut self,
        globs2: Option<&str>,
        aliases: Option<&str>,
        subclasses: Option<&str>,
    ) {
        let mut deletes = Vec::new();
        for line in globs2.unwrap_or_default().lines().filter_map(line) {
            let glob = match line {
                Line::DeleteAll(mime) => {
                    deletes.push(mime);
                    continue;
                }
                Line::Glob(glob) => glob,
            };
            if !self.known.insert((glob.pattern.clone(), glob.mime.clone())) {
                continue;
            }
            if self.deleting.contains(&glob.mime) {
                self.deleted.push(glob);
            } else {
                self.globs.push(glob);
            }
        }
        self.deleting.extend(deletes);
        for (alias, canonical) in pairs(aliases) {
            self.aliases.entry(alias.to_owned()).or_insert_with(|| canonical.to_owned());
        }
        for (mime, parent) in pairs(subclasses) {
            let parents = self.parents.entry(mime.to_owned()).or_default();
            if !parents.iter().any(|known| known == parent) {
                parents.push(parent.to_owned());
            }
        }
    }

    /// The types a file whose name ends in `extension` may have by its name, sorted: those the
    /// specification's reading leaves and those `GLib`'s leaves, `None` for a reading no glob
    /// matches (the module's Traps).
    pub(super) fn types_of(&self, extension: &str) -> Vec<Option<String>> {
        let specification = decide(&self.globs, extension, Reading::Specification);
        let glib = decide(self.globs.iter().chain(&self.deleted), extension, Reading::Glib);
        let mut types: BTreeSet<Option<&str>> = BTreeSet::new();
        for left in [specification, glib] {
            if left.is_empty() {
                types.insert(None);
            }
            types.extend(left.into_iter().map(Some));
        }
        types.into_iter().map(|mime| mime.map(str::to_owned)).collect()
    }

    /// The canonical type of `mime`, which may be an alias.
    pub(super) fn canonical<'d>(&'d self, mime: &'d str) -> &'d str {
        self.aliases.get(mime).map_or(mime, String::as_str)
    }

    /// `mime` and every type it is a subclass of, most specific first, each once: its parents,
    /// then theirs, as `GLib` orders them. Only the `subclasses` files' parents count, as for
    /// `GLib`: not the specification's implicit `text/plain` and `application/octet-stream`.
    pub(super) fn lineage(&self, mime: &str) -> Vec<String> {
        let first = self.canonical(mime);
        let (mut lineage, mut seen) = (vec![first.to_owned()], BTreeSet::from([first]));
        let mut at = 0;
        while let Some(mime) = lineage.get(at) {
            let parents = self.parents.get(mime).into_iter().flatten();
            let new: Vec<&str> =
                parents.map(|parent| self.canonical(parent)).filter(|p| seen.insert(p)).collect();
            lineage.extend(new.into_iter().map(str::to_owned));
            at += 1;
        }
        lineage
    }
}

/// The types the globs that decide `extension` under `reading` leave, sorted: of the matches,
/// those of the biggest weight and then the longest pattern for the specification, the other
/// way round for `GLib`; none when no glob decides it.
fn decide<'g>(
    globs: impl IntoIterator<Item = &'g Glob>,
    extension: &str,
    reading: Reading,
) -> Vec<&'g str> {
    let found: Vec<&Glob> =
        globs.into_iter().filter(|glob| glob.decides(extension, reading)).collect();
    match reading {
        Reading::Specification => best(&found, |glob| (glob.weight, glob.length())),
        Reading::Glib => best(&found, |glob| (glob.length(), glob.weight)),
    }
}

/// The types of the globs in `found` with the biggest `key`, sorted.
fn best<'g, K: Ord>(found: &[&'g Glob], key: impl Fn(&Glob) -> K) -> Vec<&'g str> {
    let Some(top) = found.iter().map(|glob| key(glob)).max() else { return Vec::new() };
    let types: BTreeSet<&str> =
        found.iter().filter(|glob| key(glob) == top).map(|glob| glob.mime.as_str()).collect();
    types.into_iter().collect()
}

/// The `first second` lines of an `aliases` or `subclasses` file, both MIME types; any other
/// line is skipped.
fn pairs(text: Option<&str>) -> impl Iterator<Item = (&str, &str)> {
    text.unwrap_or_default().lines().filter_map(|line| {
        let (first, second) = line.split_once(' ')?;
        (is_mime_type(first) && is_mime_type(second)).then_some((first, second))
    })
}

/// Whether `name` matches `pattern` as `fnmatch(3)` with no flags matches it: `*` any run of
/// characters, `?` one, `[...]` one of a set (`!` or `^` first negating it, `a-z` a range, a
/// `]` first a member), `\` quoting the next character, and a `[` with no closing `]` itself.
/// A failed match backtracks only to the last `*`, so it takes at most the product of the two
/// lengths.
fn matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut at, mut on) = (0, 0);
    let mut star = None;
    while let Some(&wanted) = name.get(on) {
        if pattern.get(at) == Some(&'*') {
            at += 1;
            star = Some((at, on));
            continue;
        }
        if let Some(next) = one(&pattern, at, wanted) {
            (at, on) = (next, on + 1);
            continue;
        }
        let Some((after, from)) = star else { return false };
        (at, on) = (after, from + 1);
        star = Some((after, from + 1));
    }
    pattern.get(at..).is_some_and(|rest| rest.iter().all(|c| *c == '*'))
}

/// Where the pattern goes on after its element at `at` matches `wanted`; `None` when it does not
/// or the pattern has ended.
fn one(pattern: &[char], at: usize, wanted: char) -> Option<usize> {
    match *pattern.get(at)? {
        '?' => Some(at + 1),
        '\\' => (pattern.get(at + 1) == Some(&wanted)).then_some(at + 2),
        '[' => match set(pattern, at + 1, wanted) {
            Some((matched, next)) => matched.then_some(next),
            None => (wanted == '[').then_some(at + 1),
        },
        literal => (literal == wanted).then_some(at + 1),
    }
}

/// Whether the set that starts after its `[` at `at` holds `wanted`, and where the pattern goes
/// on after its `]`; `None` when no `]` closes it.
fn set(pattern: &[char], mut at: usize, wanted: char) -> Option<(bool, usize)> {
    let negated = matches!(pattern.get(at), Some('!' | '^'));
    if negated {
        at += 1;
    }
    let mut held = false;
    let mut first = true;
    loop {
        let mut low = *pattern.get(at)?;
        if low == ']' && !first {
            return Some((held != negated, at + 1));
        }
        first = false;
        if low == '\\' {
            at += 1;
            low = *pattern.get(at)?;
        }
        at += 1;
        let high = match (pattern.get(at), pattern.get(at + 1)) {
            (Some('-'), Some(&high)) if high != ']' => {
                at += 2;
                high
            }
            _ => low,
        };
        held |= (low..=high).contains(&wanted);
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{Database, line, matches};

    fn database(folders: &[&str]) -> Database {
        let mut database = Database::default();
        for globs2 in folders {
            database.add(Some(globs2), None, None);
        }
        database
    }

    /// The types `extension` may have, `-` for no type.
    fn types(database: &Database, extension: &str) -> Vec<String> {
        let types = database.types_of(extension).into_iter();
        types.map(|mime| mime.unwrap_or_else(|| "-".to_owned())).collect()
    }

    #[test]
    fn globs_match_as_fnmatch_does() {
        assert!(matches("*.py", ".py"), "a star takes nothing");
        assert!(matches("*.py", "x.y.py"), "or anything");
        assert!(!matches("*.py", ".pyc"), "to the end");
        assert!(matches("*.[1-9]", ".7") && !matches("*.[1-9]", ".0"), "a range");
        assert!(matches("*.anim[1-9j]", ".animj"), "a range and a member");
        assert!(matches("*.[!a-c]", ".d") && !matches("*.[^a-c]", ".b"), "negated");
        assert!(matches("*.[]x]", ".]") && matches("*.[]x]", ".x"), "a bracket first is a member");
        assert!(matches("*.so.[0-9]*", ".so.1.2"), "a star after a set");
        assert!(matches("*.a?c", ".abc") && !matches("*.a?c", ".ac"), "one character");
        assert!(matches(r"*.\*", ".*") && !matches(r"*.\*", ".x"), "a quoted star");
        assert!(matches("*.[x", ".[x"), "an unclosed set is a bracket");
        assert!(matches("*\u{e9}", ".caf\u{e9}"), "characters, not bytes");
        assert!(matches("**.*z", ".gz") && !matches("*a*b", ".ba"), "stars backtrack");
    }

    #[test]
    fn globs2_lines_parse_and_malformed_ones_are_skipped() {
        assert!(line("# a comment").is_none(), "a comment");
        assert!(line("").is_none(), "blank");
        assert!(line("x:text/plain:*.txt").is_none(), "no weight");
        assert!(line("50:plain:*.txt").is_none(), "no type");
        assert!(line("50:text/plain:").is_none(), "no pattern");
        assert!(line("50:text/plain").is_none(), "no pattern field");
        let flagged = database(&["50:text/x-c++src:*.C:cs,newflag:newfeature:else\n"]);
        assert_eq!(types(&flagged, ".C"), ["text/x-c++src"], "further fields ignored");
        assert_eq!(types(&flagged, ".c"), ["-"], "and the flag kept");
    }

    #[test]
    fn the_biggest_weight_then_the_longest_pattern_wins_and_case_follows_the_flag() {
        let db = database(&[
            "80:text/html:*.html\n50:application/gzip:*.gz\n50:application/x-compressed-tar:\
             *.tar.gz\n50:text/x-c++src:*.C:cs\n50:text/x-csrc:*.c:cs\n50:image/gif:*.gif\n\
             60:a/two:*.foo\n50:a/one:*.foo\n50:text/x-makefile:Makefile\n\
             50:text/x-readme:README*\n50:text/troff:*.[1-9]\n",
        ]);
        assert_eq!(types(&db, ".foo"), ["a/two"], "the biggest weight");
        assert_eq!(types(&db, ".tar.gz"), ["application/x-compressed-tar"], "the longest");
        assert_eq!(types(&db, ".gz"), ["application/gzip"], "only the shorter");
        assert_eq!(types(&db, ".TAR.GZ"), types(&db, ".tar.gz"), "without case");
        assert_eq!(types(&db, ".GIF"), ["image/gif"], "IMAGE.GIF is a GIF");
        assert_eq!(types(&db, ".C"), ["text/x-c++src"], "main.C is C++");
        assert_eq!(types(&db, ".c"), ["text/x-csrc"], "main.c is C");
        assert_eq!(types(&db, ".3"), ["text/troff"], "a set");
        assert_eq!(types(&db, ".unknown"), ["-"], "nothing registered");
        assert_eq!(types(&db, "Makefile"), ["-"], "a literal names a whole name");
        assert_eq!(types(&db, "README.md"), ["-"], "a glob not from a star names some");
    }

    #[test]
    fn each_type_two_patterns_or_the_readers_leave_is_a_type_the_file_may_have() {
        let twice = database(&["50:video/mp2t:*.ts\n50:text/vnd.trolltech.linguist:*.ts\n"]);
        let both = ["text/vnd.trolltech.linguist", "video/mp2t"];
        assert_eq!(types(&twice, ".ts"), both, "two types, one pattern");
        let folders = database(&["50:a/mine:*.gz\n", "50:application/gzip:*.gz\n"]);
        assert_eq!(types(&folders, ".gz"), ["a/mine", "application/gzip"], "a user's beside");
        let weights = database(&["60:a/short:*.bz\n50:a/long:*.tar.bz\n"]);
        assert_eq!(types(&weights, ".tar.bz"), ["a/long", "a/short"], "GLib's longest first");
        let same = database(&["50:a/x:*.foo\n", "50:a/x:*.foo\n60:a/x:*oo\n"]);
        assert_eq!(types(&same, ".foo"), ["a/x"], "one type, however found");
    }

    #[test]
    fn a_pattern_written_again_for_its_type_keeps_its_first_line_as_ubuntus_c_globs_need() {
        let shipped =
            database(&["50:text/x-c++src:*.C:cs\n50:text/x-c++src:*.C\n50:text/x-csrc:*.c:cs\n\
             50:text/x-csrc:*.c\n"]);
        assert_eq!(types(&shipped, ".c"), ["text/x-csrc"], "C, as GLib reads it");
        assert_eq!(types(&shipped, ".C"), ["text/x-c++src"], "C++");
        let both = database(&["50:a/flagged:*.C:cs\n", "50:a/plain:*.c\n"]);
        assert_eq!(types(&both, ".C"), ["a/flagged", "a/plain"], "another type's plain glob");
        let upper = database(&["50:a/upper:*.Z\n"]);
        assert_eq!(types(&upper, ".Z"), ["a/upper"], "as written");
        assert_eq!(types(&upper, ".z"), ["-", "a/upper"], "GLib's lower case misses it");
        let weights = database(&["50:a/x:*.foo\n80:a/x:*.foo\n60:a/y:*oo\n"]);
        assert_eq!(types(&weights, ".foo"), ["a/x", "a/y"], "the first weight kept");
    }

    #[test]
    fn a_more_important_folders_noglobs_deletes_the_types_globs_after_it() {
        let user = "0:image/gif:__NOGLOBS__\n50:image/gif:*.giff\n";
        let deleted = database(&[user, "50:image/gif:*.gif\n50:image/png:*.png\n"]);
        assert_eq!(types(&deleted, ".giff"), ["image/gif"], "its own folder's");
        assert_eq!(types(&deleted, ".gif"), ["-", "image/gif"], "GLib still reads the system's");
        assert_eq!(types(&deleted, ".png"), ["image/png"], "other types stay");
        let again =
            database(&["0:image/gif:__NOGLOBS__\n50:image/gif:*.gif\n", "50:image/gif:*.gif\n"]);
        assert_eq!(types(&again, ".gif"), ["image/gif"], "GLib's answer too");
        let after = database(&["50:image/gif:*.gif\n", "0:image/gif:__NOGLOBS__\n"]);
        assert_eq!(types(&after, ".gif"), ["image/gif"], "never a more important folder's");
    }

    #[test]
    fn aliases_are_canonical_and_parents_come_most_specific_first() {
        let mut db = Database::default();
        db.add(None, Some("application/x-pdf application/pdf\nnot a line\n"), None);
        db.add(None, Some("application/x-pdf other/pdf\n"), None);
        let subclasses = "text/x-python3 text/x-python\ntext/x-python application/x-executable\n\
                          text/x-python text/plain\ntext/plain application/x-alias\n";
        db.add(None, Some("application/x-alias application/octet-stream\n"), Some(subclasses));
        assert_eq!(db.canonical("application/x-pdf"), "application/pdf", "the first folder's");
        assert_eq!(db.canonical("text/plain"), "text/plain", "a canonical type");
        let lineage = db.lineage("text/x-python3");
        let expected = [
            "text/x-python3",
            "text/x-python",
            "application/x-executable",
            "text/plain",
            "application/octet-stream",
        ];
        assert_eq!(lineage, expected, "parents breadth first, aliases made canonical");
        let looped = {
            let mut db = Database::default();
            db.add(None, None, Some("a/x a/y\na/y a/x\n"));
            db.lineage("a/x")
        };
        assert_eq!(looped, ["a/x", "a/y"], "a loop ends");
    }

    proptest! {
        #[test]
        fn reading_any_files_and_any_extension_never_panics(
            globs2 in any::<String>(),
            listed in any::<String>(),
            extension in any::<String>(),
        ) {
            let mut db = Database::default();
            db.add(Some(&globs2), Some(&listed), Some(&listed));
            let _ignored = db.types_of(&extension);
            let _ignored = db.lineage(&extension);
        }

        #[test]
        fn any_pattern_against_any_name_never_panics(
            pattern in "[a-c*?\\[\\]!^\\\\-]{0,12}",
            name in "[a-c\\[\\]*?-]{0,12}",
        ) {
            let _ignored = matches(&pattern, &name);
        }

        #[test]
        fn a_star_and_a_literal_ending_match_exactly_the_names_with_that_ending(
            ending in "[a-z.]{1,6}",
            name in "[a-z.]{0,10}",
        ) {
            prop_assert_eq!(matches(&format!("*{ending}"), &name), name.ends_with(&ending));
        }
    }
}
