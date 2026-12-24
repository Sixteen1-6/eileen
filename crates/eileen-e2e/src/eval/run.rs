//! Running a suite: every planned run in order, through a [`Driver`], within the budget.

use std::time::Duration;

use super::suite::{Allowance, Suite};
use super::{Cost, Outcome, RunResult, SkillReport, SkillRuns, Trial, judge, plan};

/// After this many broken runs in a row the rest would break too, and a usage limit is the usual
/// reason: going on would only wear it down.
const BROKEN_IN_A_ROW: u32 = 3;

/// What does one run: a stand-in, or a real Eileen.
pub trait Driver {
    /// Does `trial` of `skill`, using no more than `limit`. Hitting the limit is
    /// [`Outcome::Failed`]; anything that is not Eileen's doing is [`Outcome::InfraError`].
    fn run(&mut self, skill: &str, trial: &Trial, limit: Allowance) -> Attempt;
}

/// What came of one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempt {
    /// How it ended.
    pub outcome: Outcome,
    /// What it cost.
    pub cost: Cost,
    /// How long it took.
    pub took: Duration,
}

/// Why a suite stopped before its last run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// What was left of the budget might not have covered the next run. A checked suite only gets
    /// here when a driver lets a run go over its limit.
    Budget,
    /// Several runs in a row broke.
    Broken,
}

/// A finished suite.
#[derive(Debug, Clone, PartialEq)]
pub struct SuiteRun {
    /// One report per skill, in the suite's order.
    pub skills: Vec<SkillReport>,
    /// Runs planned.
    pub planned: usize,
    /// Runs done.
    pub done: usize,
    /// Model turns used. A run that did not say counts as all it was allowed.
    pub turns: u64,
    /// Time used.
    pub took: Duration,
    /// Why it stopped early, if it did.
    pub stopped: Option<Stopped>,
}

/// Runs `suite` and judges its skills together. Runs that were never reached are lost pairs, so a
/// suite cut short cannot pass for a whole one.
pub fn run(suite: &Suite, driver: &mut dyn Driver) -> SuiteRun {
    let mut skills: Vec<SkillRuns> = suite
        .skills
        .iter()
        .map(|skill| SkillRuns {
            skill: skill.id.clone(),
            planned: plan(&skill.cases, suite.repeats),
            results: Vec::new(),
        })
        .collect();
    let mut spent = Spent::default();
    let mut stopped = None;
    'suite: for skill in &mut skills {
        for trial in &skill.planned {
            stopped = spent.stop(suite);
            if stopped.is_some() {
                break 'suite;
            }
            let attempt = driver.run(&skill.skill, trial, suite.per_run);
            spent.add(&attempt, suite.per_run);
            skill.results.push(RunResult {
                trial: trial.clone(),
                outcome: attempt.outcome,
                cost: attempt.cost,
            });
        }
    }
    SuiteRun {
        planned: skills.iter().map(|skill| skill.planned.len()).sum(),
        done: skills.iter().map(|skill| skill.results.len()).sum(),
        skills: judge(&skills, suite.cost),
        turns: spent.turns,
        took: spent.took,
        stopped,
    }
}

#[derive(Debug, Default)]
struct Spent {
    turns: u64,
    took: Duration,
    broken_in_a_row: u32,
}

impl Spent {
    fn add(&mut self, attempt: &Attempt, limit: Allowance) {
        let turns = attempt.cost.turns.unwrap_or(limit.turns);
        self.turns = self.turns.saturating_add(u64::from(turns));
        self.took = self.took.saturating_add(attempt.took);
        self.broken_in_a_row = if attempt.outcome == Outcome::InfraError {
            self.broken_in_a_row.saturating_add(1)
        } else {
            0
        };
    }

    /// Whether the next run may start.
    fn stop(&self, suite: &Suite) -> Option<Stopped> {
        let turns = self.turns.saturating_add(u64::from(suite.per_run.turns));
        let took = self.took.saturating_add(minutes(suite.per_run.minutes));
        if self.broken_in_a_row >= BROKEN_IN_A_ROW {
            Some(Stopped::Broken)
        } else if turns > u64::from(suite.budget.turns) || took > minutes(suite.budget.minutes) {
            Some(Stopped::Budget)
        } else {
            None
        }
    }
}

fn minutes(minutes: u32) -> Duration {
    Duration::from_secs(u64::from(minutes).saturating_mul(60))
}
