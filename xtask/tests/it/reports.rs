//! The report on a night as `nightly.yml` starts it: the built xtask, with a stand-in for `gh` on
//! `PATH`. What the reports say is tested with a GitHub in memory (`github::tests::Fake`), so this
//! is about what lies in between: the command, what it asks of `gh` word for word, and what
//! becomes of the answers. The jobs that report run on Linux, so the stand-in is a shell script.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

/// What `gh` is asked for a new issue, whose text it gets on its standard input.
const POST: &str = "api repos/owner/eileen/issues --method POST --silent --input -";

/// A log as GitHub hands it over: with dates, and with colors where `gh` lets them through.
const LOG: &str = "2026-12-24T05:12:00.0000000Z \u{1b}[31merror\u{1b}[0m: the wheel came off\n";

/// A `gh` on the morning after a night in which one job failed, in a folder of its own. It keeps
/// what it is asked, and refuses what it has no answer for as GitHub does.
struct Gh(PathBuf);

impl Gh {
    /// `colors` is whether this version of it knows the option that leaves colors in a log.
    fn new(name: &str, colors: bool, refused: &str) -> Self {
        let colors = if colors { " --allow-escape-sequences" } else { "" };
        let night = json!({
            "id": 900, "created_at": "2026-12-24T05:10:00Z", "html_url": "https://github.com/900",
            "head_branch": "main", "head_sha": "0123456789abcdef0123456789abcdef01234567",
        });
        let jobs = json!({ "jobs": [{
            "id": 9001, "name": "tests on ubuntu-latest", "conclusion": "failure",
            "html_url": "https://github.com/900/job/9001",
        }]});
        let api = "api repos/owner/eileen";
        let list = "per_page=100&page=1";
        let answers = [
            ("help api".to_owned(), format!("FLAGS:{colors}\n")),
            (format!("{api}/actions/runs/900"), night.to_string()),
            (format!("{api}/actions/runs/900/jobs?{list}"), jobs.to_string()),
            (format!("{api}/actions/jobs/9001/logs{colors}"), LOG.to_owned()),
            (format!("{api}/issues?labels=nightly&state=open&{list}"), "[]".to_owned()),
            (POST.to_owned(), String::new()),
            (
                format!(
                    "{api}/actions/workflows/ci.yml/runs?branch=main&event=push&status=failure\
                     &per_page=100"
                ),
                json!({ "workflow_runs": [] }).to_string(),
            ),
        ];

        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("reports").join(name);
        if dir.try_exists().unwrap() {
            fs::remove_dir_all(&dir).unwrap();
        }
        fs::create_dir_all(&dir).unwrap();
        let known: Vec<String> = answers
            .iter()
            .filter(|(asked, _)| asked != refused)
            .map(|(asked, answer)| format!("'{asked}') printf %s '{answer}' ;;\n"))
            .collect();
        let script = format!(
            r#"#!/bin/sh
cd "${{0%/*}}" || exit
echo "$*" >> asked
cat >> posted
case "$*" in
{}*) echo 'gh: Forbidden (HTTP 403)' >&2; exit 1 ;;
esac
"#,
            known.concat()
        );
        fs::write(dir.join("gh"), script).unwrap();
        fs::set_permissions(dir.join("gh"), fs::Permissions::from_mode(0o755)).unwrap();
        Self(dir)
    }

    /// Reports on the night. Returns the exit code and what was printed.
    fn report(&self, options: &[&str]) -> (Option<i32>, String) {
        let path = std::env::var_os("PATH").unwrap();
        let dirs = std::iter::once(self.0.clone()).chain(std::env::split_paths(&path));
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(["nightly-report", "--repo", "owner/eileen", "--run", "900"])
            .args(options)
            .env("PATH", std::env::join_paths(dirs).unwrap())
            .output()
            .unwrap();
        (output.status.code(), String::from_utf8(output.stdout).unwrap())
    }

    /// How often it was asked for a new issue.
    fn posts(&self) -> usize {
        let asked = fs::read_to_string(self.0.join("asked")).unwrap();
        asked.lines().filter(|asked| *asked == POST).count()
    }
}

#[test]
fn a_night_that_failed_is_told_of_in_an_issue() {
    let gh = Gh::new("told", true, "");
    let told = "xtask: opened \"Nightly: tests failed\"\nxtask: no failure of CI on main is new\n";
    assert_eq!(gh.report(&[]), (Some(0), told.to_owned()));
    let issue: Value = serde_json::from_slice(&fs::read(gh.0.join("posted")).unwrap()).unwrap();
    assert_eq!(issue["title"], "Nightly: tests failed");
    assert_eq!(issue["labels"], json!(["nightly"]));
    let body = issue["body"].as_str().unwrap();
    assert!(body.contains("\nerror: the wheel came off\n"), "what the log says: {body}");
}

/// Where GitHub's answer gets lost there may be an issue, and a second one would be too many.
#[test]
fn an_issue_that_is_refused_fails_the_report_and_is_not_posted_again() {
    let gh = Gh::new("refused", true, POST);
    let told = "xtask: issues: gh: Forbidden (HTTP 403)\nxtask: no failure of CI on main is new\n";
    assert_eq!(gh.report(&[]), (Some(2), told.to_owned()));
    assert_eq!(gh.posts(), 1);
}

/// With a `gh` from before 2.97, which would refuse the option.
#[test]
fn a_dry_run_prints_the_issue_and_posts_nothing() {
    let gh = Gh::new("dry", false, POST);
    let (code, printed) = gh.report(&["--dry-run"]);
    assert_eq!(code, Some(0), "{printed}");
    assert!(printed.starts_with("to issues:\n\nNightly: tests failed\n\n"), "{printed}");
    assert!(printed.contains("\nerror: the wheel came off\n"), "what the log says: {printed}");
    assert_eq!(gh.posts(), 0);
}
