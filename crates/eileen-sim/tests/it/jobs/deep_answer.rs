//! Two speeds (BUILD.md sections 2.3 and 6.3, acceptance 7). A worker can finish
//! before the fast reply starts, during another turn or in a quiet moment.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::core_io::{Effect, Input, UserInput};
use eileen_contracts::harness::{BrainEvent, WorkerCmd, WorkerEvent};
use eileen_contracts::hud::{HudInput, HudPanel};
use eileen_contracts::ids::{Personal, TurnId, Untrusted, WallTime, WorkerSessionId};
use eileen_contracts::jobs::{Cost, PlanUsage};
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};
use eileen_core::CoreConfig;
use eileen_sim::{BrainReply, Profile, World};
use serde_json::{Value, json};

use super::{
    WORK_MS, accepted_jobs, events, finish_saying, ready, say, session_of, settle, step, world,
};

const ANSWER: &str = "The noodle bar is open. It is five minutes away. The cafe is closed.\n\
                      [Menu](https://example.org/menu)";
const SPOKEN: &str = "Better answer: The noodle bar is open. It is five minutes away.";
const NOTICE: &str = "The answer is on the HUD.";

fn lookup() -> Value {
    json!({
        "kind": "deep_answer", "task": "Check opening hours", "depth": "deep",
        "title_hint": "lunch options", "topic": "food near me"
    })
}

fn follow_up() -> Value {
    json!({
        "kind": "deep_answer", "task": "Check prices", "depth": "deep",
        "title_hint": "lunch prices", "topic": "food near me", "anticipated": true
    })
}

fn dispatch(world: &mut World, args: Value) -> Option<WorkerSessionId> {
    let from = world.effects().len();
    let (request, reply) = if args["anticipated"] == true {
        ("Eileen, I like that noodle bar.", "Glad you like it. ")
    } else {
        ("Eileen, where can I eat?", "I'm checking the hours. ")
    };
    world.script_brain(BrainReply::text(&[reply]).dispatching_args(args));
    say(world, 1, request);
    settle(world, 5_000);
    let effects = &world.effects()[from..];
    assert!(
        effects.iter().any(|e| matches!(
            e.body,
            Effect::Emit(BusEvent::SpeakingStopped { interrupted: false, .. })
        )),
        "the fast reply has drained"
    );
    let refused = effects
        .iter()
        .find_map(|e| {
            if let Effect::ToolReply { result, .. } = &e.body {
                Some(result.is_error)
            } else {
                None
            }
        })
        .expect("a dispatch result");
    let session = effects.iter().find_map(|e| {
        if let Effect::Worker(session, WorkerCmd::Start(_)) = e.body { Some(session) } else { None }
    });
    assert_eq!(session.is_none(), refused, "only an accepted dispatch starts a worker");
    session
}

fn waiting(mut world: World) -> (World, WorkerSessionId) {
    world.set_worker_ms(WORK_MS);
    let session = dispatch(&mut world, lookup()).expect("a deep worker");
    (world, session)
}

fn answer(session: WorkerSessionId) -> Input {
    result(session, ANSWER)
}

