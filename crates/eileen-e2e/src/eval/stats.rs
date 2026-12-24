//! The statistics of the evaluation framework. Pure functions of their arguments: the one that
//! samples does it from a fixed seed.

use eileen_stdx::rng::CoreRng;

/// The chance of a false alarm a report accepts.
pub const ALPHA: f64 = 0.05;

/// Up to this many differences the sign-flip test tries every pattern of signs (65,536 of them);
/// above it, it samples [`SAMPLES`] patterns.
const EXACT_UP_TO: usize = 16;

/// How many sign patterns a sampled test draws.
const SAMPLES: u32 = 20_000;

/// The seed of the sampled test, fixed so that the same results always give the same report.
const SEED: u64 = 0x5EED_0E7A_1000_0001;

/// The standard normal quantiles of a 95 percent interval, and of an 80 percent chance to see a
/// difference that is there.
const Z_95: f64 = 1.959_964;
const Z_POWER_80: f64 = 0.841_621;

/// Which differences count as evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tail {
    /// A mean far from zero on either side.
    Both,
    /// Only a mean above zero.
    Greater,
}

/// The chance that `k` runs of a case all pass, estimated from `passes` in `runs` as
/// C(passes, k) / C(runs, k), after tau-bench. `None` when there are fewer than `k` runs, or
/// `passes` is more than `runs`.
#[must_use]
pub fn pass_all(passes: u32, runs: u32, k: u32) -> Option<f64> {
    if k > runs || passes > runs {
        return None;
    }
    // The product stops at a zero factor when k > passes, before the subtraction could wrap.
    Some((0..k).fold(1.0, |chance, drawn| {
        chance * f64::from(passes.saturating_sub(drawn)) / f64::from(runs.saturating_sub(drawn))
    }))
}

/// The chance that at least one of `k` runs passes, estimated the same way.
#[must_use]
pub fn pass_any(passes: u32, runs: u32, k: u32) -> Option<f64> {
    pass_all(runs.checked_sub(passes)?, runs, k).map(|none| 1.0 - none)
}

/// The Wilson 95 percent interval of a rate. `None` with no runs, or more passes than runs.
#[must_use]
pub fn wilson(passes: u32, runs: u32) -> Option<(f64, f64)> {
    if runs == 0 || passes > runs {
        return None;
    }
    let n = f64::from(runs);
    let rate = f64::from(passes) / n;
    let z2 = Z_95 * Z_95;
    let middle = rate + z2 / (2.0 * n);
    let spread = Z_95 * (rate * (1.0 - rate) / n + z2 / (4.0 * n * n)).sqrt();
    let scale = 1.0 + z2 / n;
    Some((((middle - spread) / scale).max(0.0), ((middle + spread) / scale).min(1.0)))
}

/// The mean of `values`, or `None` when there are none.
#[must_use]
pub fn mean(values: &[f64]) -> Option<f64> {
    let count = u32::try_from(values.len()).ok().filter(|count| *count > 0)?;
    Some(values.iter().sum::<f64>() / f64::from(count))
}

/// The paired sign-flip test: if the two arms were the same, each case's difference would be as
/// likely to have the other sign. The result is how often chance alone gives a sum at least as
/// large as the one seen. `differences` holds one number per case, never one per run, because
/// repeats of a case are not independent. With differences of -1, 0 and 1 the two-sided test is
/// `McNemar`'s exact test. No differences at all is no evidence, 1.
#[must_use]
pub fn sign_flip(differences: &[f64], tail: Tail) -> f64 {
    let sizes: Vec<f64> = differences.iter().map(|d| d.abs()).filter(|size| *size > 0.0).collect();
    let total: f64 = sizes.iter().sum();
    // Sums that are equal on paper can differ in the last digits, depending on their order.
    let slack = total * 1e-9;
    let sum: f64 = differences.iter().sum();
    let seen = match tail {
        Tail::Both => sum.abs(),
        Tail::Greater => sum,
    };
    let extreme = |flipped: f64| match tail {
        Tail::Both => flipped.abs() >= seen - slack,
        Tail::Greater => flipped >= seen - slack,
    };
    // Bit i of a pattern makes difference i negative.
    let flipped = |pattern: u64| -> f64 {
        sizes
            .iter()
            .enumerate()
            .map(|(i, size)| if (pattern >> (i % 64)) & 1 == 1 { -size } else { *size })
            .sum()
    };
    if sizes.len() <= EXACT_UP_TO {
        let patterns = 1_u32 << sizes.len();
        let hits = (0..patterns).fold(0_u32, |hits, pattern| {
            hits.saturating_add(u32::from(extreme(flipped(u64::from(pattern)))))
        });
        return f64::from(hits) / f64::from(patterns);
    }
    let mut rng = CoreRng::from_seed(SEED);
    let hits = (0..SAMPLES).fold(0_u32, |hits, _| {
        let sum: f64 =
            sizes.iter().map(|size| if rng.next_u64() >> 63 == 1 { -size } else { *size }).sum();
        hits.saturating_add(u32::from(extreme(sum)))
    });
    // The pattern that was seen is one of the possible ones, so the chance is never zero.
    (f64::from(hits) + 1.0) / (f64::from(SAMPLES) + 1.0)
}

/// The Holm correction: each chance made larger for having asked several questions at once, in the
/// order given.
#[must_use]
pub fn holm(chances: &[f64]) -> Vec<f64> {
    let mut order: Vec<(usize, f64)> = chances.iter().copied().enumerate().collect();
    order.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut left = u32::try_from(order.len()).unwrap_or(u32::MAX);
    let mut floor = 0.0_f64;
    let mut corrected: Vec<(usize, f64)> = Vec::with_capacity(order.len());
    for (place, chance) in order {
        floor = floor.max(chance * f64::from(left)).min(1.0);
        corrected.push((place, floor));
        left = left.saturating_sub(1);
    }
    corrected.sort_by_key(|(place, _)| *place);
    corrected.into_iter().map(|(_, chance)| chance).collect()
}

/// About the smallest difference in success rate that `cases` cases with `repeats` repeats would
/// show four times in five, when `rate` of the runs pass. `None` with no runs. It is a guide and
/// not a promise: it ignores that cases differ from each other.
#[must_use]
pub fn detectable(cases: u32, repeats: u32, rate: f64) -> Option<f64> {
    let runs = f64::from(cases) * f64::from(repeats);
    // At 0 or 1 the formula would claim to see any difference, however few the runs.
    let rate = rate.clamp(0.1, 0.9);
    (runs > 0.0).then(|| ((Z_95 + Z_POWER_80) * (2.0 * rate * (1.0 - rate) / runs).sqrt()).min(1.0))
}
