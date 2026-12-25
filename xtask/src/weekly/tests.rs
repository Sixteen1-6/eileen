//! The report on a repository that lives in memory.

use serde_json::{Value, json};

use super::mutants::tests::{caught, missed};
use super::{SLOW_TITLE, mutants, report};
use crate::github::tests::{Fake, RUN, WEB};
use crate::github::text;
use crate::repo::mem::ScratchGit;

/// What the report says when the checks are fast enough.
fn fast(runs: u64, half: &str, most: &str) -> String {
    format!(
        "of the {runs} runs of CI for pull requests this week, half took at most {half} minutes, \
         and one in ten more than {most} minutes"
    )
}

/// Reports and expects no problem.
fn told(fake: &mut Fake) -> String {
    let mut told: Vec<String> = report(fake, RUN, None).into_iter().map(Result::unwrap).collect();
    told.pop().unwrap()
}

/// The time so many seconds after ten o'clock on the day before the weekly run.
fn at(seconds: u64) -> Value {
    json!(format!("2026-12-23T10:{:02}:{:02}Z", seconds / 60, seconds % 60))
}

/// Adds a run of CI for a pull request that took so long, and whose job `last` ended last. That job
/// waited 7 minutes for its runner if the id is odd, and 2 if it is even.
fn checks(fake: &mut Fake, id: u64, seconds: u64, last: &str) {
    let green = if id.is_multiple_of(2) { "all-green" } else { "draft-green" };
    let jobs =
        [("hygiene", "success"), (last, "success"), ("prune", "skipped"), (green, "success")];
    fake.run(id, "ci.yml", "pull_request", "2026-12-23T10:00:00Z", &jobs);
    fake.runs[0]["run_started_at"] = at(0);
    fake.runs[0]["updated_at"] = at(seconds);
    let end = [seconds - 5, seconds - 3, seconds];
    let waited = if id.is_multiple_of(2) { 130 } else { 430 };
    // The first starts after the one that ends last.
    let times = [[0, 440, 500], [0, waited, seconds - 5], end, end];
    for (job, [created, started, completed]) in
        fake.jobs.get_mut(&id).unwrap().iter_mut().zip(times)
    {
        job["created_at"] = at(created);
        job["started_at"] = at(started);
        job["completed_at"] = at(completed);
    }
}

#[test]
fn checks_that_half_wait_a_quarter_of_an_hour_for_are_fast_enough() {
    let mut fake = Fake::after(&[]);
    assert_eq!(told(&mut fake), "no run of CI for a pull request ended this week");
    checks(&mut fake, 1, 9 * 60 + 1, "logic-linux");
    assert_eq!(told(&mut fake), fast(1, "10", "9"), "both are true");
    checks(&mut fake, 2, 15 * 60, "logic-linux");
    checks(&mut fake, 3, 40 * 60, "logic-linux");
    assert_eq!(told(&mut fake), fast(3, "15", "40"));
    assert_eq!(fake.told(), []);
    checks(&mut fake, 4, 15 * 60 + 1, "logic-linux");
    checks(&mut fake, 5, 15 * 60 + 1, "logic-linux");
    assert_eq!(told(&mut fake), format!("opened \"{SLOW_TITLE}\""));
    assert!(text(&fake.issues[0], "body").contains("\n\nIn the 5 runs in the middle, "));
}

#[test]
fn slow_checks_have_an_issue_that_says_what_everybody_waited_for() {
    let mut fake = Fake::after(&[]);
    for id in 1..=20_u64 {
        // A pull request can call its jobs what it likes.
        let last = match id {
            5..=14 if id.is_multiple_of(3) => "`@somebody`",
            5..=14 => "logic-linux",
            _ => "not looked at",
        };
        checks(&mut fake, id, if id < 19 { 840 + 20 * id } else { 3_000 }, last);
    }
    told(&mut fake);
    let issue = &fake.issues[0];
    assert_eq!(issue["labels"][0]["name"], "weekly");
    let expected = format!(
        "Of the 20 runs of CI for pull requests that passed or failed in the 7 days before \
         [the weekly run]({WEB}/actions/runs/900), half took more than 17 minutes, and one in ten \
         more than 20 minutes. Half should be done within 15 minutes (BUILD.md section 4.6), since \
         nobody goes on before their checks have ended.

In the 10 runs in the middle, by how long they took, the last job to end was:

- `logic-linux` in 7, [for example]({WEB}/actions/runs/13/job/131): it waited 7 minutes for a \
         runner and then ran for 11 minutes
- `'@somebody'` in 3, [for example]({WEB}/actions/runs/6/job/61): it waited 2 minutes for a \
         runner and then ran for 13 minutes

What later runs find"
    );
    assert!(text(issue, "body").starts_with(&expected), "{}", text(issue, "body"));
    assert_eq!(told(&mut fake), format!("added to #1, \"{SLOW_TITLE}\""), "a week later");
}

/// One that reached its time limit ends as cancelled.
#[test]
fn a_job_that_was_stopped_can_be_what_everybody_waited_for() {
    let mut fake = Fake::after(&[]);
    checks(&mut fake, 1, 3_000, "windows-test");
    fake.jobs.get_mut(&1).unwrap()[1]["conclusion"] = json!("cancelled");
    told(&mut fake);
    assert!(text(&fake.issues[0], "body").contains("\n- `windows-test` in 1, "));
}