fn result(session: WorkerSessionId, text: &str) -> Input {
    Input::Worker(
        session,
        WorkerEvent::TurnDone {
            cost: Cost::default(),
            is_error: false,
            summary: Untrusted::new(text.to_owned()),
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
    let (mut world, session) = waiting(world());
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
fn an_answer_during_the_fast_reply_leaves_a_notice() {
    let mut world = world();
    world.set_worker_ms(WORK_MS);
    let reply = ["I'm checking the hours. ", "It can take a minute. ", "I'll tell you. "];
    world.script_brain(BrainReply::text(&reply).dispatching_args(lookup()));
    say(&mut world, 1, "Eileen, where can I eat?");
    let bound = |world: &World| {
        world.effects().iter().any(|e| matches!(e.body, Effect::Worker(_, WorkerCmd::Bind(_))))
    };
    for _ in 0..40 {
        if bound(&world) {
            break;
        }
        settle(&mut world, 50);
    }
    let all = events(&world);
    assert!(bound(&world), "the worker has its task");
    assert!(all.iter().any(|e| matches!(e, BusEvent::Speaking { .. })), "the fast reply started");
    assert!(!all.iter().any(|e| matches!(e, BusEvent::SpeakingStopped { .. })), "still speaking");
    let session = session_of(&world, accepted_jobs(&all)[0].0).expect("a deep worker");
    let from = world.effects().len();
    step(&mut world, answer(session));
    assert_eq!(panel_since(&world, from), Some(ANSWER), "the details at arrival");
    settle(&mut world, 10_000);
    let spoken = spoken_since(&world, from);
    assert_eq!(spoken.last(), Some(&NOTICE), "a short line once the fast reply ends");
    assert!(!spoken.contains(&SPOKEN), "never both answers in full");
}

#[test]
fn a_screen_only_answer_leaves_a_notice() {
    let (mut world, session) = waiting(world());
    let from = world.effects().len();
    step(&mut world, result(session, "---hud---\n[Menu](https://example.org/menu)"));
    settle(&mut world, 5_000);
    assert_eq!(spoken_since(&world, from), [NOTICE], "the user hears that it arrived");
}

#[test]
fn silence_allows_two_sentences_once() {
    let (mut world, session) = waiting(world());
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
    let (mut world, session) = waiting(world());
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
        let (mut world, session) = waiting(world());
        say(&mut world, 2, "Eileen, what time is it?");
        settle(&mut world, delay);
        let from = world.effects().len();
        step(&mut world, answer(session));
        assert_eq!(panel_since(&world, from), Some(ANSWER), "the full answer at {delay} ms");
        let spoken = spoken_since(&world, from);
        if delay < 20_000 {
            assert!(spoken.is_empty(), "the user changed the subject");
            settle(&mut world, 5_000);
            assert_eq!(spoken_since(&world, from), [NOTICE], "one short notice at a pause");
        } else {
            assert_eq!(spoken, [SPOKEN], "no other request in twenty seconds");
        }
    }
}

#[test]
fn following_the_same_job_keeps_it_relevant() {
    let (mut world, session) = waiting(world());
    world.script_brain(BrainReply::text(&["I'm following it. "]).controlling(json!({
        "job": { "name": "lunch options" }, "action": "focus"
    })));
    say(&mut world, 2, "Eileen, follow the lunch options");
    settle(&mut world, 4_000);
    let from = world.effects().len();
    step(&mut world, answer(session));
    assert_eq!(spoken_since(&world, from), [SPOKEN], "the same job can answer at once");
}

/// The worker binds between two deltas. The brain still owes the end of its first clause
/// and ignores interrupts, so its late text reaches the core even if the reply was replaced.
fn before_fast_reply() -> (World, WorkerSessionId) {
    let mut profile = Profile::default_profile().unwrap();
    profile.brain.delta_ms = 1_000;
    let mut world = ready(World::new(profile, 1));
    world.set_worker_ms(WORK_MS);
    world.script_brain(
        BrainReply::text(&["I'm checking", " the hours. "]).stalling(1).dispatching_args(lookup()),
    );
    say(&mut world, 1, "Eileen, where can I eat?");
    settle(&mut world, 1_500);
    let all = events(&world);
    let job = accepted_jobs(&all)[0].0;
    let session = session_of(&world, job).expect("a deep worker");
    assert!(all.iter().any(|e| matches!(e, BusEvent::JobStarted { .. })));
    assert!(spoken_since(&world, 0).is_empty(), "no complete clause yet");
    assert!(
        !world
            .inputs()
            .iter()
            .any(|r| matches!(r.input, Input::Brain(BrainEvent::TurnDone { .. })))
    );
    (world, session)
}

#[test]
fn the_deep_answer_replaces_an_unstarted_reply() {
    let (mut world, session) = before_fast_reply();
    step(&mut world, answer(session));
    assert_eq!(spoken_since(&world, 0), [SPOKEN], "at arrival");
    settle(&mut world, 8_000);
    assert_eq!(spoken_since(&world, 0), [SPOKEN], "no stale promise to check");
    assert_eq!(panel_since(&world, 0), Some(ANSWER));
}

#[test]
fn a_pending_reply_does_not_hide_the_user_speaking() {
    let (mut world, session) = before_fast_reply();
    let turn = TurnId::from_parts(world.now_ms(), 2);
    step(&mut world, Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false }));
    step(&mut world, answer(session));
    settle(&mut world, 2_000);
    finish_saying(&mut world, turn, "Want coffee?");
    settle(&mut world, 5_000);
    assert_eq!(panel_since(&world, 0), Some(ANSWER));
    assert!(spoken_since(&world, 0).is_empty(), "neither answer interrupts the user");
}

