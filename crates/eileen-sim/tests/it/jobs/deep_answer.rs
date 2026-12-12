//! Two speeds (BUILD.md sections 2.3 and 6.3, acceptance 7). The same worker finishes
//! on either side of a speech onset, after the fast reply has drained.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{Effect, Input, UserInput};
use eileen_contracts::harness::WorkerEvent;
use eileen_contracts::hud::HudPanel;
use eileen_contracts::ids::{TurnId, Untrusted, WorkerSessionId};
use eileen_contracts::jobs::Cost;
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};
use eileen_sim::{BrainReply, World};
use serde_json::json;

use super::{WORK_MS, accepted_jobs, events, finish_saying, say, session_of, settle, step, world};

const ANSWER: &str = "The noodle bar is open. It is five minutes away. The cafe is closed.\n\
                      [Menu](https://example.org/menu)";
const SPOKEN: &str = "Better answer: The noodle bar is open. It is five minutes away.";

fn waiting(anticipated: bool) -> (World, WorkerSessionId) {
    let mut world = world();
    world.set_worker_ms(WORK_MS);
    world.script_brain(BrainReply::text(&["I'm checking the hours. "]).dispatching_args(json!({
        "kind": "deep_answer", "task": "Check opening hours", "depth": "deep",
        "title_hint": "lunch options", "topic": "food near me", "anticipated": anticipated
    })));
    say(&mut world, 1, "Eileen, where can I eat?");
    settle(&mut world, 5_000);
    let all = events(&world);
    assert!(
        all.iter().any(|e| matches!(e, BusEvent::SpeakingStopped { interrupted: false, .. })),
        "the fast reply has drained"
    );
    let job = accepted_jobs(&all)[0].0;
    let session = session_of(&world, job).expect("a deep worker");
    (world, session)
}

fn answer(session: WorkerSessionId) -> Input {
    Input::Worker(
        session,
        WorkerEvent::TurnDone {
            cost: Cost::default(),
            is_error: false,
            summary: Untrusted::new(ANSWER.to_owned()),
        },
    )
}

fn spoken_since(world: &World, from: usize) -> Vec<&str> {
    world.effects()[from..]
        .iter()
        .filter_map(|effect| {
            if let Effect::Speech(SpeechCmd::Speak { whole_line, .. }) = &effect.body {
                Some(whole_line.as_str())
            } else {
                None
            }
        })
        .collect()
}

fn panel_since(world: &World, from: usize) -> Option<&str> {
    let state = world.effects()[from..].iter().rev().find_map(|effect| {
        if let Effect::Hud(state) = &effect.body { Some(state) } else { None }
    })?;
    let HudPanel::Markdown(text) = state.panel.as_ref()? else { return None };
    Some(text.get())
}

#[test]
fn talking_keeps_the_answer_on_the_hud() {
    let (mut world, session) = waiting(false);
    let turn = TurnId::from_parts(world.now_ms(), 2);
    step(&mut world, Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false }));
    let from = world.effects().len();
    step(&mut world, answer(session));
    let shown = panel_since(&world, from).map(str::to_owned);
    settle(&mut world, 400);
    finish_saying(&mut world, turn, "Want coffee?");
    settle(&mut world, 10_000);
    assert!(spoken_since(&world, from).is_empty(), "no delayed announcement");
    assert_eq!(shown.as_deref(), Some(ANSWER), "all the detail was visible at arrival");
}

#[test]
fn silence_allows_two_sentences_once() {
    let (mut world, session) = waiting(false);
    let from = world.effects().len();
    step(&mut world, answer(session));
    step(&mut world, answer(session));
    settle(&mut world, 12_000);
    assert_eq!(
        spoken_since(&world, from),
        [SPOKEN],
        "one brief update, even after a duplicate worker result"
    );
    assert_eq!(panel_since(&world, from), Some(ANSWER), "the full text and link");
    assert_eq!(
        events(&world)
            .iter()
            .filter(|event| matches!(
                event, BusEvent::JobCompleted { summary, .. } if summary.get() == ANSWER
            ))
            .count(),
        1,
        "one completion with the original summary"
    );
}

#[test]
fn unmuting_never_replays_an_answer() {
    let (mut world, session) = waiting(false);
    step(&mut world, Input::User(UserInput::SetMute(true)));
    let from = world.effects().len();
    step(&mut world, answer(session));
    assert_eq!(panel_since(&world, from), Some(ANSWER), "the answer is visible while muted");
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, 10_000);
    assert!(spoken_since(&world, from).is_empty(), "unmuting never replays the answer");
}

#[test]
fn a_new_topic_defers_speech_for_twenty_seconds() {
    for delay in [19_999, 20_000] {
        let (mut world, session) = waiting(false);
        say(&mut world, 2, "Eileen, what time is it?");
        settle(&mut world, delay);
        let from = world.effects().len();
        step(&mut world, answer(session));
        assert_eq!(panel_since(&world, from), Some(ANSWER), "the full answer at {delay} ms");
        let spoken = spoken_since(&world, from);
        if delay < 20_000 {
            assert!(spoken.is_empty(), "the user changed the subject");
        } else {
            assert_eq!(spoken, [SPOKEN], "no other request in twenty seconds");
        }
    }
}

#[test]
fn following_the_same_job_keeps_it_relevant() {
    let (mut world, session) = waiting(false);
    world.script_brain(BrainReply::text(&["I'm following it. "]).controlling(json!({
        "job": { "name": "lunch options" }, "action": "focus"
    })));
    say(&mut world, 2, "Eileen, follow the lunch options");
    settle(&mut world, 4_000);
    let from = world.effects().len();
    step(&mut world, answer(session));
    assert_eq!(spoken_since(&world, from), [SPOKEN], "the same job can answer at once");
}

#[test]
fn an_anticipated_answer_only_leaves_a_hint() {
    let (mut world, session) = waiting(true);
    let from = world.effects().len();
    step(&mut world, answer(session));
    settle(&mut world, 5_000);
    let hint = world.effects()[from..].iter().find_map(|effect| {
        if let Effect::Hud(state) = &effect.body { state.speaking.as_deref() } else { None }
    });
    assert_eq!(hint, Some("Also looked up lunch options."), "one line on the HUD");
    assert!(spoken_since(&world, from).is_empty(), "the user has not asked yet");
}
