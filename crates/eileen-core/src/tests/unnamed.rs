//! Speech without the name, through `Core::step` (BUILD.md section 2.8, "Speech without the name"):
//! what the judge is asked, what becomes of the words, and when nobody asks it. What only a yes lets
//! through is in `only_a_yes`.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::config::{Config, UnnamedSpeech};
use eileen_contracts::core_io::{
    ActivityEvent, AudioCmd, Earcon, Effect, Input, PlaybackEvent, TimerId, UserInput,
};
use eileen_contracts::hud::JudgeGap;
use eileen_contracts::ids::{JobId, SpeakId, TurnId};
use eileen_contracts::speech::{JudgeState, Judgement, SaidBy, SpeechCmd, VoiceEvent};

use super::calls::microphone;
use super::life::exited;
use super::{
    Harness, ask_brain, brain_turn, delta, done, end_of_turn, events, spoken, timer_set, typed,
};
use crate::CoreConfig;

mod only_a_yes;

const MARK: &str = "[addressee: unsure]";
const IGNORE: &str = "---ignore---";

const fn judge(state: JudgeState) -> Input {
    Input::Voice(VoiceEvent::Judge(state))
}

const fn verdict(turn: TurnId, verdict: Judgement) -> Input {
    Input::Voice(VoiceEvent::Judged { turn, verdict })
}

const fn plays(playing: bool) -> Input {
    Input::Activity(ActivityEvent::OtherAudio { playing })
}

/// A core whose speech process has the judge.
fn judging() -> Harness {
    let mut h = Harness::new();
    h.step(judge(JudgeState::Ready));
    h
}

fn set_to(unnamed: UnnamedSpeech) -> Harness {
    let mut config = CoreConfig { config: Config::default(), ..CoreConfig::default() };
    config.config.conversation.unnamed = unnamed;
    let mut h = Harness::with(config, Vec::new());
    h.step(judge(JudgeState::Ready));
    h
}

/// What the judge was asked.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    turn: TurnId,
    said: String,
    /// Who said each line before it, what, and how long before.
    before: Vec<(SaidBy, String, u32)>,
    /// The timer that ends the wait.
    late: TimerId,
}

fn asked(effects: &[Effect]) -> Option<Asked> {
    let (late, _) = timer_set(effects)?;
    effects.iter().find_map(|effect| {
        let Effect::Speech(SpeechCmd::Judge { turn, said, before }) = effect else { return None };
        let before = before.iter().map(|line| (line.by, line.text.get().clone(), line.ms_ago));
        Some(Asked { turn: *turn, said: said.get().clone(), before: before.collect(), late })
    })
}

/// Somebody says `text` without the name, and it waits for the judge: nothing else hears of it.
fn asks(h: &mut Harness, text: &str) -> Asked {
    let effects = h.say(text);
    let asked = asked(&effects).unwrap_or_else(|| panic!("the judge is asked: {effects:?}"));
    assert!(events(&effects).is_empty() && brain_turn(&effects).is_none(), "{effects:?}");
    assert!(h.greyed().is_none_or(|(turn, _)| turn != asked.turn), "nobody knows yet");
    asked
}

/// The words went to nobody but the HUD, greyed.
fn greyed(h: &Harness, effects: &[Effect], words: &str) -> bool {
    events(effects).is_empty()
        && brain_turn(effects).is_none()
        && h.greyed().is_some_and(|(_, shown)| shown == words)
}

/// The message in which the brain got the words marked, and whether a sound told of it.
fn passed(effects: &[Effect]) -> Option<(String, bool)> {
    let (_, message) = brain_turn(effects)?;
    let earcon = effects.contains(&Effect::Audio(AudioCmd::Earcon(Earcon::Routed)));
    message.contains(MARK).then_some((message, earcon))
}

fn heard(effects: &[Effect]) -> bool {
    events(effects).iter().any(|event| matches!(event, BusEvent::Heard { .. }))
}

/// She says `text` to its end, two seconds after the question.
fn she_says(h: &mut Harness, question: &str, text: &str) {
    let turn = ask_brain(h, question);
    h.wait(2_000);
    let mut effects = h.step(delta(turn, text));
    effects.extend(h.step(done(turn)));
    assert_eq!(h.hear(&effects).join(" "), text);
}

