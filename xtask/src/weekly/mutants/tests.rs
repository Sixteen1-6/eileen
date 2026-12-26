//! What is said of the outcomes that cargo-mutants 27.1.0 writes down.

use serde_json::{Value, json};

use super::{EVERY, Found, NAMED, OUTCOMES, OWN, PLAN, found};
use crate::github::tests::WEB;
use crate::repo::mem::ScratchGit;

const A: &str = "crates/eileen-z/src/lib.rs";
const B: &str = "crates/eileen-b/src/b.rs";

/// What came of a change to a line of a function.
fn change(file: &str, line: u64, function: &str, what: &str, summary: &str) -> Value {
    let span = json!({
        "start": { "line": line, "column": 5 }, "end": { "line": line, "column": 10 },
    });
    json!({
        "scenario": { "Mutant": {
            "name": format!("{file}:{line}:5: {what}"), "package": file.split('/').nth(1),
            "file": file, "span": span, "replacement": "", "genre": "BinaryOperator",
            "function": { "function_name": function, "return_type": "-> bool", "span": span },
        } },
        "summary": summary, "log_path": "log/a.log", "diff_path": "diff/a.diff",
        "phase_results": [],
    })
}

/// What a runner has kept of these changes, after the tests as they are.
fn outcomes(changes: &[Value]) -> String {
    let baseline = json!({ "scenario": "Baseline", "summary": "Success" });
    let all: Vec<&Value> = std::iter::once(&baseline).chain(changes).collect();
    json!({ "outcomes": all, "total_mutants": changes.len() }).to_string()
}

/// A folder with a plan of 1,234 changes, and what each runner has kept of its own ones: with the
/// tests of their crates, and with those of every crate that can notice.
fn kept(runners: &[(&[Value], &[Value])]) -> ScratchGit {
    let scratch = ScratchGit::new("mutants");
    let plan = json!({ "since": "0123456789abcdef", "changes": 1_234 });
    scratch.write(&format!("kept/{PLAN}/plan.json"), &plan.to_string());
    let crate_of = |change: &Value| change["scenario"]["Mutant"]["package"].clone();
    for (at, (own, every)) in runners.iter().enumerate() {
        for (look, changes) in [(OWN, own), (EVERY, every)] {
            for of_one in changes.chunk_by(|one, next| crate_of(one) == crate_of(next)) {
                let name = crate_of(&of_one[0]);
                let folder = format!("kept/mutants-{at}/{look}/{}", name.as_str().unwrap());
                scratch.write(&format!("{folder}/{OUTCOMES}"), &outcomes(of_one));
            }
        }
    }
    scratch
}

/// What is kept of one change, with a test that notices it and without one.
pub(in crate::weekly) fn caught() -> ScratchGit {
    kept(&[(&[change(A, 1, "a", "replace a", "CaughtMutant")], &[])])
}

pub(in crate::weekly) fn missed() -> ScratchGit {
    let missed = [change(A, 1, "a", "replace a", "MissedMutant")];
    kept(&[(&missed, &missed)])
}

fn read(kept: &ScratchGit) -> (Result<Found, String>, Vec<String>) {
    let week = json!({ "html_url": format!("{WEB}/actions/runs/900"), "head_sha": "fedcba" });
    found(&kept.path().join("kept"), &week)
}

/// The text of the issue.
fn said(runners: &[(&[Value], &[Value])]) -> String {
    match read(&kept(runners)) {
        (Ok(Found::Issue(text)), problems) if problems.is_empty() => text,
        _ => panic!("no issue, or a problem"),
    }
}

/// What is said if there is no issue.
fn why_not(kept: &ScratchGit) -> String {
    match read(kept) {
        (Ok(Found::Nothing(why)), problems) if problems.is_empty() => why,
        _ => panic!("an issue, or a problem"),
    }
}

