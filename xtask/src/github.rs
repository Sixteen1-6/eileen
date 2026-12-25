//! What the reports on workflow runs need of GitHub: they read runs, jobs, logs and issues, and
//! tell of what they found in issues. `nightly-report` ([`crate::nightly`]) and `weekly-report`
//! ([`crate::weekly`]) are such reports.

use std::io::{self, Write};
use std::process::{Command, ExitCode};
use std::time::Duration;

use serde_json::{Value, json};

use crate::cli::RunReport;
use crate::deps_age::unix_seconds;
use crate::repo::bounded_answer;
use crate::report::cut;

/// The most that is written into an issue at once. GitHub takes 65,536 characters.
const MOST_BYTES: usize = 60_000;

/// The most that GitHub lists on a page.
pub(crate) const PAGE: usize = 100;

/// How often GitHub is asked before it is given up, and the wait in between.
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(5);

/// How long an answer may take. A log is about a megabyte.
const ANSWER_MS: u64 = 60_000;

/// Has `gh api` hand over a log, which holds what sets colors. Versions before 2.97 do so anyway,
/// and do not know the option.
const WITH_COLORS: &str = "--allow-escape-sequences";

/// The repository on GitHub, as far as a report needs it. Paths are below the repository's.
pub(crate) trait GitHub {
    /// What GitHub answers for the path.
    fn get(&self, path: &str) -> Result<Value, String>;
    /// The log of a job that has ended.
    fn log(&self, job: u64) -> Result<String, String>;
    /// Creates what the body describes.
    fn post(&mut self, path: &str, body: &Value) -> Result<(), String>;
}

/// What a report did, or what it could not do.
pub(crate) type Told = Result<String, String>;

/// Runs the report on the run that the options name, and prints what came of it.
pub(crate) fn main(
    options: &RunReport,
    report: impl FnOnce(&mut dyn GitHub, u64) -> Vec<Told>,
    out: &mut dyn Write,
) -> io::Result<ExitCode> {
    let help = gh(&["help", "api"], &[]).unwrap_or_default();
    let mut github = Live {
        repo: options.repo.clone(),
        with_colors: String::from_utf8_lossy(&help).contains(WITH_COLORS),
        unsent: options.dry_run.then(Vec::new),
    };
    let told = report(&mut github, options.run);
    for (path, body) in github.unsent.iter().flatten() {
        writeln!(out, "to {path}:\n\n{}\n\n{}", text(body, "title"), text(body, "body"))?;
    }
    let code = conclude(&told, out)?;
    if options.dry_run {
        writeln!(out, "xtask: this was a dry run, so nothing was posted")?;
    }
    Ok(code)
}

/// Says what came of a report. It fails if there was anything that it could not do.
fn conclude(told: &[Told], out: &mut dyn Write) -> io::Result<ExitCode> {
    for Ok(line) | Err(line) in told {
        writeln!(out, "xtask: {line}")?;
    }
    let failed = told.iter().any(Result::is_err);
    Ok(if failed { ExitCode::from(crate::EXIT_ERROR) } else { ExitCode::SUCCESS })
}

/// What a report has found.
pub(crate) enum Found {
    /// Something to tell of in an issue, whose text this is.
    Issue(String),
    /// Nothing to tell of, and what the report's log says instead.
    Nothing(String),
}

/// Tells of what was found, in the issue of that label and title.
pub(crate) fn tell_if_any(
    github: &mut dyn GitHub,
    label: &str,
    title: &str,
    found: Result<Found, String>,
) -> Told {
    match found? {
        Found::Issue(body) => tell(github, label, title, body),
        Found::Nothing(why) => Ok(why),
    }
}

/// Adds the text to the open issue of that label and title, or opens one with it.
pub(crate) fn tell(github: &mut dyn GitHub, label: &str, title: &str, body: String) -> Told {
    let body = cut(body, MOST_BYTES);
    let open = all(github, &format!("issues?labels={label}&state=open&"), None)?;
    // GitHub lists pull requests among the issues.
    let issue = open.iter().find(|i| text(i, "title") == title && i.get("pull_request").is_none());
    if let Some(issue) = issue {
        let number = number(issue, "number");
        github.post(&format!("issues/{number}/comments"), &json!({ "body": body }))?;
        return Ok(format!("added to #{number}, \"{title}\""));
    }
    let body = format!(
        "{body}\nWhat later runs find is added below. Close this once it is fixed: a run that finds \
         nothing does not, since a fault can be one that shows only now and then.\n"
    );
    let issue = json!({ "title": title, "labels": [label], "body": body });
    github.post("issues", &issue)?;
    Ok(format!("opened \"{title}\""))
}

