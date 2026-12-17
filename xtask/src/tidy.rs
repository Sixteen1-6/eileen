//! `cargo xtask tidy denylist-add`: adds names to check 6's hashed denylist (BUILD.md sections
//! 4b.3 and 6.2, phase B).
//!
//! The owner says each earlier working name and each film or trademark name the repository must
//! never use, and the command reads them from standard input, one per line, so no name reaches a
//! file, a command line or shell history. Each name of one to three words is normalised as check
//! 6 normalises the text it scans and stored in `xtask/tidy/denylist.toml` as its salted SHA-256
//! (`lint_repo::entry_hash`). The report gives counts and line numbers, never a name.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use crate::lint_repo::{MAX_PHRASE, entry_hash, word_count};

/// The denylist, from the repository root.
const DENYLIST: &str = "xtask/tidy/denylist.toml";

/// The most standard input this command reads: a few dozen names fit many times over.
const MAX_INPUT: u64 = 64 * 1024;

/// What one run did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Update {
    /// The denylist file's new text.
    pub(crate) text: String,
    /// Names whose hash was new.
    pub(crate) added: usize,
    /// Names whose hash the list already held.
    pub(crate) known: usize,
    /// Lines that repeated an earlier name of the same input, as check 6 normalises it.
    pub(crate) repeated: usize,
    /// Entries in the list afterwards.
    pub(crate) total: usize,
}

/// Why nothing was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The denylist file cannot be read as the list.
    List(String),
    /// Standard input held no name.
    NoNames,
    /// A line that check 6 could never match: no words, or more than [`MAX_PHRASE`].
    Words {
        /// The line, counted from 1.
        line: usize,
        /// How many words it had.
        words: usize,
    },
    /// A line that is not UTF-8, or holds `?`, U+FFFD or a control character: a name never
    /// does, and a shell that re-encoded the input leaves them, which would store the hash of a
    /// fragment.
    Encoding {
        /// The line, counted from 1.
        line: usize,
    },
    /// Standard input was longer than [`MAX_INPUT`].
    TooLong,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::List(problem) => write!(f, "{DENYLIST}: {problem}"),
            Self::NoNames => f.write_str("standard input held no name; give one name per line"),
            Self::Words { line, words } => {
                write!(
                    f,
                    "line {line} has {words} words; check 6 matches names of 1 to {MAX_PHRASE} \
                     words"
                )?;
                if *words > MAX_PHRASE {
                    f.write_str(", so give each name on its own line")?;
                }
                Ok(())
            }
            Self::Encoding { line } => write!(
                f,
                "line {line} is not plain UTF-8 text (it holds `?`, U+FFFD, a control character \
                 or bytes that are not UTF-8); pipe the names as UTF-8, for example with \
                 `$OutputEncoding = [Text.UTF8Encoding]::new()` in Windows PowerShell"
            ),
            Self::TooLong => {
                write!(
                    f,
                    "standard input is over {} KiB; give fewer names at a time",
                    MAX_INPUT / 1024
                )
            }
        }
    }
}

/// Adds the names in `input`, one per line, to the denylist whose text is `list`.
pub(crate) fn add_names(list: &str, input: &str) -> Result<Update, Refusal> {
    let list = list.strip_prefix('\u{feff}').unwrap_or(list);
    let (salt, mut entries) = read_list(list)?;
    let mut names = BTreeSet::new();
    let mut repeated = 0;
    for (index, line) in input.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        if line.chars().any(|c| c == '?' || c == '\u{fffd}' || (c.is_control() && c != '\t')) {
            return Err(Refusal::Encoding { line: index + 1 });
        }
        let words = word_count(line);
        if words == 0 || words > MAX_PHRASE {
            return Err(Refusal::Words { line: index + 1, words });
        }
        if !names.insert(entry_hash(&salt, line)) {
            repeated += 1;
        }
    }
    if names.is_empty() {
        return Err(Refusal::NoNames);
    }
    let known = names.intersection(&entries).count();
    let added = names.len() - known;
    entries.append(&mut names);
    let text = if added == 0 { list.to_owned() } else { render(list, &salt, &entries) };
    Ok(Update { text, added, known, repeated, total: entries.len() })
}

