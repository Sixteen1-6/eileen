//! What the weekly mutation run found. cargo-mutants makes one small change to the code at a time,
//! such as `>=` for `>` or another return value, and runs the tests. A change after which they all
//! pass shows what none of them checks.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::github::{Found, list, number, short, text};
use crate::report::{grouped, quoted};

/// The title of the issue on them.
pub(super) const TITLE: &str = "Changes to the code that no test notices";

/// What the jobs of `weekly.yml` keep, each in a folder of its own. [`PLAN`] says how much there
/// was to do. The others hold, crate by crate, what came of the changes: with the tests of the
/// crate, and with those of every crate that can notice. The second has those that the first did
/// not notice, and all of a crate that nothing else uses.
pub(crate) const PLAN: &str = "mutants-plan";
pub(crate) const OWN: &str = "own";
pub(crate) const EVERY: &str = "every";

/// Where cargo-mutants writes that in a folder.
const OUTCOMES: &str = "mutants.out/outcomes.json";

/// How many functions of a crate are named. Nobody works through a longer list.
const NAMED: usize = 7;

/// What came of a change.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Came {
    /// A test failed.
    Noticed,
    /// Every test passed that could have failed.
    Unnoticed,
    /// The tests of its crate passed. Whether another would have failed is not known.
    Unsure,
    /// The code no longer compiled, so nobody could make that mistake.
    NotCompiled,
}

/// What came of the changes to one function.
#[derive(Default)]
struct Function {
    tried: usize,
    /// Those that no test noticed: the line, and in cargo-mutants' words what was changed to what.
    unnoticed: Vec<(u64, String)>,
}

/// A crate's functions, by file and name.
type Functions = BTreeMap<(String, String), Function>;

/// Reads what the jobs of this weekly run have kept in the folder. What cannot be read of it does
/// not keep the rest from being told.
pub(super) fn found(folder: &Path, week: &Value) -> (Result<Found, String>, Vec<String>) {
    let (tried, problems) = tried(folder);
    (read(&folder.join(PLAN).join("plan.json")).map(|plan| told(&plan, &tried, week)), problems)
}

/// What there is to tell of these changes, by their names.
fn told(plan: &Value, tried: &BTreeMap<String, (Value, Came)>, week: &Value) -> Found {
    let count = |which: Came| tried.values().filter(|(_, came)| *came == which).count() as u64;
    let made = grouped(count(Came::Noticed) + count(Came::Unnoticed));
    let left = number(plan, "changes").saturating_sub(tried.len() as u64);
    let rest: Vec<String> = [
        (count(Came::NotCompiled), "did not compile"),
        (
            count(Came::Unsure),
            "went unnoticed by the tests of their own crate and were not tried with the others",
        ),
        (
            left,
            "have no answer: there was no time for them, their tests did not end, or their part of \
             the run failed",
        ),
    ]
    .iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, what)| format!(" {} more {what}.", grouped(*count)))
    .collect();
    let rest = rest.concat();
    if count(Came::Unnoticed) == 0 {
        return Found::Nothing(format!("a test noticed each of {made} changes.{rest}"));
    }

    let mut crates = BTreeMap::<String, Functions>::new();
    for (name, (change, came)) in tried {
        if !matches!(came, Came::Noticed | Came::Unnoticed) {
            continue;
        }
        let function = change.pointer("/function/function_name").and_then(Value::as_str);
        let place = (quoted(text(change, "file")), quoted(function.unwrap_or_default()));
        let functions = crates.entry(quoted(text(change, "package"))).or_default();
        let function = functions.entry(place).or_default();
        function.tried += 1;
        if *came == Came::Unnoticed {
            let line = change.pointer("/span/start").map_or(0, |start| number(start, "line"));
            // `<file>:<line>:<column>: <what>`
            let what = name.split_once(": ").map_or(name.as_str(), |(_, what)| what);
            function.unnoticed.push((line, quoted(what)));
        }
    }
    let mut crates: Vec<_> = crates
        .into_iter()
        .map(|(name, functions)| {
            let tried: usize = functions.values().map(|function| function.tried).sum();
            let unnoticed: usize = functions.values().map(|f| f.unnoticed.len()).sum();
            (unnoticed, tried, name, functions)
        })
        .collect();
    crates.sort_by_key(|(unnoticed, ..)| Reverse(*unnoticed));

    let link = text(week, "html_url");
    let mut said = vec![format!(
        "[The weekly run]({link}) made {made} small changes to the code that `main` got since \
         `{}`, one at a time and at most one for each line, such as `>=` for `>` or another return \
         value. After {} of them every test still passed, so none would notice such a mistake \
         either. Each asks for a test that fails with the change, or for simpler code. Two kinds say \
         nothing here: code for Windows or macOS that stands beside code for Linux, which is not \
         compiled, and what only a doc test or a test in a desktop session checks, which do not \
         run.{rest}\n",
        short(text(plan, "since")),
        grouped(count(Came::Unnoticed)),
    )];
    said.push("| Crate | Changes | Not noticed |\n|---|---:|---:|".to_owned());
    for (unnoticed, tried, name, _) in &crates {
        let (tried, unnoticed) = (grouped(*tried as u64), grouped(*unnoticed as u64));
        said.push(format!("| `{name}` | {tried} | {unnoticed} |"));
    }
    said.push(
        "\nThe artifacts `mutants-*` list all of them, in `every/<crate>/mutants.out/missed.txt`, \
         beside their diffs.\n"
            .to_owned(),
    );
    let web = link.split("/actions/").next().unwrap_or_default();
    let blob = format!("{web}/blob/{}", text(week, "head_sha"));
    for (unnoticed, _, name, functions) in &crates {
        if *unnoticed > 0 {
            said.push(format!("## `{name}`\n\n{}", named(&blob, functions)));
        }
    }
    Found::Issue(said.join("\n"))
}

