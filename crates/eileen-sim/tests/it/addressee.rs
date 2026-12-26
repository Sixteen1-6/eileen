//! A follow-up that may not be for Eileen, over the whole simulated path (BUILD.md sections 2.3,
//! 2.8 and 2.12): the user talks on inside the conversation window, the brain is asked with
//! `[addressee: unsure]`, and ignores or answers it. Every step keeps every invariant the world
//! checks.

use eileen_contracts::bus::{BusEvent, TurnRoute};
use eileen_contracts::core_io::{ActivityEvent, Effect, Input, UserInput};
use eileen_contracts::harness::BrainCmd;
use eileen_contracts::ids::{Personal, TurnId};
use eileen_contracts::speech::{SpeechCmd, TurnEndReason, VoiceEvent};
use eileen_sim::parts::LOAD_MS;
use eileen_sim::resolver::SimResolver;
use eileen_sim::{BrainReply, Profile, World};

const FOLLOW_UP: &str = "and what about the streams";

pub(super) fn step(world: &mut World, input: Input) {
    let outcome = world.step(input);
    assert_eq!(outcome.violation, None, "{}", outcome.line);
}

pub(super) fn settle(world: &mut World, ms: u64) {
    for outcome in world.settle(ms) {
        assert_eq!(outcome.violation, None, "{}", outcome.line);
    }
    assert_eq!(world.pending_violation(), None, "after the last step");
}

/// The user speaks `text` as turn `n`: speech starts, 400 ms later the turn ends.
pub(super) fn say(world: &mut World, n: u64, text: &str) -> TurnId {
    let turn = TurnId::from_parts(world.now_ms(), u128::from(n));
    step(
        world,
        Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }),
    );
    settle(world, 400);
    end_of_turn(world, turn, text);
    turn
}

pub(super) fn end_of_turn(world: &mut World, turn: TurnId, text: &str) {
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
    let world = World::with_resolver(Profile::default_profile().unwrap(), 1, resolver);
    after_the_time(world, FOLLOW_UP, Some(BrainReply::text(deltas)))
}

/// Eileen has told the time; then the user says `text` and the brain sends `reply`, or what it
/// would in any run.
fn after_the_time(mut world: World, text: &str, reply: Option<BrainReply>) -> FollowUp {
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, LOAD_MS);
    say(&mut world, 1, "Eileen, what time is it?");
    settle(&mut world, 5_000);
    assert!(world.speaking().is_empty(), "she has told the time");
    if let Some(reply) = reply {
        world.script_brain(reply);
    }
    let from = world.effects().len();
    let turn = say(&mut world, 2, text);
    settle(&mut world, 3_000);
    let after = || world.effects().iter().skip(from);
    let marked = after().any(|e| {
        matches!(&e.body, Effect::Brain(BrainCmd::Turn { message, .. })
            if message.contains("[addressee: unsure]"))
    });
    assert!(marked, "the brain is told the gate was unsure");
    let said = said_since(&world, from);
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

/// Text of a turn that may not be for Eileen is kept back until it clearly is, which a tool call
/// shows. While she is muted it then comes on the HUD, and that is the answer.
#[test]
fn text_that_a_tool_call_lets_out_while_she_is_muted_answers_the_question() {
    let mut world = World::new(Profile::default_profile().unwrap(), 1);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, LOAD_MS);
    say(&mut world, 1, "Eileen, what time is it?");
    settle(&mut world, 5_000);
    world.script_brain(
        BrainReply::text(&["Sure, I will start that. "]).dispatching("the hello file", "make it"),
    );
    say(&mut world, 2, "play the next one");
    step(&mut world, Input::User(UserInput::SetMute(true)));
    let mut lines = Vec::new();
    for _ in 0..100 {
        settle(&mut world, 20);
        lines.push(world.hud().and_then(|hud| hud.speaking.clone()));
    }
    lines.dedup();
    let answer = "Sure, I will start that.".to_owned();
    assert_eq!(lines, [Some("Thinking...".to_owned()), Some(answer)]);
}