/// The salt and the entries of the denylist's text, which holds nothing else.
fn read_list(list: &str) -> Result<(String, BTreeSet<String>), Refusal> {
    let refuse = |problem: &str| Refusal::List(problem.to_owned());
    let table: toml::Table =
        list.parse().map_err(|error| Refusal::List(format!("not TOML: {error}")))?;
    if table.keys().any(|key| !matches!(key.as_str(), "salt" | "entries")) {
        return Err(refuse("it may hold only `salt` and `entries`"));
    }
    let salt = table
        .get("salt")
        .and_then(toml::Value::as_str)
        .filter(|salt| !salt.is_empty())
        .ok_or_else(|| refuse("it has no salt"))?;
    let entries = table
        .get("entries")
        .and_then(toml::Value::as_array)
        .ok_or_else(|| refuse("it has no `entries` list"))?
        .iter()
        .map(|entry| {
            entry
                .as_str()
                .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(str::to_ascii_lowercase)
                .ok_or_else(|| refuse("every entry is a SHA-256 written as 64 hex digits"))
        })
        .collect::<Result<BTreeSet<_>, _>>()?;
    if body(list).lines().any(has_comment) {
        return Err(refuse(
            "a comment below the leading comment would be lost when the list is rewritten; \
             move it to the top",
        ));
    }
    Ok((salt.to_owned(), entries))
}

/// The leading comment and blank lines of the list's text, which a rewrite keeps.
fn header(list: &str) -> &str {
    let mut end = 0;
    for line in list.split_inclusive('\n') {
        if !(line.trim().is_empty() || line.trim_start().starts_with('#')) {
            break;
        }
        end += line.len();
    }
    list.get(..end).unwrap_or_default()
}

/// The list's text after its header.
fn body(list: &str) -> &str {
    list.get(header(list).len()..).unwrap_or_default()
}

/// Whether a TOML line holds a comment: a `#` outside a basic or literal string.
fn has_comment(line: &str) -> bool {
    let mut quote = None;
    let mut escaped = false;
    for c in line.chars() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(open) if c == open => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' => return true,
            _ => {}
        }
    }
    false
}

/// The list's text: its leading comment kept as it is, then the salt and the sorted entries,
/// one per line. [`read_list`] refuses a list with any other comment, which this would drop.
fn render(list: &str, salt: &str, entries: &BTreeSet<String>) -> String {
    let mut text = header(list).to_owned();
    text.push_str("salt = ");
    text.push_str(&toml::Value::String(salt.to_owned()).to_string());
    text.push('\n');
    if entries.is_empty() {
        text.push_str("entries = []\n");
    } else {
        text.push_str("entries = [\n");
        for entry in entries {
            text.push_str("  \"");
            text.push_str(entry);
            text.push_str("\",\n");
        }
        text.push_str("]\n");
    }
    text
}

/// Runs `cargo xtask tidy denylist-add` in the repository at `root`, reading names from `input`.
pub(crate) fn denylist_add(
    root: &Path,
    input: &mut dyn Read,
    prompt: bool,
    out: &mut dyn Write,
) -> io::Result<ExitCode> {
    if prompt {
        writeln!(
            out,
            "tidy: type one name per line, then end the input (Ctrl-D, or Ctrl-Z and Enter on \
             Windows); the names are not echoed to any file"
        )?;
    }
    let mut bytes = Vec::new();
    if let Err(error) = input.take(MAX_INPUT + 1).read_to_end(&mut bytes) {
        writeln!(out, "tidy denylist-add: nothing written: cannot read standard input: {error}")?;
        return Ok(ExitCode::from(crate::EXIT_ERROR));
    }
    let path = root.join(DENYLIST);
    let update = match plan(&path, &bytes) {
        Ok(update) => update,
        Err(refusal) => {
            writeln!(out, "tidy denylist-add: nothing written: {refusal}")?;
            return Ok(ExitCode::from(crate::EXIT_ERROR));
        }
    };
    if update.added > 0
        && let Err(error) = replace(&path, &update.text)
    {
        writeln!(
            out,
            "tidy denylist-add: nothing written: cannot replace {DENYLIST}: {error}; the list is \
             unchanged, so close whatever holds it open and run the command again"
        )?;
        return Ok(ExitCode::from(crate::EXIT_ERROR));
    }
    writeln!(
        out,
        "tidy denylist-add: {} added, {} already listed, {} repeated in the input; {DENYLIST} \
         holds {}",
        crate::count(update.added, "name", "names"),
        update.known,
        update.repeated,
        crate::count(update.total, "entry", "entries")
    )?;
    Ok(ExitCode::SUCCESS)
}

/// Replaces the file at `path` with `text` through a staging file beside it, removed again if
/// the rename fails, so the list is either the old one or the new one.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    let staging = path.with_extension("toml.new");
    let written = fs::write(&staging, text).and_then(|()| fs::rename(&staging, path));
    if written.is_err() {
        // The staging file holds only hashes; removing it keeps the tree clean.
        let _left: io::Result<()> = fs::remove_file(&staging);
    }
    written
}

