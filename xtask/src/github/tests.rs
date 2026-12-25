//! A repository that lives in memory and answers the way GitHub does, for the tests of the reports.

use std::collections::BTreeMap;
use std::process::ExitCode;

use serde_json::{Value, json};

use super::{GitHub, conclude, number, text, until_answered};
use crate::nightly::{ALL_GREEN, BOT};

pub(crate) const WEB: &str = "https://github.com/owner/eileen";

/// The id of the run that is reported on.
pub(crate) const RUN: u64 = 900;

/// Lists have the newest entry first, as GitHub's do.
pub(crate) struct Fake {
    pub(crate) runs: Vec<Value>,
    pub(crate) jobs: BTreeMap<u64, Vec<Value>>,
    pub(crate) logs: BTreeMap<u64, String>,
    pub(crate) issues: Vec<Value>,
    pub(crate) comments: BTreeMap<u64, Vec<Value>>,
    /// Every request whose path has one of these in it fails.
    pub(crate) down: Vec<&'static str>,
}

impl Fake {
    /// The repository after a run in which these jobs ended this way.
    pub(crate) fn after(jobs: &[(&str, &str)]) -> Self {
        let mut fake = Self {
            runs: Vec::new(),
            jobs: BTreeMap::new(),
            logs: BTreeMap::new(),
            issues: Vec::new(),
            comments: BTreeMap::new(),
            down: Vec::new(),
        };
        fake.run(RUN, "reported-on.yml", "schedule", "2026-12-24T05:10:00Z", jobs);
        fake
    }

    /// Adds a run on `main` whose jobs, with ids from ten times its own on, ended this way.
    pub(crate) fn run(
        &mut self,
        id: u64,
        workflow: &str,
        event: &str,
        at: &str,
        jobs: &[(&str, &str)],
    ) {
        let failed = jobs.iter().any(|(_, end)| *end == "failure");
        let link = format!("{WEB}/actions/runs/{id}");
        let run = json!({
            "id": id, "path": workflow, "event": event, "head_branch": "main", "created_at": at,
            "status": "completed", "conclusion": if failed { "failure" } else { "success" },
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
    pub(crate) fn ci(&mut self, id: u64, day: &str, job: &str, log: &str) {
        let jobs = [(job, "failure"), ("other", "success"), (ALL_GREEN, "failure")];
        self.run(id, "ci.yml", "push", &format!("{day}T10:00:00Z"), &jobs);
        self.logs.insert(id * 10, log.to_owned());
        self.logs.insert(id * 10 + 2, "a job failed".to_owned());
    }

    pub(crate) fn comment(&mut self, issue: u64, login: &str, body: &str) {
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
    pub(crate) fn told(&self) -> Vec<(&str, usize)> {
        let comments = |issue| self.comments.get(&number(issue, "number")).map_or(0, Vec::len);
        self.issues.iter().rev().map(|issue| (text(issue, "title"), comments(issue))).collect()
    }

    pub(crate) fn close(&mut self, title: &str) {
        for issue in &mut self.issues {
            if text(issue, "title") == title {
                issue["state"] = json!("closed");
            }
        }
    }
}

impl GitHub for Fake {
    fn get(&self, path: &str) -> Result<Value, String> {
        assert!(path.bytes().all(|byte| byte.is_ascii_graphic()), "part of a link: {path}");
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
                // How far a run is and how it ended are asked for by the same name.
                let wanted = [
                    ("branch", &["head_branch"][..]),
                    ("event", &["event"]),
                    ("status", &["status", "conclusion"]),
                ];
                let runs = self.runs.iter().filter(|run| {
                    let is = |(asked_as, keys): &(&str, &[&str])| {
                        let has = |value: &&str| keys.iter().any(|key| text(run, key) == *value);
                        query.get(asked_as).is_none_or(has)
                    };
                    let until = query.get("created").map(|at| at.strip_prefix("%3C%3D").unwrap());
                    text(run, "path") == workflow
                        && wanted.iter().all(is)
                        && until.is_none_or(|until| text(run, "created_at") <= until)
                });
                // However many there are, the pages end here.
                json!({ "workflow_runs": page(runs.take(1_000).collect()) })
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

/// One answer that is lost must not cost a night's report, nor may GitHub be asked for ever.
#[test]
fn github_is_asked_three_times_with_pauses_in_between() {
    let answered = |by_try: u8| {
        let (mut tries, mut pauses) = (0, 0);
        let ask = || {
            tries += 1;
            if tries < by_try { Err(format!("no {tries}")) } else { Ok(vec![by_try]) }
        };
        let answer = until_answered(ask, || pauses += 1);
        (answer, tries, pauses)
    };
    assert_eq!(answered(1), (Ok(vec![1]), 1, 0), "at once");
    assert_eq!(answered(3), (Ok(vec![3]), 3, 2), "at the last try");
    assert_eq!(answered(4), (Err("no 3".to_owned()), 3, 2), "too late");
}

/// The job would be green otherwise, and nobody would know that a report is missing.
#[test]
fn one_thing_that_could_not_be_told_of_fails_a_report() {
    let said = |told: &[super::Told]| {
        let mut out = Vec::new();
        let code = conclude(told, &mut out).unwrap();
        (code, String::from_utf8(out).unwrap())
    };
    let told = [Ok("told".to_owned()), Err("GitHub is down".to_owned())];
    assert_eq!(said(&told[..1]), (ExitCode::SUCCESS, "xtask: told\n".to_owned()));
    let lines = "xtask: told\nxtask: GitHub is down\n".to_owned();
    assert_eq!(said(&told), (ExitCode::from(crate::EXIT_ERROR), lines));
}
