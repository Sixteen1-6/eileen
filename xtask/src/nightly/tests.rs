//! The report on a repository that lives in memory and answers the way GitHub does.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{ALL_GREEN, BOT, FLAKE, FLAKE_TITLE, GitHub, NIGHTLY, number, report, text};
use crate::report::FOLLOWS;

const WEB: &str = "https://github.com/owner/eileen";

/// The id of the nightly run.
const NIGHT: u64 = 900;

/// Lists have the newest entry first, as GitHub's do.
struct Fake {
    runs: Vec<Value>,
    jobs: BTreeMap<u64, Vec<Value>>,
    logs: BTreeMap<u64, String>,
    issues: Vec<Value>,
    comments: BTreeMap<u64, Vec<Value>>,
    /// Every request whose path has one of these in it fails.
    down: Vec<&'static str>,
}

impl Fake {
    /// The repository after a night in which these jobs ended this way.
    fn after(night: &[(&str, &str)]) -> Self {
        let mut fake = Self {
            runs: Vec::new(),
            jobs: BTreeMap::new(),
            logs: BTreeMap::new(),
            issues: Vec::new(),
            comments: BTreeMap::new(),
            down: Vec::new(),
        };
        fake.run(NIGHT, "nightly.yml", "schedule", "2026-12-24T05:10:00Z", night);
        fake
    }

    /// Adds a run on `main` whose jobs, with ids from ten times its own on, ended this way.
    fn run(&mut self, id: u64, workflow: &str, event: &str, at: &str, jobs: &[(&str, &str)]) {
        let failed = jobs.iter().any(|(_, end)| *end == "failure");
        let link = format!("{WEB}/actions/runs/{id}");
        let run = json!({
            "id": id, "path": workflow, "event": event, "head_branch": "main", "created_at": at,
            "conclusion": if failed { "failure" } else { "success" },
            "head_sha": format!("{id:0>40}"), "html_url": link,
        });
        self.runs.insert(0, run);
        let jobs = (id * 10..).zip(jobs).map(|(job, (name, end))| {
            json!({
                "id": job, "name": name, "conclusion": end, "html_url": format!("{link}/job/{job}"),
            })
        });
        self.jobs.insert(id, jobs.collect());
    }

    /// Adds a failed run of CI on `main` with one job that failed, whose log this is.
    fn ci(&mut self, id: u64, day: &str, job: &str, log: &str) {
        let jobs = [(job, "failure"), ("other", "success"), (ALL_GREEN, "failure")];
        self.run(id, "ci.yml", "push", &format!("{day}T10:00:00Z"), &jobs);
        self.logs.insert(id * 10, log.to_owned());
        self.logs.insert(id * 10 + 2, "a job failed".to_owned());
    }

    fn comment(&mut self, issue: u64, login: &str, body: &str) {
        let comment = json!({ "body": body, "user": { "login": login } });
        self.comments.entry(issue).or_default().push(comment);
        let issue = self.issues.iter_mut().find(|i| number(i, "number") == issue).unwrap();
        issue["comments"] = json!(number(issue, "comments") + 1);
    }

    fn answer(&self, path: &str) -> Result<(), String> {
        match self.down.iter().find(|down| path.contains(*down)) {
            Some(down) => Err(format!("{path}: no {down} today")),
            None => Ok(()),
        }
    }

    /// The titles of the issues, the oldest first, each with how many comments it has.
    fn told(&self) -> Vec<(&str, usize)> {
        let comments = |issue| self.comments.get(&number(issue, "number")).map_or(0, Vec::len);
        self.issues.iter().rev().map(|issue| (text(issue, "title"), comments(issue))).collect()
    }

    /// Reports and expects no problem.
    fn report(&mut self) -> Vec<String> {
        let (told, problems) = report(self, NIGHT);
        assert_eq!(problems, [""; 0]);
        told
    }

    fn close(&mut self, title: &str) {
        for issue in &mut self.issues {
            if text(issue, "title") == title {
                issue["state"] = json!("closed");
            }
        }
    }
}

