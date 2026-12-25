//! `cargo xtask nightly-report`: tells in issues what failed at night (BUILD.md section 4.6). The
//! last job of `nightly.yml` runs it.
//!
//! - Each part of the night that failed has an issue of its own, labelled `nightly`, with what the
//!   logs of its jobs say ([`crate::failures`]). A part that fails again adds a comment.
//! - One issue, labelled `flake`, gathers the runs of CI that failed on `main`. Most of what
//!   `main` gets passed these checks in the merge queue just before, so a test that fails there
//!   mostly fails only now and then, and has nothing to do with the pull request it hits next. A
//!   run that passes when somebody starts it again is not seen: GitHub lists it as passed.
//!
//! It keeps no record of what it has told of. A run of CI is new until this command has linked to
//! it in a `flake` issue, open or closed, so a night that is missed loses none and one that runs
//! twice repeats none. An issue is closed by whoever fixes what it tells of, never by a night that
//! passes, since most of what is found here fails only now and then. What fails after that opens a
//! new one.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::process::{Command, ExitCode};
use std::time::Duration;

use serde_json::{Value, json};

use crate::cli::NightlyReport;
use crate::deps_age::unix_seconds;
use crate::failures;
use crate::repo::bounded_output;
use crate::report::{cut, quoted};

/// The label of the issues on the parts of the nightly run.
pub(crate) const NIGHTLY: &str = "nightly";

/// The label of the issue on the tests that fail now and then, and its title.
pub(crate) const FLAKE: &str = "flake";
const FLAKE_TITLE: &str = "Tests that fail now and then";

/// The workflow every pull request and every push to `main` runs, and the job in it that only
/// says whether the others passed.
pub(crate) const CI: &str = "ci.yml";
pub(crate) const ALL_GREEN: &str = "all-green";

/// Who writes what the workflow posts, as GitHub names the token's owner.
const BOT: &str = "github-actions[bot]";

/// How many days back failed runs of [`CI`] are looked for. GitHub keeps logs for longer.
const DAYS: i64 = 14;

/// The most that is written into an issue at once. GitHub takes 65,536 characters.
const MOST_BYTES: usize = 60_000;

/// The most that GitHub lists on a page.
const PAGE: usize = 100;

/// How often GitHub is asked before it is given up, and the wait in between.
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(5);

/// How long an answer may take. A log is about a megabyte.
const ANSWER_MS: u64 = 60_000;

/// Has `gh api` hand over a log, which holds what sets colors. Versions before 2.97 do so anyway,
/// and do not know the option.
const WITH_COLORS: &str = "--allow-escape-sequences";

/// The repository on GitHub, as far as this command needs it. Paths are below the repository's.
trait GitHub {
    /// What GitHub answers for the path.
    fn get(&self, path: &str) -> Result<Value, String>;
    /// The log of a job that has ended.
    fn log(&self, job: u64) -> Result<String, String>;
    /// Creates what the body describes.
    fn post(&mut self, path: &str, body: &Value) -> Result<(), String>;
}

/// Tells of what failed. A part that cannot be told of does not keep the others from it.
pub(crate) fn main(options: &NightlyReport, out: &mut dyn Write) -> io::Result<ExitCode> {
    let help = gh(&["help", "api"]).unwrap_or_default();
    let mut github = Live {
        repo: options.repo.clone(),
        with_colors: String::from_utf8_lossy(&help).contains(WITH_COLORS),
        unsent: options.dry_run.then(Vec::new),
    };
    let (told, problems) = report(&mut github, options.run);
    for (path, body) in github.unsent.iter().flatten() {
        writeln!(out, "to {path}:\n\n{}\n\n{}", text(body, "title"), text(body, "body"))?;
    }
    for line in told.iter().chain(&problems) {
        writeln!(out, "xtask: {line}")?;
    }
    if options.dry_run {
        writeln!(out, "xtask: this was a dry run, so nothing was posted")?;
    }
    Ok(if problems.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(crate::EXIT_ERROR) })
}

/// Tells of the nightly run with this id and of the runs of CI on `main` before it. Returns what
/// it did and what it could not do.
fn report(github: &mut dyn GitHub, run: u64) -> (Vec<String>, Vec<String>) {
    let (mut told, mut problems) = (Vec::new(), Vec::new());
    let night = match github.get(&format!("actions/runs/{run}")) {
        Ok(night) => night,
        Err(problem) => return (told, vec![problem]),
    };
    let parts = failed_jobs(github, run).map(by_part);
    match parts {
        Ok(parts) if parts.is_empty() => told.push("no part of the run failed".to_owned()),
        Ok(parts) => {
            for (part, jobs) in parts {
                let text = part_failed(github, &part, &night, &jobs);
                match tell(github, NIGHTLY, &format!("Nightly: {part} failed"), text) {
                    Ok(done) => told.push(done),
                    Err(problem) => problems.push(problem),
                }
            }
        }
        Err(problem) => problems.push(problem),
    }
    match failures_on_main(github, &night) {
        Ok(None) => told.push("no failure of CI on main is new".to_owned()),
        Ok(Some(text)) => match tell(github, FLAKE, FLAKE_TITLE, text) {
            Ok(done) => told.push(done),
            Err(problem) => problems.push(problem),
        },
        Err(problem) => problems.push(problem),
    }
    (told, problems)
}