/// The line keeps an older answer while the brain is asked whether the words were for Eileen at all.
/// Let out at the end and in the same words, the new one changes nothing there.
#[test]
fn an_answer_in_the_words_of_the_line_is_told_by_it() {
    let mut world = World::new(Profile::default_profile().unwrap(), 1);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, LOAD_MS);
    say(&mut world, 1, "Eileen, what time is it?");
    settle(&mut world, 5_000);
    let answer = "Rivers carry water.";
    step(&mut world, Input::User(UserInput::SetMute(true)));
    world.script_brain(BrainReply::text(&[answer]));
    let typed = Personal::new("what is a river".to_owned());
    step(&mut world, Input::User(UserInput::Typed { text: typed }));
    settle(&mut world, 3_000);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    world.script_brain(BrainReply::text(&[answer]));
    say(&mut world, 2, "play the next one");
    step(&mut world, Input::User(UserInput::SetMute(true)));
    settle(&mut world, 3_000);
    let hud = world.hud().expect("a HUD");
    assert_eq!(hud.speaking.as_deref(), Some(answer));
    assert!(hud.heard.is_none(), "answered, so nothing is greyed");
}

/// The generator says both, so the random runs check every invariant over such turns too.
#[test]
fn a_run_has_follow_ups_that_its_brain_ignores_and_others_that_it_answers() {
    for (text, answered) in [("want coffee?", false), ("play the next one", true)] {
        let world = World::new(Profile::default_profile().unwrap(), 1);
        let FollowUp { world, said, .. } = after_the_time(world, text, None);
        assert_eq!(said.is_empty(), !answered, "{text}: {said}");
        let greyed = world.hud().is_some_and(|hud| hud.heard.is_some());
        assert_eq!(greyed, !answered, "{text}");
    }
}

/// Turns end in the pauses of a request, since a detector that waits for more would make every
/// answer late. What comes after the pause is still the request, which is answered once.
#[test]
fn a_request_that_a_pause_cut_is_answered_whole() {
    let mut world = World::new(Profile::default_profile().unwrap(), 1);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, LOAD_MS);
    let from = world.effects().len();
    say(&mut world, 1, "Eileen, tell me about");
    world.script_brain(BrainReply::text(&["Rivers carry water to the sea."]));
    say(&mut world, 2, "rivers and lakes");
    settle(&mut world, 5_000);
    let asked = asked_since(&world, from);
    assert_eq!(asked.len(), 2, "the first part, then the whole: {asked:?}");
    assert!(asked[1].contains("Eileen, tell me about rivers and lakes"), "{asked:?}");
    assert!(!asked[1].contains("[addressee: unsure]"), "it began with the name: {asked:?}");
    assert_eq!(said_since(&world, from), "Rivers carry water to the sea.");
}

/// The user goes on just as she begins to answer the first part, and hears no more of that.
#[test]
fn a_request_goes_on_over_the_answer_to_its_first_part() {
    let mut world = World::new(Profile::default_profile().unwrap(), 1);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, LOAD_MS);
    let from = world.effects().len();
    world.script_brain(BrainReply::text(&["About what? ", "I know of rivers and of lakes. "]));
    say(&mut world, 1, "Eileen, tell me about");
    until_she_speaks(&mut world, from);
    world.script_brain(BrainReply::text(&["Mountains are high."]));
    say(&mut world, 2, "the highest mountains");
    settle(&mut world, 8_000);
    let asked = asked_since(&world, from);
    assert_eq!(asked.len(), 2, "{asked:?}");
    for part in ["the highest mountains", "they heard: \"About", "[addressee: unsure]"] {
        assert!(asked[1].contains(part), "{part}: {asked:?}");
    }
    assert!(said_since(&world, from).ends_with("Mountains are high."));
}

