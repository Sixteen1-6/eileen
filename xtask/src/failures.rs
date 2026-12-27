//! `cargo xtask failures <log>`: what went wrong, read from the log of a job on GitHub or of a run
//! of the tests, in a few lines to read in place of thousands. `nightly-report` tells of each job
//! that failed this way. For each step that failed it is the first of these that the step printed:
//!
//! - the report that a long run of xtask ends with;
//! - the tests that failed, in how many rounds when they were repeated, and what each said the
//!   first time, which nextest prints there and then and, for one that passed when it was tried
//!   again, never repeats;
//! - its last lines, which also follow the others when the step went on after them.
//!
//! What nextest prints for people is no interface, so a release that words it differently leaves
//! the last of the three. The lines here are nextest 0.9.148's, the version CI pins.
//!
//! The text is Markdown for an issue, and a log holds whatever was printed. So all that comes from
//! the log is in code, where GitHub looks for no person, link or issue.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use crate::report::{FOLLOWS, QUOTED_CHARS, code_block, cut, grouped, quoted};

/// The most lines quoted of what one test said.
const SAID_LINES: usize = 12;

/// The most tests of a run that are quoted. The others are named, up to [`NAMED`].
const QUOTED: usize = 8;

/// The most tests of a run that are named without a quote.
const NAMED: usize = 40;

/// How many lines are quoted from the end of a step that has nothing better.
const LAST_LINES: usize = 30;

/// The longest text on a log, so that an issue has room for those of three jobs.
const MOST_BYTES: usize = 20_000;

/// The longest line of a report. An input that a fuzz run found, in Base64, takes up to about 5,600.
const REPORT_CHARS: usize = 10_000;

/// What GitHub puts before the line that says why a step failed.
const ERROR: &str = "##[error]";

/// What GitHub puts before the first line of a step's script. The whole script follows, then its
/// shell and environment, and after the last of these what the step prints.
const STEP: &str = "##[group]Run ";
const SHELL: &str = "shell: ";
const HEADER_ENDS: &str = "##[endgroup]";

/// What GitHub prints before what a job does after its last step.
const CLEANUPS: [&str; 2] = ["Post job cleanup.", "Cleaning up orphan processes"];

/// What GitHub says of a step that ended with nextest's own exit code for tests that failed.
const TESTS_FAILED: &str = "##[error]Process completed with exit code 100.";

/// How the lines begin that say no more than that the tests or the long run before them failed:
/// nextest's, xtask's, cargo's on Windows, GitHub's, and the one after which GitHub acts again on
/// what is printed.
const ONLY_FAILED: [&str; 5] = [
    "error: test run failed",
    "xtask: ",
    "error: process didn't exit successfully: ",
    "##[error]Process completed with exit code ",
    "::",
];

/// The headings that nextest puts over what a test wrote and over why one did not start.
const HEADINGS: [&str; 4] = ["stdout", "stderr", "output", "execfail"];

/// How the last line begins that nextest adds to what a test printed, if it did not end by a panic
/// alone: `(test timed out)`.
const ENDED: &str = "    (test ";

/// Prints what went wrong according to the log in the file.
pub(crate) fn main(log: &Path, out: &mut dyn Write) -> io::Result<ExitCode> {
    match std::fs::read(log) {
        Ok(bytes) => {
            out.write_all(describe(&text(&bytes)).as_bytes())?;
            Ok(ExitCode::SUCCESS)
        }
        Err(error) => {
            writeln!(out, "xtask: cannot read {}: {error}", log.display())?;
            Ok(ExitCode::from(crate::EXIT_ERROR))
        }
    }
}

/// The text of a file. Windows PowerShell keeps what a command prints as UTF-16.
fn text(bytes: &[u8]) -> Cow<'_, str> {
    let Some(wide) = bytes.strip_prefix(&[0xff, 0xfe]) else {
        return String::from_utf8_lossy(bytes);
    };
    let units: Vec<u16> = wide.as_chunks().0.iter().copied().map(u16::from_le_bytes).collect();
    String::from_utf16_lossy(&units).into()
}

/// What went wrong according to the log, in Markdown.
pub(crate) fn describe(log: &str) -> String {
    let lines: Vec<String> = log.lines().map(plain).collect();
    let parts: Vec<String> = steps(&lines).iter().flat_map(Step::describe).collect();
    if parts.is_empty() {
        return "The log is empty.\n".to_owned();
    }
    cut(parts.join("\n"), MOST_BYTES)
}

