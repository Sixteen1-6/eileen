//! Tests of suites, the runner, the stand-in and the report. Every answer here is scripted.

use std::time::Duration;

use super::report::{self, Source};
use super::run::{Attempt, Driver, Stopped, run};
use super::standin::{StandIn, StandInError};
use super::suite::{Allowance, Suite, SuiteError};
use super::{Arm, Cost, Outcome, Trial, UnprovenReason, Verdict};

const SUITE: &str = include_str!("../../tests/data/learning.toml");
const ANSWERS: &str = include_str!("../../tests/data/stand-in.toml");

/// Answers from a function, and keeps what it was asked.
struct Fake<F> {
    answer: F,
    asked: Vec<(String, Trial)>,
}

impl<F: FnMut(usize, &Trial) -> Attempt> Driver for Fake<F> {
    fn run(&mut self, skill: &str, trial: &Trial, limit: Allowance) -> Attempt {
        assert_eq!(limit, Allowance { turns: 20, minutes: 5 });
        let attempt = (self.answer)(self.asked.len(), trial);
        self.asked.push((skill.to_owned(), trial.clone()));
        attempt
    }
}

fn attempt(outcome: Outcome, turns: Option<u32>, seconds: u64) -> Attempt {
    Attempt { outcome, cost: Cost { turns, kilotokens: None }, took: Duration::from_secs(seconds) }
}

fn suite() -> Suite {
    Suite::parse(SUITE).unwrap()
}

#[test]
fn a_rehearsal_runs_from_files_to_report() {
    let suite = suite();
    let mut driver = StandIn::parse(ANSWERS, &suite).unwrap();
    let done = run(&suite, &mut driver);
    assert_eq!((done.planned, done.done, done.stopped), (44, 44, None));
    let verdicts: Vec<_> = done.skills.iter().map(|skill| skill.verdict).collect();
    assert_eq!(verdicts, [Verdict::Helps, Verdict::Unproven(UnprovenReason::TooManyLost)]);
    let report = report::markdown(&suite, &done, Source::StandIn);
    for line in [
        "No model ran, so this says nothing about Eileen.",
        "44 of 44 runs done, 256 model turns, 25 min 36 s.",
        "| `play-at` | **Helps** | 100% | 100% | 77% less |",
        "| `tidy-downloads` | Unproven: too many runs gave no result |",
        "2 of 6 pairs of `tidy-downloads` do not count:",
        "- `tidy/invoices`, repeat 2: broke for a reason that is not Eileen's",
    ] {
        assert!(report.contains(line), "{line}\n---\n{report}");
    }
    assert!(!report.contains("Partial"), "{report}");
}

#[test]
fn the_preview_says_what_a_run_costs_and_cannot_prove() {
    let preview = report::preview(&suite());
    assert!(preview.contains("44 runs, at most 880 model turns and 220 minutes"), "{preview}");
    assert!(preview.contains("`tidy-downloads` has 3 cases and a verdict takes 8"), "{preview}");
}

#[test]
fn every_planned_run_is_done_once_in_order() {
    let suite = suite();
    let mut fake =
        Fake { answer: |_, _: &Trial| attempt(Outcome::Passed, Some(1), 1), asked: Vec::new() };
    let done = run(&suite, &mut fake);
    let planned: Vec<_> = suite
        .skills
        .iter()
        .flat_map(|skill| {
            super::plan(&skill.cases, suite.repeats).into_iter().map(|t| (skill.id.clone(), t))
        })
        .collect();
    assert_eq!(fake.asked, planned);
    assert_eq!((done.turns, done.took), (44, Duration::from_secs(44)));
}