#[test]
fn a_no_greys_the_words_and_nothing_leaves_the_computer() {
    let mut h = judging();
    let ask = asks(&mut h, "did you feed the cat");
    assert_eq!((ask.said.as_str(), ask.before.len()), ("did you feed the cat", 0));
    let effects = h.step(verdict(ask.turn, Judgement::No));
    assert!(greyed(&h, &effects, "did you feed the cat"), "{effects:?}");
}

#[test]
fn a_yes_and_a_not_sure_go_to_the_brain_which_has_the_last_word() {
    for (said, sound) in [(Judgement::Yes, true), (Judgement::Unsure, false)] {
        let mut h = judging();
        let ask = asks(&mut h, "what's the capital of France");
        let effects = h.step(verdict(ask.turn, said));
        let (message, earcon) = passed(&effects).expect("the brain is asked, marked");
        assert!(message.contains("[heard] what's the capital of France"), "{message}");
        assert_eq!(earcon, sound, "she does not beep at a room that talks: {effects:?}");
        assert!(!heard(&effects), "the words wait for the brain: {effects:?}");
        let effects = h.step(delta(ask.turn, "Paris. It has been for long. "));
        assert!(heard(&effects) && !spoken(&effects).is_empty(), "it was for her: {effects:?}");

        let mut h = judging();
        let ask = asks(&mut h, "what's the capital of France");
        h.step(verdict(ask.turn, said));
        let effects = h.step(delta(ask.turn, IGNORE));
        assert!(spoken(&effects).is_empty() && !heard(&effects), "{effects:?}");
        assert!(h.greyed().is_some(), "it was not for her after all");
    }
}

/// Nobody has to wait for a model that is stuck, and its answer that comes after all is for
/// words that are gone.
#[test]
fn a_late_judge_is_a_not_sure() {
    let mut h = judging();
    let ask = asks(&mut h, "what's the capital of France");
    h.wait(600);
    let effects = h.step(Input::Timer(ask.late));
    assert_eq!(passed(&effects).map(|(_, earcon)| earcon), Some(false), "{effects:?}");
    let effects = h.step(verdict(ask.turn, Judgement::No));
    assert!(effects.is_empty() && h.greyed().is_none(), "{effects:?}");
}

#[test]
fn a_judge_that_is_late_too_often_rests_for_a_minute() {
    let mut h = judging();
    for text in ["one of them", "two of them"] {
        let ask = asks(&mut h, text);
        let effects = h.step(Input::Timer(ask.late));
        let turn = brain_turn(&effects).expect("a not sure").0;
        h.step(delta(turn, IGNORE));
        h.step(done(turn));
        let ask = asks(&mut h, "not late");
        h.step(verdict(ask.turn, Judgement::No));
        assert_eq!(h.name_needed(), None);
    }
    let ask = asks(&mut h, "three of them");
    let effects = h.step(Input::Timer(ask.late));
    assert!(passed(&effects).is_some(), "it is still a not sure: {effects:?}");
    let (rested, at) = timer_set(&effects).expect("the end of the rest");
    assert_eq!(at.0 - h.now().0.0, 60_000_000_000);
    assert_eq!(h.name_needed(), Some(JudgeGap::Late));
    h.step(delta(ask.turn, IGNORE));
    h.step(done(ask.turn));
    let effects = h.say("four of them");
    assert!(greyed(&h, &effects, "four of them"), "nobody asks it: {effects:?}");
    h.now_ms = at.0 / 1_000_000;
    h.step(Input::Timer(rested));
    assert_eq!(h.name_needed(), None);
    let ask = asks(&mut h, "five of them");
    assert!(ask.before.is_empty(), "nothing was kept while it rested: {ask:?}");
}

