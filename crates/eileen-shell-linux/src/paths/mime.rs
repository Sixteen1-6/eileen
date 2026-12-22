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
//! - `GLib` 2.80 (its `xdgmime`) reads otherwise, measured on 2026-12-17. It keeps a simple
//!   glob (a `*` and plain text) in a suffix tree and gives every type of the longest suffix
//!   that matches, whatever its weight (`*.py` at 60 and at 50 alike; `*.tar.bz` at 50 over
//!   `*.bz` at 60), for `g_content_type_guess` to choose among by the file's bytes. It matches
//!   the name in lower case against the unflagged globs as written, then, when that found fewer
//!   than two, the name as written against them all (a glob both find counts twice), so an
//!   unflagged `*.Z` takes `x.Z` and not `x.z`. Only when the two found fewer than two does it
//!   try the other globs (`*.[1-9]`), as written. And it ignores a more important folder's
//!   `__NOGLOBS__` line for a less important folder's globs. The file's possible types are the
//!   ones the specification's reading leaves and every one `xdgmime` gives, so `handler`
//!   answers only what all of them open with.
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

/// One glob of a `globs2` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Glob {
    weight: u32,
    mime: String,
    pattern: String,
    pub(crate) case_sensitive: bool,
}

impl Glob {
    /// Whether the glob, read as the specification reads it (without ASCII case unless `cs`),
    /// matches every name that ends in `extension`.
    pub(crate) fn decides(&self, extension: &str) -> bool {
        if !self.pattern.starts_with('*') {
            return false;
        }
        if self.case_sensitive {
            matches(&self.pattern, extension)
        } else {
            matches(&self.pattern.to_ascii_lowercase(), &extension.to_ascii_lowercase())
        }
    }

    /// The pattern's length, by which the longest match wins.
    fn length(&self) -> usize {
        self.pattern.chars().count()
    }

    /// The text after the `*` of a glob `xdgmime` reads as simple, a `*` and then text with no
    /// `\`, `[`, `?` or `*`; `None` for any other glob. `*` alone is simple, with no text, and its
    /// suffix tree never finds it.
    pub(crate) fn suffix(&self) -> Option<&str> {
        let rest = self.pattern.strip_prefix('*')?;
        (!rest.contains(['\\', '[', '?', '*'])).then_some(rest)
    }
}

/// What one `globs2` line says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Line {
    Glob(Glob),
    /// `__NOGLOBS__`: the type's globs in less important folders are deleted.
    DeleteAll(String),
}

/// One `globs2` line (`weight:type:pattern[:flags[:...]]`); `None` for a comment, a blank line
/// or a malformed one. Flags are comma-separated, and `cs` the one known; further fields are
/// ignored, as the specification asks.
pub(crate) fn line(text: &str) -> Option<Line> {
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
pub(crate) fn is_mime_type(text: &str) -> bool {
    let name = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"!#$&^_.+-".contains(&b))
    };
    text.split_once('/').is_some_and(|(media, subtype)| name(media) && name(subtype))
}