/// What adding the names in `bytes` to the list at `path` would write.
fn plan(path: &Path, bytes: &[u8]) -> Result<Update, Refusal> {
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_INPUT {
        return Err(Refusal::TooLong);
    }
    let input = std::str::from_utf8(bytes).map_err(|error| {
        let before = bytes.get(..error.valid_up_to()).unwrap_or_default();
        Refusal::Encoding { line: before.split(|&b| b == b'\n').count() }
    })?;
    let list = fs::read_to_string(path)
        .map_err(|error| Refusal::List(format!("cannot read it: {error}")))?;
    add_names(&list, input)
}

/// Whether standard input is a terminal, so the command says what it waits for.
pub(crate) fn interactive() -> bool {
    io::stdin().is_terminal()
}

#[cfg(test)]
mod tests {
    use super::{Refusal, add_names, denylist_add, plan};
    use crate::lint_repo::mem::MemTree;
    use crate::lint_repo::{Check, entry_hash, run};

    const SALT: &str = "00112233445566778899aabbccddeeff";
    const EMPTY: &str = "# The denylist.\n# Hashes only.\n\nsalt = \"00112233445566778899aabbccddeeff\"\nentries = []\n";

    #[test]
    fn an_added_name_is_denied_by_check_6_and_never_written() {
        let added = add_names(EMPTY, "Zorblax Prime\n\n  quintar  \n").unwrap();
        assert_eq!((added.added, added.known, added.total), (2, 0, 2), "two names");
        let lower = added.text.to_lowercase();
        assert!(!lower.contains("zorblax") && !lower.contains("quintar"), "{}", added.text);
        assert!(added.text.contains(&entry_hash(SALT, "zorblax prime")), "the phrase's hash");
        assert!(added.text.contains(&entry_hash(SALT, "Quintar")), "the token's hash");
        let mut tree = MemTree::clean();
        tree.set("xtask/tidy/denylist.toml", &added.text);
        tree.set("docs/a.md", "Plain text.\nWe met ZORBLAX-prime and a Quintar.\n");
        let found: Vec<_> = run(&tree)
            .unwrap()
            .into_iter()
            .filter(|f| f.check == Check::Style)
            .map(|f| (f.line, f.problem))
            .collect();
        assert_eq!(found.len(), 2, "both names, as check 6 normalises them: {found:?}");
        assert!(found.iter().all(|(line, _)| *line == Some(2)), "{found:?}");
    }

    #[test]
    fn adding_again_keeps_the_list_and_its_header() {
        let once = add_names(EMPTY, "Zorblax\nQuintar\n").unwrap();
        let again = add_names(&once.text, "zorblax\nNew One\n").unwrap();
        assert_eq!((again.added, again.known, again.total), (1, 1, 3), "one new, one known");
        assert!(
            again.text.starts_with("# The denylist.\n# Hashes only.\n\nsalt = "),
            "{}",
            again.text
        );
        let same = add_names(&again.text, "QUINTAR\n").unwrap();
        assert_eq!((same.added, same.text.as_str()), (0, again.text.as_str()), "unchanged");
        let entries: Vec<&str> =
            again.text.lines().filter(|line| line.starts_with("  \"")).collect();
        let mut sorted = entries.clone();
        sorted.sort_unstable();
        assert_eq!(entries, sorted, "entries stay sorted, one per line");
    }

    #[test]
    fn a_line_check_6_could_never_match_is_refused_by_number_alone() {
        let refusal = add_names(EMPTY, "Zorblax\nOne Two Three Four\n").unwrap_err();
        assert_eq!(refusal, Refusal::Words { line: 2, words: 4 }, "four words");
        assert!(!refusal.to_string().contains("One"), "never the name: {refusal}");
        assert_eq!(
            add_names(EMPTY, "Zorblax\n-- !\n").unwrap_err(),
            Refusal::Words { line: 2, words: 0 },
            "no words"
        );
    }

    #[test]
    fn windows_line_ends_a_byte_order_mark_and_repeats_are_read_as_names() {
        let added = add_names(EMPTY, "\u{feff}Zorblax\r\nzorblax\r\nQuintar Prime\r\n").unwrap();
        assert_eq!((added.added, added.known, added.repeated), (2, 0, 1), "one repeat");
        assert!(added.text.contains(&entry_hash(SALT, "zorblax")), "{}", added.text);
        assert!(added.text.contains(&entry_hash(SALT, "quintar prime")), "{}", added.text);
        let marked = format!("\u{feff}{EMPTY}");
        let kept = add_names(&marked, "Zorblax\n").unwrap();
        assert!(kept.text.starts_with("# The denylist.\n"), "the header survives: {}", kept.text);
    }

