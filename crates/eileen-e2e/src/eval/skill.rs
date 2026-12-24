//! Does a skill earn its place? Skills an agent writes for itself can do worse than no skill, so
//! counting a skill's successes cannot show that it helps. Only the same jobs without it can.

use serde::Deserialize;

use super::compare::Comparison;
use super::stats::{self, ALPHA, Tail};
use super::{Cost, RunResult, Trial};

/// The smallest change in cost worth acting on, as a share of the dearer arm.
const WORTH_IT: f64 = 0.10;

/// At most one pair in this many may be lost.
const LOST_ONE_IN: usize = 10;

/// Which cost a suite judges by. It is declared before the run: choosing the better looking one
/// afterwards would be choosing the answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CostKind {
    /// Model turns.
    #[default]
    Turns,
    /// Tokens in and out.
    Tokens,
}

impl CostKind {
    const fn read(self) -> fn(&Cost) -> Option<u32> {
        match self {
            Self::Turns => |cost| cost.turns,
            Self::Tokens => |cost| cost.kilotokens,
        }
    }
}

/// One skill's planned runs and their results.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRuns {
    /// The skill.
    pub skill: String,
    /// Every run planned for it, from [`super::plan`].
    pub planned: Vec<Trial>,
    /// The results that came back, in any order.
    pub results: Vec<RunResult>,
}

/// Whether a skill beats doing the job without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// It passes more often, or costs clearly less without passing less often.
    Helps,
    /// It passes less often, or costs clearly more without passing more often.
    Hurts,
    /// A saving worth having is ruled out, and it does not pass more often.
    NoGain,
    /// Not known yet, and why.
    Unproven(UnprovenReason),
}

/// Why a skill has no verdict yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnprovenReason {
    /// Too few cases for any result to be more than luck.
    TooFewCases {
        /// Cases with a pair that counts.
        have: usize,
        /// Cases it takes.
        need: usize,
    },
    /// More than one pair in ten gave no result, and those may not be a fair sample.
    TooManyLost,
    /// Success and cost point in opposite directions.
    Mixed,
    /// The runs fit both a gain and none.
    NotClear,
}

/// One skill's verdict and what it rests on.
#[derive(Debug, Clone, PartialEq)]
pub struct SkillReport {
    /// The skill.
    pub skill: String,
    /// The verdict.
    pub verdict: Verdict,
    /// The two arms.
    pub comparison: Comparison,
    /// The chance that the change in success is luck, corrected for every question of the run.
    pub success_chance: f64,
    /// The chance that the change in cost is luck, corrected the same way.
    pub cost_chance: f64,
    /// About the smallest change in success rate these runs could have shown.
    pub detectable: Option<f64>,
}

/// How many cases it takes before a run that judges `skills` skills at once can prove anything:
/// even when every case points the same way, `n` of them have a chance of 2 in 2^n, and each
/// skill asks two questions.
#[must_use]
pub fn cases_needed(skills: usize) -> usize {
    let questions = f64::from(u32::try_from(skills.max(1)).unwrap_or(u32::MAX)) * 2.0;
    let mut cases = 1_usize;
    let mut chance = 1.0_f64;
    while chance * questions > ALPHA {
        chance /= 2.0;
        cases = cases.saturating_add(1);
    }
    cases
}

/// Judges every skill of one run together, so that asking about many skills does not turn up a
/// winner by luck.
#[must_use]
pub fn judge(skills: &[SkillRuns], cost: CostKind) -> Vec<SkillReport> {
    let compared: Vec<Comparison> = skills
        .iter()
        .map(|runs| Comparison::of(&runs.planned, &runs.results, cost.read()))
        .collect();
    let chances: Vec<f64> = compared
        .iter()
        .flat_map(|comparison| {
            [&comparison.success, &comparison.cost]
                .map(|change| change.as_ref().map_or(1.0, |change| change.chance))
        })
        .collect();
    // Moved up by the saving worth having, a mean above zero says that saving is not there.
    let no_saving: Vec<f64> = compared
        .iter()
        .map(|comparison| {
            comparison.cost.as_ref().map_or(1.0, |change| {
                let moved: Vec<f64> = change.per_case.iter().map(|c| c + WORTH_IT).collect();
                stats::sign_flip(&moved, Tail::Greater)
            })
        })
        .collect();
    let chances = stats::holm(&chances);
    let no_saving = stats::holm(&no_saving);
    let need = cases_needed(skills.len());
    skills
        .iter()
        .zip(compared)
        .zip(chances.as_chunks::<2>().0.iter().zip(no_saving))
        .map(|((runs, comparison), (&[success_chance, cost_chance], no_saving))| {
            let verdict =
                verdict(&comparison, success_chance, cost_chance, no_saving < ALPHA, need);
            SkillReport {
                skill: runs.skill.clone(),
                verdict,
                detectable: detectable(&comparison),
                comparison,
                success_chance,
                cost_chance,
            }
        })
        .collect()
}

/// The rule of BUILD.md section 4.9's table.
fn verdict(
    comparison: &Comparison,
    success_chance: f64,
    cost_chance: f64,
    no_saving: bool,
    need: usize,
) -> Verdict {
    if comparison.lost.len().saturating_mul(LOST_ONE_IN) > comparison.planned {
        return Verdict::Unproven(UnprovenReason::TooManyLost);
    }
    let have = comparison.success.as_ref().map_or(0, super::Change::cases);
    if have < need {
        return Verdict::Unproven(UnprovenReason::TooFewCases { have, need });
    }
    let success = comparison.success.as_ref().map_or(0.0, |change| change.mean);
    let cost = comparison.cost.as_ref().map_or(0.0, |change| change.mean);
    let sure = success_chance < ALPHA;
    let cheaper = cost_chance < ALPHA && cost <= -WORTH_IT;
    let dearer = cost_chance < ALPHA && cost >= WORTH_IT;
    if sure && success < 0.0 {
        Verdict::Hurts
    } else if sure && success > 0.0 {
        if dearer { Verdict::Unproven(UnprovenReason::Mixed) } else { Verdict::Helps }
    } else if cheaper {
        if success < 0.0 { Verdict::Unproven(UnprovenReason::Mixed) } else { Verdict::Helps }
    } else if dearer {
        if success > 0.0 { Verdict::Unproven(UnprovenReason::Mixed) } else { Verdict::Hurts }
    } else if no_saving && success <= 0.0 {
        Verdict::NoGain
    } else {
        Verdict::Unproven(UnprovenReason::NotClear)
    }
}

/// The smallest change in success these runs could have shown, from the pairs that count.
fn detectable(comparison: &Comparison) -> Option<f64> {
    let cases = u32::try_from(comparison.success.as_ref()?.cases()).ok()?;
    let pairs = u32::try_from(comparison.planned.checked_sub(comparison.lost.len())?).ok()?;
    let rate = f64::midpoint(comparison.success_without?, comparison.success_with?);
    stats::detectable(cases, pairs.checked_div(cases)?, rate)
}
