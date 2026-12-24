use eileen_stdx::rng::CoreRng;

use super::stats::{self, Tail};
use super::*;

fn close(got: f64, want: f64) {
    assert!((got - want).abs() < 1e-6, "got {got}, want {want}");
}

fn cases(count: usize) -> Vec<String> {
    (0..count).map(|case| format!("case-{case:02}")).collect()
}

/// The number of a case [`cases`] named.
fn number(case: &str) -> usize {
    case.strip_prefix("case-").unwrap().parse().unwrap()
}

/// A stand-in for real runs of one skill: `run` says how each planned run ended and how many
/// turns it took.
fn skill(
    name: &str,
    count: usize,
    repeats: u16,
    mut run: impl FnMut(&Trial) -> (Outcome, u32),
) -> SkillRuns {
    let planned = plan(&cases(count), repeats);
    let results = planned
        .iter()
        .map(|trial| {
            let (outcome, turns) = run(trial);
            let cost = Cost { turns: Some(turns), kilotokens: None };
            RunResult { trial: trial.clone(), outcome, cost }
        })
        .collect();
    SkillRuns { skill: name.to_owned(), planned, results }
}

fn verdict_of(runs: SkillRuns) -> Verdict {
    judge(&[runs], CostKind::Turns)[0].verdict
}

/// Turns that differ a little from case to case, as real ones do.
fn wobble(trial: &Trial) -> u32 {
    trial.case.bytes().map(u32::from).sum::<u32>() % 3
}

#[test]
fn a_plan_holds_every_run_once_and_shares_out_who_goes_first() {
    let trials = plan(&cases(4), 2);
    assert_eq!(trials.len(), 16, "four cases, two repeats, two arms");
    let mut first_without = 0;
    for pair in trials.chunks(2) {
        assert_eq!((&pair[0].case, pair[0].repeat), (&pair[1].case, pair[1].repeat));
        assert_ne!(pair[0].arm, pair[1].arm, "a pair has one run on each arm");
        first_without += usize::from(pair[0].arm == Arm::Without);
    }
    assert_eq!(first_without, 4, "each arm goes first half the time");
    let of_one_case = plan(&cases(1), 2);
    assert_ne!(of_one_case[0].arm, of_one_case[2].arm, "a case's repeats take turns too");
    let one_repeat = plan(&cases(4), 1);
    let firsts: Vec<Arm> = one_repeat.chunks(2).map(|pair| pair[0].arm).collect();
    assert_eq!(firsts, [Arm::Without, Arm::With, Arm::Without, Arm::With]);
}

#[test]
fn the_estimators_match_reference_values() {
    close(stats::pass_all(2, 3, 1).unwrap(), 2.0 / 3.0);
    close(stats::pass_all(2, 3, 2).unwrap(), 1.0 / 3.0);
    close(stats::pass_all(2, 3, 3).unwrap(), 0.0);
    close(stats::pass_any(1, 3, 2).unwrap(), 2.0 / 3.0);
    assert_eq!(stats::pass_all(1, 2, 3), None, "three runs of a case that ran twice");
    assert_eq!(stats::pass_any(4, 3, 1), None, "more passes than runs");
    let (low, high) = stats::wilson(8, 10).unwrap();
    close(low, 0.490_162_5);
    close(high, 0.943_317_8);
    assert_eq!(stats::wilson(0, 0), None);
    for (got, want) in stats::holm(&[0.01, 0.04, 0.03]).into_iter().zip([0.03, 0.06, 0.06]) {
        close(got, want);
    }
}

