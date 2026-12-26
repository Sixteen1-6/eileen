//! `cargo xtask weekly-plan` reads the changes to the code that `cargo mutants --list --json`
//! prints from standard input, and prints the names of those to what this system compiles. No test
//! here would notice any other.
//!
//! cargo-mutants reads the code without its conditions, so on Linux it also changes what stands
//! under `#[cfg(windows)]` ([its issue 50](https://github.com/sourcefrog/cargo-mutants/issues/50)).
//! `weekly.yml` leaves out the files that the compiler does not read. This is for the code for
//! Windows or macOS in the others.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::env::consts::{ARCH, FAMILY, OS};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;

use serde_json::Value;

use crate::EXIT_ERROR;
use crate::lint_repo::lexer::{is_ident, lex};

/// What a condition can ask of a system, in the compiler's words.
#[derive(Clone, Copy)]
struct System {
    family: &'static str,
    os: &'static str,
    arch: &'static str,
}

/// The one that runs this.
const HERE: System = System { family: FAMILY, os: OS, arch: ARCH };

/// Prints the names of the changes in `list` to what is compiled here. Everything else that there
/// is to say goes to standard error, since the next program reads what is printed.
pub(crate) fn main(root: &Path, list: &mut dyn Read, out: &mut dyn Write) -> io::Result<ExitCode> {
    let mut changes = String::new();
    list.read_to_string(&mut changes)?;
    let said = &mut io::stderr().lock();
    match compiled(&HERE, &changes, |file| std::fs::read_to_string(root.join(file))) {
        Ok((kept, all)) => {
            for change in &kept {
                writeln!(out, "{change}")?;
            }
            writeln!(
                said,
                "xtask: {} of {all} changes are to code that is not compiled on {OS}",
                all - kept.len()
            )?;
            Ok(ExitCode::SUCCESS)
        }
        Err(problem) => {
            writeln!(said, "xtask: {problem}")?;
            Ok(ExitCode::from(EXIT_ERROR))
        }
    }
}

/// The names of the changes in `list` to what `system` compiles of the files, whose code `read`
/// returns, and how many changes there are in all.
fn compiled(
    system: &System,
    list: &str,
    read: impl Fn(&str) -> io::Result<String>,
) -> Result<(Vec<String>, usize), String> {
    // If no code is new, cargo-mutants prints nothing at all.
    let list = if list.trim().is_empty() { "[]" } else { list };
    let changes: Vec<Value> = serde_json::from_str(list)
        .map_err(|error| format!("this is not a list of changes: {error}"))?;
    let mut files = BTreeMap::new();
    let mut kept = Vec::new();
    for change in &changes {
        let text = |at| change.pointer(at).and_then(Value::as_str);
        let line = |at| change.pointer(at).and_then(Value::as_u64);
        let (Some(name), Some(file), Some(from), Some(to)) =
            (text("/name"), text("/file"), line("/span/start/line"), line("/span/end/line"))
        else {
            return Err(format!("no name, no file or no lines in the change {change}"));
        };
        let lines = match files.entry(file) {
            Entry::Occupied(lines) => lines.into_mut(),
            Entry::Vacant(lines) => {
                let code = read(file).map_err(|error| format!("{file}: {error}"))?;
                lines.insert(compiled_lines(system, &code))
            }
        };
        // One for the value of a function takes the place of its whole body.
        if lines.range(from..).next().is_some_and(|line| *line <= to) {
            kept.push(name.to_owned());
        }
    }
    Ok((kept, changes.len()))
}

/// The lines of a file with code, counted from 1, that `system` compiles: all but those with a
/// condition that is false for it, and what stands under these.
fn compiled_lines(system: &System, source: &str) -> BTreeSet<u64> {
    // Blank where a comment is, or a text, so what looks like an attribute there is one.
    let code = lex(source).code;
    let lines: Vec<(&str, &str)> = source.lines().zip(code.lines()).collect();
    let mut compiled = BTreeSet::new();
    let mut left_out = 0; // the lines before this one
    let mut rest = source; // from this line on
    for (at, (number, (_, code))) in (1..).zip(&lines).enumerate() {
        for (attribute, inner) in [("#[cfg(", false), ("#![cfg(", true)] {
            if code.trim_start().starts_with(attribute)
                && let Some(condition) = rest.trim_start().strip_prefix(attribute)
                && holds(system, condition).0 == Some(false)
            {
                left_out = left_out.max(at + under(lines.get(at..).unwrap_or_default(), inner));
            }
        }
        if at >= left_out && !code.trim().is_empty() {
            compiled.insert(number);
        }
        rest = rest.split_once('\n').map_or("", |(_, rest)| rest);
    }
    compiled
}