/// A job that failed.
struct Job {
    id: u64,
    name: String,
    link: String,
    stopped: bool,
}

/// The jobs of a run that failed. One that ran past its time limit counts, which GitHub calls
/// cancelled: nobody reports on a run that a person cancelled.
fn failed_jobs(github: &dyn GitHub, run: u64) -> Result<Vec<Job>, String> {
    let jobs = all(github, &format!("actions/runs/{run}/jobs?"), Some("jobs"))?;
    let failed = jobs
        .iter()
        .filter(|job| matches!(text(job, "conclusion"), "failure" | "cancelled" | "timed_out"));
    Ok(failed
        .map(|job| Job {
            id: number(job, "id"),
            name: text(job, "name").to_owned(),
            link: text(job, "html_url").to_owned(),
            stopped: text(job, "conclusion") != "failure",
        })
        .collect())
}

/// The jobs by the part of the night they belong to. The name of a job begins with its part's:
/// `tests on windows-latest`, or `fuzz / fuzz 1` in a workflow that the nightly one calls.
fn by_part(jobs: Vec<Job>) -> BTreeMap<String, Vec<Job>> {
    let mut parts: BTreeMap<String, Vec<Job>> = BTreeMap::new();
    for job in jobs {
        let part = job.name.split(' ').next().unwrap_or_default().to_owned();
        parts.entry(part).or_default().push(job);
    }
    parts
}

/// What an issue says of a part of the night that failed.
fn part_failed(github: &dyn GitHub, part: &str, night: &Value, jobs: &[Job]) -> String {
    let run = text(night, "html_url");
    let branch = quoted(text(night, "head_branch"));
    let commit = short(text(night, "head_sha"));
    let mut said =
        vec![format!("`{part}` of [the nightly run]({run}) failed on `{branch}` at `{commit}`.\n")];
    said.extend(logs(github, jobs));
    said.join("\n")
}

/// What the log of each job says, under a heading that links to the job.
fn logs(github: &dyn GitHub, jobs: &[Job]) -> impl Iterator<Item = String> {
    jobs.iter().map(move |Job { id, name, link, stopped }| {
        let said = match github.log(*id) {
            Ok(log) => failures::describe(&log),
            Err(problem) => format!("Its log could not be read: `{}`\n", quoted(&problem)),
        };
        let end = if *stopped { "It ran for as long as it may and was stopped.\n\n" } else { "" };
        format!("## [{name}]({link})\n\n{end}{said}")
    })
}

/// What failed in CI on `main` in the runs that no issue tells of yet.
fn failures_on_main(github: &dyn GitHub, night: &Value) -> Result<Option<String>, String> {
    let since = unix_seconds(text(night, "created_at"))
        .ok_or("GitHub's answer does not say when the nightly run began")?
        - DAYS * 86_400;
    let path = format!("actions/workflows/{CI}/runs?branch=main&event=push&status=failure&");
    let runs = github.get(&format!("{path}per_page={PAGE}"))?;
    let mut runs: Vec<&Value> = list(&runs, Some("workflow_runs"))
        .iter()
        .filter(|run| unix_seconds(text(run, "created_at")).is_some_and(|at| at >= since))
        .collect();
    let told = if runs.is_empty() { String::new() } else { told_of(github)? };
    runs.retain(|run| !told.contains(&format!("({})", text(run, "html_url"))));
    if runs.is_empty() {
        return Ok(None);
    }
    // GitHub lists the newest first, whose message fits today's code best.
    let mut tests: BTreeMap<String, Flake> = BTreeMap::new();
    let mut others = Vec::new();
    for run in &runs {
        for job in failed_jobs(github, number(run, "id"))? {
            if job.name == ALL_GREEN {
                continue;
            }
            let failed = github.log(job.id).map(|log| failures::tests(&log)).unwrap_or_default();
            if failed.is_empty() {
                others.push(job);
                continue;
            }
            let link = format!("[{}]({}) on {}", job.name, job.link, day(run));
            for (name, said) in failed {
                let flake = tests.entry(name).or_insert_with(|| Flake { said, links: Vec::new() });
                flake.links.push(link.clone());
            }
        }
    }
    let links: Vec<String> = runs
        .iter()
        .map(|run| {
            let commit = short(text(run, "head_sha"));
            format!("[`{commit}`]({}) on {}", text(run, "html_url"), day(run))
        })
        .collect();
    let mut said = vec![format!(
        "CI failed on `main` at {}. Most of what `main` gets passed these checks in the merge \
         queue just before, so most of what fails there fails only now and then. What fails every \
         time is broken: the queue runs no tests for a change of docs alone. To repeat a test: \
         `cargo xtask test -p <crate> -E 'test(=<test>)' --stress-count 100`.\n",
        links.join(", "),
    )];
    let mut tests: Vec<(String, Flake)> = tests.into_iter().collect();
    tests.sort_by_key(|(_, flake)| std::cmp::Reverse(flake.links.len()));
    for (name, flake) in tests {
        let sentence = format!("`{}` failed in {}", quoted(&name), flake.links.join(", "));
        said.push(failures::quote(&sentence, &flake.said));
    }
    said.extend(logs(github, &others));
    Ok(Some(said.join("\n")))
}

