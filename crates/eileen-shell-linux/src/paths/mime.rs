//! An extension's MIME type, for `handler`, from shared-mime-info's database (the Shared
//! MIME-info Database specification, version 0.21): the `globs2`, `aliases` and `subclasses`
//! files of each data folder's `mime/`, read most important folder first (`XDG_DATA_HOME`, then
//! `XDG_DATA_DIRS` in order).
//!
//! A glob decides an extension only when it starts with `*`: it then matches every name that
//! ends in the extension, where a literal (`Makefile`) or any other glob (`README*`) names some
//! names and not others. Globs match without ASCII case, unless their `cs` flag says otherwise.
//! The specification keeps the matches of the biggest weight, then those of the longest
//! pattern, and one type left is the answer.
//!
//! # Traps
//!
//! - `GLib` 2.80 (its `xdgmime`) reads otherwise in two ways, measured on 2026-12-17: it takes
//!   the longest suffix before the weight (`*.tar.bz` at 50 over `*.bz` at 60), and it ignores
//!   a more important folder's `__NOGLOBS__` line for a less important folder's globs. Where
//!   either would change the answer it is refused, as is an extension that two types claim,
//!   which only the file's first bytes, never read here, could settle.
//! - A malformed line (no weight, no type, an empty pattern) is skipped, as `xdgmime` skips it;
//!   POSIX classes in brackets (`[[:alpha:]]`) are read as their characters, which no glob that
//!   shared-mime-info ships uses.

use std::collections::{BTreeMap, BTreeSet};

use eileen_platform::PlatformError;

/// The pattern by which a `globs2` line deletes the globs of its type in less important folders.
const NO_GLOBS: &str = "__NOGLOBS__";

const UNDECIDED: &str = "an extension that more than one MIME type claims";
const DELETED: &str = "an extension whose type GLib reads from deleted globs";

