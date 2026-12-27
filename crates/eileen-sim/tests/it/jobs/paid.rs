//! Jobs whose work paid usage credits begin to pay for (BUILD.md section 2.3, "When answers begin to
//! cost extra"): each stops, and goes on with the user's yes or once the limit has reset.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::ids::JobId;
use eileen_sim::faults::{Faults, WORKER_PAID};
use eileen_sim::{BrainReply, Profile, World};

use super::unserved::fan_out;
use super::{accepted_jobs, ends, events, ready, say, settle};

/// A world in which each turn of a job costs extra, the resets drawn.
fn world(seed: u64) -> World {
    let mut world = World::new(Profile::default_profile().unwrap(), seed);
    world.set_faults(Faults::every(&[WORKER_PAID]).unwrap());
    ready(world)
}

/// The jobs that were stopped, in order and each as often as it was.
fn stopped(all: &[BusEvent]) -> Vec<JobId> {
    let of = |event: &BusEvent| {
        if let BusEvent::JobBlocked { job, .. } = event { Some(*job) } else { None }
    };
    all.iter().filter_map(of).collect()
}

/// Whether a job went on.
fn went_on(all: &[BusEvent]) -> bool {
    all.iter().any(|event| matches!(event, BusEvent::JobProgressed { .. }))
}

/// The invariants hold at each step: no turn goes on before the yes, and none waits after it.
#[test]
fn a_job_that_costs_extra_waits_for_a_yes_or_the_reset() {
    let mut by_itself = 0;
    for seed in 1..=20 {
        let mut world = world(seed);
        let reply = BrainReply::text(&["Starting it now. "]);
        world.script_brain(reply.dispatching("the report", "write the report"));
        say(&mut world, 1, "Eileen, start the report");
        settle(&mut world, 15_000);
        let all = events(&world);
        let report = accepted_jobs(&all)[0].0;
        assert_eq!((stopped(&all), ends(&all, report)), (vec![report], 0), "seed {seed}");
        assert!(!went_on(&all), "seed {seed}");
        if seed % 2 == 0 {
            settle(&mut world, 60_000);
            by_itself += usize::from(went_on(&events(&world)));
            continue;
        }
        say(&mut world, 2, "Yes, please.");
        assert!(went_on(&events(&world)), "seed {seed}");
        // The next turn can meet another limit, which is a question of its own.
        for n in 3..8 {
            settle(&mut world, 15_000);
            say(&mut world, n, "Yes, please.");
        }
        settle(&mut world, 10_000);
        assert_eq!(ends(&events(&world), report), 1, "seed {seed}");
    }
    assert!(by_itself > 0, "no limit reset within a minute");
}

#[test]
fn a_fan_out_that_costs_extra_waits_as_a_whole_and_ends_once() {
    let mut waited = 0;
    for seed in 1..=20 {
        let mut world = world(seed);
        fan_out(&mut world);
        settle(&mut world, 10_000);
        let jobs = accepted_jobs(&events(&world));
        for n in 2..8 {
            say(&mut world, n, "Yes, please.");
            settle(&mut world, 15_000);
        }
        settle(&mut world, 30_000);
        let all = events(&world);
        for (job, name) in jobs {
            waited += usize::from(stopped(&all).contains(&job));
            assert_eq!(ends(&all, job), 1, "seed {seed}: {name}");
        }
    }
    assert!(waited >= 40, "only {waited} agents waited");
}