/// The same talk was for somebody else in the room, and the user still gets the answer.
#[test]
fn an_answer_that_room_talk_cut_is_finished() {
    let mut world = World::new(Profile::default_profile().unwrap(), 1);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, LOAD_MS);
    let from = world.effects().len();
    world.script_brain(BrainReply::text(&["Rivers carry water to the sea. "]));
    say(&mut world, 1, "Eileen, tell me about rivers");
    until_she_speaks(&mut world, from);
    let answered = world.effects().len();
    world.script_brain(BrainReply::text(&["---ignore---"]));
    say(&mut world, 2, "want some coffee");
    settle(&mut world, 8_000);
    assert_eq!(asked_since(&world, from).len(), 2, "the brain says for whom it was");
    let rest = said_since(&world, answered);
    assert!("Rivers carry water to the sea.".ends_with(&rest) && !rest.is_empty(), "{rest:?}");
}

/// Runs until she has begun to speak since effect `from`.
pub(super) fn until_she_speaks(world: &mut World, from: usize) {
    for _ in 0..100 {
        if !said_since(world, from).is_empty() {
            return;
        }
        settle(world, 20);
    }
    panic!("she never spoke");
}

/// She is called, and asked after a pause as long as people make to see that she listens.
#[test]
fn a_question_after_the_name_said_alone_is_answered() {
    let mut world = World::new(Profile::default_profile().unwrap(), 1);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    settle(&mut world, LOAD_MS);
    let from = world.effects().len();
    say(&mut world, 1, "Eileen");
    settle(&mut world, 3_000);
    assert_eq!(asked_since(&world, from), [""; 0], "nothing to ask yet");
    assert_eq!(said_since(&world, from), "", "she only shows that she listens");
    world.script_brain(BrainReply::text(&["Rivers carry water to the sea."]));
    say(&mut world, 2, "tell me about rivers");
    settle(&mut world, 5_000);
    assert_eq!(asked_since(&world, from).len(), 1);
    assert_eq!(said_since(&world, from), "Rivers carry water to the sea.");
}

/// The words that were for her a moment ago are the video's now, and the brain never sees them. A
/// core that starts again while it plays is told so by the runtime.
#[test]
fn a_follow_up_needs_the_name_while_a_video_plays() {
    let resolver = SimResolver::with_follow_ups(&[FOLLOW_UP]);
    let mut world = World::with_resolver(Profile::default_profile().unwrap(), 1, resolver);
    step(&mut world, Input::User(UserInput::SetMute(false)));
    let video = |playing| Input::Activity(ActivityEvent::OtherAudio { playing });
    let mut n = 0;
    let mut asks = |world: &mut World, text: &str| {
        n += 1;
        say(world, n, "Eileen, what time is it?");
        settle(world, 5_000);
        let from = world.effects().len();
        n += 1;
        world.script_brain(BrainReply::text(&["Streams feed the rivers."]));
        say(world, n, text);
        settle(world, 5_000);
        !asked_since(world, from).is_empty()
    };
    settle(&mut world, LOAD_MS);
    step(&mut world, video(true));
    assert!(!asks(&mut world, FOLLOW_UP), "the video's words");
    assert!(asks(&mut world, &format!("Eileen, {FOLLOW_UP}")), "by name");
    world.restart_core();
    settle(&mut world, LOAD_MS);
    assert!(!asks(&mut world, FOLLOW_UP), "it plays on");
    step(&mut world, video(false));
    assert!(asks(&mut world, FOLLOW_UP), "it is over");
}

/// The messages the brain got since effect `from`.
pub(super) fn asked_since(world: &World, from: usize) -> Vec<String> {
    let mut asked = Vec::new();
    for effect in world.effects().iter().skip(from) {
        if let Effect::Brain(BrainCmd::Turn { message, .. }) = &effect.body {
            asked.push(message.clone());
        }
    }
    asked
}

/// What she said since effect `from`.
pub(super) fn said_since(world: &World, from: usize) -> String {
    let mut said = Vec::new();
    for effect in world.effects().iter().skip(from) {
        if let Effect::Speech(SpeechCmd::Speak { clauses, .. }) = &effect.body {
            said.extend(clauses.iter().map(String::as_str));
        }
    }
    said.join(" ")
}
