//! Check 21's scan: every span and named event in code takes its name from
//! `eileen_trace::names` (BUILD.md sections 2.13 and 4b.3).
//!
//! Outside tests, a span macro (`span!`, `trace_span!` up to `error_span!`) names its span with
//! a `names::<CONST>` path, and an event macro (`event!`, `trace!` up to `error!`) that gives a
//! `name:` gives it the same way. `<CONST>` is declared in [`NAMES`] with the macro's kind: a
//! span for a span macro, an event for an event macro. A literal is refused even when it equals
//! a declared name: the names module keeps names as constants so that a search for one finds
//! every place that emits it, and an undeclared one never reaches the span-parent table or the
//! slow-span thresholds. `#[instrument]` is refused too, since it names the span after the
//! function. An event without a `name:` is a plain log line and is not checked. A macro renamed
//! on import or wrapped in a `macro_rules!` is out of the scan's sight; Eileen uses neither.
//!
//! The `names!` macro builds each constant and its row of `names::ALL` from one declaration, so
//! a declared name is always in the table. `eileen-trace`'s own tests hold the table's half:
//! every row has a parent rule and every named parent is a declared span.
//!
//! Test code is left out, since the schema check's own tests emit undeclared names on purpose:
//! an integration test, a `tests.rs` file, the body of an item under `#[cfg(test)]` or
//! `#[cfg(all(test, ...))]`, and the file and folder of a module declared under one.

use std::collections::BTreeMap;

use super::code::{is_test_file, test_blocks};
use super::lexer::{find_word, lex};
use super::{Check, Finding, Tree, TreeError, has_extension, line_of};

/// Where the names are declared.
pub(crate) const NAMES: &str = "crates/eileen-trace/src/names.rs";

/// The macros that open a span; `span!` takes a level first.
const SPAN_MACROS: [&str; 6] =
    ["span", "trace_span", "debug_span", "info_span", "warn_span", "error_span"];

/// The macros that emit an event, named when they give `name:`.
const EVENT_MACROS: [&str; 6] = ["event", "trace", "debug", "info", "warn", "error"];

/// How to name a span or an event.
const FIX: &str = "declare the name in crates/eileen-trace/src/names.rs and pass its constant, \
     as `info_span!(names::TURN, ...)` or `info!(name: names::CHILD_SPAWNED, ...)`";

/// What a declared name is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Span,
    Event,
}

impl Kind {
    const fn noun(self) -> &'static str {
        match self {
            Self::Span => "span",
            Self::Event => "event",
        }
    }

    const fn with_article(self) -> &'static str {
        match self {
            Self::Span => "a span",
            Self::Event => "an event",
        }
    }
}

/// Runs check 21's scan.
pub(crate) fn check(tree: &dyn Tree, findings: &mut Vec<Finding>) -> Result<(), TreeError> {
    let declared = tree.read(NAMES)?.map(|text| declared(&text)).unwrap_or_default();
    if declared.is_empty() {
        findings.push(Finding::new(
            Check::Spans,
            NAMES,
            None,
            "declares no span or event names in a `names!` table, so no name can be checked",
            "keep the `names!` table: one `CONST = \"name\", Span or Event, ...;` entry per name",
        ));
        return Ok(());
    }
    let mut sources = Vec::new();
    for path in tree.files() {
        let Some(rest) = path.strip_prefix("crates/") else { continue };
        let in_src = rest.split_once('/').is_some_and(|(_, file)| file.starts_with("src/"));
        if in_src && has_extension(path, "rs") && !is_test_file(path) {
            let Some(text) = tree.read(path)? else { continue };
            let code = lex(&text).code;
            let regions = test_regions(&code);
            sources.push((path.as_str(), code, regions));
        }
    }
    // A module declared under `cfg(test)` is test code in its own file and folder.
    let test_folders: Vec<String> = sources
        .iter()
        .flat_map(|(path, _, regions)| {
            regions.modules.iter().map(move |module| format!("{}{module}", folder(path)))
        })
        .collect();
    for (path, code, regions) in &sources {
        let stem = path.strip_suffix(".rs").unwrap_or(path);
        if test_folders
            .iter()
            .any(|folder| stem == folder || path.starts_with(&format!("{folder}/")))
        {
            continue;
        }
        let code = code.as_str();
        let in_tests =
            |at: usize| regions.blocks.iter().any(|(start, end)| (*start..*end).contains(&at));
        let mut report = |at: usize, problem: String| {
            findings.push(Finding::new(Check::Spans, path, Some(line_of(code, at)), problem, FIX));
        };
        for (macros, kind) in [(SPAN_MACROS, Kind::Span), (EVENT_MACROS, Kind::Event)] {
            for name in macros {
                for at in find_word(code, name) {
                    if in_tests(at) {
                        continue;
                    }
                    let Some(args) = arguments(code, at + name.len()) else { continue };
                    let given = match kind {
                        Kind::Span => span_name(name, &args),
                        Kind::Event => event_name(&args),
                    };
                    if let Some(given) = given
                        && let Some(problem) = misnamed(&declared, kind, &given)
                    {
                        report(at, format!("`{name}!` {problem}"));
                    }
                }
            }
        }
        for at in find_word(code, "instrument") {
            if is_attribute(code, at) && !in_tests(at) {
                report(at, "`#[instrument]` names its span after the function".to_owned());
            }
        }
    }
    Ok(())
}

