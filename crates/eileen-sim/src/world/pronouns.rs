//! A follow-up while the brain is slow. Only the live job's progress line is supplied
//! by the test. Speech, playback, the follow-up window and the tool call run in the world.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{Input, UserInput};
use eileen_contracts::ids::{Personal, TurnId};
use eileen_contracts::jobs::JobStatus;
use eileen_contracts::speech::{TurnEndReason, VoiceEvent};
use serde_json::json;

use super::{NS_PER_MS, World};
use crate::parts::LOAD_MS;
use crate::{BrainReply, Profile};

fn step(world: &mut World, input: Input) {
    let outcome = world.step(input);
    assert_eq!(outcome.violation, None, "{}", outcome.line);
}

fn settle(world: &mut World, ms: u64) {
    for outcome in world.settle(ms) {
        assert_eq!(outcome.violation, None, "{}", outcome.line);
    }
}

fn say(world: &mut World, text: &str) {
    let turn = TurnId::from_parts(world.now_ms(), 1);
    step(
        world,
        Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }),
    );
    settle(world, 400);
    let end = VoiceEvent::EndOfTurn {
        turn,
        text: Personal::new(text.to_owned()),
        smart_turn_pct: 92,
        silence_ms: 250,
        asr_confidence_pct: 96,
        reason: TurnEndReason::SmartTurn,
        source: 0,
        level_db: -28,
        frame: 0,
    };
    step(world, Input::Voice(end));
}

#[test]
fn a_delayed_cancel_targets_the_announced_job_after_a_continuation() {
    let mut world = World::new(Profile::default_profile().unwrap(), 1);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, LOAD_MS);
    world.set_worker_ms(30_000);
    for title in ["the report", "the hotel search"] {
        world.script_brain(BrainReply::text(&["Starting. "]).dispatching(title, title));
        say(&mut world, &format!("Eileen, start {title}"));
        settle(&mut world, 3_000);
    }
    let jobs = world.core.snapshot().jobs;
    let (report, search) = (jobs[0].id, jobs[1].id);
    world.core.queue_test_announcement(report, "The report is running.");
    settle(&mut world, 3_000);
    let spoken = world.published().iter().find(|event| {
        event.ctx.job == Some(report)
            && matches!(event.body, BusEvent::SpeakingStopped { interrupted: false, .. })
    });
    let end = spoken.expect("the report announcement played").mono.0 / NS_PER_MS;
    let jobs = world.core.snapshot().jobs;
    assert!(jobs[1].focus && jobs.iter().all(|j| j.status == JobStatus::Running), "{jobs:?}");

    // "Cancel it" alone would take the fast path. Keep the brain busy past the window.
    let wait = end + 2_600 - world.now_ms();
    settle(&mut world, wait);
    world.script_brain(BrainReply::text(&["Checking. "]).stalling(9_000));
    say(&mut world, "Eileen, could you cancel it?");
    settle(&mut world, 5_600);
    world.script_brain(BrainReply::text(&["Stopping. "]).controlling(json!({
        "job": { "name": "it" }, "action": "cancel"
    })));
    say(&mut world, "Eileen, please");
    settle(&mut world, 3_000);
    assert_eq!(world.now_ms(), end + 12_000, "still waiting for the brain");
    assert_eq!(world.eileen_use().workers, 2, "no fast-path cancellation");
    settle(&mut world, 3_000);
    let jobs = world.core.snapshot().jobs;
    assert_eq!((jobs[0].id, jobs[0].status), (report, JobStatus::Cancelled), "the report");
    assert_eq!((jobs[1].id, jobs[1].status), (search, JobStatus::Running), "the search");
    assert!(jobs[1].focus, "the hotel search keeps focus");
}
