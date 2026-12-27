//! A core restart in the world (invariants 5 and 12): the running jobs end interrupted on the
//! new core's first step, the speech process starts again, and a job dispatched after it gets
//! IDs no earlier core minted. A core restarted from a snapshot older than its last job leaves
//! that job running, and one restarted from a snapshot without its counters mints an ID again,
//! both of which invariant 12 catches. A restart during a call tells the new core the
//! microphone is taken, a restart after a stop owes the new core no heard prefix, and seeded
//! runs restart the core through a fault point.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{ActivityEvent, Effect, Input};
use eileen_contracts::harness::BrainCmd;
use eileen_contracts::record::SimRegression;
use eileen_contracts::speech::SpeechCmd;
use eileen_sim::faults::CORE_RESTART;
use eileen_sim::parts::{LOAD_MS, Process};
use eileen_sim::pc::MEMORY_SAMPLE_MS;
use eileen_sim::run::{replay, run_seed};
use eileen_sim::{BrainReply, Profile, World};

use super::{
    WORK_MS, accepted_jobs, ends, events, ready, say, session_of, settle, start_three, step, world,
};

#[test]
fn a_restart_interrupts_every_running_job_and_the_next_job_gets_new_ids() {
    let mut world = world();
    world.set_worker_ms(WORK_MS);
    let three = start_three(&mut world);
    let before = world.published().len();

    world.restart_core();
    assert_eq!(world.eileen_use().workers, 0, "the old core's sessions went with it");
    // The next memory reading is the new core's first step, and its speech process loads.
    settle(&mut world, MEMORY_SAMPLE_MS + LOAD_MS);
    assert_eq!(world.speech().process(), Process::Up, "speech is ready again");
    let all = events(&world);
    for (job, name) in &three {
        assert_eq!(ends(&all, *job), 1, "{name} ends once");
        let interrupted =
            all.iter().any(|e| matches!(e, BusEvent::JobInterrupted { job: j } if j == job));
        assert!(interrupted, "{name} ends interrupted");
    }
    let first = world.published()[before..]
        .iter()
        .take_while(|e| matches!(e.body, BusEvent::JobInterrupted { .. }))
        .count();
    assert_eq!(first, 3, "the new core's first events interrupt the three jobs");

    world.script_brain(
        BrainReply::text(&["Starting it now. "]).dispatching("the summary", "write the summary"),
    );
    say(&mut world, 6, "Eileen, start the summary");
    settle(&mut world, 3_000);
    let jobs = accepted_jobs(&events(&world));
    assert_eq!(jobs.len(), 4, "one new job: {jobs:?}");
    let (summary, name) = jobs[3].clone();
    assert_eq!(name, "the summary", "{jobs:?}");
    assert!(three.iter().all(|(job, _)| *job != summary), "a new job id");
    let session = session_of(&world, summary).expect("its session");
    for (job, name) in &three {
        assert_ne!(session_of(&world, *job), Some(session), "a new session id, not {name}'s");
    }

    settle(&mut world, WORK_MS + 15_000);
    let all = events(&world);
    assert_eq!(ends(&all, summary), 1, "the new job ends once");
    let completed =
        all.iter().any(|e| matches!(e, BusEvent::JobCompleted { job, .. } if *job == summary));
    assert!(completed, "and completes on the new core");
}

#[test]
fn a_core_restarted_from_a_stale_snapshot_breaks_invariant_12() {
    let mut world = world();
    world.set_worker_ms(WORK_MS);
    let mut stale = world.snapshot();
    world.script_brain(
        BrainReply::text(&["Starting it now. "]).dispatching("the report", "write the report"),
    );
    say(&mut world, 1, "Eileen, start the report");
    settle(&mut world, 3_000);
    let (report, _) = accepted_jobs(&events(&world))[0].clone();

    // A checkpoint taken before the report was accepted: the new core never hears of it. Its
    // counters are today's, or the new core's first event would break invariant 6 as well.
    stale.counters = world.snapshot().counters;
    world.restart_core_from(stale);
    let broken = world
        .settle(MEMORY_SAMPLE_MS)
        .into_iter()
        .find_map(|step| step.violation)
        .expect("the new core's first step breaks invariant 12");
    assert_eq!(broken.number, 12, "{broken}");
    assert!(broken.detail.contains(&report.to_string()), "{broken}");
    assert!(broken.detail.contains("unfinished at the restart"), "{broken}");
}