/// Every change that was tried, by its name, and what could not be read.
fn tried(folder: &Path) -> (BTreeMap<String, (Value, Came)>, Vec<String>) {
    let (mut tried, mut problems) = (BTreeMap::new(), Vec::new());
    // What came of a change with the tests of every crate stands for what came of it before.
    for look in [OWN, EVERY] {
        let crates = entries(folder).into_iter().flat_map(|part| entries(&part.join(look)));
        // One has none if the run ended before its first change.
        let kept = crates.map(|name| name.join(OUTCOMES)).filter(|file| file.exists());
        for file in kept {
            let kept = read(&file).unwrap_or_else(|problem| {
                problems.push(problem);
                Value::Null
            });
            for (change, summary) in changes(&kept) {
                let came = match summary {
                    "CaughtMutant" => Came::Noticed,
                    "MissedMutant" if look == EVERY => Came::Unnoticed,
                    "MissedMutant" => Came::Unsure,
                    "Unviable" => Came::NotCompiled,
                    // The tests did not end, which says nothing.
                    _ => continue,
                };
                tried.insert(text(change, "name").to_owned(), (change.clone(), came));
            }
        }
    }
    (tried, problems)
}

/// The changes that cargo-mutants made, each with what came of it.
fn changes(kept: &Value) -> impl Iterator<Item = (&Value, &str)> {
    let outcomes = list(kept, Some("outcomes")).iter();
    // The one without a change is the tests as they are.
    outcomes.filter_map(|outcome| {
        Some((outcome.pointer("/scenario/Mutant")?, text(outcome, "summary")))
    })
}

/// A line for each function with changes that no test noticed, those with the most first.
fn named(blob: &str, functions: &Functions) -> String {
    let mut functions: Vec<_> = functions
        .iter()
        .filter_map(|(place, function)| Some((place, function, function.unnoticed.iter().min()?)))
        .collect();
    functions.sort_by_key(|(_, function, _)| Reverse(function.unnoticed.len()));
    let named = functions.iter().take(NAMED).map(|((file, _), function, (line, what))| {
        let (unnoticed, tried) = (function.unnoticed.len(), function.tried);
        format!("- [`{file}:{line}`]({blob}/{file}#L{line}): {unnoticed} of {tried} here, such as `{what}`\n")
    });
    let rest = functions.len().saturating_sub(NAMED);
    let rest = (rest > 0).then(|| format!("- {rest} more functions\n"));
    named.chain(rest).collect()
}

/// What a folder holds: nothing, if there is none.
fn entries(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).collect()
}

fn read(file: &Path) -> Result<Value, String> {
    let bytes = std::fs::read(file).map_err(|error| format!("{}: {error}", file.display()))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", file.display()))
}

#[cfg(test)]
pub(super) mod tests;
