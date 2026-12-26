//! No speaker takes Eileen's sound, through `Core::step`: what was not heard is on the HUD with the
//! rest of the reply, each reply is tried aloud, a question shows that it was taken, and news of
//! jobs waits for a speaker with a place of its own on the HUD.

use eileen_contracts::core_io::{ActivityEvent, AudioCmd, Effect, Input, PlaybackEvent, UserInput};
use eileen_contracts::ids::{JobId, SpeakId, TurnId, WorkerSessionId};
use eileen_contracts::speech::{SpeechCmd, VoiceEvent};

use super::calls::microphone;
use super::jobs::{finished, worker_ready};
use super::screen::{at_a_pause, close, deep_answer};
use super::steering::start;
use super::{Harness, ask_brain, brain_turn, cli, delta, done, spoken, timer_set, typed};
use crate::CoreConfig;

pub(super) const fn clause_ready(speak: SpeakId) -> Input {
    Input::Voice(VoiceEvent::ClauseReady { speak, clause: 0, chars: 30, samples: 1_000 })
}

const fn played(speak: SpeakId, samples_played: u32) -> Input {
    Input::Playback(PlaybackEvent::Played { speak, clause: 0, samples_played })
}

const BACK: Input = Input::Playback(PlaybackEvent::DeviceChanged);

