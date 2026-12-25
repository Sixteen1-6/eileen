//! No speaker takes Eileen's sound, through `Core::step`: what was not heard is on the HUD with the
//! rest of the reply, each utterance is tried aloud, and a question shows that it was taken.

use eileen_contracts::core_io::{AudioCmd, Effect, Input, PlaybackEvent};
use eileen_contracts::ids::{SpeakId, TurnId};
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};

use super::jobs::{finished, worker_ready};
use super::steering::start;
use super::{Harness, ask_brain, brain_turn, delta, done, spoken, timer_set, typed};

const fn clause_ready(speak: SpeakId) -> Input {
    Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 30, samples: 1_000 })
}

const fn played(speak: SpeakId, samples_played: u32) -> Input {
    Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played })
}

const BACK: Input = Input::Playback(PlaybackEvent::DeviceChanged);

/// The speakers' device is lost. It answers no stop, so the core's wait for its last position ends
/// on the core's own timer.
fn lose(h: &mut Harness) -> Vec<Effect> {
    let mut effects = h.step(Input::Playback(PlaybackEvent::Stalled));
    if h.core.turns().waiting_for_stop() {
        let (timer, at) = timer_set(&effects).expect("the wait has an end");
        h.now_ms = at.0 / 1_000_000;
        effects.extend(h.step(Input::Timer(timer)));
    }
    effects
}

/// A question whose answer has begun: its first sentence is being said, `heard` of its 1,000
/// samples are played, and more of the answer is still to come.
fn answering(heard: u32) -> (Harness, SpeakId, TurnId) {
    let mut h = Harness::new();
    let turn = ask_brain(&mut h, "Eileen, tell me about rivers");
    let speak = spoken(&h.step(delta(turn, "Rivers carry water to the sea. They "))).remove(0).0;
    h.step(clause_ready(speak));
    if heard > 0 {
        h.step(played(speak, heard));
    }
    (h, speak, turn)
}

/// A PC with no speakers, or whose only headset is gone: the first sound of a reply comes back as
/// `Stalled`, before or after the word that its clause is ready.
#[test]
fn an_answer_that_no_speaker_took_is_shown_whole_and_the_next_is_tried_aloud() {
    for ready_first in [false, true] {
        let mut h = Harness::new();
        let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
        let speak = spoken(&h.step(delta(turn, "It is two miles away. Take "))).remove(0).0;
        if ready_first {
            h.step(clause_ready(speak));
        }
        let effects = lose(&mut h);
        assert!(effects.contains(&Effect::Audio(AudioCmd::Stop { speak })), "{effects:?}");
        assert!(effects.contains(&Effect::Speech(SpeechCmd::Cancel { speak })), "{effects:?}");
        assert_eq!(h.hud_line(), Some("It is two miles away."), "ready first: {ready_first}");
        let mut more = h.step(delta(turn, "the coast road."));
        more.extend(h.step(done(turn)));
        assert!(spoken(&more).is_empty(), "the rest follows it there: {more:?}");
        assert_eq!(h.hud_line(), Some("It is two miles away. Take the coast road."));

        let turn = ask_brain(&mut h, "Eileen, and the lake?");
        assert_eq!(spoken(&h.step(delta(turn, "Five miles. "))).len(), 1, "one may be back");
    }
}

/// The HUD's line has the end of the answer too. "Go on" could only put the words from before that
/// in its place, so it waits for a speaker.
#[test]
fn what_was_not_heard_when_the_speaker_went_is_shown_and_said_once_one_is_back() {
    let (mut h, _, turn) = answering(500);
    lose(&mut h);
    assert_eq!(h.hud_line(), Some("water to the sea."), "from the word that was cut");
    h.step(delta(turn, "shape valleys."));
    h.step(done(turn));
    let line = Some("water to the sea. They shape valleys.");
    assert_eq!(h.hud_line(), line);
    let effects = h.say("Eileen, go on");
    assert!(spoken(&effects).is_empty(), "{effects:?}");
    assert_eq!(h.hud_line(), line);
    h.step(BACK);
    let said = spoken(&h.say("Eileen, go on"));
    assert_eq!(
        said.first().map(|(_, words)| words.join(" ")).as_deref(),
        Some("water to the sea.")
    );
}