/// The tests that failed according to the log, each with what it said the first time.
pub(crate) fn tests(log: &str) -> BTreeMap<String, Vec<String>> {
    let lines: Vec<String> = log.lines().map(plain).collect();
    let mut tests = BTreeMap::new();
    for run in runs(&lines).0.iter().filter(|run| run.failed()) {
        for (name, test) in &run.tests {
            let said = || test.said.iter().map(|&line| line.to_owned()).collect();
            tests.entry((*name).to_owned()).or_insert_with(said);
        }
    }
    tests
}

/// A line as it was printed, without the date that GitHub puts before it and without colors.
fn plain(line: &str) -> String {
    let mut rest = undated(line.trim_start_matches('\u{feff}'));
    let mut text = String::with_capacity(rest.len());
    while let Some((before, after)) = rest.split_once("\u{1b}[") {
        text.push_str(before);
        let end = after.find(|c: char| ('@'..='~').contains(&c));
        rest = end.and_then(|end| after.get(end + 1..)).unwrap_or_default();
    }
    text.push_str(rest);
    text
}

/// The line after a date such as `2026-12-23T16:26:12.6122222Z `.
fn undated(line: &str) -> &str {
    const SHAPE: &str = "0000-00-00T00:00:00.0000000Z ";
    let dated = line.len() >= SHAPE.len()
        && line.bytes().zip(SHAPE.bytes()).all(|(byte, shape)| match shape {
            b'0' => byte.is_ascii_digit(),
            _ => byte == shape,
        });
    if dated { line.get(SHAPE.len()..).unwrap_or_default() } else { line }
}

/// A step of a job.
struct Step<'a> {
    /// The lines of its script, or none if the log does not say where a step begins.
    script: Vec<&'a str>,
    printed: &'a [String],
    failed: bool,
}

/// The steps of a job, or one for all lines if the log does not say where a step begins. If no step
/// has an error, the last is taken for the one that failed.
fn steps(lines: &[String]) -> Vec<Step<'_>> {
    let begins = |line: &String| line.starts_with(STEP) || CLEANUPS.contains(&line.as_str());
    let mut steps: Vec<Step<'_>> = lines.chunk_by(|_, next| !begins(next)).map(Step::new).collect();
    if steps.iter().all(|step| !step.failed) {
        // Of those with a script if there are any, since the cleanup comes after them.
        if let Some(last) = steps.iter_mut().max_by_key(|step| !step.script.is_empty()) {
            last.failed = true;
        }
    }
    steps
}

impl<'a> Step<'a> {
    fn new(lines: &'a [String]) -> Self {
        let (script, printed) = match lines.split_first() {
            Some((first, _)) if first.starts_with(STEP) => {
                let end = lines.iter().position(|line| line == HEADER_ENDS).unwrap_or_default();
                let (header, printed) = lines.split_at(end + 1);
                let shell = header.iter().position(|line| line.starts_with(SHELL));
                let script = match shell.and_then(|at| header.get(1..at)) {
                    Some(script) => script.iter().map(String::as_str).collect(),
                    // It is an action, which has no script.
                    None => first.strip_prefix(STEP).into_iter().collect(),
                };
                (script, printed)
            }
            _ => (Vec::new(), lines),
        };
        Self { script, printed, failed: printed.iter().any(|line| line.starts_with(ERROR)) }
    }

    /// What went wrong in it.
    fn describe(&self) -> Vec<String> {
        let (mut parts, ended, after) = match self.report() {
            Some((report, after)) if self.failed => (vec![report], true, after),
            _ => {
                let (runs, after) = runs(self.printed);
                let ended = runs.last().is_some_and(|run| run.summary.is_some());
                let failed = runs.iter().filter(|run| run.failed());
                (failed.map(Run::describe).collect(), ended, after)
            }
        };
        if !self.failed {
            return parts;
        }
        // Tests do not say what a run did when it was stopped, nor what the step did after them.
        if parts.is_empty() || !ended {
            parts.push(self.printed_last(self.printed));
        } else if goes_on(after) {
            parts.push(self.printed_last(after));
        }
        parts
    }

