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

use serde_json::Value;

use crate::failures;
use crate::github::{
    Found, GitHub, PAGE, Told, all, list, number, short, tell, tell_if_any, text, time,
};
use crate::report::quoted;

/// The label of the issue on the tests that fail now and then, and its title.
pub(crate) const FLAKE: &str = "flake";
const FLAKE_TITLE: &str = "Tests that fail now and then";

/// The workflow every pull request and every push to `main` runs, and the job in it that only
/// says whether the others passed.
pub(crate) const CI: &str = "ci.yml";
pub(crate) const ALL_GREEN: &str = "all-green";

/// Who writes what the workflow posts, as GitHub names the token's owner.
pub(crate) const BOT: &str = "github-actions[bot]";

/// How many days back failed runs of [`CI`] are looked for. GitHub keeps logs for longer.
const DAYS: i64 = 14;

/// Tells of the nightly run with this id and of the runs of CI on `main` before it. What cannot be
/// told of does not keep the rest from it.
pub(crate) fn report(github: &mut dyn GitHub, run: u64) -> Vec<Told> {
    let night = match github.get(&format!("actions/runs/{run}")) {
        Ok(night) => night,
        Err(problem) => return vec![Err(problem)],
    };
    let mut told = failed_parts(github, "Nightly", &night);
    let found = failures_on_main(github, &night);
    told.push(tell_if_any(github, FLAKE, FLAKE_TITLE, found));
    told
}

/// Tells of each part of a run that failed in an issue of its own. The titles of these begin with
/// the lane, `Nightly` or `Weekly`, and their label is the same in small letters.
pub(crate) fn failed_parts(github: &mut dyn GitHub, lane: &str, run: &Value) -> Vec<Told> {
    let label = lane.to_ascii_lowercase();
    let parts = match failed_jobs(github, number(run, "id")) {
        Ok(jobs) => by_part(jobs),
        Err(problem) => return vec![Err(problem)],
    };
    if parts.is_empty() {
        return vec![Ok("no part of the run failed".to_owned())];
    }
    let mut told = Vec::new();
    for (part, jobs) in parts {
        let text = part_failed(github, &label, &part, run, &jobs);
        told.push(tell(github, &label, &format!("{lane}: {part} failed"), text));
    }
    told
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

/// The jobs by the part of the run they belong to. The name of a job begins with its part's:
/// `tests on windows-latest`, or `fuzz / fuzz 1` in a workflow that the nightly one calls.
fn by_part(jobs: Vec<Job>) -> BTreeMap<String, Vec<Job>> {
    let mut parts: BTreeMap<String, Vec<Job>> = BTreeMap::new();
    for job in jobs {
        let part = job.name.split(' ').next().unwrap_or_default().to_owned();
        parts.entry(part).or_default().push(job);
    }
    parts
}

/// What an issue says of a part of a run that failed.
fn part_failed(github: &dyn GitHub, lane: &str, part: &str, run: &Value, jobs: &[Job]) -> String {
    let link = text(run, "html_url");
    let branch = quoted(text(run, "head_branch"));
    let commit = short(text(run, "head_sha"));
    let mut said =
        vec![format!("`{part}` of [the {lane} run]({link}) failed on `{branch}` at `{commit}`.\n")];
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
fn failures_on_main(github: &dyn GitHub, night: &Value) -> Result<Found, String> {
    let since = time(night, "created_at")
        .ok_or("GitHub's answer does not say when the nightly run began")?
        - DAYS * 86_400;
    let path = format!("actions/workflows/{CI}/runs?branch=main&event=push&status=failure&");
    let runs = github.get(&format!("{path}per_page={PAGE}"))?;
    let mut runs: Vec<&Value> = list(&runs, Some("workflow_runs"))
        .iter()
        .filter(|run| time(run, "created_at").is_some_and(|at| at >= since))
        .collect();
    let told = if runs.is_empty() { String::new() } else { told_of(github)? };
    runs.retain(|run| !told.contains(&format!("({})", text(run, "html_url"))));
    if runs.is_empty() {
        return Ok(Found::Nothing("no failure of CI on main is new".to_owned()));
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
    Ok(Found::Issue(said.join("\n")))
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

#[cfg(test)]
mod tests;
