//! Two arms compared over the same cases. The unit is the case: each gives one number, however
//! often it was repeated.

use std::collections::BTreeMap;

use super::stats::{self, Tail};
use super::{Arm, Cost, Outcome, RunResult, Trial};

/// A change from the arm without to the arm with, over cases.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// One number per case.
    pub(super) per_case: Vec<f64>,
    /// Their mean.
    pub mean: f64,
    /// How often chance alone would give a mean this far from zero, before any correction.
    pub chance: f64,
}

impl Change {
    fn over(per_case: Vec<f64>) -> Option<Self> {
        let mean = stats::mean(&per_case)?;
        let chance = stats::sign_flip(&per_case, Tail::Both);
        Some(Self { per_case, mean, chance })
    }

    /// How many cases it rests on.
    #[must_use]
    pub const fn cases(&self) -> usize {
        self.per_case.len()
    }
}

/// Why a planned pair gave no result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LostReason {
    /// The run never reported.
    Missing,
    /// The run reported more than once, so which one counts is anybody's guess.
    Repeated,
    /// The machine, the network, a limit or the runner broke.
    InfraError,
    /// No valid grade came back.
    Ungraded,
}

/// A planned pair that does not count, and the first arm that made it so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LostPair {
    /// The case.
    pub case: String,
    /// The repeat.
    pub repeat: u16,
    /// The arm without a result.
    pub arm: Arm,
    /// Why it has none.
    pub reason: LostReason,
}

/// Two arms over the same cases.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    /// Pairs that were planned.
    pub planned: usize,
    /// Pairs that do not count.
    pub lost: Vec<LostPair>,
    /// The mean success rate without, over cases.
    pub success_without: Option<f64>,
    /// The mean success rate with, over cases.
    pub success_with: Option<f64>,
    /// The change in success rate. `None` when no pair counts.
    pub success: Option<Change>,
    /// The change in cost over pairs where both arms passed, as a share of the dearer arm: -0.25
    /// is a quarter saved. `None` when no such pair was measured.
    pub cost: Option<Change>,
}

/// A run that counts: whether it passed, and what it cost where that was measured.
#[derive(Debug, Clone, Copy)]
struct Graded {
    passed: bool,
    cost: Option<u32>,
}

/// The one result of a planned run, or why it has none.
fn graded(
    found: Option<&Vec<&RunResult>>,
    cost: fn(&Cost) -> Option<u32>,
) -> Result<Graded, LostReason> {
    let result = match found.map(Vec::as_slice) {
        None | Some([]) => return Err(LostReason::Missing),
        Some([one]) => one,
        Some(_) => return Err(LostReason::Repeated),
    };
    let passed = match result.outcome {
        Outcome::Passed => true,
        Outcome::Failed => false,
        Outcome::InfraError => return Err(LostReason::InfraError),
        Outcome::Ungraded => return Err(LostReason::Ungraded),
    };
    Ok(Graded { passed, cost: cost(&result.cost) })
}

/// The change from `without` to `with` as a share of the dearer one, which stays defined when a
/// replayed skill needs no model turns at all.
fn share(without: f64, with: f64) -> f64 {
    let dearer = without.max(with);
    if dearer > 0.0 { (with - without) / dearer } else { 0.0 }
}

/// What one case showed.
#[derive(Debug, Default)]
struct CaseRuns {
    without: Vec<f64>,
    with: Vec<f64>,
    cost_without: Vec<f64>,
    cost_with: Vec<f64>,
}

impl Comparison {
    /// Compares the arms of `planned` by `results`, with `cost` choosing the measurement. A result
    /// for a run that was not planned is ignored.
    pub(super) fn of(
        planned: &[Trial],
        results: &[RunResult],
        cost: fn(&Cost) -> Option<u32>,
    ) -> Self {
        let mut found: BTreeMap<&Trial, Vec<&RunResult>> = BTreeMap::new();
        for result in results {
            found.entry(&result.trial).or_default().push(result);
        }
        let mut lost = Vec::new();
        let mut cases: BTreeMap<&str, CaseRuns> = BTreeMap::new();
        let mut pairs = 0_usize;
        for without in planned.iter().filter(|trial| trial.arm == Arm::Without) {
            pairs = pairs.saturating_add(1);
            let with = Trial { arm: Arm::With, ..without.clone() };
            let drop_pair = |arm, reason| LostPair {
                case: without.case.clone(),
                repeat: without.repeat,
                arm,
                reason,
            };
            let before = graded(found.get(without), cost);
            let after = graded(found.get(&with), cost);
            let (before, after) = match (before, after) {
                (Ok(before), Ok(after)) => (before, after),
                (Err(reason), _) => {
                    lost.push(drop_pair(Arm::Without, reason));
                    continue;
                }
                (Ok(_), Err(reason)) => {
                    lost.push(drop_pair(Arm::With, reason));
                    continue;
                }
            };
            let runs = cases.entry(&without.case).or_default();
            runs.without.push(f64::from(u8::from(before.passed)));
            runs.with.push(f64::from(u8::from(after.passed)));
            // A failure that ends early is not a saving.
            if let (true, Some(before), Some(after)) =
                (before.passed && after.passed, before.cost, after.cost)
            {
                runs.cost_without.push(f64::from(before));
                runs.cost_with.push(f64::from(after));
            }
        }
        let rates = |side: fn(&CaseRuns) -> &[f64]| -> Vec<f64> {
            cases.values().filter_map(|runs| stats::mean(side(runs))).collect()
        };
        let without = rates(|runs| &runs.without);
        let with = rates(|runs| &runs.with);
        let success = without.iter().zip(&with).map(|(before, after)| after - before).collect();
        let costs = cases
            .values()
            .filter_map(|runs| {
                Some(share(stats::mean(&runs.cost_without)?, stats::mean(&runs.cost_with)?))
            })
            .collect();
        Self {
            planned: pairs,
            lost,
            success_without: stats::mean(&without),
            success_with: stats::mean(&with),
            success: Change::over(success),
            cost: Change::over(costs),
        }
    }
}