impl GitHub for Fake {
    fn get(&self, path: &str) -> Result<Value, String> {
        self.answer(path)?;
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let query: BTreeMap<_, _> = query.split('&').filter_map(|q| q.split_once('=')).collect();
        // What a request does not say, GitHub fills in.
        let asked = |key: &str, default| query.get(key).copied().unwrap_or(default).to_owned();
        let page = |all: Vec<&Value>| {
            let size = asked("per_page", "30").parse::<usize>().unwrap().min(100);
            let before = (asked("page", "1").parse::<usize>().unwrap() - 1) * size;
            Value::Array(all.into_iter().skip(before).take(size).cloned().collect())
        };
        let id = |id: &str| id.parse::<u64>().unwrap();
        Ok(match *path.split('/').collect::<Vec<_>>() {
            ["actions", "runs", run] => {
                self.runs.iter().find(|r| number(r, "id") == id(run)).cloned().ok_or(path)?
            }
            ["actions", "runs", run, "jobs"] => {
                json!({ "jobs": page(self.jobs.get(&id(run)).ok_or(path)?.iter().collect()) })
            }
            ["actions", "workflows", workflow, "runs"] => {
                let wanted =
                    [("branch", "head_branch"), ("event", "event"), ("status", "conclusion")];
                let runs = self.runs.iter().filter(|run| {
                    let is = |(asked_as, key): &(&str, &str)| {
                        query.get(asked_as).is_none_or(|value| text(run, key) == *value)
                    };
                    text(run, "path") == workflow && wanted.iter().all(is)
                });
                json!({ "workflow_runs": page(runs.collect()) })
            }
            ["issues"] => {
                let (state, label) = (asked("state", "open"), asked("labels", ""));
                let issues = self.issues.iter().filter(|issue| {
                    (state == "all" || text(issue, "state") == state)
                        && (label.is_empty() || issue["labels"][0]["name"] == *label)
                });
                page(issues.collect())
            }
            ["issues", issue, "comments"] => {
                page(self.comments.get(&id(issue)).into_iter().flatten().collect())
            }
            _ => return Err(format!("{path}: Not Found")),
        })
    }

    fn log(&self, job: u64) -> Result<String, String> {
        self.answer(&format!("actions/jobs/{job}/logs"))?;
        self.logs.get(&job).cloned().ok_or_else(|| format!("job `{job}` has no log"))
    }

    fn post(&mut self, path: &str, body: &Value) -> Result<(), String> {
        self.answer(&format!("POST {path}"))?;
        if path == "issues" {
            let number = self.issues.len() + 1;
            self.issues.insert(
                0,
                json!({
                    "number": number, "title": body["title"], "body": body["body"],
                    "labels": [{ "name": body["labels"][0] }], "state": "open", "comments": 0,
                    "user": { "login": BOT },
                }),
            );
            return Ok(());
        }
        let issue: u64 = path.split('/').nth(1).unwrap().parse().unwrap();
        self.comment(issue, BOT, text(body, "body"));
        Ok(())
    }
}

/// The log of a job in which the test failed with this message.
fn failing(test: &str, message: &str) -> String {
    format!(
        " Nextest run ID 1
        FAIL [   0.1s] (1/2) {test}
  stderr ───

    thread 'x' (1) panicked at src/a.rs:1:1:
    {message}

     Summary [   0.1s] 2 tests run: 1 passed, 1 failed, 0 skipped
"
    )
}

const STARTS: &str = "eileen-cli::it run::starts";

#[test]
fn a_night_that_passes_on_a_main_that_does_opens_nothing() {
    let mut fake = Fake::after(&[("tests on windows-latest", "success"), ("report", "")]);
    fake.run(1, "ci.yml", "push", "2026-12-23T10:00:00Z", &[("windows-test", "success")]);
    assert_eq!(fake.report(), ["no part of the run failed", "no failure of CI on main is new"]);
    assert_eq!(fake.told(), []);
}