#[test]
fn the_sign_flip_test_is_mcnemars_exact_test_on_passes_and_fails() {
    // Eight cases only the second arm passed, one only the first did, three alike:
    // 2 * (C(9,0) + C(9,1)) / 2^9.
    let mut differences = vec![1.0; 8];
    differences.extend([-1.0, 0.0, 0.0, 0.0]);
    close(stats::sign_flip(&differences, Tail::Both), 20.0 / 512.0);
    close(stats::sign_flip(&differences, Tail::Greater), 10.0 / 512.0);
    close(stats::sign_flip(&[], Tail::Both), 1.0);
    close(stats::sign_flip(&[0.0, 0.0], Tail::Both), 1.0);
    // 2 in 2^5: five cases cannot reach 0.05 even when they all agree.
    close(stats::sign_flip(&[0.3; 5], Tail::Both), 0.0625);
}

#[test]
fn a_sampled_test_agrees_with_the_exact_one_and_repeats_itself() {
    // Twenty differences are over the exact limit: 15 up and 5 down is 0.041389 by the binomial.
    let mut differences = vec![1.0; 15];
    differences.extend([-1.0; 5]);
    let chance = stats::sign_flip(&differences, Tail::Both);
    assert!((chance - 0.041_389).abs() < 0.005, "got {chance}");
    close(stats::sign_flip(&differences, Tail::Both), chance);
}

#[test]
fn the_cases_needed_grow_with_the_skills_judged_at_once() {
    assert_eq!(cases_needed(1), 7, "2 / 2^7 times two questions is under 0.05, 2 / 2^6 is not");
    assert!(cases_needed(10) > cases_needed(1));
    assert_eq!(cases_needed(0), cases_needed(1));
}

#[test]
fn a_skill_that_saves_turns_helps() {
    let runs = skill("good", 8, 2, |trial| match trial.arm {
        Arm::Without => (Outcome::Passed, 12 + wobble(trial)),
        Arm::With => (Outcome::Passed, 5 + wobble(trial)),
    });
    assert_eq!(verdict_of(runs), Verdict::Helps);
}

#[test]
fn a_replay_with_no_model_turns_is_a_full_saving() {
    let runs = skill("replay", 8, 1, |trial| match trial.arm {
        Arm::Without => (Outcome::Passed, 9),
        Arm::With => (Outcome::Passed, 0),
    });
    let report = judge(&[runs], CostKind::Turns).remove(0);
    assert_eq!(report.verdict, Verdict::Helps);
    close(report.comparison.cost.unwrap().mean, -1.0);
}

#[test]
fn a_skill_that_breaks_jobs_hurts_however_cheap_its_failures_are() {
    let runs = skill("bad", 8, 2, |trial| match trial.arm {
        Arm::Without => (Outcome::Passed, 12),
        Arm::With => (Outcome::Failed, 1),
    });
    let report = judge(&[runs], CostKind::Turns).remove(0);
    assert_eq!(report.verdict, Verdict::Hurts);
    assert_eq!(report.comparison.cost, None, "a failure that ends early is not a saving");
}

#[test]
fn a_skill_that_costs_more_for_the_same_result_hurts() {
    let runs = skill("heavy", 8, 1, |trial| match trial.arm {
        Arm::Without => (Outcome::Passed, 6),
        Arm::With => (Outcome::Passed, 10 + wobble(trial)),
    });
    assert_eq!(verdict_of(runs), Verdict::Hurts);
}

#[test]
fn a_skill_that_changes_nothing_has_no_gain() {
    let runs = skill("idle", 8, 1, |trial| (Outcome::Passed, 10 + wobble(trial)));
    assert_eq!(verdict_of(runs), Verdict::NoGain);
}

#[test]
fn five_cases_prove_nothing_however_often_they_are_repeated() {
    let runs = skill("few", 5, 20, |trial| match trial.arm {
        Arm::Without => (Outcome::Failed, 12),
        Arm::With => (Outcome::Passed, 5),
    });
    let reason = UnprovenReason::TooFewCases { have: 5, need: 7 };
    assert_eq!(verdict_of(runs), Verdict::Unproven(reason));
}