    /// The report that a long run of xtask ended with, and the lines after it.
    fn report(&self) -> Option<(String, &'a [String])> {
        let at = self.printed.iter().rposition(|line| line.starts_with(FOLLOWS))?;
        let after = self.printed.get(at + 1..)?;
        let mut code = false;
        let end = after.iter().position(|line| {
            code ^= line.starts_with("```");
            !code && (line.starts_with(ERROR) || (only_failed(line) && !line.trim().is_empty()))
        });
        let (report, after) = after.split_at(end.unwrap_or(after.len()));
        report.iter().find(|line| !line.trim().is_empty())?;
        let report = code_block(report.iter().map(String::as_str), REPORT_CHARS);
        Some((format!("A long run ended with this report:\n\n{report}"), after))
    }

    /// The last of these lines, below a sentence that says which step printed them.
    fn printed_last(&self, lines: &[String]) -> String {
        let mut script = self.script.iter().filter(|line| !line.trim().is_empty());
        let what = match (script.next(), script.next()) {
            (None, _) => "What it".to_owned(),
            (Some(line), None) => format!("`{}`", quoted(line)),
            (Some(first), _) => format!("The step that begins with `{}`", quoted(first)),
        };
        let last = lines.iter().skip(lines.len().saturating_sub(LAST_LINES)).map(String::as_str);
        format!("{what} printed last:\n\n{}", code_block(last, QUOTED_CHARS))
    }
}

/// Whether the lines after a run say more than that it failed. They do not if the step ended with
/// its tests and no other error: what follows them is then from what the script does when it ends.
fn goes_on(after: &[String]) -> bool {
    let errors = after.iter().filter(|line| line.starts_with(ERROR));
    !after.iter().all(|line| only_failed(line)) && !errors.eq([TESTS_FAILED])
}

/// Whether a line after a run says no more than that it failed.
fn only_failed(line: &str) -> bool {
    line.trim().is_empty()
        || ONLY_FAILED.iter().any(|start| line.starts_with(start))
        || line.contains(" not run due to test failure (")
}

/// A run of nextest in a log.
#[derive(Default)]
struct Run<'a> {
    /// Nothing if it was stopped before it printed one.
    summary: Option<Summary>,
    /// The tests that failed at least once, by the names nextest writes: a binary and a test.
    tests: BTreeMap<&'a str, Test<'a>>,
}

/// What nextest says of a run at its end.
#[derive(Clone, Copy)]
struct Summary {
    /// How many tests it ran or, if it ran the same ones again and again, how many rounds.
    ran: u64,
    rounds: bool,
    failed: bool,
}

/// How a test failed.
#[derive(Default)]
struct Test<'a> {
    /// What it said the first time.
    said: Vec<&'a str>,
    /// How often it failed however often it was tried.
    broken: u64,
    /// How often it failed and then passed when it was tried again.
    flaky: u64,
}

/// The runs of nextest in the lines, and what follows the last. While tests run, nextest prints
/// what each one that fails says. After its summary it names each that failed, once for each round.
fn runs(lines: &[String]) -> (Vec<Run<'_>>, &[String]) {
    let mut runs: Vec<Run<'_>> = Vec::new();
    let (mut rest, mut after) = (lines, lines);
    while let [line, next @ ..] = rest {
        rest = next;
        if line.starts_with(" Nextest run ID ") {
            runs.push(Run::default());
        }
        let Some(run) = runs.last_mut() else { continue };
        if let Some(summary) = summary(line) {
            run.summary = Some(summary);
            after = rest;
        }
        let Some((word, name)) = status(line) else { continue };
        let said = rest.iter().take_while(|line| is_of_a_test(line)).count();
        let (said, next) = rest.split_at(said);
        (rest, after) = (next, next);
        if !failed(word) {
            continue;
        }
        let test = run.tests.entry(name).or_default();
        if test.said.is_empty() {
            test.said = gist(name, said);
        }
        if run.summary.is_some() {
            if word.starts_with("FLKY-FL ") || word.starts_with("FLAKY ") {
                test.flaky += 1;
            } else {
                test.broken += 1;
            }
        }
    }
    (runs, after)
}

/// What the line says of a run, if it is nextest's summary: `     Summary [  83.918s] 3618 tests
/// run: 3617 passed, 1 failed` or, of repeated tests, `     Summary [1500.018s] 18 stress run
/// iterations: 17 passed, 1 failed`.
fn summary(line: &str) -> Option<Summary> {
    let (_, text) = line.strip_prefix("     Summary [")?.split_once("] ")?;
    let (number, text) = text.split_once(' ')?;
    // `120/3618 tests run` when it was told to stop, and `3/3 stress run iterations` for a set
    // number of them.
    let ran = number.split('/').next()?.parse().ok()?;
    let failed = text.contains(" failed") || text.contains(" timed out");
    Some(Summary { ran, rounds: text.starts_with("stress run"), failed })
}