/// A refusal of the extension, for `reason`.
const fn refused(reason: &'static str) -> PlatformError {
    PlatformError::Refused { what: "file type", reason }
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
    /// Whether the glob matches every name that ends in `extension`.
    fn decides(&self, extension: &str) -> bool {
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
            match line {
                Line::DeleteAll(mime) => deletes.push(mime),
                Line::Glob(glob) if self.deleting.contains(&glob.mime) => self.deleted.push(glob),
                Line::Glob(glob) => self.globs.push(glob),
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

    /// The type a file whose name ends in `extension` has by its name; `None` when no glob
    /// decides it. Refused when more than one type is left, or when `GLib` reads it otherwise
    /// (the module's Traps).
    pub(super) fn type_of(&self, extension: &str) -> Result<Option<String>, PlatformError> {
        let answer = decide(&self.globs, extension);
        if self.deleted.iter().any(|glob| glob.decides(extension))
            && decide(self.globs.iter().chain(&self.deleted), extension) != answer
        {
            return Err(refused(DELETED));
        }
        answer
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

/// The one type the globs that decide `extension` leave by the specification's rule (the
/// biggest weight, then the longest pattern), which taking the longest first must leave too;
/// `None` when no glob decides it, and refused when more than one type is left either way.
fn decide<'g>(
    globs: impl IntoIterator<Item = &'g Glob>,
    extension: &str,
) -> Result<Option<String>, PlatformError> {
    let found: Vec<&Glob> = globs.into_iter().filter(|glob| glob.decides(extension)).collect();
    if found.is_empty() {
        return Ok(None);
    }
    let by_weight = best(&found, |glob| (glob.weight, glob.length()));
    let by_length = best(&found, |glob| (glob.length(), glob.weight));
    match by_weight.as_slice() {
        [mime] if by_weight == by_length => Ok(Some((*mime).to_owned())),
        _ => Err(refused(UNDECIDED)),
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
    use eileen_platform::PlatformError;
    use proptest::prelude::*;

    use super::{DELETED, Database, UNDECIDED, line, matches};

    fn database(folders: &[&str]) -> Database {
        let mut database = Database::default();
        for globs2 in folders {
            database.add(Some(globs2), None, None);
        }
        database
    }

    fn type_of(database: &Database, extension: &str) -> Option<String> {
        database.type_of(extension).unwrap()
    }

    fn refused(reason: &'static str) -> Result<Option<String>, PlatformError> {
        Err(PlatformError::Refused { what: "file type", reason })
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
        assert_eq!(type_of(&flagged, ".C").as_deref(), Some("text/x-c++src"), "fields ignored");
        assert_eq!(type_of(&flagged, ".c"), None, "and the flag kept");
    }

    #[test]
    fn the_biggest_weight_then_the_longest_pattern_wins_and_case_follows_the_flag() {
        let db = database(&[
            "80:text/html:*.html\n50:application/gzip:*.gz\n50:application/x-compressed-tar:\
             *.tar.gz\n50:text/x-c++src:*.C:cs\n50:text/x-csrc:*.c:cs\n50:image/gif:*.gif\n\
             60:a/two:*.foo\n50:a/one:*.foo\n50:text/x-makefile:Makefile\n\
             50:text/x-readme:README*\n50:text/troff:*.[1-9]\n",
        ]);
        assert_eq!(type_of(&db, ".foo").as_deref(), Some("a/two"), "the biggest weight");
        let tar = type_of(&db, ".tar.gz");
        assert_eq!(tar.as_deref(), Some("application/x-compressed-tar"), "the longest");
        assert_eq!(type_of(&db, ".gz").as_deref(), Some("application/gzip"), "only the shorter");
        assert_eq!(type_of(&db, ".TAR.GZ"), tar, "without case");
        assert_eq!(type_of(&db, ".GIF").as_deref(), Some("image/gif"), "IMAGE.GIF is a GIF");
        assert_eq!(type_of(&db, ".C").as_deref(), Some("text/x-c++src"), "main.C is C++");
        assert_eq!(type_of(&db, ".c").as_deref(), Some("text/x-csrc"), "main.c is C");
        assert_eq!(type_of(&db, ".3").as_deref(), Some("text/troff"), "a set");
        assert_eq!(type_of(&db, ".unknown"), None, "nothing registered");
        assert_eq!(type_of(&db, "Makefile"), None, "a literal names a whole name");
        assert_eq!(type_of(&db, "README.md"), None, "a glob not from a star names some");
    }

    #[test]
    fn an_extension_two_types_claim_or_glib_reads_otherwise_is_refused() {
        let twice = database(&["50:video/mp2t:*.ts\n50:text/vnd.trolltech.linguist:*.ts\n"]);
        assert_eq!(twice.type_of(".ts"), refused(UNDECIDED), "two types, one pattern");
        let folders = database(&["50:a/mine:*.gz\n", "50:application/gzip:*.gz\n"]);
        assert_eq!(folders.type_of(".gz"), refused(UNDECIDED), "a user's type beside the system's");
        let weights = database(&["60:a/short:*.bz\n50:a/long:*.tar.bz\n"]);
        assert_eq!(weights.type_of(".tar.bz"), refused(UNDECIDED), "GLib takes the longest first");
        let same = database(&["50:a/x:*.foo\n", "50:a/x:*.foo\n60:a/x:*oo\n"]);
        assert_eq!(type_of(&same, ".foo").as_deref(), Some("a/x"), "one type, however found");
    }

    #[test]
    fn a_more_important_folders_noglobs_deletes_the_types_globs_after_it() {
        let user = "0:image/gif:__NOGLOBS__\n50:image/gif:*.giff\n";
        let deleted = database(&[user, "50:image/gif:*.gif\n50:image/png:*.png\n"]);
        assert_eq!(type_of(&deleted, ".giff").as_deref(), Some("image/gif"), "its own folder's");
        assert_eq!(deleted.type_of(".gif"), refused(DELETED), "GLib still reads the system's");
        assert_eq!(type_of(&deleted, ".png").as_deref(), Some("image/png"), "other types stay");
        let again =
            database(&["0:image/gif:__NOGLOBS__\n50:image/gif:*.gif\n", "50:image/gif:*.gif\n"]);
        assert_eq!(type_of(&again, ".gif").as_deref(), Some("image/gif"), "GLib's answer too");
        let after = database(&["50:image/gif:*.gif\n", "0:image/gif:__NOGLOBS__\n"]);
        assert_eq!(type_of(&after, ".gif").as_deref(), Some("image/gif"), "never a more important");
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
            let _ignored = db.type_of(&extension);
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