/// A test that failed on `main`.
struct Flake {
    /// What it said the last time.
    said: Vec<String>,
    /// The jobs it failed in, the last one first.
    links: Vec<String>,
}

/// The day a run began.
fn day(run: &Value) -> &str {
    text(run, "created_at").split('T').next().unwrap_or_default()
}

/// What this command wrote in the `flake` issues, those that are closed as well. Anyone may
/// comment on an issue, so what others link to does not count.
fn told_of(github: &dyn GitHub) -> Result<String, String> {
    let mut texts = all(github, &format!("issues?labels={FLAKE}&state=all&"), None)?;
    let commented: Vec<u64> = texts
        .iter()
        .filter(|issue| number(issue, "comments") > 0)
        .map(|issue| number(issue, "number"))
        .collect();
    for issue in commented {
        texts.extend(all(github, &format!("issues/{issue}/comments?"), None)?);
    }
    let by_bot = |entry: &&Value| entry.pointer("/user/login").is_some_and(|login| login == BOT);
    Ok(texts.iter().filter(by_bot).map(|entry| text(entry, "body")).collect())
}

/// Adds the text to the open issue of that label and title, or opens one with it. Returns what it
/// did.
fn tell(github: &mut dyn GitHub, label: &str, title: &str, body: String) -> Result<String, String> {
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
        "{body}\nWhat fails after this is added below. Close this once it is fixed: a night that \
         passes does not, since a fault can be one that shows only now and then.\n"
    );
    let issue = json!({ "title": title, "labels": [label], "body": body });
    github.post("issues", &issue)?;
    Ok(format!("opened \"{title}\""))
}

/// Every entry that GitHub lists under the path, from all pages. `path` ends where the page's
/// number goes.
fn all(github: &dyn GitHub, path: &str, key: Option<&str>) -> Result<Vec<Value>, String> {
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
fn list<'a>(answer: &'a Value, key: Option<&str>) -> &'a [Value] {
    let list = key.map_or(Some(answer), |key| answer.get(key));
    list.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn text<'a>(entry: &'a Value, key: &str) -> &'a str {
    entry.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn number(entry: &Value, key: &str) -> u64 {
    entry.get(key).and_then(Value::as_u64).unwrap_or_default()
}

/// As much of a commit's name as the reports of long runs show.
fn short(commit: &str) -> &str {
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
    /// Asks until there is an answer.
    fn ask(&self, path: &str, options: &[&str]) -> Result<Vec<u8>, String> {
        let mut tried = 1;
        loop {
            match self.api(path, options) {
                Err(_) if tried < TRIES => {
                    std::thread::sleep(PAUSE);
                    tried += 1;
                }
                answer => return answer,
            }
        }
    }

    fn api(&self, path: &str, options: &[&str]) -> Result<Vec<u8>, String> {
        let whole = format!("repos/{}/{path}", self.repo);
        gh(&[&["api", &whole], options].concat()).map_err(|problem| format!("{path}: {problem}"))
    }
}

/// Runs gh and returns what it printed.
fn gh(args: &[&str]) -> Result<Vec<u8>, String> {
    let output = bounded_output(Command::new("gh").args(args), ANSWER_MS)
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
        let file = crate::repo_root().join("target/nightly-report.json");
        std::fs::write(&file, body.to_string())
            .map_err(|error| format!("cannot write {}: {error}", file.display()))?;
        let file = file.to_string_lossy();
        self.api(path, &["--method", "POST", "--silent", "--input", &file]).map(drop)
    }
}

#[cfg(test)]
mod tests;