/// How a test did and its name, if the line says so: `  TRY 1 FAIL [   0.007s] [3] (───)
/// eileen-cli::it run::starts`. The first twelve columns say how, and then come the time, the
/// round when tests are repeated, how many of the tests are done, and the test.
fn status(line: &str) -> Option<(&str, &str)> {
    let (word, rest) = (line.get(..12)?, line.get(12..)?.strip_prefix(" [")?);
    let (time, rest) = rest.split_once("] ")?;
    time.trim_start_matches(['>', ' ']).strip_suffix('s')?.parse::<f64>().ok()?;
    let rest = match rest.strip_prefix('[') {
        Some(round) => round.split_once("] ")?.1,
        None => rest,
    };
    let (_, name) = rest.strip_prefix('(')?.split_once(") ")?;
    (!name.trim().is_empty()).then(|| (word.trim(), name))
}

/// Whether nextest's word is for a test, or a try of one, that failed. The words for those are many,
/// the names of signals among them, so the list is of the others.
fn failed(word: &str) -> bool {
    let word = match word.strip_prefix("TRY ") {
        Some(number) => number.split_once(' ').map_or(number, |(_, word)| word),
        None => word,
    };
    let passed = ["PASS", "LEAK", "SLOW + LEAK", "TIMEOUT-PASS", "TMPASS", "SLOW+TMPASS"];
    !passed.contains(&word) && !["SLOW", "TERMINATING", "TRMNTG", "SKIP"].contains(&word)
}

/// Whether a line after a test's status is part of what the test printed. nextest puts four columns
/// before that, under a heading for each stream. So a line as nextest writes it that a test prints,
/// as the tests of this module do, is too far right to be taken for one of this run.
fn is_of_a_test(line: &str) -> bool {
    line.trim().is_empty()
        || is_heading(line)
        || (line.starts_with("    ") && status(line).is_none() && summary(line).is_none())
}

/// Whether the line is one of the [`HEADINGS`], such as `  stderr ───`.
fn is_heading(line: &str) -> bool {
    let word = line.strip_prefix("  ").and_then(|line| line.split(' ').next());
    word.is_some_and(|word| HEADINGS.contains(&word))
}

/// What a failed test said, in a few lines: its own panics, other threads' if it has none, or else
/// the last that it printed. How it ended comes last if nextest says it.
fn gist<'a>(name: &str, said: &'a [String]) -> Vec<&'a str> {
    let test = name.split_once(' ').map_or(name, |(_, test)| test);
    let last = said.iter().rposition(|line| !line.trim().is_empty()).unwrap_or_default();
    let (said, end) = match said.split_at(last) {
        (said, [end, ..]) if end.starts_with(ENDED) => (said, Some(unindented(end))),
        _ => (said, None),
    };
    let room = SAID_LINES - end.iter().len();
    let mut panics = panics(said, &format!("    thread '{test}' "));
    if panics.is_empty() {
        panics = self::panics(said, "    thread '");
    }
    let mut gist = panics.pop().unwrap_or_else(|| {
        let own = said.iter().filter(|line| !is_the_harness(line, test));
        let mut last: Vec<&str> = own.rev().take(room).map(|line| unindented(line)).collect();
        last.reverse();
        last
    });
    // The last panic is the one that ended the test, but an earlier one is the reason when the last
    // came from a value that was dropped. So those before it are quoted as well if there is room.
    for panic in panics.iter().rev() {
        if panic.len() + gist.len() > room {
            break;
        }
        gist.splice(..0, panic.iter().copied());
    }
    gist.truncate(room);
    gist.extend(end);
    gist
}

/// The panics whose first lines begin like `thread`, each up to its backtrace.
fn panics<'a>(said: &'a [String], thread: &str) -> Vec<Vec<&'a str>> {
    let mut panics = Vec::new();
    let mut lines = said.iter().map(String::as_str).peekable();
    while let Some(line) = lines.next() {
        let Some(place) = panicked_at(line) else { continue };
        let mut panic = vec![place];
        while let Some(line) = lines.next_if(|line| !ends_a_panic(line)) {
            panic.push(unindented(line));
        }
        while panic.last().is_some_and(|line| line.is_empty()) {
            panic.pop();
        }
        if line.starts_with(thread) {
            panics.push(panic);
        }
    }
    panics
}