#[test]
fn the_brain_is_told_what_was_heard_before_the_speaker_went() {
    let (mut h, ..) = answering(500);
    lose(&mut h);
    let (_, message) = brain_turn(&h.say("Eileen, what about lakes?")).expect("asked");
    assert!(message.contains("[interrupted] they heard: \"Rivers carry wa\""), "{message}");
}

/// A pause already reported where she is, so nothing is waited for.
#[test]
fn a_speaker_lost_while_the_user_speaks_over_her_shows_the_rest_at_once() {
    let (mut h, speak, _) = answering(400);
    for window in 1..=3 {
        h.step(Input::Voice(VoiceEvent::BargeInWindow { speak, window, prob_pct: 90 }));
    }
    h.step(Input::Playback(PlaybackEvent::Paused { speak, clause: 0, samples_played: 500 }));
    let effects = h.step(Input::Playback(PlaybackEvent::Stalled));
    assert!(effects.contains(&Effect::Audio(AudioCmd::Unduck)), "{effects:?}");
    assert_eq!(h.hud_line(), Some("water to the sea."));
}

/// The user's own words stopped it, so it is kept for "go on" and shown nowhere.
#[test]
fn a_reply_that_the_user_stopped_is_not_shown_when_the_speaker_goes() {
    let (mut h, ..) = answering(500);
    let effects = h.step(typed("stop"));
    let (timer, at) = timer_set(&effects).expect("the device has to say where it stopped");
    h.step(Input::Playback(PlaybackEvent::Stalled));
    h.now_ms = at.0 / 1_000_000;
    h.step(Input::Timer(timer));
    assert_eq!(h.hud_line(), None);
    assert_eq!(h.core.turns().rest(), Some("water to the sea."));
}

#[test]
fn a_fast_reply_and_an_announcement_that_no_speaker_took_are_shown() {
    let mut h = Harness::new();
    let (_, session) = start(&mut h, "general", "the report");
    h.step(Input::Worker(session, worker_ready()));
    assert_eq!(spoken(&h.say("Eileen, what time is it?")).len(), 1);
    lose(&mut h);
    assert_eq!(h.hud_line(), Some("It's 3:05 pm."));
    let effects = h.step(Input::Worker(session, finished()));
    let (timer, at) = timer_set(&effects).expect("a second of quiet");
    h.now_ms = at.0 / 1_000_000;
    assert_eq!(spoken(&h.step(Input::Timer(timer))).len(), 1, "announced");
    lose(&mut h);
    assert_eq!(h.hud_line(), Some("The report is done. Claude says: Done."));
}

/// The earcon says that a question was taken, and nobody hears it. Only sound that a device takes,
/// or the word that there is another one, says that it is heard again. The playback answers a pause
/// and a stop without a device too.
#[test]
fn a_question_that_no_speaker_can_answer_shows_that_it_was_taken() {
    let mut h = Harness::new();
    ask_brain(&mut h, "Eileen, how far is the sea?");
    assert_eq!(h.hud_line(), None, "the earcon said so");
    lose(&mut h);
    assert_eq!(h.hud_line(), Some("Thinking..."), "it waits for its answer in silence");
    let turn = ask_brain(&mut h, "Eileen, and the lake?");
    assert_eq!(h.hud_line(), Some("Thinking..."));
    let speak = spoken(&h.step(delta(turn, "Five miles. "))).remove(0).0;
    let (clause, samples_played) = (0, 10);
    for (report, works) in [
        (BACK, true),
        (played(speak, 10), true),
        (Input::Playback(PlaybackEvent::Drained { speak }), false),
        (Input::Playback(PlaybackEvent::Paused { speak, clause, samples_played }), false),
        (Input::Playback(PlaybackEvent::Stopped { speak, clause, samples_played }), false),
    ] {
        lose(&mut h);
        h.step(report.clone());
        ask_brain(&mut h, "Eileen, and the hills?");
        assert_eq!(h.hud_line().is_none(), works, "{report:?}: {:?}", h.hud_line());
    }
}