#[test]
fn it_reads_the_last_four_lines_of_the_minute_before() {
    let mut h = judging();
    for text in ["who has the keys", "they are on the table"] {
        let ask = asks(&mut h, text);
        h.step(verdict(ask.turn, Judgement::No));
        h.wait(3_600);
    }
    she_says(&mut h, "Eileen, how far is the sea?", "Two miles.");
    h.wait(1_600);
    let ask = asks(&mut h, "and the lake");
    let line = |by, text: &str, ago| (by, text.to_owned(), ago);
    assert_eq!(
        ask.before,
        [
            line(SaidBy::Someone, "who has the keys", 11_600),
            line(SaidBy::Someone, "they are on the table", 7_600),
            line(SaidBy::ToEileen, "Eileen, how far is the sea?", 3_600),
            line(SaidBy::Eileen, "Two miles.", 1_600),
        ]
    );
    h.step(verdict(ask.turn, Judgement::No));
    h.wait(1_600);
    let ask = asks(&mut h, "or the river");
    assert_eq!(ask.before.len(), 4);
    assert_eq!(ask.before[3], line(SaidBy::Someone, "and the lake", 1_600), "the oldest is gone");
    h.step(verdict(ask.turn, Judgement::No));
    h.wait(60_001);
    assert_eq!(asks(&mut h, "never mind").before, [], "all of it is more than a minute ago");
}

/// Whether a question was for her the brain says, and the lines tell the judge that.
#[test]
fn the_lines_say_whom_a_judged_question_was_for() {
    for (reply, by) in [("Paris. It has been. ", SaidBy::ToEileen), (IGNORE, SaidBy::Someone)] {
        let mut h = judging();
        let ask = asks(&mut h, "what's the capital of France");
        let mut effects = h.step(verdict(ask.turn, Judgement::Yes));
        effects.extend(h.step(delta(ask.turn, reply)));
        effects.extend(h.step(done(ask.turn)));
        h.hear(&effects);
        h.wait(1_000);
        let ask = asks(&mut h, "how big is it");
        assert_eq!(ask.before[0].0, by, "{ask:?}");
        assert_eq!(ask.before.len(), if by == SaidBy::ToEileen { 2 } else { 1 }, "{ask:?}");
    }
}

/// She answers the parts of a question together, so all of them were for her.
#[test]
fn the_lines_say_it_of_every_part_of_a_question() {
    let yes = |h: &mut Harness, text: &str| {
        let ask = asks(h, text);
        h.step(verdict(ask.turn, Judgement::Yes))
    };
    for sure in [true, false] {
        let mut h = judging();
        let goes_on = if sure {
            ask_brain(&mut h, "Eileen, how far is the sea?");
            h.say("from here")
        } else {
            yes(&mut h, "how far is the sea?");
            yes(&mut h, "from here")
        };
        let (turn, message) = brain_turn(&goes_on).expect("one question");
        assert!(message.contains("how far is the sea? from here"), "{message}");
        h.step(delta(turn, "Two miles. It is a nice walk. "));
        h.step(done(turn));
        h.wait(4_000);
        let before = asks(&mut h, "did you feed the cat").before;
        let by: Vec<SaidBy> = before.iter().map(|line| line.0).collect();
        assert_eq!(by[..2], [SaidBy::ToEileen, SaidBy::ToEileen], "{before:?}");
    }
}

/// A long story costs the model no more time than a short one, and the end of it says whom it was
/// for.
#[test]
fn it_reads_the_last_500_characters() {
    let mut h = judging();
    let story = format!("{} is that right", "é".repeat(700));
    let ask = asks(&mut h, &story);
    assert_eq!(ask.said.chars().count(), 500);
    assert!(ask.said.ends_with("é is that right"));
    let effects = h.step(verdict(ask.turn, Judgement::Yes));
    let (message, _) = passed(&effects).expect("the brain is asked");
    assert!(message.contains(&story), "the brain gets it all");
}

