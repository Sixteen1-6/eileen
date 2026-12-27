//! Suite files, `evals/<suite>.toml`: which skills to judge, on which cases, and what the run may
//! spend. Everything that decides the answer is fixed here, before the first run.

use std::collections::BTreeSet;

use serde::Deserialize;

use super::CostKind;

/// One suite. A case is the path of a scenario under `scenarios/`, which the driver reads.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    /// Its name.
    pub name: String,
    /// How often each case runs on each arm.
    pub repeats: u16,
    /// The cost it judges by.
    #[serde(default)]
    pub cost: CostKind,
    /// What one run may use. A run that hits either limit has failed.
    pub per_run: Allowance,
    /// What the whole suite may use.
    pub budget: Allowance,
    /// The skills to judge.
    pub skills: Vec<SkillCases>,
}

/// Model turns and minutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Allowance {
    /// Model turns.
    pub turns: u32,
    /// Minutes.
    pub minutes: u32,
}

/// One skill and the requests that would use it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillCases {
    /// The skill.
    pub id: String,
    /// Its cases: the same job with different slot values.
    pub cases: Vec<String>,
}

/// The most a suite can use, known before its first run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Estimate {
    /// Runs, both arms counted.
    pub runs: u64,
    /// Model turns, if every run uses all it may.
    pub turns: u64,
    /// Minutes, likewise.
    pub minutes: u64,
}

/// Why a suite cannot run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SuiteError {
    /// The file does not parse.
    #[error("the suite file is not valid: {0}")]
    Toml(String),
    /// A name holds something else than small letters, digits, `-`, `_` and `/`.
    #[error("`{0}` is not a valid name: use small letters, digits, `-`, `_` and `/`")]
    Name(String),
    /// Something is empty or zero.
    #[error("the suite has no {0}")]
    Empty(&'static str),
    /// A skill, or a case of one skill, is listed twice.
    #[error("`{0}` is listed twice")]
    Twice(String),
    /// It could spend more than its budget.
    #[error(
        "the suite could use {} turns and {} minutes in {} runs, over its budget of {} turns and \
         {} minutes: raise the budget, or cut cases or repeats",
        .worst.turns, .worst.minutes, .worst.runs, .budget.turns, .budget.minutes
    )]
    OverBudget {
        /// The most it could use.
        worst: Estimate,
        /// What it may use.
        budget: Allowance,
    },
}

impl Suite {
    /// Reads and checks a suite file. One that could overspend is refused here, before anything
    /// runs or its plan is even built.
    pub fn parse(text: &str) -> Result<Self, SuiteError> {
        let suite: Self =
            toml::from_str(text).map_err(|error| SuiteError::Toml(error.message().to_owned()))?;
        suite.check()?;
        Ok(suite)
    }

    fn check(&self) -> Result<(), SuiteError> {
        name(&self.name)?;
        for (empty, what) in [
            (self.repeats == 0, "repeats"),
            (self.skills.is_empty(), "skills"),
            (self.per_run.turns == 0 || self.per_run.minutes == 0, "allowance per run"),
        ] {
            if empty {
                return Err(SuiteError::Empty(what));
            }
        }
        let mut skills = BTreeSet::new();
        for skill in &self.skills {
            name(&skill.id)?;
            if !skills.insert(&skill.id) {
                return Err(SuiteError::Twice(skill.id.clone()));
            }
            if skill.cases.is_empty() {
                return Err(SuiteError::Empty("cases for one of its skills"));
            }
            let mut cases = BTreeSet::new();
            for case in &skill.cases {
                name(case)?;
                if !cases.insert(case) {
                    return Err(SuiteError::Twice(case.clone()));
                }
            }
        }
        let worst = self.estimate();
        if worst.turns > u64::from(self.budget.turns)
            || worst.minutes > u64::from(self.budget.minutes)
        {
            return Err(SuiteError::OverBudget { worst, budget: self.budget });
        }
        Ok(())
    }

    /// The most this suite can use.
    #[must_use]
    pub fn estimate(&self) -> Estimate {
        let cases = self.skills.iter().fold(0_u64, |sum, skill| {
            sum.saturating_add(u64::try_from(skill.cases.len()).unwrap_or(u64::MAX))
        });
        let runs = cases.saturating_mul(u64::from(self.repeats)).saturating_mul(2);
        Estimate {
            runs,
            turns: runs.saturating_mul(u64::from(self.per_run.turns)),
            minutes: runs.saturating_mul(u64::from(self.per_run.minutes)),
        }
    }
}

/// Names go into a Markdown report and, later, a file path, so they stay plain.
fn name(text: &str) -> Result<(), SuiteError> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_/".contains(c);
    if !text.is_empty() && text.chars().all(plain) {
        Ok(())
    } else {
        Err(SuiteError::Name(text.to_owned()))
    }
}