#[test]
fn a_snapshot_without_its_counters_repeats_an_id_and_breaks_invariant_12() {
    let mut world = world();
    let mut snapshot = world.snapshot();
    // A checkpoint that lost the counters the core keeps its IDs apart with, but not the one of
    // its events: the new core's first event would break invariant 6 as well.
    snapshot.counters.retain(|name, _| name == "effect_seq");
    world.restart_core_from(snapshot);
    let broken = world
        .settle(MEMORY_SAMPLE_MS)
        .into_iter()
        .find_map(|step| step.violation)
        .expect("the new core mints an ID the old one did");
    assert_eq!(broken.number, 12, "{broken}");
    assert!(broken.detail.contains("minted again"), "{broken}");
}

#[test]
fn a_restart_after_a_stop_owes_the_new_core_no_heard_prefix() {
    let mut recording = World::new(Profile::default_profile().unwrap(), 1);
    recording.record_audio();
    let mut world = ready(recording);
    world.script_brain(BrainReply::text(&[
        "Rivers carry water from the hills down to the sea. ",
        "Along the way they cut valleys and feed the lakes and marshes.",
    ]));
    say(&mut world, 1, "Eileen, tell me about rivers");
    settle(&mut world, 1_500);
    say(&mut world, 2, "Eileen, stop");
    settle(&mut world, 500);
    let stopped = world.published().iter().any(|event| {
        matches!(event.body, BusEvent::SpeakingStopped { interrupted: true, heard_chars, .. }
            if heard_chars > 0)
    });
    assert!(stopped, "the old core owes its next brain turn what the user heard");

    // What the old core was told went with it: the new core's first brain turn tells nothing.
    world.restart_core();
    settle(&mut world, MEMORY_SAMPLE_MS + LOAD_MS);
    world.script_brain(BrainReply::text(&["Lakes hold still water."]));
    say(&mut world, 3, "Eileen, tell me about lakes");
    settle(&mut world, 1_500);
    let turns = world
        .effects()
        .iter()
        .filter(|effect| matches!(effect.body, Effect::Brain(BrainCmd::Turn { .. })))
        .count();
    assert_eq!(turns, 2, "one brain turn on each core");
}

#[test]
fn a_restart_during_a_call_tells_the_new_core_the_microphone_is_taken() {
    let mut world = world();
    step(&mut world, Input::Activity(ActivityEvent::MicInUseElsewhere(true)));
    world.restart_core();
    let from = world.inputs().len();
    settle(&mut world, MEMORY_SAMPLE_MS + LOAD_MS);
    let told = world.inputs()[from..].iter().any(|record| {
        matches!(record.input, Input::Activity(ActivityEvent::MicInUseElsewhere(true)))
    });
    assert!(told, "the runtime tells the new core about the call");

    let spoken = world.effects().len();
    say(&mut world, 2, "Eileen, what time is it?");
    settle(&mut world, 1_000);
    let line = world.hud().and_then(|state| state.speaking.as_deref()).unwrap_or_default();
    assert!(line.starts_with("It's "), "the answer is on the HUD: {line}");
    let speaks = world.effects()[spoken..]
        .iter()
        .any(|effect| matches!(effect.body, Effect::Speech(SpeechCmd::Speak { .. })));
    assert!(!speaks, "and nothing is spoken during the call");
}

#[test]
fn a_seeded_run_restarts_the_core_and_replays_with_its_restarts() {
    // Every fault site is on in flaky-sidecars, so a few minutes of a run restart the core.
    let flaky = Profile::load("flaky-sidecars").unwrap();
    let report = (1..=8)
        .map(|seed| run_seed(&flaky, seed, Some(800)).unwrap())
        .find(|report| report.faults.iter().any(|fault| fault.site == CORE_RESTART))
        .expect("a seed whose run restarted the core");
    assert!(report.passed(), "{}\n{:?}", report.log, report.failure);
    let regression = SimRegression {
        profile: report.profile.clone(),
        seed: report.seed,
        found_at_commit: "0000000".to_owned(),
        inputs: report.inputs.clone(),
        faults: report.faults.clone(),
        invariant: "12".to_owned(),
    };
    let replayed = replay(&regression).unwrap();
    assert!(replayed.passed(), "{:?}", replayed.failure);
    assert_eq!(replayed.log, report.log, "the replay restarts where the run did");
}