#[test]
fn only_what_the_weeks_pull_requests_waited_for_counts() {
    let changes = [
        ("created_at", "2026-12-17T05:09:59Z"),
        ("created_at", "2026-12-24T05:10:01Z"),
        ("conclusion", "cancelled"),
        ("status", "in_progress"),
        ("event", "push"),
        ("path", "long.yml"),
    ];
    for (key, value) in changes {
        let mut fake = Fake::after(&[]);
        checks(&mut fake, 1, 600, "logic-linux");
        for id in [2, 3] {
            checks(&mut fake, id, 3_000, "logic-linux");
            fake.runs[0][key] = json!(value);
        }
        assert_eq!(told(&mut fake), fast(1, "10", "10"), "{key}: {value}");
    }
    for (start, end) in [("17", "success"), ("17", "failure"), ("24", "failure")] {
        let mut fake = Fake::after(&[]);
        checks(&mut fake, 1, 3_000, "logic-linux");
        fake.runs[0]["created_at"] = json!(format!("2026-12-{start}T05:10:00Z"));
        fake.runs[0]["conclusion"] = json!(end);
        assert_eq!(told(&mut fake), format!("opened \"{SLOW_TITLE}\""), "7 days, to the second");
    }
    let mut fake = Fake::after(&[]);
    checks(&mut fake, 1, 600, "logic-linux");
    fake.runs[0]["created_at"] = json!("2026-12-22T10:00:00Z");
    assert_eq!(told(&mut fake), fast(1, "10", "10"), "started again the next day");
}

/// GitHub lists no more than a thousand for one question, and the older ones decide here. Three
/// begin in the same second each time.
#[test]
fn every_run_of_a_busy_week_counts() {
    let mut fake = Fake::after(&[]);
    for id in 1_001..=3_300 {
        checks(&mut fake, id, if id <= 2_200 { 3_000 } else { 600 }, "logic-linux");
        let at = id / 3;
        fake.runs[0]["created_at"] = json!(format!("2026-12-19T{:02}:{:02}:00Z", at / 60, at % 60));
    }
    assert_eq!(told(&mut fake), format!("opened \"{SLOW_TITLE}\""));
    let said = text(&fake.issues[0], "body");
    assert!(said.starts_with("Of the 2,300 runs of CI for pull requests "), "{said}");
}

#[test]
fn what_failed_and_what_no_test_noticed_have_issues_of_their_own() {
    let jobs = [("mutants plan", "success"), ("mutants 3", "failure"), ("mutants 4", "success")];
    let mut fake = Fake::after(&jobs);
    fake.logs.insert(9001, "the tests fail without a change".to_owned());
    let kept = missed();
    let mut told = |kept: &ScratchGit| -> Vec<Result<String, String>> {
        report(&mut fake, RUN, Some(&kept.path().join("kept")))
    };
    let failed = "Weekly: mutants failed";
    let opened = |title: &str| Ok(format!("opened \"{title}\""));
    let fast = Ok("no run of CI for a pull request ended this week".to_owned());
    assert_eq!(told(&kept), [opened(failed), opened(mutants::TITLE), fast.clone()]);
    let added = Ok(format!("added to #1, \"{failed}\""));
    let noticed = "a test noticed each of 1 changes. 1,233 more have no answer: there was no time for \
                   them, their tests did not end, or their part of the run failed.";
    let noticed = Ok(noticed.to_owned());
    assert_eq!(told(&caught()), [added.clone(), noticed.clone(), fast.clone()]);
    let broken = caught();
    broken.write("kept/mutants-1/own/eileen-b/mutants.out/outcomes.json", "{");
    let broken = told(&broken);
    assert_eq!((&broken[1], &broken[3]), (&noticed, &fast));
    let part = |problem: &String| problem.replace('\\', "/").contains("/mutants-1/");
    assert!(broken[2].as_ref().is_err_and(part), "{broken:?}");
    let nothing_kept = told(&ScratchGit::new("weekly-nothing"));
    assert!(nothing_kept[1].as_ref().is_err_and(|e| e.contains("plan.json")), "{nothing_kept:?}");
    assert_eq!((&nothing_kept[0], &nothing_kept[2]), (&added, &fast));

    for issue in &fake.issues {
        assert_eq!(issue["labels"][0]["name"], "weekly");
    }
    let said = text(&fake.issues[1], "body");
    let expected =
        format!("`mutants` of [the weekly run]({WEB}/actions/runs/900) failed on `main`");
    assert!(said.starts_with(&expected) && said.contains("without a change"), "{said}");
}

#[test]
fn nothing_is_told_of_while_github_does_not_answer() {
    let mut fake = Fake::after(&[]);
    checks(&mut fake, 1, 3_000, "logic-linux");
    for down in ["actions/runs/900", "actions/workflows/ci.yml", "runs/1/jobs"] {
        fake.down = vec![down];
        let told = report(&mut fake, RUN, None).pop().unwrap();
        assert!(told.as_ref().is_err_and(|problem| problem.contains(down)), "{told:?}");
    }
    assert_eq!(fake.told(), []);
}