#[test]
fn a_part_that_fails_has_one_issue_with_what_the_logs_of_its_jobs_say() {
    let night = [
        ("tests on ubuntu-latest", "failure"),
        ("tests on windows-latest", "cancelled"),
        ("tests on macos-15", "success"),
        ("fuzz / plan", "success"),
        ("fuzz / fuzz 1", "timed_out"),
        ("loom", "skipped"),
    ];
    let mut fake = Fake::after(&night);
    fake.logs.insert(9000, failing(STARTS, "too late"));
    fake.logs.insert(9001, "it hangs\n##[error]The operation was canceled.".to_owned());
    assert_eq!(
        fake.report()[..2],
        ["opened \"Nightly: fuzz failed\"", "opened \"Nightly: tests failed\""]
    );
    assert_eq!(fake.told(), [("Nightly: fuzz failed", 0), ("Nightly: tests failed", 0)]);

    let issue = &fake.issues[0];
    assert_eq!(issue["labels"][0]["name"], NIGHTLY);
    let expected = format!(
        "`tests` of [the nightly run]({WEB}/actions/runs/900) failed on `main` at `000000000000`.

## [tests on ubuntu-latest]({WEB}/actions/runs/900/job/9000)

1 test of 2 failed.

`{STARTS}` failed:

````text
panicked at src/a.rs:1:1:
too late
````

## [tests on windows-latest]({WEB}/actions/runs/900/job/9001)

It ran for as long as it may and was stopped.

What it printed last:

````text
it hangs
##[error]The operation was canceled.
````

What fails after this is added below."
    );
    assert!(text(issue, "body").starts_with(&expected), "{}", text(issue, "body"));
    // The log of a job is gone when its runner is.
    let lost = "## [fuzz / fuzz 1](https://github.com/owner/eileen/actions/runs/900/job/9004)\n\n\
                It ran for as long as it may and was stopped.\n\n\
                Its log could not be read: `job '9004' has no log`\n";
    assert!(text(&fake.issues[1], "body").contains(lost), "{}", text(&fake.issues[1], "body"));
}

#[test]
fn a_part_that_fails_again_adds_to_its_issue_until_that_is_closed() {
    let mut fake = Fake::after(&[("deny", "failure")]);
    fake.logs.insert(9000, "a yanked version".to_owned());
    fake.report();
    assert_eq!(fake.report()[0], "added to #1, \"Nightly: deny failed\"");
    assert_eq!(fake.told(), [("Nightly: deny failed", 1)]);
    let comment = text(&fake.comments[&1][0], "body");
    assert!(comment.contains("a yanked version") && !comment.contains("Close this"), "{comment}");

    fake.close("Nightly: deny failed");
    fake.report();
    assert_eq!(fake.told(), [("Nightly: deny failed", 1), ("Nightly: deny failed", 0)]);
}

#[test]
fn neither_a_pull_request_nor_an_issue_with_another_label_is_added_to() {
    let mut fake = Fake::after(&[("deny", "failure")]);
    let title = "Nightly: deny failed";
    for (number, label, pull) in [(1, NIGHTLY, true), (2, "question", false)] {
        let mut issue = json!({
            "number": number, "title": title, "labels": [{ "name": label }], "state": "open",
        });
        if pull {
            issue["pull_request"] = json!({});
        }
        fake.issues.insert(0, issue);
    }
    assert_eq!(fake.report()[0], format!("opened \"{title}\""));
    assert_eq!(fake.told(), [(title, 0); 3]);
}