/// Whether the condition that `text` begins with holds for `system`, and what comes after it. One
/// that asks for something else too, such as a test or a feature, has no answer if that decides:
/// some build here may have it.
fn holds<'a>(system: &System, text: &'a str) -> (Option<bool>, &'a str) {
    let text = text.trim_start();
    let (name, rest) = text.split_at(text.find(|c| !is_ident(c)).unwrap_or(text.len()));
    let rest = rest.trim_start();
    if let Some(rest) = rest.strip_prefix('=') {
        let here = match name {
            "target_family" => Some(system.family),
            "target_os" => Some(system.os),
            "target_arch" => Some(system.arch),
            _ => None,
        };
        let mut quoted = rest.splitn(3, '"').skip(1);
        let asked_for = quoted.next();
        return (here.map(|here| asked_for == Some(here)), quoted.next().unwrap_or_default());
    }
    let Some(mut rest) = rest.strip_prefix('(') else {
        return (matches!(name, "unix" | "windows").then_some(name == system.family), rest);
    };
    let mut parts = Vec::new();
    loop {
        rest = rest.trim_start_matches(|c: char| c == ',' || c.is_whitespace());
        if let Some(after) = rest.strip_prefix(')') {
            rest = after;
            break;
        }
        let (part, after) = holds(system, rest);
        if after.len() == rest.len() {
            return (None, ""); // not a condition
        }
        parts.push(part);
        rest = after;
    }
    let value = match name {
        "not" => parts.first().copied().flatten().map(|part| !part),
        // One part decides: for `all` one that is false, for `any` one that is true.
        "all" | "any" if parts.contains(&Some(name == "any")) => Some(name == "any"),
        "all" | "any" if parts.contains(&None) => None,
        "all" | "any" => Some(name == "all"),
        _ => None,
    };
    (value, rest)
}

/// How many of the `lines`, each as it is written and as its code, an attribute takes with what
/// stands under it. For an `inner` one that is the rest of the block or of the file, and for any
/// other what comes next. That goes on while a bracket is open, in a line that is indented deeper,
/// and in one as deep before it has ended. All of this goes by the layout, so code that `rustfmt`
/// leaves as somebody wrote it can lose a line.
fn under(lines: &[(&str, &str)], inner: bool) -> usize {
    // In the attribute's own line stands a parameter or a field of a tuple, or whatever somebody
    // put there by hand. More can come after it, so nothing of that is left out.
    let behind = lines.iter().find_map(|(_, code)| code.split_once(']'));
    if behind.is_some_and(|(_, behind)| !behind.trim().is_empty()) {
        return 0;
    }
    let indent = |line: &str| line.len() - line.trim_start().len();
    let own = lines.first().map_or(0, |(line, _)| indent(line));
    let (mut open, mut had_bar, mut list) = (0_usize, false, false);
    let (mut before, mut taken) = ("", 0);
    'lines: for (count, (line, code)) in (1..).zip(lines) {
        let text = code.trim();
        if text.is_empty() {
            continue;
        }
        let ended = open == 0
            && (indent(line) < own || indent(line) == own && !goes_on(before, line.trim_start()));
        if ended && !inner {
            break;
        }
        let mut previous = ' ';
        for (written, c) in line.chars().zip(code.chars()) {
            match c {
                '(' | '[' | '{' => open += 1,
                // The end of the block around it, or of the parameters of the closure around it: an
                // "or" and a closure's first one stand behind a space or a `&`.
                ')' | ']' | '}' if open == 0 => break 'lines,
                '|' if open == 0 && !had_bar && !matches!(previous, ' ' | '&') => break 'lines,
                ')' | ']' | '}' => open -= 1,
                '|' => had_bar |= open == 0,
                _ => {}
            }
            previous = written;
        }
        // The list of a `where` does not end what it belongs to.
        list |= open == 0 && text.split(' ').next_back() == Some("where");
        before = if list { text.trim_end_matches(',') } else { text };
        taken = count;
    }
    taken
}

/// Whether a line as deep as the attribute goes on with what the code `before` it belongs to.
fn goes_on(before: &str, line: &str) -> bool {
    // Only the last thing in a block ends without one of these. After one there still can be the
    // end of a list of types, one more pattern (a closure begins without the space) or a method (no
    // range). A block is taken for one of its own, even if a condition before it ends with `}`.
    !before.ends_with([',', ';', '}'])
        || line.starts_with('>')
        || line.starts_with("| ")
        || line.starts_with('.') && !line.starts_with("..")
}

#[cfg(test)]
mod tests;