/// The constants the `names!` table declares, with their kinds: entries of the form
/// `CONST = "name", Span, ...;`, however they are wrapped.
fn declared(text: &str) -> BTreeMap<String, Kind> {
    let code = lex(text).code;
    let mut declared = BTreeMap::new();
    for at in find_word(&code, "names") {
        let Some(rest) = code.get(at + "names".len()..) else { continue };
        let Some(body) = rest.trim_start().strip_prefix('!').map(str::trim_start) else {
            continue;
        };
        let Some(body) = body.strip_prefix('{') else { continue };
        let body = body.get(..closing(body)).unwrap_or(body);
        for entry in body.split(';') {
            let Some((konst, rest)) = entry.split_once('=') else { continue };
            let konst = konst.trim();
            let constant = !konst.is_empty()
                && konst.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
            let mut fields = rest.split(',').map(str::trim);
            let literal = fields.next().is_some_and(|field| field.starts_with('"'));
            let kind = match fields.next() {
                Some("Span") => Kind::Span,
                Some("Event") => Kind::Event,
                _ => continue,
            };
            if constant && literal {
                declared.insert(konst.to_owned(), kind);
            }
        }
    }
    declared
}

/// The offset of the `}` that closes a block whose `{` came just before `body`.
fn closing(body: &str) -> usize {
    let mut depth = 0_usize;
    for (at, c) in body.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return at,
            '}' => depth -= 1,
            _ => {}
        }
    }
    body.len()
}

/// The test code inside one file.
#[derive(Debug, Default)]
struct TestRegions {
    /// The byte ranges of items under `cfg(test)`.
    blocks: Vec<(usize, usize)>,
    /// The modules declared under `cfg(test)` without a body, whose files are test code.
    modules: Vec<String>,
}

/// The items under `#[cfg(test)]` or `#[cfg(all(test, ...))]`: a body's range, or the name of
/// a module whose body is its own file.
fn test_regions(code: &str) -> TestRegions {
    let mut regions = TestRegions { blocks: test_blocks(code), modules: Vec::new() };
    for marker in ["cfg(test)", "cfg(all(test"] {
        let mut from = 0;
        while let Some(at) = code.get(from..).and_then(|rest| rest.find(marker)).map(|at| from + at)
        {
            from = at + marker.len();
            let Some(close) = code.get(at..).and_then(|rest| rest.find(']')) else { continue };
            let item_at = at + close + 1;
            let Some(item) = code.get(item_at..) else { continue };
            // The item runs to its first `;` or its body's closing brace, whichever comes first.
            let semicolon = item.find(';').unwrap_or(item.len());
            let brace = item.find('{').unwrap_or(item.len());
            if semicolon < brace {
                let head = item.get(..semicolon).unwrap_or_default();
                let words: Vec<&str> = head.split_whitespace().collect();
                if let [.., "mod", name] = words.as_slice() {
                    regions.modules.push((*name).to_owned());
                }
            } else if let Some(body) = item.get(brace + 1..) {
                let end = item_at + brace + 1 + closing(body);
                regions.blocks.push((item_at, end));
            }
        }
    }
    regions
}

/// The folder a file's child modules live in: beside `lib.rs`, `main.rs` and `mod.rs`, and in
/// the folder named after any other file.
fn folder(path: &str) -> String {
    let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
    match file {
        "lib.rs" | "main.rs" | "mod.rs" => format!("{dir}/"),
        _ => format!("{}/", path.strip_suffix(".rs").unwrap_or(path)),
    }
}