/// Every entry that GitHub lists under the path, from all pages. `path` ends where the page's
/// number goes.
pub(crate) fn all(
    github: &dyn GitHub,
    path: &str,
    key: Option<&str>,
) -> Result<Vec<Value>, String> {
    let mut found = Vec::new();
    for page in 1..=PAGE {
        let answer = github.get(&format!("{path}per_page={PAGE}&page={page}"))?;
        let entries = list(&answer, key);
        found.extend(entries.iter().cloned());
        if entries.len() < PAGE {
            break;
        }
    }
    Ok(found)
}

/// The list in an answer, which some of GitHub's keep under a key.
pub(crate) fn list<'a>(answer: &'a Value, key: Option<&str>) -> &'a [Value] {
    let list = key.map_or(Some(answer), |key| answer.get(key));
    list.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

pub(crate) fn text<'a>(entry: &'a Value, key: &str) -> &'a str {
    entry.get(key).and_then(Value::as_str).unwrap_or_default()
}

pub(crate) fn number(entry: &Value, key: &str) -> u64 {
    entry.get(key).and_then(Value::as_u64).unwrap_or_default()
}

/// When something happened, in Unix seconds.
pub(crate) fn time(entry: &Value, key: &str) -> Option<i64> {
    unix_seconds(text(entry, key))
}

/// As much of a commit's name as the reports of long runs show.
pub(crate) fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

/// GitHub through its own command line, which signs in with the token in `GH_TOKEN`.
struct Live {
    /// The repository, as `<owner>/<name>`.
    repo: String,
    /// Whether this version of it knows [`WITH_COLORS`].
    with_colors: bool,
    /// In a dry run, what would have been posted, and where.
    unsent: Option<Vec<(String, Value)>>,
}

impl Live {
    fn ask(&self, path: &str, options: &[&str]) -> Result<Vec<u8>, String> {
        until_answered(|| self.api(path, options, &[]), || std::thread::sleep(PAUSE))
    }

    fn api(&self, path: &str, options: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
        let whole = format!("repos/{}/{path}", self.repo);
        let args = [&["api", &whole], options].concat();
        gh(&args, input).map_err(|problem| format!("{path}: {problem}"))
    }
}

/// Asks until there is an answer, at most [`TRIES`] times and with a pause in between.
fn until_answered(
    mut ask: impl FnMut() -> Result<Vec<u8>, String>,
    mut pause: impl FnMut(),
) -> Result<Vec<u8>, String> {
    for _ in 1..TRIES {
        if let Ok(answer) = ask() {
            return Ok(answer);
        }
        pause();
    }
    ask()
}

/// Runs gh with this on its standard input, and returns what it printed.
fn gh(args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    let output = bounded_answer(Command::new("gh").args(args), input, ANSWER_MS)
        .map_err(|error| format!("cannot run gh: {error}"))?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(error.lines().next().unwrap_or("gh failed").to_owned())
}

impl GitHub for Live {
    fn get(&self, path: &str) -> Result<Value, String> {
        let answer = self.ask(path, &[])?;
        serde_json::from_slice(&answer).map_err(|error| format!("{path}: {error}"))
    }

    fn log(&self, job: u64) -> Result<String, String> {
        let options: &[&str] = if self.with_colors { &[WITH_COLORS] } else { &[] };
        let log = self.ask(&format!("actions/jobs/{job}/logs"), options)?;
        Ok(String::from_utf8_lossy(&log).into_owned())
    }

    /// Asked once only: when an answer is lost, what it was for may have been created.
    fn post(&mut self, path: &str, body: &Value) -> Result<(), String> {
        if let Some(unsent) = &mut self.unsent {
            unsent.push((path.to_owned(), body.clone()));
            return Ok(());
        }
        let options = ["--method", "POST", "--silent", "--input", "-"];
        self.api(path, &options, body.to_string().as_bytes()).map(drop)
    }
}

#[cfg(test)]
pub(crate) mod tests;
