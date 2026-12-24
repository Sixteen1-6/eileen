//! A follow-up that may not be for Eileen, over the whole simulated path (BUILD.md sections 2.3,
//! 2.8 and 2.12): the user talks on inside the conversation window, the brain is asked with
//! `[addressee: unsure]`, and ignores or answers it. Every step keeps every invariant the world
//! checks.

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::core_io::{Effect, Input, UserInput};
use eileen_contracts::harness::BrainCmd;
use eileen_contracts::ids::{Personal, TurnId};
use eileen_contracts::speech::{SpeechCmd, TurnEndReason, VoiceEvent};
use eileen_sim::parts::LOAD_MS;
use eileen_sim::resolver::SimResolver;
use eileen_sim::{BrainReply, Profile, World};

const FOLLOW_UP: &str = "and what about the streams";

fn step(world: &mut World, input: Input) {
    let outcome = world.step(input);
    assert_eq!(outcome.violation, None, "{}", outcome.line);
}

fn settle(world: &mut World, ms: u64) {
    for outcome in world.settle(ms) {
        assert_eq!(outcome.violation, None, "{}", outcome.line);
    }
    assert_eq!(world.pending_violation(), None, "after the last step");
}

/// The user speaks `text` as turn `n`: speech starts, 400 ms later the turn ends.
fn say(world: &mut World, n: u64, text: &str) -> TurnId {
    let turn = TurnId::from_parts(world.now_ms(), u128::from(n));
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
    turn
}

/// What came of the follow-up: its turn, what Eileen said and the turn's bus events.
struct FollowUp {
    world: World,
    turn: TurnId,
    said: String,
    events: Vec<BusEvent>,
}

/// Eileen has told the time; then the user says [`FOLLOW_UP`] and the brain sends `deltas`.
fn follow_up(deltas: &[&str]) -> FollowUp {
    let resolver = SimResolver::with_follow_ups(&[FOLLOW_UP]);
    let mut world = World::with_resolver(Profile::default_profile().unwrap(), 1, resolver);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, LOAD_MS);
    say(&mut world, 1, "Eileen, what time is it?");
    settle(&mut world, 5_000);
    assert!(world.speaking().is_empty(), "she has told the time");
    world.script_brain(BrainReply::text(deltas));
    let from = world.effects().len();
    let turn = say(&mut world, 2, FOLLOW_UP);
    settle(&mut world, 3_000);
    let after = || world.effects().iter().skip(from);
    let marked = after().any(|e| {
        matches!(&e.body, Effect::Brain(BrainCmd::Turn { message, .. })
            if message.contains("[addressee: unsure]"))
    });
    assert!(marked, "the brain is told the gate was unsure");
    let said = after()
        .filter_map(|e| {
            if let Effect::Speech(SpeechCmd::Speak { clauses, .. }) = &e.body {
                Some(clauses.join(" "))
            } else {
                None
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    let events = world
        .published()
        .iter()
        .filter(|e| e.ctx.turn == Some(turn))
        .map(|e| e.body.clone())
        .collect();
    FollowUp { world, turn, said, events }
}

#[test]
fn words_not_for_eileen_are_never_spoken_or_known_and_show_greyed_for_a_while() {
    for deltas in
        [&["---ignore---"][..], &[" \n--", "-ign", "ore-", "--"], &["Not me.\n", "---ignore---"]]
    {
        let FollowUp { mut world, turn, said, events } = follow_up(deltas);
        assert_eq!(said, "", "{deltas:?}");
        assert!(
            !events.iter().any(|e| matches!(e, BusEvent::Heard { .. })),
            "{deltas:?}: {events:?}"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, BusEvent::TurnRouted { route: TurnRoute::Ignored, .. })),
            "{deltas:?}: {events:?}"
        );
        let line = world.hud().and_then(|hud| hud.heard.clone()).expect("the greyed line");
        assert_eq!((line.turn, line.addressed), (turn, Some(false)), "{deltas:?}");
        assert_eq!(line.text.get(), FOLLOW_UP);
        settle(&mut world, 30_000);
        assert!(world.hud().is_some_and(|hud| hud.heard.is_none()), "{deltas:?}: gone again");
    }
}

#[test]
fn a_follow_up_for_eileen_is_answered_whole_and_its_words_are_known() {
    let FollowUp { world, said, events, .. } =
        follow_up(&["Streams feed the rivers. ", "They start ", "in the hills."]);
    assert_eq!(said, "Streams feed the rivers. They start in the hills.");
    assert!(
        events.iter().any(|e| matches!(e, BusEvent::Heard { text } if text.get() == FOLLOW_UP)),
        "{events:?}"
    );
    assert!(world.hud().is_some_and(|hud| hud.heard.is_none()), "nothing greyed");
}