/// What failed on `main` is told of test by test, since the same few fail again and again.
#[test]
fn the_tests_that_failed_on_main_are_gathered_in_one_issue() {
    let mut fake = Fake::after(&[("deny", "success")]);
    let two = format!("{}{}", failing("eileen-hud `idles`", "is busy"), failing(STARTS, "first"));
    fake.ci(1, "2026-12-20", "windows-test", &two);
    fake.ci(2, "2026-12-21", "hygiene", "a typo\n##[error]Process completed with exit code 1.");
    fake.ci(3, "2026-12-22", "logic-linux", &failing(STARTS, "last"));
    assert_eq!(fake.report()[1], format!("opened \"{FLAKE_TITLE}\""));

    let issue = &fake.issues[0];
    assert_eq!(issue["labels"][0]["name"], FLAKE);
    let run = |id: u64, day| format!("[`000000000000`]({WEB}/actions/runs/{id}) on 2026-12-{day}");
    let job = |id: u64, name| format!("[{name}]({WEB}/actions/runs/{}/job/{id})", id / 10);
    let expected = format!(
        "CI failed on `main` at {}, {}, {}. Most of what `main` gets passed these checks in the \
         merge queue just before, so most of what fails there fails only now and then. What fails \
         every time is broken: the queue runs no tests for a change of docs alone. To repeat a \
         test: `cargo xtask test -p <crate> -E 'test(=<test>)' --stress-count 100`.

`{STARTS}` failed in {} on 2026-12-22, {} on 2026-12-20:

````text
panicked at src/a.rs:1:1:
last
````

`eileen-hud 'idles'` failed in {} on 2026-12-20:

````text
panicked at src/a.rs:1:1:
is busy
````

## {}

What it printed last:

````text
a typo
##[error]Process completed with exit code 1.
````

What fails after this",
        run(3, 22),
        run(2, 21),
        run(1, 20),
        job(30, "logic-linux"),
        job(10, "windows-test"),
        job(10, "windows-test"),
        job(20, "hygiene"),
    );
    assert!(text(issue, "body").starts_with(&expected), "{}", text(issue, "body"));
}

#[test]
fn a_failure_on_main_is_told_of_once() {
    let mut fake = Fake::after(&[("deny", "success")]);
    fake.ci(12, "2026-12-20", "windows-test", &failing(STARTS, "too late"));
    fake.report();
    assert_eq!(fake.report()[1], "no failure of CI on main is new");
    // The next is a comment, and only on what is new. The link to 12 begins as the one to 1 does.
    fake.ci(1, "2026-12-21", "windows-test", &failing(STARTS, "too late"));
    fake.report();
    assert_eq!(fake.told(), [(FLAKE_TITLE, 1)]);
    let comment = text(&fake.comments[&1][0], "body");
    assert!(comment.contains("runs/1)") && !comment.contains("runs/12)"), "{comment}");
    // Closing the issue makes neither new again.
    fake.close(FLAKE_TITLE);
    assert_eq!(fake.report()[1], "no failure of CI on main is new");
    fake.ci(3, "2026-12-22", "windows-test", &failing(STARTS, "too late"));
    fake.report();
    assert_eq!(fake.told(), [(FLAKE_TITLE, 1), (FLAKE_TITLE, 0)]);
}

/// Anyone may comment on the issue, and a pull request can have its label.
#[test]
fn what_others_link_to_is_still_told_of() {
    let mut fake = Fake::after(&[("deny", "success")]);
    fake.ci(1, "2026-12-20", "windows-test", &failing(STARTS, "too late"));
    fake.report();
    fake.ci(2, "2026-12-21", "windows-test", &failing(STARTS, "too late"));
    let link = format!("[this one]({WEB}/actions/runs/2)");
    fake.comment(1, "somebody", &link);
    fake.issues.insert(
        0,
        json!({
            "number": 2, "title": "Wait longer", "body": link, "labels": [{ "name": FLAKE }],
            "state": "open", "comments": 0, "user": { "login": "somebody" }, "pull_request": {},
        }),
    );
    assert_eq!(fake.report()[1], format!("added to #1, \"{FLAKE_TITLE}\""));
    assert_eq!(fake.report()[1], "no failure of CI on main is new");
}

#[test]
fn only_recent_pushes_to_main_count() {
    let mut fake = Fake::after(&[("deny", "success")]);
    let failed = [("windows-test", "failure")];
    fake.run(1, "ci.yml", "push", "2026-12-10T05:09:59Z", &failed);
    fake.run(2, "ci.yml", "pull_request", "2026-12-23T10:00:00Z", &failed);
    fake.run(3, "pages.yml", "push", "2026-12-23T10:00:00Z", &failed);
    fake.run(4, "ci.yml", "push", "2026-12-23T10:00:00Z", &failed);
    fake.runs[0]["head_branch"] = json!("wp0/other");
    assert_eq!(fake.report()[1], "no failure of CI on main is new");
    fake.run(5, "ci.yml", "push", "2026-12-10T05:10:00Z", &failed);
    assert_eq!(fake.report()[1], format!("opened \"{FLAKE_TITLE}\""), "14 days, to the second");
}

