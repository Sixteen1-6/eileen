//! Handoffs to screen drivers (section 6.16 acceptance 1): invariant 17 in every state one
//! handoff can reach, and proof that a broken core fails the search and the seeds. That it holds
//! over every pull request seed is [`crate::pr_seeds`]'s to show.

use std::collections::BTreeSet;

use eileen_sim::handoff::{Fault, TURNS, explore, facts, run_seed};
use eileen_sim::run::PR_SEEDS;

/// What the search covers. A change here is a change in its reach, to be explained in review.
const REACH: &str = "975149 states, 6130821 steps, \
                     at most 8750 ms from the end of a driver's work to the end of its handoff";

/// The shortest run that shows each broken core, in what it breaks.
const FOUND: [(Fault, &str); 12] = [
    (Fault::DeafToStop, "a stop did not reach it in its step"),
    (Fault::NoDeadlines, "5250 ms after a stop it is neither over nor reported"),
    (Fault::EndsAtOnce, "its processes were ended 0 ms after the stop"),
    (Fault::EndsUnasked, "its processes were ended with no stop"),
    (Fault::KeepsQuiet, "5250 ms after a stop it is neither over nor reported"),
    (Fault::GivesAfterStop, "the task was given after a stop"),
    (Fault::GivesTwice, "the task was given twice"),
    (Fault::BelievesOneLook, "the task was given to a driver at work on something else"),
    (Fault::BelievesUnknown, "the task was given to a driver at work on something else"),
    (Fault::BelievesOldLooks, "the task was given to a driver at work on something else"),
    (Fault::BelievesItBegan, "Idle was reported while the driver still acts"),
    (Fault::NeverBelieves, "the driver was done for 40000 ms and its handoff stayed open"),
];

/// The broken cores that the search cannot show: three take two handoffs, and what the last does
/// falls between two of its steps.
const HIDDEN: [Fault; 4] =
    [Fault::StopsOne, Fault::StopsAll, Fault::SharesDesktops, Fault::BelievesEarly];

#[test]
fn every_state_of_a_handoff_keeps_invariant_17() {
    let explored = explore(Fault::Off).unwrap_or_else(|found| panic!("{found}"));
    let reach = format!(
        "{} states, {} steps, at most {} ms from the end of a driver's work to the end of its \
         handoff",
        explored.states, explored.steps, explored.longest_ms
    );
    let missed = &facts() - &explored.facts;
    assert_eq!(missed, BTreeSet::new(), "every phase, end and turn of events is reached");
    assert_eq!(reach, REACH, "the search's reach changed");
}

#[test]
fn the_search_finds_every_broken_core_that_one_handoff_can_show() {
    let known: Vec<Fault> = FOUND.iter().map(|(fault, _)| *fault).collect();
    let others = Fault::BROKEN.into_iter().filter(|fault| !known.contains(fault));
    assert_eq!(others.collect::<Vec<_>>(), HIDDEN, "each broken core but these");
    for (fault, broke) in FOUND {
        let found = explore(fault).expect_err("a broken core breaks the invariant");
        assert_eq!(found.violation.detail, broke, "{fault:?}, {found}");
    }
}

#[test]
fn most_seeds_catch_every_broken_core() {
    for fault in Fault::BROKEN {
        let caught = |seed: &&u64| run_seed(**seed, TURNS, fault).is_err();
        let count = PR_SEEDS.iter().filter(caught).count();
        assert!(count > PR_SEEDS.len() / 2, "{fault:?} is caught by {count} seeds");
    }
}

#[test]
fn between_them_the_seeds_reach_all_that_the_search_does() {
    let mut reached = BTreeSet::new();
    for seed in PR_SEEDS {
        let run = run_seed(*seed, TURNS, Fault::Off).unwrap_or_else(|broken| panic!("{broken}"));
        assert!(run.handoffs > 100, "seed {seed} started only {} handoffs", run.handoffs);
        reached.extend(run.facts);
    }
    let missed = &facts() - &reached;
    assert_eq!(missed, BTreeSet::new(), "every phase, end and turn of events is reached");
}