#[test]
fn a_cheaper_skill_that_fails_a_little_more_is_not_called_a_help() {
    let runs = skill("mixed", 10, 1, |trial| match trial.arm {
        Arm::Without => (Outcome::Passed, 12),
        Arm::With if trial.case == "case-00" => (Outcome::Failed, 3),
        Arm::With => (Outcome::Passed, 5),
    });
    assert_eq!(verdict_of(runs), Verdict::Unproven(UnprovenReason::Mixed));
}

/// Runs that all pass, with the skill's turns given case by case.
fn turns(name: &str, without: u32, with: &[u32]) -> SkillRuns {
    skill(name, with.len(), 1, |trial| match trial.arm {
        Arm::Without => (Outcome::Passed, without),
        Arm::With => (Outcome::Passed, with[number(&trial.case)]),
    })
}

#[test]
fn a_change_too_small_to_matter_is_no_gain_however_sure_it_is() {
    assert_eq!(verdict_of(turns("a little cheaper", 100, &[95; 10])), Verdict::NoGain);
    assert_eq!(verdict_of(turns("a little dearer", 100, &[105; 10])), Verdict::NoGain);
}

#[test]
fn asking_about_many_skills_asks_more_of_each() {
    // Nine cases cheaper and one dearer: a chance of 22 in 1024, enough for one skill alone.
    let mostly_cheaper = turns("cheaper", 10, &[5, 5, 5, 5, 5, 5, 5, 5, 5, 20]);
    assert_eq!(verdict_of(mostly_cheaper.clone()), Verdict::Helps);
    let idle = turns("idle", 10, &[10; 10]);
    let report = judge(&[mostly_cheaper, idle.clone(), idle], CostKind::Turns).remove(0);
    assert_eq!(report.verdict, Verdict::Unproven(UnprovenReason::NotClear));

    // Eight cases alike and one a fifth cheaper: a chance of 10 in 512 that a saving is there.
    let mostly_alike = turns("alike", 10, &[10, 10, 10, 10, 10, 10, 10, 10, 8]);
    assert_eq!(verdict_of(mostly_alike.clone()), Verdict::NoGain);
    let report = judge(&vec![mostly_alike; 3], CostKind::Turns).remove(0);
    assert_eq!(report.verdict, Verdict::Unproven(UnprovenReason::NotClear));
}

#[test]
fn a_better_but_dearer_skill_is_left_to_a_person() {
    // Surely better: without the skill only one repeat of two passes.
    let runs = skill("better", 10, 2, |trial| match (trial.arm, trial.repeat) {
        (Arm::Without, 0) => (Outcome::Passed, 5),
        (Arm::Without, _) => (Outcome::Failed, 5),
        (Arm::With, _) => (Outcome::Passed, 12),
    });
    assert_eq!(verdict_of(runs), Verdict::Unproven(UnprovenReason::Mixed));
    // Perhaps better: one case of ten.
    let one_better = |turns| {
        skill("perhaps", 10, 1, move |trial| match trial.arm {
            Arm::Without if trial.case == "case-00" => (Outcome::Failed, 5),
            Arm::Without => (Outcome::Passed, 5),
            Arm::With => (Outcome::Passed, turns),
        })
    };
    assert_eq!(verdict_of(one_better(12)), Verdict::Unproven(UnprovenReason::Mixed));
    let same_cost = verdict_of(one_better(5));
    assert_eq!(same_cost, Verdict::Unproven(UnprovenReason::NotClear), "it may pass more often");
}

#[test]
fn the_cost_judged_is_the_one_declared() {
    let mut runs = turns("chatty", 10, &[5; 8]);
    for result in &mut runs.results {
        result.cost.kilotokens = Some(if result.trial.arm == Arm::With { 90 } else { 30 });
    }
    assert_eq!(verdict_of(runs.clone()), Verdict::Helps);
    assert_eq!(judge(&[runs], CostKind::Tokens)[0].verdict, Verdict::Hurts);
}