#[test]
fn what_ends_while_words_wait_is_judged_with_them() {
    let mut h = judging();
    let first = asks(&mut h, "can you check");
    h.wait(100);
    let both = asks(&mut h, "whether the shop is open");
    assert_eq!(both.said, "can you check whether the shop is open");
    assert!(both.before.is_empty(), "the first part is no line before it: {both:?}");
    for late in [verdict(first.turn, Judgement::No), Input::Timer(first.late)] {
        assert!(h.step(late).is_empty(), "nobody waits for the first part alone");
    }
    let effects = h.step(verdict(both.turn, Judgement::Yes));
    let (message, _) = passed(&effects).expect("the brain gets both");
    assert!(message.contains("[heard] can you check whether the shop is open"), "{message}");

    // Three at most: what a fourth turn finds waiting has waited for long enough.
    let mut h = judging();
    for text in ["one", "two", "three"] {
        asks(&mut h, text);
        h.wait(100);
    }
    let effects = h.say("four");
    let (message, _) = passed(&effects).expect("a not sure");
    assert!(message.contains("[heard] one two three\n"), "{message}");
    assert_eq!(asked(&effects).expect("and the judge is asked again").said, "four");
}

/// Either part alone is no command, and the judge cannot tell whether the room said them.
#[test]
fn what_makes_a_command_only_together_is_for_the_brain() {
    let mut h = judging();
    asks(&mut h, "what time");
    let both = asks(&mut h, "is it");
    let effects = h.step(verdict(both.turn, Judgement::Unsure));
    let (message, _) = passed(&effects).expect("the brain is asked, marked");
    assert!(message.contains("[heard] what time is it\n"), "{message}");
}

#[test]
fn the_name_said_alone_is_for_the_words_that_wait() {
    let mut h = judging();
    let ask = asks(&mut h, "what's the capital of France");
    h.wait(100);
    let effects = h.say("Eileen?");
    let (_, message) = brain_turn(&effects).expect("they are for her");
    assert!(message.contains("[heard] what's the capital of France Eileen?"), "{message}");
    assert!(!message.contains(MARK), "nothing is left to decide: {message}");
    assert!(h.step(verdict(ask.turn, Judgement::No)).is_empty() && h.greyed().is_none());
}

#[test]
fn anything_else_said_to_her_ends_the_wait() {
    let others: [fn(&mut Harness) -> Vec<Effect>; 3] = [
        |h| h.say("Eileen, how far is the sea?"),
        |h| h.say("what time is it"),
        |h| h.step(typed("how far is the sea?")),
    ];
    for other in others {
        let mut h = judging();
        let ask = asks(&mut h, "did you feed the cat");
        let effects = other(&mut h);
        assert!(!events(&effects).is_empty(), "it is answered: {effects:?}");
        assert_eq!(h.greyed().map(|(_, words)| words), Some("did you feed the cat"));
        for late in [verdict(ask.turn, Judgement::Yes), Input::Timer(ask.late)] {
            assert!(h.step(late).is_empty(), "nobody waits any more");
        }
    }
}

#[test]
fn a_mute_other_audio_and_the_end_of_the_speech_process_grey_what_waits() {
    for input in [Input::User(UserInput::SetMute(true)), plays(true), exited()] {
        let mut h = judging();
        let ask = asks(&mut h, "did you feed the cat");
        let effects = h.step(input.clone());
        assert!(brain_turn(&effects).is_none(), "{effects:?}");
        assert_eq!(h.greyed().map(|(_, words)| words), Some("did you feed the cat"), "{input:?}");
        assert_eq!(h.step(verdict(ask.turn, Judgement::Yes)), Vec::new(), "{input:?}");
    }
}

/// They may be the first words of the call.
#[test]
fn a_call_drops_what_waits() {
    let mut h = judging();
    let ask = asks(&mut h, "hi it's me");
    let effects = h.step(microphone(true));
    assert!(events(&effects).is_empty() && h.greyed().is_none(), "{effects:?}");
    assert_eq!(h.step(verdict(ask.turn, Judgement::Yes)), Vec::new());
}

#[test]
fn a_mute_forgets_what_was_said_before_it() {
    let mut h = judging();
    let ask = asks(&mut h, "did you feed the cat");
    h.step(verdict(ask.turn, Judgement::No));
    h.step(Input::User(UserInput::SetMute(true)));
    h.step(Input::User(UserInput::SetMute(false)));
    assert_eq!(asks(&mut h, "yes I did").before, []);
}