/// The database as the folders' files give it.
#[derive(Debug, Default)]
pub(crate) struct Database {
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
    pub(crate) fn add(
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
    pub(crate) fn types_of(&self, extension: &str) -> Vec<Option<String>> {
        let specification = specification(&self.globs, extension);
        let all: Vec<&Glob> = self.globs.iter().chain(&self.deleted).collect();
        let glib = glib(&all, extension);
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
    pub(crate) fn canonical<'d>(&'d self, mime: &'d str) -> &'d str {
        self.aliases.get(mime).map_or(mime, String::as_str)
    }

    /// `mime` and every type it is a subclass of, most specific first, each once: its parents,
    /// then theirs, as `GLib` orders them. Only the `subclasses` files' parents count, as for
    /// `GLib`: not the specification's implicit `text/plain` and `application/octet-stream`.
    pub(crate) fn lineage(&self, mime: &str) -> Vec<String> {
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

/// The types the specification's reading of `globs` leaves for `extension`, sorted: of the
/// globs that decide it, those of the biggest weight and then the longest pattern; none when no
/// glob decides it.
fn specification<'g>(globs: &'g [Glob], extension: &str) -> Vec<&'g str> {
    let found: Vec<&Glob> = globs.iter().filter(|glob| glob.decides(extension)).collect();
    let Some(top) = found.iter().map(|glob| (glob.weight, glob.length())).max() else {
        return Vec::new();
    };
    let best = found.iter().filter(|glob| (glob.weight, glob.length()) == top);
    let types: BTreeSet<&str> = best.map(|glob| glob.mime.as_str()).collect();
    types.into_iter().collect()
}

/// The types `xdgmime` gives for a name that ends in `extension`, whatever their weights,
/// sorted (the module's Traps): the simple globs of the longest suffix of the name in lower
/// case, unflagged ones only; when that found fewer than two, those of the name as written;
/// and when both found fewer than two, the other globs that decide it as written.
fn glib<'g>(globs: &[&'g Glob], extension: &str) -> Vec<&'g str> {
    let lower = extension.to_ascii_lowercase();
    let unflagged = globs.iter().copied().filter(|glob| !glob.case_sensitive);
    let mut found = longest_suffix(unflagged, &lower);
    if found.len() < 2 {
        found.extend(longest_suffix(globs.iter().copied(), extension));
    }
    if found.len() < 2 {
        let full = globs.iter().copied().filter(|glob| glob.suffix().is_none());
        let starred = full.filter(|glob| glob.pattern.starts_with('*'));
        found.extend(starred.filter(|glob| matches(&glob.pattern, extension)));
    }
    let types: BTreeSet<&str> = found.into_iter().map(|glob| glob.mime.as_str()).collect();
    types.into_iter().collect()
}

/// The simple globs of `globs` whose text is the longest that `name` ends in.
fn longest_suffix<'g>(globs: impl Iterator<Item = &'g Glob>, name: &str) -> Vec<&'g Glob> {
    let ending: Vec<(&Glob, usize)> = globs
        .filter_map(|glob| {
            glob.suffix()
                .filter(|text| !text.is_empty() && name.ends_with(text))
                .map(|text| (glob, text.len()))
        })
        .collect();
    let Some(longest) = ending.iter().map(|(_, length)| *length).max() else { return Vec::new() };
    ending.into_iter().filter(|(_, length)| *length == longest).map(|(glob, _)| glob).collect()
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

    use super::{Database, Glob, glib, line, matches, specification};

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
        assert_eq!(specification(&db.globs, ".foo"), ["a/two"], "the biggest weight");
        assert_eq!(types(&db, ".foo"), ["a/one", "a/two"], "GLib's reading keeps both");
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
    fn glibs_reading_keeps_every_weight_of_the_longest_suffix_and_tries_other_globs_last() {
        let read = |globs2: &str, extension: &str| {
            let db = database(&[globs2]);
            let all: Vec<&Glob> = db.globs.iter().collect();
            let types: Vec<String> = glib(&all, extension).into_iter().map(str::to_owned).collect();
            types
        };
        let python = "60:text/x-python:*.py\n50:text/x-python3:*.py\n";
        assert_eq!(read(python, ".py"), ["text/x-python", "text/x-python3"], "every weight");
        assert_eq!(types(&database(&[python]), ".py"), ["text/x-python", "text/x-python3"]);
        let html = "80:text/html:*.html\n50:application/xhtml+xml:*.html\n50:a/l:*l\n";
        assert_eq!(read(html, ".html"), ["application/xhtml+xml", "text/html"], "Ubuntu's .html");
        let full = "50:a/x:*.foo\n90:a/z:*.[f]oo\n";
        assert_eq!(read(full, ".foo"), ["a/x"], "found by both cases: no full glob");
        assert_eq!(types(&database(&[full]), ".foo"), ["a/x", "a/z"], "the specification's a/z");
        let upper = "50:a/x:*.foo\n90:a/z:*.[F]OO\n";
        assert_eq!(read(upper, ".FOO"), ["a/x", "a/z"], "found by one case: the full globs too");
        assert_eq!(read(full, ".FOO"), ["a/x"], "a full glob as written");
        let flagged = "50:a/x:*.foo:cs\n90:a/z:*.[f]oo\n";
        assert_eq!(read(flagged, ".foo"), ["a/x", "a/z"], "a flagged one counts once");
        assert_eq!(read("50:text/troff:*.[1-9]\n50:a/any:*\n", ".3"), ["text/troff"], "no simple");
        assert_eq!(read("50:a/x:*.c:cs\n", ".C"), Vec::<String>::new(), "cs as written");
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