#[test]
fn a_run_that_broke_is_neither_a_pass_nor_a_fail() {
    let runs = skill("unlucky", 10, 1, |trial| match (trial.arm, trial.case.as_str()) {
        (Arm::With, "case-03") => (Outcome::InfraError, 0),
        (Arm::Without, _) => (Outcome::Passed, 12),
        (Arm::With, _) => (Outcome::Passed, 5),
    });
    let report = judge(&[runs], CostKind::Turns).remove(0);
    assert_eq!(report.verdict, Verdict::Helps, "one pair in ten may be lost");
    close(report.comparison.success_with.unwrap(), 1.0);
    assert_eq!(
        report.comparison.lost,
        [LostPair {
            case: "case-03".to_owned(),
            repeat: 0,
            arm: Arm::With,
            reason: LostReason::InfraError,
        }]
    );
}

#[test]
fn too_many_lost_pairs_withhold_the_verdict() {
    let mut runs = skill("good", 10, 1, |trial| match trial.arm {
        Arm::Without => (Outcome::Passed, 12),
        Arm::With if trial.case == "case-01" => (Outcome::Ungraded, 5),
        Arm::With => (Outcome::Passed, 5),
    });
    assert_eq!(verdict_of(runs.clone()), Verdict::Helps);
    runs.results.retain(|result| result.trial.case != "case-02");
    let report = judge(&[runs.clone()], CostKind::Turns).remove(0);
    assert_eq!(report.verdict, Verdict::Unproven(UnprovenReason::TooManyLost));
    let reasons: Vec<LostReason> = report.comparison.lost.iter().map(|lost| lost.reason).collect();
    assert_eq!(reasons, [LostReason::Ungraded, LostReason::Missing]);
    let again = runs.results[0].clone();
    runs.results.push(again);
    let report = judge(&[runs], CostKind::Turns).remove(0);
    assert_eq!(report.comparison.lost[0].reason, LostReason::Repeated);
}

#[test]
fn a_cost_nobody_measured_is_not_zero() {
    let mut runs = skill("quiet", 8, 1, |_| (Outcome::Passed, 10));
    for result in &mut runs.results {
        if result.trial.arm == Arm::With {
            result.cost.turns = None;
        }
    }
    let report = judge(&[runs], CostKind::Turns).remove(0);
    assert_eq!(report.comparison.cost, None);
    assert_eq!(report.verdict, Verdict::Unproven(UnprovenReason::NotClear));
}

/// Skills that do nothing, judged many times on noisy runs. Counting runs instead of cases calls
/// twice as many of them a real difference as chance allows, because some cases suit one arm by
/// luck and every repeat says so again.
#[test]
fn a_useless_skill_is_rarely_called_a_help_or_a_harm() {
    let mut rng = CoreRng::from_seed(7);
    let mut wrong = 0;
    for _ in 0..400 {
        // Each case leans one way or the other, the same way in all of its repeats.
        let leans: Vec<u64> = (0..10).map(|_| rng.below(2)).collect();
        let runs = skill("nothing", 10, 5, |trial| {
            let favoured = (trial.arm == Arm::With) == (leans[number(&trial.case)] == 1);
            let passes = rng.below(10) < if favoured { 9 } else { 5 };
            (if passes { Outcome::Passed } else { Outcome::Failed }, 10)
        });
        wrong += u32::from(matches!(verdict_of(runs), Verdict::Helps | Verdict::Hurts));
    }
    assert!(wrong <= 28, "{wrong} of 400 called a difference; chance allows about 20");
}

#[test]
fn what_a_run_can_see_shrinks_with_more_runs_and_is_never_nothing() {
    let few = stats::detectable(8, 1, 0.9).unwrap();
    let many = stats::detectable(50, 3, 0.9).unwrap();
    assert!(many < few, "{many} against {few}");
    close(many, 0.097_049_7);
    assert!(stats::detectable(8, 1, 1.0).unwrap() > 0.0);
    assert_eq!(stats::detectable(0, 3, 0.5), None);
}