/// What needs no judge, or must not reach it.
#[test]
fn it_is_not_asked_about_everything() {
    let room = "did you feed the cat";
    let mut h = judging();
    let effects = h.say("uh-huh");
    assert!(greyed(&h, &effects, "uh-huh"), "a backchannel: {effects:?}");

    let mut h = judging();
    h.step(plays(true));
    let effects = h.say(room);
    assert!(greyed(&h, &effects, room), "beside a video: {effects:?}");

    let mut h = judging();
    h.turns += 1;
    let turn = TurnId::from_parts(h.turns, 9);
    let start = VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 };
    h.step(Input::Voice(start));
    h.step(plays(true));
    h.step(plays(false));
    let effects = h.step(Input::Voice(end_of_turn(turn, room)));
    assert!(greyed(&h, &effects, room), "a video in the middle of it: {effects:?}");

    let mut h = judging();
    h.step(microphone(true));
    let effects = h.say(room);
    assert!(effects.is_empty() && h.greyed().is_none(), "in a call: {effects:?}");

    let mut h = judging();
    h.turns += 1;
    let turn = TurnId::from_parts(h.turns, 9);
    let late = VoiceEvent::SpeechStarted { turn, source: 0, replayed: true, frame: 0 };
    h.step(Input::Voice(late));
    let effects = h.step(Input::Voice(end_of_turn(turn, room)));
    assert!(greyed(&h, &effects, room), "heard late: {effects:?}");

    let mut h = judging();
    she_says(&mut h, "Eileen, tell me about rivers", "Rivers carry water to the sea.");
    let effects = h.say("rivers carry water to the sea");
    assert!(greyed(&h, &effects, "rivers carry water to the sea"), "her voice: {effects:?}");
}

/// Nothing said beside a video or in a call is kept for it either.
#[test]
fn nothing_from_a_video_or_a_call_is_a_line() {
    let mut h = judging();
    h.step(plays(true));
    h.say("Eileen, how far is the sea?");
    h.step(plays(false));
    h.step(microphone(true));
    h.say("Eileen, how far is the lake?");
    h.step(microphone(false));
    h.wait(3_000);
    assert_eq!(asks(&mut h, "did you feed the cat").before, []);
}

/// The computer hears of a call a moment after its first words.
#[test]
fn a_call_forgets_what_was_said_before_it() {
    let mut h = judging();
    let ask = asks(&mut h, "hi, it's me");
    h.step(verdict(ask.turn, Judgement::No));
    h.step(microphone(true));
    h.step(microphone(false));
    assert_eq!(asks(&mut h, "did you feed the cat").before, []);
}

#[test]
fn without_the_judge_the_name_is_needed_and_the_screen_says_why() {
    let room = "what's the capital of France";
    for (state, gap) in [
        (None, Some(JudgeGap::Unknown)),
        (Some(JudgeState::FilesMissing), Some(JudgeGap::FilesMissing)),
        (Some(JudgeState::NotLoaded), Some(JudgeGap::NotLoaded)),
    ] {
        let mut h = Harness::new();
        if let Some(state) = state {
            h.step(judge(state));
        }
        let effects = h.say(room);
        assert!(greyed(&h, &effects, room), "{state:?}: {effects:?}");
        assert_eq!(h.name_needed(), gap);
        assert!(brain_turn(&h.say(&format!("Eileen, {room}"))).is_some(), "by name");
    }
    // Each start of the process begins without it.
    let mut h = judging();
    h.step(exited());
    h.step(super::speech(super::ready()));
    assert_eq!(h.name_needed(), Some(JudgeGap::Unknown));
    let effects = h.say(room);
    assert!(greyed(&h, &effects, room), "{effects:?}");
}

#[test]
fn the_user_can_let_the_brain_hear_it_all_or_nobody() {
    let room = "what's the capital of France";
    let mut h = set_to(UnnamedSpeech::Brain);
    let effects = h.say(room);
    assert_eq!(passed(&effects).map(|(_, earcon)| earcon), Some(false), "{effects:?}");
    assert_eq!(asked(&effects), None);
    h.step(judge(JudgeState::NotLoaded));
    assert_eq!(h.name_needed(), None, "it needs no judge");

    let mut h = set_to(UnnamedSpeech::Window);
    h.step(judge(JudgeState::Ready));
    assert_eq!(h.name_needed(), Some(JudgeGap::TurnedOff));
    let effects = h.say(room);
    assert!(greyed(&h, &effects, room), "{effects:?}");
}