/// Whether the word at `at` sits in an attribute: `#[instrument]`, `#[tracing::instrument]` or
/// inside `#[cfg_attr(...)]`.
fn is_attribute(code: &str, at: usize) -> bool {
    let before = code.get(..at).unwrap_or_default();
    let Some(open) = before.rfind("#[") else { return false };
    let attribute: String =
        before.get(open..).unwrap_or_default().chars().filter(|c| !c.is_whitespace()).collect();
    !attribute.contains(']')
        && (matches!(attribute.as_str(), "#[" | "#[tracing::" | "#[::tracing::")
            || attribute.starts_with("#[cfg_attr("))
}

/// The top-level arguments of the macro call whose name ends at `end`, if a `!` and an opening
/// delimiter follow it, each trimmed.
fn arguments(code: &str, end: usize) -> Option<Vec<String>> {
    let rest = code.get(end..)?.trim_start().strip_prefix('!')?.trim_start();
    let close = match rest.chars().next()? {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => return None,
    };
    let mut args = vec![String::new()];
    let mut depth = 0_usize;
    // Generic arguments after a turbofish, `f::<A, B>()`, whose commas split nothing.
    let mut angle = 0_usize;
    let (mut before, mut last) = (' ', ' ');
    for c in rest.chars().skip(1) {
        let turbofish = before == ':' && last == ':';
        (before, last) = (last, c);
        match c {
            '<' if turbofish => angle += 1,
            '>' if angle > 0 => angle -= 1,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => {
                if c == close {
                    break;
                }
                return None;
            }
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 && angle == 0 => {
                args.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(arg) = args.last_mut() {
            arg.push(c);
        }
    }
    Some(args.into_iter().map(|arg| arg.trim().to_owned()).collect())
}

/// Whether an argument is a `key: value` one such as `target:`, `parent:` or `name:`.
fn keyed<'a>(arg: &'a str, key: &str) -> Option<&'a str> {
    let rest = arg.strip_prefix(key)?.trim_start();
    rest.strip_prefix(':').filter(|value| !value.starts_with(':')).map(str::trim)
}

/// A span macro's name argument: the first that is not `target:` or `parent:`, after the
/// level for `span!`.
fn span_name(name: &str, args: &[String]) -> Option<String> {
    let mut positional =
        args.iter().filter(|arg| keyed(arg, "target").is_none() && keyed(arg, "parent").is_none());
    if name == "span" {
        positional.next()?;
    }
    positional.next().cloned()
}

/// An event macro's `name:` argument, if it gives one.
fn event_name(args: &[String]) -> Option<String> {
    args.iter().find_map(|arg| keyed(arg, "name")).map(str::to_owned)
}