/// The first line of a panic from where it says the place, if the line is one.
fn panicked_at(line: &str) -> Option<&str> {
    let line = line.strip_prefix("    thread '")?;
    line.get(line.find("panicked at ")?..)
}

/// A line that a test printed, without what nextest puts before it.
fn unindented(line: &str) -> &str {
    line.strip_prefix("    ").unwrap_or(line)
}

/// Whether a line comes after a panic's message: the backtrace, a hint at one, the next panic or
/// another stream.
fn ends_a_panic(line: &str) -> bool {
    line.starts_with("    stack backtrace:")
        || line.starts_with("    note: ")
        || panicked_at(line).is_some()
        || is_heading(line)
}

/// Whether a line is the test harness's and not the test's own.
fn is_the_harness(line: &str, test: &str) -> bool {
    let word = line.trim();
    word.is_empty()
        || is_heading(line)
        || ["running 1 test", "failures:", test].contains(&word)
        || word.starts_with("test result: ")
        || word.starts_with(&format!("test {test} ... "))
}

impl Run<'_> {
    /// Whether tests explain that it failed. One that passed can have tests that passed only when
    /// they were tried again.
    fn failed(&self) -> bool {
        !self.tests.is_empty() && self.summary.is_none_or(|summary| summary.failed)
    }

    /// The tests that failed, those first that failed most often however often they were tried.
    fn describe(&self) -> String {
        let mut tests: Vec<(&str, &Test<'_>)> =
            self.tests.iter().map(|(&name, test)| (name, test)).collect();
        tests.sort_by_key(|(_, test)| std::cmp::Reverse((test.broken, test.flaky)));
        let failed = crate::count(tests.len(), "test", "tests");
        let mut parts = vec![match self.summary {
            Some(Summary { ran, rounds: true, .. }) => {
                let rounds = if ran == 1 { "round" } else { "rounds" };
                format!("{failed} failed in {} {rounds} of the same tests.\n", grouped(ran))
            }
            Some(Summary { ran, .. }) => format!("{failed} of {} failed.\n", grouped(ran)),
            None => format!("{failed} had failed when the run was stopped.\n"),
        }];
        let (quoted, others) = tests.split_at(tests.len().min(QUOTED));
        parts.extend(quoted.iter().map(|(name, test)| quote(&self.how(name, test), &test.said)));
        let (named, more) = others.split_at(others.len().min(NAMED));
        let mut list: Vec<String> =
            named.iter().map(|(name, test)| format!("- {}\n", self.how(name, test))).collect();
        if !more.is_empty() {
            list.push(format!("- and {} more, which the log names\n", more.len()));
        }
        parts.extend((!list.is_empty()).then(|| list.concat()));
        parts.join("\n")
    }

    /// Which test failed and how often.
    fn how(&self, name: &str, test: &Test<'_>) -> String {
        let name = quoted(name);
        let Test { broken, flaky, .. } = *test;
        let rounds = self.summary.filter(|summary| summary.rounds).map(|summary| summary.ran);
        match (rounds, broken + flaky) {
            // nextest does not name them again after a summary when it was interrupted.
            (_, 0) => format!("`{name}` failed"),
            (Some(rounds), _) if broken == rounds => format!("`{name}` failed in every round"),
            (Some(rounds), failed) => {
                let again = match (broken, flaky) {
                    (_, 0) => String::new(),
                    (0, _) => ", and passed when it was tried again".to_owned(),
                    _ => {
                        let some = grouped(flaky);
                        format!(", and passed in {some} of them when it was tried again")
                    }
                };
                let (some, all) = (grouped(failed), grouped(rounds));
                format!("`{name}` failed in {some} of {all} rounds{again}")
            }
            (None, _) if flaky > 0 => {
                format!("`{name}` failed, and passed when it was tried again")
            }
            (None, _) => format!("`{name}` failed"),
        }
    }
}

/// A sentence on a test and what the test said.
pub(crate) fn quote<T: AsRef<str>>(sentence: &str, said: &[T]) -> String {
    if said.is_empty() {
        return format!("{sentence}. The log does not show what it said.\n");
    }
    format!("{sentence}:\n\n{}", code_block(said.iter().map(AsRef::as_ref), QUOTED_CHARS))
}

#[cfg(test)]
mod tests;
