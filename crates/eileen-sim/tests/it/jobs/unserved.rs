//! Jobs whose calls to the model get no answer though their workers run (BUILD.md section 2.3): the
//! vendor's CLI tries again for as long as it does, and then Eileen says why the job failed, once
//! for the whole of a fan-out.

use std::collections::BTreeSet;

use eileen_contracts::bus::BusEvent;
use eileen_contracts::harness::ServiceProblem;
use eileen_sim::faults::{Faults, WORKER_NO_ANSWER};
use eileen_sim::parts::{Came, Outage, Then};
use eileen_sim::{BrainReply, Profile, World};
use serde_json::json;

use super::{
    WORK_MS, accepted_jobs, announced, ends, events, ready, say, settle, start_three, steer, world,
};

#[test]
fn a_job_waits_out_its_clis_tries_and_then_names_the_cause() {
    let mut world = world();
    let problem = ServiceProblem::Unreachable;
    world.set_worker_outage(Outage { problem, then: Then::Lasts, came: Came::Nothing });
    let reply = BrainReply::text(&["Starting it now. "]);
    world.script_brain(reply.dispatching("the report", "write the report"));
    say(&mut world, 1, "Eileen, start the report");
    settle(&mut world, 120_000);
    let all = events(&world);
    let report = accepted_jobs(&all)[0].0;
    assert_eq!((ends(&all, report), announced(&all)), (0, vec![]), "its CLI still tries");
    settle(&mut world, 60_000);
    let all = events(&world);
    assert_eq!(ends(&all, report), 1);
    assert_eq!(announced(&all), ["The report failed: Claude could not be reached."]);
}

/// The turn that the steer ends met another outage.
#[test]
fn a_steers_own_turn_can_get_no_answer_and_names_its_own_cause() {
    let mut world = world();
    world.set_worker_ms(WORK_MS);
    let (problem, came) = (ServiceProblem::Busy, Came::FirstText);
    world.set_worker_outage(Outage { problem, then: Then::Passes(9), came });
    let parser = start_three(&mut world)[2].0;
    let problem = ServiceProblem::LimitReached { model_only: false, resets_at: None };
    world.set_worker_outage(Outage { problem, then: Then::GivenUp, came });
    steer(&mut world, parser);
    let all = events(&world);
    let error = all.iter().find_map(|event| {
        let BusEvent::JobFailed { job, error } = event else { return None };
        (*job == parser).then_some(error.as_str())
    });
    assert_eq!(error, Some("your Claude plan's limit is used up"));
}

/// Asks for three agents on the flaky login tests.
pub(super) fn fan_out(world: &mut World) {
    let fan_out = json!({
        "kind": "coding",
        "task": "fix the flaky login tests",
        "title_hint": "flaky login tests",
        "fanout": 3
    });
    world.script_brain(BrainReply::text(&["Starting three agents. "]).dispatching_args(fan_out));
    say(world, 1, "Eileen, launch three agents to fix the flaky login tests");
}

/// They fail while she still speaks, or minutes later in a quiet room, and one after the other.
#[test]
fn a_fan_out_whose_agents_all_meet_the_same_outage_is_told_of_once() {
    let limit = ServiceProblem::LimitReached { model_only: false, resets_at: None };
    for (problem, then, came, why) in [
        (limit, Then::GivenUp, Came::FirstText, "your Claude plan's limit is used up"),
        (ServiceProblem::Unreachable, Then::Lasts, Came::Nothing, "Claude could not be reached"),
    ] {
        let mut world = world();
        world.set_worker_outage(Outage { problem, then, came });
        fan_out(&mut world);
        settle(&mut world, 200_000);
        let all = events(&world);
        let jobs = accepted_jobs(&all);
        assert_eq!(jobs.len(), 4, "the parent and its agents: {jobs:?}");
        for (job, name) in jobs {
            assert_eq!(ends(&all, job), 1, "{name}");
        }
        assert_eq!(announced(&all), [format!("Flaky login tests failed: {why}.")]);
    }
}

/// The waits of its agents are the fan-out's too, which goes on for as long as they do.
#[test]
fn a_fan_out_waits_out_its_agents_tries() {
    let mut world = world();
    let problem = ServiceProblem::Unreachable;
    world.set_worker_outage(Outage { problem, then: Then::Passes(9), came: Came::Nothing });
    fan_out(&mut world);
    settle(&mut world, 200_000);
    let told = ["Flaky login tests is done: 3 of 3 agents finished."];
    assert_eq!(announced(&events(&world)), told);
}

/// The fault draws how each turn's calls go, and the invariants hold at each step whatever it
/// draws.
#[test]
fn each_fan_out_whose_agents_calls_fail_ends_once_and_is_told_of_once() {
    let mut told = BTreeSet::new();
    for seed in 1..=60 {
        let mut world = World::new(Profile::default_profile().unwrap(), seed);
        world.set_faults(Faults::every(&[WORKER_NO_ANSWER]).unwrap());
        let mut world = ready(world);
        fan_out(&mut world);
        settle(&mut world, 200_000);
        let all = events(&world);
        for (job, name) in accepted_jobs(&all) {
            assert_eq!(ends(&all, job), 1, "seed {seed}: {name}");
        }
        let lines = announced(&all);
        // Each cause of this kind names Claude, and what went wrong with an agent alone does not.
        let of_it = |line: &str| line.contains("Claude");
        let (last, alone) = lines.split_last().expect("the fan-out's own line");
        assert!(!alone.iter().any(|line| of_it(line)), "seed {seed}: {lines:?}");
        let whole = last.find("Flaky login tests ").expect("its name");
        let (agents, last) = last.split_at(whole);
        let causes: BTreeSet<_> = agents
            .split_terminator(". ")
            .filter_map(|told| Some(told.split_once(" failed: ")?.1))
            .collect();
        // One cause is said of the whole, and only several are said of the agents.
        let wanted = if of_it(last) { causes.is_empty() } else { causes.len() != 1 };
        assert!(wanted, "seed {seed}: {lines:?}");
        told.insert((causes.len() > 1, of_it(last), last.contains(" is done")));
    }
    for kind in [(false, true, false), (false, true, true), (true, false, false)] {
        assert!(told.contains(&kind), "{kind:?} is not among {told:?}");
    }
}

/// The fault draws how each job's calls go, and the invariants hold at each step whatever it draws.
#[test]
fn each_job_whose_calls_fail_ends_once() {
    let (mut completed, mut failed) = (0, 0);
    for seed in 1..=20 {
        let mut world = World::new(Profile::default_profile().unwrap(), seed);
        world.set_faults(Faults::every(&[WORKER_NO_ANSWER]).unwrap());
        let mut world = ready(world);
        let reply = BrainReply::text(&["Starting it now. "]);
        world.script_brain(reply.dispatching("the report", "write the report"));
        say(&mut world, 1, "Eileen, start the report");
        settle(&mut world, 200_000);
        let all = events(&world);
        let report = accepted_jobs(&all)[0].0;
        assert_eq!(ends(&all, report), 1, "seed {seed}");
        if all.iter().any(|event| matches!(event, BusEvent::JobFailed { .. })) {
            failed += 1;
        } else {
            completed += 1;
        }
    }
    assert!(completed > 0 && failed > 0, "{completed} completed and {failed} failed");
}
