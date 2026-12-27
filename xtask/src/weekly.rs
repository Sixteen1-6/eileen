//! `cargo xtask weekly-report`: tells in issues, labelled `weekly`, what the weekly run found
//! (BUILD.md section 4.6). The last job of `weekly.yml` runs it.
//!
//! - Each part of the run that failed has an issue of its own, as after a night
//!   ([`crate::nightly`]).
//! - One lists the small changes to the code that no test notices ([`mutants`]).
//! - One says when half of the runs of CI for pull requests took longer than they may. Each check
//!   that is added takes a little more of everybody's time, and nobody sees it grow.

pub(crate) mod mutants;
pub(crate) mod plan;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::Value;

use crate::github::{Found, GitHub, PAGE, Told, all, list, number, tell_if_any, text, time};
use crate::nightly::{ALL_GREEN, CI, failed_parts};
use crate::report::{grouped, minutes, quoted};

/// The label of the issues.
const WEEKLY: &str = "weekly";

/// The title of the issue on how long the checks take.
const SLOW_TITLE: &str = "Pull requests wait too long for their checks";

/// The seconds that half of the runs of [`CI`] for pull requests may take.
const LIMIT: i64 = 15 * 60;

/// How many days before the weekly run count.
const DAYS: i64 = 7;

/// How many of the runs around the middle say what everybody waited for.
const LOOKED_AT: usize = 10;

/// The names of the job in [`CI`] that waits for the others, the second one on a draft.
pub(crate) const WAITS: [&str; 2] = [ALL_GREEN, "draft-green"];

/// Tells of the weekly run with this id and of the week before it. What cannot be told of does not
/// keep the rest from it. `mutants` is the folder with what the mutation run has kept.
pub(crate) fn report(github: &mut dyn GitHub, run: u64, mutants: Option<&Path>) -> Vec<Told> {
    let week = match github.get(&format!("actions/runs/{run}")) {
        Ok(week) => week,
        Err(problem) => return vec![Err(problem)],
    };
    let mut told = failed_parts(github, "Weekly", &week);
    if let Some(folder) = mutants {
        let (found, problems) = mutants::found(folder, &week);
        told.push(tell_if_any(github, WEEKLY, mutants::TITLE, found));
        told.extend(problems.into_iter().map(Err));
    }
    let found = slow_checks(github, &week);
    told.push(tell_if_any(github, WEEKLY, SLOW_TITLE, found));
    told
}

/// Whether half of the runs of CI for pull requests took too long, and what they waited for.
fn slow_checks(github: &dyn GitHub, week: &Value) -> Result<Found, String> {
    let runs = runs(github, week)?;
    let count = grouped(runs.len() as u64);
    // By nearest rank: so many percent of the runs took no longer than this one.
    let rank = |percent: usize| (runs.len() * percent).div_ceil(100).saturating_sub(1);
    let took = |percent| runs.get(rank(percent)).map_or(0, |(took, _)| *took);
    let (half, most) = (took(50), took(90));
    if runs.is_empty() {
        return Ok(Found::Nothing("no run of CI for a pull request ended this week".to_owned()));
    }
    if half <= LIMIT {
        return Ok(Found::Nothing(format!(
            "of the {count} runs of CI for pull requests this week, half took at most {}, and one in \
             ten more than {}",
            minutes(u32::try_from(half).unwrap_or_default().div_ceil(60)),
            whole(most),
        )));
    }

    // Of each job that ended last, in these runs, how long it ran, how long it had waited for a
    // runner, and its page.
    let mut last: BTreeMap<String, Vec<(i64, i64, String)>> = BTreeMap::new();
    let middle = runs.iter().skip(rank(50).saturating_sub(LOOKED_AT / 2)).take(LOOKED_AT);
    let looked_at = middle.len();
    for (_, run) in middle {
        let jobs = all(github, &format!("actions/runs/{run}/jobs?"), Some("jobs"))?;
        // GitHub ends the jobs that it skips when it likes.
        let jobs = jobs.iter().filter(|job| {
            text(job, "conclusion") != "skipped" && !WAITS.contains(&text(job, "name"))
        });
        if let Some(job) = jobs.max_by_key(|job| time(job, "completed_at")) {
            let part = |from, to| between(job, from, to).unwrap_or_default();
            last.entry(quoted(text(job, "name"))).or_default().push((
                part("started_at", "completed_at"),
                part("created_at", "started_at"),
                text(job, "html_url").to_owned(),
            ));
        }
    }
    let mut last: Vec<_> = last.into_iter().collect();
    last.sort_by_key(|(_, runs)| std::cmp::Reverse(runs.len()));
    let last: Vec<String> = last
        .into_iter()
        .map(|(name, mut runs)| {
            runs.sort_unstable();
            let (ran, waited, page) = runs.get(runs.len() / 2).cloned().unwrap_or_default();
            format!(
                "- `{name}` in {}, [for example]({page}): it waited {} for a runner and then ran \
                 for {}\n",
                runs.len(),
                whole(waited),
                whole(ran),
            )
        })
        .collect();
    Ok(Found::Issue(format!(
        "Of the {count} runs of CI for pull requests that passed or failed in the {DAYS} days before \
         [the weekly run]({}), half took more than {}, and one in ten more than {}. Half should be \
         done within {} (BUILD.md section 4.6), since nobody goes on before their checks have \
         ended.\n\nIn the {looked_at} runs in the middle, by how long they took, the last job to \
         end was:\n\n{}",
        text(week, "html_url"),
        whole(half),
        whole(most),
        whole(LIMIT),
        last.concat(),
    )))
}

/// The seconds that each run of CI for a pull request took in the days before the weekly run, with
/// its id, the shortest first. One that a newer push cancelled says nothing about how long the
/// checks take.
fn runs(github: &dyn GitHub, week: &Value) -> Result<Vec<(i64, u64)>, String> {
    let mut until = text(week, "created_at").to_owned();
    let since = time(week, "created_at")
        .ok_or("GitHub's answer does not say when the weekly run began")?
        - DAYS * 86_400;
    let (mut seen, mut runs) = (BTreeSet::new(), Vec::new());
    // Each question goes on from the oldest run in the answer before. The pages of a single one end
    // after a thousand runs, which can be fewer than a week's.
    loop {
        let path = format!(
            "actions/workflows/{CI}/runs?event=pull_request&status=completed\
             &created=%3C%3D{until}&per_page={PAGE}"
        );
        let answer = github.get(&path)?;
        let before = seen.len();
        for run in list(&answer, Some("workflow_runs")) {
            let id = number(run, "id");
            if time(run, "created_at") < Some(since) || !seen.insert(id) {
                continue;
            }
            until.clear();
            until.push_str(text(run, "created_at"));
            if matches!(text(run, "conclusion"), "success" | "failure") {
                runs.extend(between(run, "run_started_at", "updated_at").map(|took| (took, id)));
            }
        }
        if seen.len() == before {
            break;
        }
    }
    runs.sort_unstable();
    Ok(runs)
}

/// The seconds between two times that the entry holds.
fn between(entry: &Value, from: &str, to: &str) -> Option<i64> {
    Some(time(entry, to)? - time(entry, from)?)
}

/// Seconds as whole minutes, for something that took more than that.
fn whole(seconds: i64) -> String {
    minutes(u32::try_from(seconds / 60).unwrap_or_default())
}

#[cfg(test)]
mod tests;