fn dismiss(world: &mut World) {
    step(world, Input::User(UserInput::Hud { input: HudInput::DismissPanel, physical: true }));
}

#[test]
fn dismissal_survives_the_next_hud_change() {
    let (mut world, session) = waiting(world());
    step(&mut world, answer(session));
    assert_eq!(panel_since(&world, 0), Some(ANSWER));
    let from = world.effects().len();
    dismiss(&mut world);
    assert!(
        world.effects()[from..]
            .iter()
            .any(|e| matches!(&e.body, Effect::Hud(state) if state.panel.is_none())),
        "the panel closes immediately"
    );
    step(&mut world, Input::User(UserInput::SetMute(true)));
    assert!(world.hud().unwrap().panel.is_none(), "mute cannot reopen the panel");
}

#[test]
fn a_notice_waits_for_the_new_reply_and_expires_with_the_panel() {
    for withdrawn in [None, Some("the panel closed"), Some("a mute")] {
        let (mut world, session) = waiting(world());
        world.script_brain(BrainReply::text(&["It's sunny. "]));
        say(&mut world, 2, "Eileen, how is the weather?");
        let from = world.effects().len();
        step(&mut world, answer(session));
        assert_eq!(panel_since(&world, from), Some(ANSWER));
        assert!(spoken_since(&world, from).is_empty(), "the newer turn owns the floor");
        match withdrawn {
            Some("the panel closed") => dismiss(&mut world),
            Some(_) => {
                step(&mut world, Input::User(UserInput::SetMute(true)));
                step(&mut world, Input::User(UserInput::SetMute(false)));
            }
            None => {}
        }
        settle(&mut world, 10_000);
        let spoken = spoken_since(&world, from);
        if let Some(why) = withdrawn {
            assert_eq!(spoken, ["It's sunny."], "no notice after {why}");
        } else {
            assert_eq!(spoken, ["It's sunny.", NOTICE], "no delayed reading of the answer");
        }
    }
}

#[test]
fn deep_fan_out_is_refused_before_starting_any_workers() {
    let mut world = world();
    let mut args = lookup();
    args["fanout"] = json!(2);
    assert_eq!(dispatch(&mut world, args), None);
    assert!(accepted_jobs(&events(&world)).is_empty(), "no parent or children");
    assert_eq!(world.eileen_use().workers, 0);
}

fn opted_in() -> World {
    let mut config = CoreConfig::default();
    config.config.anticipation.enabled = true;
    ready(World::with_config(Profile::default_profile().unwrap(), 1, config))
}

fn usage(pct: u8) -> PlanUsage {
    PlanUsage { five_hour_pct: Some(pct), ..PlanUsage::default() }
}

fn answered(world: World) -> World {
    let (mut world, session) = waiting(world);
    step(&mut world, answer(session));
    settle(&mut world, 8_000);
    world
}

fn anticipated() -> (World, WorkerSessionId) {
    let mut world = answered(opted_in());
    step(&mut world, Input::Brain(BrainEvent::RateLimit(usage(49))));
    let session = dispatch(&mut world, follow_up()).expect("one eligible follow-up");
    (world, session)
}

#[test]
fn anticipation_is_off_by_default_even_with_plan_room() {
    let mut world = answered(world());
    step(&mut world, Input::Brain(BrainEvent::RateLimit(usage(10))));
    assert_eq!(dispatch(&mut world, follow_up()), None);
}