#[test]
fn a_suite_that_could_overspend_is_refused() {
    let turns = SUITE.replace("turns = 1200", "turns = 879");
    let error = Suite::parse(&turns).unwrap_err();
    assert!(matches!(&error, SuiteError::OverBudget { worst, .. } if worst.turns == 880));
    assert!(error.to_string().contains("880 turns and 220 minutes in 44 runs"), "{error}");
    let minutes = SUITE.replace("minutes = 300", "minutes = 219");
    assert!(matches!(Suite::parse(&minutes), Err(SuiteError::OverBudget { .. })));
    let exact =
        SUITE.replace("turns = 1200", "turns = 880").replace("minutes = 300", "minutes = 220");
    assert!(Suite::parse(&exact).is_ok());
}

#[test]
fn broken_runs_in_a_row_stop_the_suite() {
    let suite = suite();
    let mut fake = Fake {
        answer: |n, _: &Trial| {
            let broken = n == 1 || n == 2 || n >= 6;
            attempt(if broken { Outcome::InfraError } else { Outcome::Passed }, Some(1), 1)
        },
        asked: Vec::new(),
    };
    let done = run(&suite, &mut fake);
    assert_eq!((done.done, done.stopped), (9, Some(Stopped::Broken)));
    assert!(done.skills.iter().all(|s| matches!(s.verdict, Verdict::Unproven(_))));
    let report = report::markdown(&suite, &done, Source::StandIn);
    assert!(report.contains("**Partial: it stopped early because several runs"), "{report}");
    assert!(report.contains("`tidy/pictures`, repeat 1: never ran"), "{report}");
}

#[test]
fn runs_over_their_limit_cannot_break_the_budget() {
    let suite = suite();
    for (turns, seconds) in [(Some(200), 1), (Some(1), 3000)] {
        let mut fake = Fake {
            answer: |_, _: &Trial| attempt(Outcome::Passed, turns, seconds),
            asked: Vec::new(),
        };
        let done = run(&suite, &mut fake);
        assert_eq!((done.done, done.stopped), (6, Some(Stopped::Budget)));
    }
}

#[test]
fn a_run_that_hides_its_turns_counts_as_all_it_was_allowed() {
    let mut fake =
        Fake { answer: |_, _: &Trial| attempt(Outcome::Passed, None, 1), asked: Vec::new() };
    assert_eq!(run(&suite(), &mut fake).turns, 880);
}

#[test]
fn a_suite_with_a_mistake_in_it_is_refused() {
    for (from, to, says) in [
        ("repeats = 2", "repeats = 0", "no repeats"),
        ("turns = 20,", "turns = 0,", "no allowance"),
        ("repeats = 2", "repeat = 2", "not valid"),
        ("\"tidy/pictures\", ", "\"tidy/invoices\", ", "`tidy/invoices` is listed twice"),
        ("id = \"tidy-downloads\"", "id = \"play-at\"", "`play-at` is listed twice"),
        ("\"tidy/pictures\"", "\"tidy | pictures\"", "not a valid name"),
        ("[\"tidy/pictures\", \"tidy/invoices\", \"tidy/installers\"]", "[]", "no cases"),
    ] {
        assert!(SUITE.contains(from), "{from}");
        let error = Suite::parse(&SUITE.replace(from, to)).unwrap_err().to_string();
        assert!(error.contains(says), "{to}: {error}");
    }
}

#[test]
fn a_stand_in_answers_every_run_exactly_once() {
    let suite = suite();
    let missing = ANSWERS.replacen("arm = \"with\"", "arm = \"without\"", 1);
    assert!(matches!(StandIn::parse(&missing, &suite), Err(StandInError::Twice { .. })));
    let other = ANSWERS.replacen("case = \"tidy/pictures\"", "case = \"tidy/other\"", 1);
    assert!(matches!(
        StandIn::parse(&other, &suite),
        Err(StandInError::NoAnswer { case, .. }) if case == "tidy/pictures"
    ));
    let mut driver = StandIn::parse(ANSWERS, &suite).unwrap();
    let trial = Trial { case: "play-at/15-30".to_owned(), repeat: 1, arm: Arm::With };
    let got = driver.run("play-at", &trial, suite.per_run);
    assert_eq!(got, attempt(Outcome::Passed, Some(2), 12));
}