/// She answers, is 500 ms into it, and pauses since somebody talks.
fn talked_over() -> (Harness, SpeakId, TurnId) {
    let mut h = judging();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let reply = "Rivers carry water to the sea. They begin as springs. ";
    let speak = spoken(&h.step(delta(turn, reply))).first().expect("she answers").0;
    h.step(done(turn));
    for clause in 0..2 {
        h.step(Input::Voice(VoiceEvent::ClauseReady { speak, clause, chars: 30, samples: 1_000 }));
    }
    h.step(Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played: 500 }));
    h.wait(3_000);
    h.turns += 1;
    let turn = TurnId::from_parts(h.turns, u128::from(h.turns) + 77);
    h.step(Input::Voice(VoiceEvent::SpeechStarted { turn, source: 0, replayed: false, frame: 0 }));
    for window in 1..=3 {
        h.step(Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 }));
    }
    assert!(h.core.turns().paused());
    h.wait(200);
    (h, speak, turn)
}

#[test]
fn paused_by_the_words_she_goes_on_after_a_no_and_stops_for_the_rest() {
    let (mut h, speak, turn) = talked_over();
    let ask = asked(&h.step(Input::Voice(end_of_turn(turn, "who left this here")))).unwrap();
    assert_eq!(ask.before.last().map(|line| (line.0, line.2)), Some((SaidBy::Eileen, 0)));
    assert!(h.core.turns().paused(), "nobody knows yet");
    let effects = h.step(verdict(turn, Judgement::No));
    assert!(effects.contains(&Effect::Audio(AudioCmd::Resume { speak })), "{effects:?}");

    let (mut h, speak, turn) = talked_over();
    h.step(Input::Voice(end_of_turn(turn, "who lives in them")));
    let mut effects = h.step(verdict(turn, Judgement::Yes));
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{effects:?}");
    let stop = PlaybackEvent::Stopped { speak, clause: 0, samples_played: 500 };
    effects.extend(h.step(Input::Playback(stop)));
    assert!(passed(&effects).is_some(), "{effects:?}");
    // The brain ignores it, so she says the rest of her answer.
    let mut effects = h.step(delta(turn, IGNORE));
    effects.extend(h.step(done(turn)));
    assert!(!spoken(&effects).is_empty(), "{effects:?}");
}

/// The pause is over before the judge is late, and what it lets through later stops her.
#[test]
fn she_goes_on_while_words_still_wait() {
    let (mut h, speak, turn) = talked_over();
    let ask = asked(&h.step(Input::Voice(end_of_turn(turn, "who lives in them")))).unwrap();
    h.wait(400);
    let (decide, _) = h.core.timers.live[&crate::TimerKind::BargeIn];
    let effects = h.step(Input::Timer(decide));
    assert!(effects.contains(&Effect::Audio(AudioCmd::Resume { speak })), "{effects:?}");
    let effects = h.step(verdict(ask.turn, Judgement::Unsure));
    assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{effects:?}");
}

/// She would talk over the question that it turns out to be.
#[test]
fn her_news_waits_while_words_do() {
    let mut h = judging();
    h.wait(5_000);
    let ask = asks(&mut h, "what's the capital of France");
    h.core.queue_test_announcement(JobId::from_parts(1, 1), "The report is done.");
    let pause = |effects: &[Effect]| {
        let timers = effects.iter().filter(|e| matches!(e, Effect::SetTimer { .. }));
        timers.count()
    };
    assert_eq!(pause(&h.step(plays(false))), 0, "no pause has begun");
    let effects = h.step(verdict(ask.turn, Judgement::No));
    assert!(pause(&effects) > 0, "now one has: {effects:?}");
}

impl Harness {
    /// Why the HUD says that the name is needed.
    fn name_needed(&self) -> Option<JudgeGap> {
        self.hud.as_ref().and_then(|state| state.indicators.name_needed)
    }
}