#[test]
fn what_no_test_notices_is_told_by_crate_and_function() {
    let missed = |changes: &[Value]| -> Vec<Value> {
        changes.iter().filter(|change| change["summary"] == "MissedMutant").cloned().collect()
    };
    let one = [
        change(A, 12, "Ring::push", "replace > with >= in Ring::push", "MissedMutant"),
        change(A, 9, "Ring::push", "replace + with - in Ring::push", "MissedMutant"),
        change(A, 9, "Ring::push", "replace + with * in Ring::push", "CaughtMutant"),
        change(A, 30, "Ring::pop", "replace while in Ring::pop", "Timeout"),
        change(A, 31, "Ring::pop", "replace Ring::pop with 0", "Unviable"),
    ];
    let other = [
        change(A, 3, "new", "replace new with `x`", "MissedMutant"),
        change("crates/eileen-a/src/lib.rs", 1, "c", "replace c with ()", "CaughtMutant"),
    ];
    let mut every = missed(&other);
    // No other crate uses this one, so its own tests were all that there are.
    every.push(change(B, 7, "b", "replace b with ()", "MissedMutant"));
    let text = said(&[(&one, &missed(&one)), (&other, &every)]);
    let expected = format!(
        "[The weekly run]({WEB}/actions/runs/900) made 6 small changes to the code that `main` got \
         since `0123456789ab`, one at a time and at most one for each line, such as `>=` for `>` or \
         another return value. After 4 of them every test still passed, so none would notice such a \
         mistake either. Each asks for a test that fails with the change, or for simpler code. Two \
         kinds say nothing: what `cfg!` keeps for Windows or macOS, which does not run here, and \
         what only a doc test or a test in a desktop session checks, which do not run here either. \
         1 more did not compile. 1,227 more have no answer: there was no time for them, their tests \
         did not end, or their part of the run failed.

| Crate | Changes | Not noticed |
|---|---:|---:|
| `eileen-z` | 4 | 3 |
| `eileen-b` | 1 | 1 |
| `eileen-a` | 1 | 0 |

The artifacts `mutants-*` list all of them, in `every/<crate>/mutants.out/missed.txt`, beside their \
         diffs.

## `eileen-z`

- [`{A}:9`]({WEB}/blob/fedcba/{A}#L9): 2 of 3 here, such as `replace + with - in Ring::push`
- [`{A}:3`]({WEB}/blob/fedcba/{A}#L3): 1 of 1 here, such as `replace new with 'x'`

## `eileen-b`

- [`{B}:7`]({WEB}/blob/fedcba/{B}#L7): 1 of 1 here, such as `replace b with ()`
"
    );
    assert_eq!(text, expected);
}

/// `eileen-core` is tested in the simulator, for one.
#[test]
fn only_what_no_crate_that_could_notice_does_counts() {
    let own = [
        change(A, 1, "a", "a test elsewhere fails", "MissedMutant"),
        change(A, 2, "a", "the tests elsewhere do not end", "MissedMutant"),
        change(A, 3, "a", "another crate no longer compiles", "MissedMutant"),
        change(A, 4, "a", "no time was left", "MissedMutant"),
        change(A, 5, "a", "still not noticed", "MissedMutant"),
    ];
    let again = |at: usize, summary: &str| {
        let mut again = own[at].clone();
        again["summary"] = json!(summary);
        again
    };
    let every = [
        again(0, "CaughtMutant"),
        again(1, "Timeout"),
        again(2, "Unviable"),
        again(4, "MissedMutant"),
    ];
    let rest = " 1 more did not compile. 2 more went unnoticed by the tests of their own crate and \
                were not tried with the others. ";
    let text = said(&[(&own, &every)]);
    assert!(text.contains(" made 2 small changes "), "{text}");
    assert!(text.contains(&format!("{rest}1,229 more have no answer: ")), "{text}");
    assert!(text.contains("\n| `eileen-z` | 2 | 1 |\n"), "{text}");
    assert!(text.contains(": 1 of 2 here, such as `still not noticed`\n"), "{text}");

    let why = why_not(&kept(&[(&own[..4], &every[..3])]));
    assert!(
        why.starts_with(&format!("a test noticed each of 1 changes.{rest}1,230 more")),
        "{why}"
    );
}

#[test]
fn the_functions_with_the_most_are_named_and_the_rest_counted() {
    let mut missed = Vec::new();
    for function in 1..=NAMED as u64 + 2 {
        for line in 0..function {
            let name = format!("f{function}");
            missed.push(change(A, function * 100 + line, &name, "replace x", "MissedMutant"));
        }
    }
    let text = said(&[(&missed, &missed)]);
    let (_, named) = text.split_once("\n## `eileen-z`\n\n").unwrap();
    let lines: Vec<&str> = named.lines().collect();
    assert_eq!(lines.len(), NAMED + 1, "{named}");
    assert!(lines[0].starts_with(&format!("- [`{A}:900`]")), "{named}");
    assert!(lines[0].contains(": 9 of 9 here, "), "{named}");
    assert!(lines[NAMED - 1].contains(": 3 of 3 here, "), "{named}");
    assert_eq!(lines[NAMED], "- 2 more functions");
}

#[test]
fn a_run_that_got_to_everything_does_not_speak_of_more() {
    let kept = missed();
    kept.write(
        &format!("kept/{PLAN}/plan.json"),
        &json!({ "since": "abc", "changes": 1 }).to_string(),
    );
    let (Ok(Found::Issue(text)), _) = read(&kept) else { panic!("no issue") };
    assert!(text.contains(", which do not run here either.\n\n| Crate |"), "{text}");
}

/// The job of a part that failed or did not begin has an issue of its own.
#[test]
fn what_a_runner_has_not_kept_has_no_answer() {
    let kept = caught();
    let expected = |made, left| {
        format!(
            "a test noticed each of {made} changes. {left} have no answer: there was no time for \
             them, their tests did not end, or their part of the run failed."
        )
    };
    assert_eq!(why_not(&kept), expected(1, "1,233 more"));
    // The first run without a change was still going on, or nothing was there to try again.
    kept.write(&format!("kept/mutants-0/{EVERY}/eileen-z/changes"), "");
    std::fs::create_dir_all(kept.path().join("kept/mutants-1")).unwrap();
    assert_eq!(why_not(&kept), expected(1, "1,233 more"));
    std::fs::remove_dir_all(kept.path().join("kept/mutants-0")).unwrap();
    assert_eq!(why_not(&kept), expected(0, "1,234 more"));
}

#[test]
fn what_cannot_be_read_is_told_beside_the_rest() {
    let kept = missed();
    let file = format!("kept/mutants-1/{OWN}/eileen-b/{OUTCOMES}");
    kept.write(&file, "{");
    let (found, problems) = read(&kept);
    assert!(matches!(found, Ok(Found::Issue(_))));
    let names = |problem: &String| problem.replace('\\', "/").contains(&file);
    assert!(matches!(&problems[..], [problem] if names(problem)), "{problems:?}");

    let plan = kept.path().join("kept").join(PLAN).join("plan.json");
    std::fs::write(&plan, "{").unwrap();
    assert!(read(&kept).0.is_err_and(|problem| problem.contains("plan.json")));
    std::fs::remove_file(&plan).unwrap();
    assert!(read(&kept).0.is_err_and(|problem| problem.contains("plan.json")));
}