#[test]
fn what_cannot_be_told_of_does_not_keep_the_rest_from_it() {
    let mut fake = Fake::after(&[("deny", "failure"), ("loom", "failure")]);
    fake.ci(1, "2026-12-20", "windows-test", &failing(STARTS, "too late"));
    fake.down = vec!["labels=nightly"];
    let (told, problems) = report(&mut fake, NIGHT);
    assert_eq!(told, [format!("opened \"{FLAKE_TITLE}\"")]);
    assert_eq!(problems.len(), 2, "one for each part: {problems:?}");
    assert!(problems[0].contains("no labels=nightly today"), "{problems:?}");
    fake.down = vec!["actions/workflows"];
    let (told, problems) = report(&mut fake, NIGHT);
    assert_eq!(told, ["opened \"Nightly: deny failed\"", "opened \"Nightly: loom failed\""]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    fake.down = vec!["POST", "runs/900/jobs"];
    fake.ci(2, "2026-12-21", "windows-test", &failing(STARTS, "too late"));
    assert_eq!(report(&mut fake, NIGHT).1.len(), 2, "neither the jobs nor the comment");
}

/// Everything would be told of again.
#[test]
fn nothing_is_told_of_while_github_does_not_say_what_has_been() {
    let mut fake = Fake::after(&[("deny", "success")]);
    for (id, day) in [(1, "2026-12-20"), (2, "2026-12-21")] {
        fake.ci(id, day, "windows-test", &failing(STARTS, "too late"));
        fake.report();
    }
    for down in ["labels=flake&state=all", "issues/1/comments?", "runs/3/jobs"] {
        fake.ci(3, "2026-12-22", "windows-test", &failing(STARTS, "too late"));
        fake.down = vec![down];
        let (told, problems) = report(&mut fake, NIGHT);
        assert_eq!(told, ["no part of the run failed"], "{down}");
        assert!(problems[0].contains(down), "{problems:?}");
        assert_eq!(fake.told(), [(FLAKE_TITLE, 1)], "{down}");
    }
}

/// As a dry run by hand does for a trial of the workflow.
#[test]
fn a_run_on_another_branch_is_told_of_as_that() {
    let mut fake = Fake::after(&[("deny", "failure")]);
    fake.runs[0]["head_branch"] = json!("wp0/`trial`");
    fake.report();
    let told = text(&fake.issues[0], "body");
    assert!(told.contains(") failed on `wp0/'trial'` at `000000000000`.\n"), "{told}");
}

#[test]
fn a_run_that_github_does_not_know_is_a_problem() {
    let mut fake = Fake::after(&[]);
    assert_eq!(report(&mut fake, 1), (Vec::new(), vec!["actions/runs/1".to_owned()]));
}

#[test]
fn lists_are_read_to_the_last_page() {
    let mut fake = Fake::after(&[("deny", "failure")]);
    fake.report();
    for number in 2..=250 {
        let labels = [json!({ "name": NIGHTLY })];
        let issue = json!({ "number": number, "title": "x", "labels": labels, "state": "open" });
        fake.issues.insert(0, issue);
    }
    assert_eq!(fake.report()[0], "added to #1, \"Nightly: deny failed\"");
}

/// Four jobs, each with as much as is said of a log.
#[test]
fn an_issue_and_a_comment_hold_what_github_takes() {
    let night = [1, 2, 3, 4].map(|n| format!("fuzz / fuzz {n}"));
    let mut fake = Fake::after(&night.each_ref().map(|job| (job.as_str(), "failure")));
    let log = format!("{FOLLOWS}a file:\n\n{}", "a line\n".repeat(9_000));
    fake.logs.extend((9000..9004).map(|job| (job, log.clone())));
    fake.report();
    fake.report();
    for told in [&fake.issues[0], &fake.comments[&1][0]] {
        let told = text(told, "body");
        assert!(told.len() < 65_536 && told.contains("[fuzz / fuzz 3]"), "{}", told.len());
        let end = "\na line\n````\n\nThere is more, which does not fit here: see the log.\n";
        assert!(told.contains(end), "{told}");
    }
}