/// What is wrong with `given` as a name of `kind`, if anything.
fn misnamed(declared: &BTreeMap<String, Kind>, kind: Kind, given: &str) -> Option<String> {
    let path: String = given.chars().filter(|c| !c.is_whitespace()).collect();
    let mut segments = path.rsplit("::");
    let konst = segments.next().unwrap_or_default();
    if path.is_empty() || path.starts_with('"') {
        return Some(format!("names its {} with a literal", kind.noun()));
    }
    if segments.next() != Some("names") {
        return Some(format!("names its {} with `{given}`, not a `names::` constant", kind.noun()));
    }
    match declared.get(konst) {
        None => Some(format!(
            "names its {} with `{konst}`, which names.rs does not declare",
            kind.noun()
        )),
        Some(found) if *found != kind => Some(format!(
            "names its {} with `{konst}`, which names.rs declares as {}",
            kind.noun(),
            found.with_article()
        )),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::NAMES;
    use crate::lint_repo::mem::{GOOD_NAMES, GOOD_TRACE, MemTree};
    use crate::lint_repo::{Check, Finding, run};

    const TRACE: &str = "crates/demo/src/trace.rs";

    fn findings(tree: &MemTree) -> Vec<Finding> {
        run(tree).unwrap().into_iter().filter(|f| f.check == Check::Spans).collect()
    }

    /// The problems the fixture gives with `from` replaced by `to`.
    fn edited(from: &str, to: &str) -> Vec<String> {
        assert!(GOOD_TRACE.contains(from), "the fixture has `{from}`");
        let mut tree = MemTree::clean();
        tree.set(TRACE, &GOOD_TRACE.replacen(from, to, 1));
        findings(&tree).into_iter().map(|f| f.problem).collect()
    }

    fn one(from: &str, to: &str, needle: &str) {
        let found = edited(from, to);
        assert_eq!(found.len(), 1, "`{to}`: {found:?}");
        assert!(found.iter().all(|problem| problem.contains(needle)), "`{to}`: {found:?}");
    }

    #[test]
    fn declared_names_pass() {
        assert_eq!(findings(&MemTree::clean()), Vec::new(), "spans and a named event");
        assert_eq!(edited("names::TURN, turn_id", "eileen_trace::names::TURN, turn_id"), [""; 0]);
        let mut tree = MemTree::clean();
        tree.set("crates/demo/tests/it/spans.rs", "fn t() { tracing::info_span!(\"made.up\"); }\n");
        tree.set("crates/demo/src/x/tests.rs", "fn t() { tracing::info_span!(\"made.up\"); }\n");
        assert_eq!(findings(&tree), Vec::new(), "tests may emit any name");
        let literal = "fn t() { tracing::info_span!(\"made.up\"); }\n";
        let mut tree = MemTree::clean();
        tree.set("crates/demo/src/lib.rs", "//! Demo.\n\n#[cfg(test)]\npub(crate) mod helpers;\n");
        tree.set("crates/demo/src/helpers.rs", literal);
        tree.set("crates/demo/src/helpers/deep.rs", literal);
        tree.set("crates/demo/src/other.rs", &format!("#[cfg(all(test, unix))]\n{literal}"));
        tree.set("crates/demo/src/more.rs", &format!("#[cfg(test)]\n#[allow(unused)]\n{literal}"));
        assert_eq!(findings(&tree), Vec::new(), "test modules' files and cfg(test) items");
        tree.set("crates/demo/src/helpers2.rs", literal);
        assert_eq!(findings(&tree).len(), 1, "a file no cfg(test) declares");
    }

    #[test]
    fn the_names_table_is_read_however_it_wraps() {
        assert!(GOOD_NAMES.contains("TURN = \"turn\",\n"), "the fixture wraps an entry");
        let mut tree = MemTree::clean();
        tree.remove(NAMES);
        let found = findings(&tree);
        assert_eq!(found.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), [NAMES], "{found:?}");
    }

    #[test]
    fn a_span_takes_a_declared_span_constant() {
        one("names::TURN, turn_id", "\"turn\", turn_id", "literal");
        one("names::TURN, turn_id", "names::MADE_UP, turn_id", "does not declare");
        one("names::TURN, turn_id", "names::CHILD_SPAWNED, turn_id", "as an event");
        one("names::TURN, turn_id", "TURN, turn_id", "not a `names::` constant");
        one("Level::INFO, names::TURN", "Level::INFO, \"turn\"", "literal");
        one("parent: None, names::TURN", "target: \"demo\", \"turn\"", "literal");
        one("u16>(), Level::INFO, names::TURN", "u16>(), Level::INFO, \"turn\"", "literal");
        let found = edited("names::TURN, turn_id", "\n        names::NOPE, turn_id");
        assert_eq!(found.len(), 1, "a name on the next line: {found:?}");
    }

    #[test]
    fn a_named_event_takes_a_declared_event_constant() {
        one("name: names::CHILD_SPAWNED", "name: \"child.spawned\"", "literal");
        one("name: names::CHILD_SPAWNED", "name: names::TURN", "as a span");
        one("name: names::CHILD_SPAWNED", "name: names::GONE", "does not declare");
        let event = "name: names::CHILD_SPAWNED, target";
        one(event, "name: \"child.spawned\", target", "literal");
    }

    #[test]
    fn instrument_is_refused_outside_tests() {
        let item = "/// Opens the demo's spans.\n";
        one(item, &format!("{item}#[instrument]\n"), "`#[instrument]`");
        one(item, &format!("{item}#[tracing::instrument(skip_all)]\n"), "`#[instrument]`");
        one(item, &format!("{item}#[ :: tracing :: instrument]\n"), "`#[instrument]`");
        one(item, &format!("{item}#[cfg_attr(feature = \"t\", instrument)]\n"), "`#[instrument]`");
        assert_eq!(edited(item, &format!("{item}// tracing::instrument\n")), [""; 0], "a comment");
    }
}