    #[test]
    fn re_encoded_input_is_refused_by_line_instead_of_storing_a_fragment() {
        for line in ["Zo?", "Zo\u{fffd}", "Zo\u{7}e"] {
            let input = format!("Zorblax\n{line}\n");
            assert_eq!(add_names(EMPTY, &input), Err(Refusal::Encoding { line: 2 }), "{line:?}");
        }
        let path = std::path::Path::new("/nonexistent/denylist.toml");
        let refusal = plan(path, b"Zorblax\n\nZo\xEB\n").unwrap_err();
        assert_eq!(refusal, Refusal::Encoding { line: 3 }, "bytes that are not UTF-8");
        assert!(!refusal.to_string().contains("Zo"), "never the name: {refusal}");
    }

    #[test]
    fn a_quoted_salt_survives_and_listed_entries_are_normalised() {
        let list = "# h\nsalt = 'a\"b#c'\nentries = []\n";
        let added = add_names(list, "Zorblax\n").unwrap();
        let table: toml::Table = added.text.parse().unwrap();
        assert_eq!(table.get("salt").and_then(toml::Value::as_str), Some("a\"b#c"), "salt");
        assert!(added.text.contains(&entry_hash("a\"b#c", "zorblax")), "{}", added.text);
        assert_eq!(add_names(&added.text, "zorblax\n").map(|u| u.known), Ok(1), "rereads");
        let hash = entry_hash(SALT, "zorblax");
        let upper = hash.to_uppercase();
        let doubled = format!("salt = \"{SALT}\"\nentries = [\"{upper}\", \"{hash}\"]\n");
        let update = add_names(&doubled, "Quintar\nZorblax\n").unwrap();
        assert_eq!((update.added, update.known, update.total), (1, 1, 2), "one entry each");
        assert!(!update.text.contains(&upper), "lowercase only: {}", update.text);
    }

    #[test]
    fn a_comment_the_rewrite_would_drop_is_refused() {
        for list in [
            format!("{EMPTY}# a note\n"),
            EMPTY.replace("entries = []", "entries = [] # a note"),
            EMPTY.replace("\nentries", "\n# a note\nentries"),
        ] {
            assert!(matches!(add_names(&list, "Zorblax\n"), Err(Refusal::List(_))), "{list}");
        }
    }

    #[test]
    fn no_names_a_missing_salt_or_another_key_is_refused() {
        assert_eq!(add_names(EMPTY, "\n  \n").unwrap_err(), Refusal::NoNames, "blank input");
        for list in
            ["entries = []\n", "salt = \"\"\nentries = []\n", "salt = \"ab\"\nentries = [1]\n"]
        {
            assert!(matches!(add_names(list, "Zorblax\n"), Err(Refusal::List(_))), "{list}");
        }
        let extra = format!("{EMPTY}other = 1\n");
        assert!(matches!(add_names(&extra, "Zorblax\n"), Err(Refusal::List(_))), "another key");
    }

    #[test]
    fn the_command_writes_only_hashes_and_refuses_long_input() {
        let root = std::env::temp_dir().join(format!("xtask-denylist-{}", std::process::id()));
        let _stale: std::io::Result<()> = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("xtask/tidy")).unwrap();
        let path = root.join("xtask/tidy/denylist.toml");
        std::fs::write(&path, EMPTY).unwrap();
        let mut out = Vec::new();
        let code = denylist_add(&root, &mut "Zorblax\n".as_bytes(), false, &mut out).unwrap();
        let report = String::from_utf8(out).unwrap();
        assert_eq!(code, std::process::ExitCode::SUCCESS, "{report}");
        assert!(report.contains("1 name added, 0 already listed"), "{report}");
        assert!(!report.to_lowercase().contains("zorblax"), "never the name: {report}");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(&entry_hash(SALT, "zorblax")) && !text.contains("Zorblax"), "{text}");
        let left = root.join("xtask/tidy/denylist.toml.new");
        assert!(!left.exists(), "no staging file is left behind");
        let long = "Zorblax\n".repeat(9000);
        let mut out = Vec::new();
        let code = denylist_add(&root, &mut long.as_bytes(), false, &mut out).unwrap();
        assert_eq!(code, std::process::ExitCode::from(crate::EXIT_ERROR), "too long");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "nothing written");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
