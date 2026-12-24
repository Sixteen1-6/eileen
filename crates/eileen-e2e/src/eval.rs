//! Judging how well Eileen does her job, not whether her code is right: the evaluation framework
//! of BUILD.md section 4.9 (decision D87). It starts with the question the learning loop needs
//! first: does a skill beat doing the same job without it?
//!
//! A [`suite`] says what to compare and what it may spend. [`plan`] lists every run before the
//! first one starts, [`run`] does them through a driver, [`judge`] pairs them up and gives each
//! skill a [`Verdict`], and [`report`] says it in words. The one driver so far is [`standin`],
//! which plays scripted answers. Nothing here starts a process, reads a clock or calls a model,
//! so the same answers always give the same report.
//!
//! # Prior art, read on 2026-12-23
//!
//! - Pi, `packages/evals/src/{plan,report}.ts` at `cd51c3b9`: every run planned before the first,
//!   arms in pairs, a missing measurement kept missing. It reports the plain difference with no
//!   test, and with one repeat always runs the same arm first. Here a difference must be more
//!   than luck, and the first arm alternates over cases too.
//! - Harbor, `models/trial/error_policy.py` at `40e94249`: which errors leave a valid score. An
//!   agent's own timeout does, a rate limit does not. [`Outcome`] keeps that line.
//! - tau2-bench, `metrics/agent_metrics.py` at `9daa383b`: the pass^k estimator.
//! - Inspect, `scorer/_metrics/std.py` at `1d5d48b3`: errors grouped by cluster. The cluster here
//!   is the case, and the test is exact, since these runs are few.

mod compare;
pub mod report;
pub mod run;
mod skill;
pub mod standin;
pub mod stats;
pub mod suite;

#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;

use serde::Deserialize;

pub use compare::{Change, Comparison, LostPair, LostReason};
pub use skill::{CostKind, SkillReport, SkillRuns, UnprovenReason, Verdict, cases_needed, judge};

/// Which side of a comparison a run is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arm {
    /// The job done without the skill: the baseline.
    Without,
    /// The same job with the skill.
    With,
}

/// One planned run.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Trial {
    /// The case: one request with its own slot values.
    pub case: String,
    /// Which repeat of the case, from 0.
    pub repeat: u16,
    /// The side it is on.
    pub arm: Arm,
}

/// How a run ended. Only the first two are results; the others are never a pass, a fail or a tie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Every expectation held.
    Passed,
    /// An expectation failed. Running out of its own time or turns counts here, or a skill that
    /// makes Eileen loop would look harmless.
    Failed,
    /// The machine, the network, a usage limit or the runner broke, not Eileen.
    InfraError,
    /// It ran, and no valid grade came back.
    Ungraded,
}

/// What a run cost. `None` is "not measured", which is never read as zero.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cost {
    /// Model turns.
    pub turns: Option<u32>,
    /// Tokens in and out, in thousands rounded up.
    pub kilotokens: Option<u32>,
}

/// One finished run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResult {
    /// The planned run this is the result of.
    pub trial: Trial,
    /// How it ended.
    pub outcome: Outcome,
    /// What it cost.
    pub cost: Cost,
}

/// Every run of `cases`, `repeats` times on each arm, in the order to run them. The two arms of a
/// pair are neighbours, and the arm that goes first alternates over cases and over repeats, so a
/// warm cache or a busy hour favours neither.
#[must_use]
pub fn plan(cases: &[String], repeats: u16) -> Vec<Trial> {
    let mut trials = Vec::new();
    for repeat in 0..repeats {
        let mut without_first = repeat % 2 == 0;
        for case in cases {
            let arms =
                if without_first { [Arm::Without, Arm::With] } else { [Arm::With, Arm::Without] };
            trials.extend(arms.map(|arm| Trial { case: case.clone(), repeat, arm }));
            without_first = !without_first;
        }
    }
    trials
}