/// The speakers' device is lost. It answers no stop, so the core's wait for its last position ends
/// on the core's own timer.
pub(super) fn lose(h: &mut Harness) -> Vec<Effect> {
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

/// The end of the answer was only shown, and "go on" says that too. It tries whether or not the core
/// heard of a speaker: a device that is back unreported takes it, and with none the words return.
#[test]
fn go_on_says_all_that_the_hud_has_of_an_answer_whose_speaker_went() {
    let (mut h, _, turn) = answering(500);
    lose(&mut h);
    assert_eq!(h.hud_line(), Some("water to the sea."), "from the word that was cut");
    h.step(delta(turn, "shape valleys."));
    h.step(done(turn));
    let line = "water to the sea. They shape valleys.";
    assert_eq!(h.hud_line(), Some(line));
    for back in [false, false, true] {
        if back {
            h.step(BACK);
        }
        let said = spoken(&h.say("Eileen, go on"));
        assert_eq!(said.first().map(|(_, words)| words.join(" ")).as_deref(), Some(line));
        lose(&mut h);
        assert_eq!(h.hud_line(), Some(line), "nobody heard it");
    }
}

/// What is left of it follows on the HUD, and "go on" would cut it off there.
#[test]
fn go_on_with_no_speaker_leaves_an_answer_that_still_comes_alone() {
    let (mut h, _, turn) = answering(500);
    lose(&mut h);
    let effects = h.say("Eileen, go on");
    assert!(!effects.iter().any(|e| matches!(e, Effect::Brain(_))), "{effects:?}");
    assert!(spoken(&effects).is_empty(), "{effects:?}");
    h.step(delta(turn, "shape valleys."));
    h.step(done(turn));
    assert_eq!(h.hud_line(), Some("water to the sea. They shape valleys."));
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

/// Talk in the room that may not be for her leaves the line where it is, also while the core waits
/// for the position of a device that is gone.
#[test]
fn talk_in_the_room_right_after_the_loss_leaves_the_rest_on_the_hud() {
    let mut h = Harness::with(CoreConfig::default(), vec!["and we could take the bikes"]);
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    let speak = spoken(&h.step(delta(turn, "It is two miles away. "))).remove(0).0;
    h.step(done(turn));
    h.step(clause_ready(speak));
    h.step(played(speak, 500));
    let effects = h.step(Input::Playback(PlaybackEvent::Stalled));
    let (timer, _) = timer_set(&effects).expect("the wait has an end");
    h.say("and we could take the bikes");
    let (talk, message) = brain_turn(&h.step(Input::Timer(timer))).expect("asked");
    assert!(message.contains("[addressee: unsure]"), "{message}");
    assert_eq!(h.hud_line(), Some("miles away."));
    h.step(delta(talk, "---ignore---"));
    h.step(done(talk));
    assert_eq!(h.hud_line(), Some("miles away."));
}

const REPORT: &str = "The report is done. Claude says: Done.";
const LETTER: &str = "The letter is done. Claude says: Done.";

/// Nor is it after a stop that comes in the moment before the core knows where she stopped.
#[test]
fn a_reply_that_the_user_stops_right_after_the_loss_is_not_shown() {
    let (mut h, ..) = answering(500);
    let effects = h.step(Input::Playback(PlaybackEvent::Stalled));
    let (timer, at) = timer_set(&effects).expect("the device has to say where it stopped");
    h.step(typed("stop"));
    h.now_ms = at.0 / 1_000_000;
    h.step(Input::Timer(timer));
    assert_eq!(h.hud_line(), None);
    assert_eq!(h.core.turns().rest(), Some("water to the sea."), "for \"go on\"");
}

/// The user types something in the moment before the core knows where she stopped, and somebody talks
/// before that is answered. The answer is on the HUD, and the older words do not take its place.
#[test]
fn a_command_right_after_the_loss_takes_the_place_of_the_rest() {
    let mut h = Harness::with(CoreConfig::default(), vec!["and we could take the bikes"]);
    let turn = ask_brain(&mut h, "Eileen, how far is the sea?");
    let speak = spoken(&h.step(delta(turn, "It is two miles away. "))).remove(0).0;
    h.step(done(turn));
    h.step(clause_ready(speak));
    h.step(played(speak, 500));
    let effects = h.step(Input::Playback(PlaybackEvent::Stalled));
    let (timer, _) = timer_set(&effects).expect("the wait has an end");
    h.step(cli("what time is it"));
    h.say("and we could take the bikes");
    h.step(Input::Timer(timer));
    assert_eq!(h.hud_line(), Some("It's 3:05 pm."));
}

/// The news that has a row of its own on the HUD, with the job it is about.
fn rows(h: &Harness) -> Vec<(JobId, &str)> {
    let jobs = &h.hud.as_ref().expect("a HUD state").jobs;
    jobs.iter().filter_map(|job| Some((job.id, job.line.as_ref()?.get().as_str()))).collect()
}

/// A job called `title`, with its worker at work.
fn working(h: &mut Harness, title: &str) -> (JobId, WorkerSessionId) {
    let (job, session) = start(h, "general", title);
    h.step(Input::Worker(session, worker_ready()));
    (job, session)
}

/// The brain says `answer`, and no speaker takes it.
fn answered_unheard(h: &mut Harness, question: &str, answer: &str) {
    let turn = ask_brain(h, question);
    assert_eq!(spoken(&h.step(delta(turn, answer))).len(), 1, "tried aloud");
    lose(h);
    h.step(done(turn));
}

/// News waits for a speaker as it does for an unmute, and until then it is on the HUD. No piece of
/// it takes the place of an answer that nobody heard, nor that of another.
#[test]
fn news_waits_for_a_speaker_in_a_place_of_its_own_on_the_hud() {
    let mut h = Harness::new();
    let (report, session) = working(&mut h, "the report");
    let (letter, other) = working(&mut h, "the letter");
    answered_unheard(&mut h, "Eileen, how far is the sea?", "It is two miles away. ");
    h.step(Input::Worker(session, finished()));
    h.step(Input::Worker(other, finished()));
    for _ in 0..3 {
        assert_eq!(h.hud_line(), Some("It is two miles away."));
        assert_eq!(rows(&h), [(report, REPORT), (letter, LETTER)]);
        assert!(at_a_pause(&mut h).is_empty(), "nobody would hear it");
    }
    h.step(BACK);
    assert_eq!(at_a_pause(&mut h).join(" "), REPORT);
    assert_eq!(at_a_pause(&mut h).join(" "), LETTER);
    assert!(at_a_pause(&mut h).is_empty() && rows(&h).is_empty(), "each is told once");
}

/// Its first words found no speaker, or it was cut off halfway.
#[test]
fn news_that_the_lost_speaker_cut_off_is_told_again_whole() {
    for heard in [0, 500] {
        let mut h = Harness::new();
        let (_, session) = working(&mut h, "the report");
        h.step(Input::Worker(session, finished()));
        h.wait(1_000);
        let told = h.step(Input::Activity(ActivityEvent::PhysicalInput));
        let speak = spoken(&told).remove(0).0;
        if heard > 0 {
            h.step(clause_ready(speak));
            h.step(played(speak, heard));
        }
        lose(&mut h);
        assert_eq!(h.hud_line(), Some(REPORT), "the line is free");
        assert!(rows(&h).is_empty(), "it is there once");
        let effects = h.say("Eileen, go on");
        assert!(spoken(&effects).is_empty(), "no reply was cut off: {effects:?}");
        assert_eq!(h.hud_line(), Some(REPORT));
        h.step(BACK);
        assert_eq!(at_a_pause(&mut h).join(" "), REPORT);
    }
}

/// On a PC without a speaker nothing says that the user read it. It stays through the answer to
/// what they ask next, since that is when they look, and it does not pile up.
#[test]
fn news_that_nobody_can_hear_leaves_with_the_question_after_an_answer_beside_it() {
    let mut h = Harness::new();
    let (report, session) = working(&mut h, "the report");
    let (letter, other) = working(&mut h, "the letter");
    lose(&mut h);
    h.step(Input::Worker(session, finished()));
    assert_eq!(h.hud_line(), Some(REPORT), "nothing else is there");
    let turn = brain_turn(&h.step(cli("how far is the sun?"))).expect("asked").0;
    h.step(delta(turn, "It is far. "));
    assert_eq!((h.hud_line(), rows(&h)), (Some("Thinking..."), vec![(report, REPORT)]));
    lose(&mut h);
    h.step(done(turn));
    h.say("so I told him");
    ask_brain(&mut h, "Eileen, how far is the sea");
    assert_eq!(rows(&h), [(report, REPORT)], "no answer that the user asked for came yet");
    answered_unheard(&mut h, "Eileen, from here?", "It is two miles away. ");
    assert_eq!(rows(&h), [(report, REPORT)], "beside the answer");
    h.step(Input::Worker(other, finished()));
    assert_eq!(rows(&h), [(report, REPORT), (letter, LETTER)]);
    h.step(typed("what time is it"));
    assert_eq!((h.hud_line(), rows(&h)), (None, vec![(letter, LETTER)]), "a command counts too");
    lose(&mut h);
    assert_eq!(h.hud_line(), Some("It's 3:05 pm."), "nor did a speaker take that");
    ask_brain(&mut h, "Eileen, and the lake?");
    assert_eq!(rows(&h), []);
    h.step(typed("stop"));
    h.step(BACK);
    assert!(at_a_pause(&mut h).is_empty(), "it is old news by now");
}

/// The question may have been for somebody else until its answer came. What counts is
/// the news that was on the HUD when the user asked it.
#[test]
fn a_question_that_proves_to_be_for_her_leaves_what_came_after_it_on_the_hud() {
    for gone in [true, false] {
        let mut h = Harness::with(CoreConfig::default(), vec!["and the lakes too"]);
        let (report, session) = working(&mut h, "the report");
        let (letter, other) = working(&mut h, "the letter");
        if gone {
            lose(&mut h);
        }
        h.step(Input::Worker(session, finished()));
        let (turn, message) = brain_turn(&h.say("and the lakes too")).expect("asked");
        assert!(message.contains("[addressee: unsure]"), "{message}");
        lose(&mut h);
        h.step(Input::Worker(other, finished()));
        h.step(delta(turn, "They are deep. "));
        h.step(done(turn));
        lose(&mut h);
        let both = vec![(report, REPORT), (letter, LETTER)];
        assert_eq!((h.hud_line(), rows(&h)), (Some("They are deep."), both.clone()));
        h.step(typed("what time is it"));
        lose(&mut h);
        let left = if gone { both[1..].to_vec() } else { both };
        assert_eq!((h.hud_line(), rows(&h)), (Some("It's 3:05 pm."), left), "gone: {gone}");
        h.step(typed("what time is it"));
        assert_eq!(rows(&h), [], "gone: {gone}");
    }
}

/// A speaker worked when the user asked, so the news was not on the HUD beside that question, and only
/// came back there when the speaker went again.
#[test]
fn a_question_asked_while_a_speaker_worked_leaves_the_news_on_the_hud() {
    let mut h = Harness::with(CoreConfig::default(), vec!["and the lakes too"]);
    let (report, session) = working(&mut h, "the report");
    lose(&mut h);
    h.step(Input::Worker(session, finished()));
    answered_unheard(&mut h, "Eileen, how far is the sea?", "It is two miles away. ");
    h.step(BACK);
    let turn = brain_turn(&h.say("and the lakes too")).expect("asked").0;
    lose(&mut h);
    h.step(delta(turn, "They are close by, and they are all quite small. "));
    h.step(done(turn));
    assert_eq!(rows(&h), [(report, REPORT)]);
}

/// An answer can be for the screen alone, and the user can close it once it is read.
#[test]
fn news_leaves_after_an_answer_that_is_on_the_panel_alone() {
    for closes in [false, true] {
        let mut h = Harness::new();
        let (_, session) = working(&mut h, "the report");
        lose(&mut h);
        h.step(Input::Worker(session, finished()));
        let turn = ask_brain(&mut h, "Eileen, which rivers are there?");
        h.step(delta(turn, "---hud---\n| Nile |\n"));
        h.step(done(turn));
        if closes {
            h.step(close());
        }
        assert_eq!(h.hud_line(), Some(REPORT), "beside the answer, which leaves the line free");
        ask_brain(&mut h, "Eileen, and the lakes?");
        let news = (h.hud_line(), rows(&h));
        assert_eq!(news, (Some("Thinking..."), vec![]), "the question after that answer");
    }
}

/// The user may be away while a script asks, so it does not say that they saw the news.
#[test]
fn a_question_that_the_user_did_not_ask_leaves_the_news_on_the_hud() {
    let mut h = Harness::new();
    let (report, session) = working(&mut h, "the report");
    lose(&mut h);
    h.step(Input::Worker(session, finished()));
    answered_unheard(&mut h, "Eileen, how far is the sea?", "It is two miles away. ");
    h.step(cli("how far is the sun?"));
    assert_eq!(rows(&h), [(report, REPORT)]);
}

/// It is about no single job, so without room on the line it stands after what is there.
#[test]
fn what_came_of_a_calls_jobs_is_on_the_hud_while_no_speaker_works() {
    let summary = "During the call, 1 job completed.";
    for answer in [None, Some("It is two miles away. ")] {
        let mut h = Harness::new();
        let (_, session) = working(&mut h, "the report");
        lose(&mut h);
        if let Some(answer) = answer {
            answered_unheard(&mut h, "Eileen, how far is the sea?", answer);
        }
        h.step(microphone(true));
        h.step(Input::Worker(session, finished()));
        h.step(microphone(false));
        assert_eq!(h.hud_line(), Some(format!("{}{summary}", answer.unwrap_or("")).as_str()));
        assert!(rows(&h).is_empty(), "the call's own notice goes with the call");
        assert!(at_a_pause(&mut h).is_empty(), "nobody would hear it");
        h.step(BACK);
        assert_eq!(at_a_pause(&mut h).join(" "), summary);
    }
}

/// The panel has all of it. Neither its first sentences nor the word that it is there may take the
/// place of an answer to another question.
#[test]
fn a_deep_answer_that_comes_while_no_speaker_works_is_on_the_panel_alone() {
    for asked_since in [false, true] {
        let mut h = Harness::new();
        let (_, session) = start(&mut h, "deep_answer", "the sky");
        h.step(Input::Worker(session, worker_ready()));
        lose(&mut h);
        if asked_since {
            answered_unheard(&mut h, "Eileen, how far is the sea?", "It is two miles away. ");
        }
        let line = h.hud_line().map(str::to_owned);
        assert!(spoken(&h.step(deep_answer(session))).is_empty(), "asked since: {asked_since}");
        assert!(h.hud.as_ref().unwrap().panel.is_some());
        for back in [false, true] {
            if back {
                h.step(BACK);
            }
            assert!(at_a_pause(&mut h).is_empty(), "back: {back}, asked since: {asked_since}");
            assert_eq!(h.hud_line(), line.as_deref());
        }
    }
}

/// She is silent on purpose then, and has nothing of it to tell while the news can be read.
#[test]
fn a_mute_does_not_take_the_news_off_the_hud() {
    let mut h = Harness::new();
    let (_, session) = working(&mut h, "the report");
    lose(&mut h);
    h.step(Input::User(UserInput::SetMute(true)));
    h.step(Input::Worker(session, finished()));
    assert_eq!(h.hud_line(), Some(REPORT));
    h.step(BACK);
    assert_eq!(h.hud_line(), None, "a mute alone keeps it for later");
    h.step(Input::User(UserInput::SetMute(false)));
    assert_eq!(at_a_pause(&mut h).join(" "), REPORT);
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