#[test]
fn anticipation_needs_an_answer_and_current_plan_room() {
    let mut world = opted_in();
    step(&mut world, Input::Brain(BrainEvent::RateLimit(usage(20))));
    assert_eq!(dispatch(&mut world, follow_up()), None, "no answer yet");
    let (mut world, session) = waiting(world);
    step(&mut world, Input::Worker(session, WorkerEvent::RateLimit(usage(50))));
    step(&mut world, answer(session));
    settle(&mut world, 8_000);
    assert_eq!(dispatch(&mut world, follow_up()), None, "at the limit");
    step(&mut world, Input::Brain(BrainEvent::RateLimit(PlanUsage::default())));
    assert_eq!(dispatch(&mut world, follow_up()), None, "no known five-hour usage");
    let expired = PlanUsage { resets_at: Some(WallTime(1)), ..usage(10) };
    step(&mut world, Input::Brain(BrainEvent::RateLimit(expired)));
    assert_eq!(dispatch(&mut world, follow_up()), None, "the old window has reset");
    step(&mut world, Input::Brain(BrainEvent::RateLimit(usage(49))));
    let mut args = follow_up();
    args["fanout"] = json!(2);
    assert_eq!(dispatch(&mut world, args), None, "no speculative fan-out");
    assert!(dispatch(&mut world, follow_up()).is_some(), "a refusal spends no lookup");
}

#[test]
fn an_anticipated_answer_only_leaves_a_hint() {
    let (mut world, session) = anticipated();
    let from = world.effects().len();
    step(&mut world, result(session, "Lunch is $10."));
    settle(&mut world, 5_000);
    let state = world.hud().expect("a HUD");
    assert_eq!(state.suggestions, ["Also looked up lunch prices."]);
    assert_eq!(state.speaking, None, "the hint is separate from the reply");
    assert_eq!(panel_since(&world, 0), Some(ANSWER), "the original answer remains");
    assert!(spoken_since(&world, from).is_empty(), "the user has not asked yet");
}

#[test]
fn anticipation_is_limited_to_one_lookup_per_answer() {
    let (mut world, session) = anticipated();
    assert_eq!(dispatch(&mut world, follow_up()), None, "one per answer");
    step(&mut world, result(session, "Lunch is $10."));
    settle(&mut world, 5_000);
    assert_eq!(dispatch(&mut world, follow_up()), None, "no chain of lookups");
}

#[test]
fn a_failed_anticipated_lookup_stays_silent() {
    let (mut world, session) = anticipated();
    let from = world.effects().len();
    step(&mut world, Input::Worker(session, WorkerEvent::Exited { code: Some(1) }));
    settle(&mut world, 5_000);
    assert!(spoken_since(&world, from).is_empty(), "the user did not request this lookup");
    assert_eq!(panel_since(&world, 0), Some(ANSWER));
    assert_eq!(world.hud().unwrap().suggestions, ["I couldn't find an answer for lunch prices."]);
    assert!(events(&world).iter().any(|e| matches!(e, BusEvent::JobFailed { .. })));
}

#[test]
fn a_hint_does_not_split_an_unspoken_reply() {
    for muted in [true, false] {
        let (mut world, session) = anticipated();
        if muted {
            step(&mut world, Input::User(UserInput::SetMute(true)));
        } else {
            world.crash_speech();
            settle(&mut world, 10);
        }
        world.script_brain(BrainReply::text(&["Take the train. ", "Get off at Oak."]));
        step(
            &mut world,
            Input::User(UserInput::Typed { text: Personal::new("How do I get there?".to_owned()) }),
        );
        let first_ms = u64::from(world.profile().brain.first_ms);
        settle(&mut world, first_ms);
        assert_eq!(world.hud().unwrap().speaking.as_deref(), Some("Take the train."));
        step(&mut world, result(session, "Lunch is $10."));
        settle(&mut world, 2_000);
        let state = world.hud().unwrap();
        assert_eq!(state.speaking.as_deref(), Some("Take the train. Get off at Oak."));
        assert_eq!(state.suggestions, ["Also looked up lunch prices."]);
        assert_eq!(panel_since(&world, 0), Some(ANSWER));
    }
}

#[test]
fn an_empty_result_keeps_the_previous_answer() {
    let mut world = answered(world());
    for empty in ["", " \n\t "] {
        let session = dispatch(&mut world, lookup()).expect("another lookup");
        let from = world.effects().len();
        step(&mut world, result(session, empty));
        settle(&mut world, 3_000);
        assert_eq!(panel_since(&world, 0), Some(ANSWER), "keep the useful panel");
        assert_eq!(
            world.hud().unwrap().suggestions,
            ["I couldn't find an answer for lunch options."]
        );
        assert!(spoken_since(&world, from).is_empty(), "no empty answer");
    }
}
