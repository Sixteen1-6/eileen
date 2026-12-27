//! One source's windows through scripted voice activity, a recognizer that gains a word for
//! every few windows it hears and an end-of-turn detector that votes as it is told.

use std::collections::VecDeque;
use std::time::Duration;

use eileen_contracts::ids::TurnId;
use eileen_contracts::speech::{
    AUDIO_FRAME_SAMPLES, AudioFlags, FrameBody, LanguageSupport, TurnEndReason, VoiceEvent,
};

use tokio::sync::oneshot;

use super::{
    Final, Heard, Listener, MintTurn, OPEN_AFTER, PRE_ROLL, Partial, Recognizer, VoiceActivity,
};
use crate::outbox::Outbox;
use crate::pipe::{AudioIn, Replies, decode};
use crate::turn::{Ballot, TurnDetector, Vote};

/// Speech probabilities, one per window, then silence. [`LOST`] is a window it cannot score.
#[derive(Default)]
struct Script {
    probabilities: VecDeque<f32>,
    failures: u32,
    resets: usize,
}

const LOST: f32 = -1.0;

impl VoiceActivity for Script {
    fn speech_probability(&mut self, _window: &[i16; AUDIO_FRAME_SAMPLES]) -> f32 {
        let probability = self.probabilities.pop_front().unwrap_or(0.0);
        self.failures = if probability < 0.0 { self.failures + 1 } else { 0 };
        probability.max(0.0)
    }

    fn failures(&self) -> u32 {
        self.failures
    }

    fn reset(&mut self) {
        self.resets += 1;
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

const WORDS: [&str; 4] = ["turn", "lights", "off", "now"];

/// The first `count` of [`WORDS`].
fn words(count: usize) -> String {
    WORDS[..count.min(WORDS.len())].join(" ")
}

/// Hears window ids (each window's first sample). Its partial gains a word for every `per`
/// windows heard in the turn, up to four, and is stable from the 40th. Settling decodes a part
/// window's worth as a word too, as a streaming recognizer pads its last chunk. `finals` answer
/// for its first turns.
struct Words {
    per: usize,
    heard: Vec<i16>,
    turn: usize,
    resets: usize,
    text: String,
    /// Its partials do not cover all it was given.
    behind: bool,
    finals: VecDeque<Final>,
}

impl Words {
    fn every(per: usize) -> Self {
        let (heard, text, finals) = (Vec::new(), String::new(), VecDeque::new());
        Self { per, heard, turn: 0, resets: 0, text, behind: false, finals }
    }
}

impl Recognizer for Words {
    fn accept(&mut self, window: &[i16; AUDIO_FRAME_SAMPLES]) {
        self.heard.push(window[0]);
        self.turn += 1;
        self.text = words(self.turn / self.per);
    }

    fn settle(&mut self) {
        self.text = words(self.turn.div_ceil(self.per));
    }

    fn partial(&mut self) -> Partial {
        Partial { text: self.text.clone(), stable: self.turn >= 40, current: !self.behind }
    }

    fn finish(&mut self) -> Final {
        let text = std::mem::take(&mut self.text);
        self.turn = 0;
        let heard = Final::Ready(Heard { text, confidence_pct: 87 });
        self.finals.pop_front().unwrap_or(heard)
    }

    fn reset(&mut self) {
        self.resets += 1;
        self.turn = 0;
        self.text.clear();
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

/// Votes `complete` at 98 percent and keeps the window ids of each vote's audio.
struct Detector {
    complete: bool,
    votes: Vec<Vec<i16>>,
}

impl TurnDetector for Detector {
    fn vote(&mut self, audio: &[i16], _partial: &str) -> Ballot {
        self.votes.push(audio.iter().step_by(AUDIO_FRAME_SAMPLES).copied().collect());
        Ballot::Cast(Vote { complete: self.complete, smart_turn_pct: 98 })
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

/// Mints turn IDs 1, 2, 3 and so on.
#[derive(Default)]
struct Counter(u128);

impl MintTurn for Counter {
    fn mint(&mut self) -> TurnId {
        self.0 += 1;
        TurnId::from_parts(1, self.0)
    }
}

fn id(n: u128) -> TurnId {
    TurnId::from_parts(1, n)
}

/// A window whose samples are all `level`, but the first, which is its id.
fn window(seq: u64, level: i16, flags: AudioFlags) -> AudioIn {
    let mut samples = Box::new([level; AUDIO_FRAME_SAMPLES]);
    samples[0] = i16::try_from(seq).unwrap();
    AudioIn { flags, source: 3, seq, samples }
}

struct Run {
    listener: Listener<Script, Words>,
    detector: Detector,
    mint: Counter,
    seq: u64,
    out: Outbox,
    /// What was sent: each event with the window its frame names.
    events: Vec<(u64, VoiceEvent)>,
}

impl Run {
    fn build(probabilities: impl IntoIterator<Item = f32>, complete: bool, per: usize) -> Self {
        let probabilities = probabilities.into_iter().collect();
        let vad = Script { probabilities, ..Script::default() };
        Self {
            listener: Listener::new(3, vad, Words::every(per)),
            detector: Detector { complete, votes: Vec::new() },
            mint: Counter::default(),
            seq: 0,
            out: Outbox::new(),
            events: Vec::new(),
        }
    }

    /// A source whose turns end on the first vote, with a word every 8 windows.
    fn new(probabilities: impl IntoIterator<Item = f32>) -> Self {
        Self::build(probabilities, true, 8)
    }

    /// A source whose turns end only at the silence cap.
    fn unsure(probabilities: impl IntoIterator<Item = f32>) -> Self {
        Self::build(probabilities, false, 8)
    }

    /// A source whose recognizer needs 12 windows for a word.
    fn slow(probabilities: impl IntoIterator<Item = f32>) -> Self {
        Self::build(probabilities, true, 12)
    }

    /// Hears `count` windows at `level` with `flags`.
    fn hear(&mut self, count: usize, level: i16, flags: AudioFlags) {
        for _ in 0..count {
            self.seq += 1;
            let frame = window(self.seq, level, flags);
            self.listener.hear(&frame, &mut self.detector, &mut self.mint, &mut self.out);
            self.send();
        }
    }

    /// Sends what waits for nothing.
    fn send(&mut self) {
        let mut bytes = Vec::new();
        self.out.send(&mut Replies::stamped(self.seq, &mut bytes), || Ok(()));
        for frame in decode(&bytes) {
            let FrameBody::Event(event) = frame.body else { panic!("not an event") };
            self.events.push((frame.seq, event.event));
        }
    }

    fn open_turn(&self) -> Option<TurnId> {
        self.listener.open_turn().map(|(_, turn)| turn)
    }

    /// The events without partials, each with the window that caused it.
    fn moments(&self) -> Vec<(u64, &'static str, TurnId)> {
        self.events
            .iter()
            .filter_map(|(seq, event)| {
                if let VoiceEvent::SpeechStarted { turn, .. } = event {
                    Some((*seq, "started", *turn))
                } else if let VoiceEvent::SpeechEnded { turn } = event {
                    Some((*seq, "ended", *turn))
                } else if let VoiceEvent::EndOfTurn { turn, .. } = event {
                    Some((*seq, "end of turn", *turn))
                } else {
                    None
                }
            })
            .collect()
    }

    /// The partials' text and stability, each with the window that caused it.
    fn partials(&self) -> Vec<(u64, String, bool)> {
        self.events
            .iter()
            .filter_map(|(seq, event)| {
                let VoiceEvent::Partial { text, stable, .. } = event else { return None };
                Some((*seq, text.get().clone(), *stable))
            })
            .collect()
    }

    /// Each start's turn, and whether it is marked replayed.
    fn starts(&self) -> Vec<(TurnId, bool)> {
        self.events
            .iter()
            .filter_map(|(_, event)| {
                let VoiceEvent::SpeechStarted { turn, replayed, .. } = event else { return None };
                Some((*turn, *replayed))
            })
            .collect()
    }

    fn end_of_turn(&self) -> &VoiceEvent {
        let mut ends =
            self.events.iter().filter(|(_, e)| matches!(e, VoiceEvent::EndOfTurn { .. }));
        let (_, end) = ends.next().expect("an end of turn");
        end
    }

    /// The first turn's level.
    fn level(&self) -> i16 {
        let VoiceEvent::EndOfTurn { level_db, .. } = self.end_of_turn() else {
            panic!("not an end of turn")
        };
        *level_db
    }
}

fn speech(windows: usize) -> impl Iterator<Item = f32> {
    std::iter::repeat_n(0.9, windows)
}

fn quiet(windows: usize) -> impl Iterator<Item = f32> {
    std::iter::repeat_n(0.0, windows)
}

fn ids(from: i16, to: i16) -> Vec<i16> {
    (from..=to).collect()
}

#[test]
fn a_turn_opens_after_its_run_and_ends_with_the_recognizers_words() {
    let mut run = Run::new(quiet(12).chain(speech(10)));
    run.hear(12 + 10 + 40, 1_000, AudioFlags::NONE);
    // Speech from window 13; the turn opened at the eighth speech window (20), speech stopped
    // after the tenth (23 is quiet), and the turn ended at the first quiet window 200 ms on,
    // when the vote is taken: 7 quiet windows (224 ms) after the speech.
    assert_eq!(
        run.moments(),
        [(20, "started", id(1)), (23, "ended", id(1)), (29, "end of turn", id(1))]
    );
    // The core hears the turn start before its first words.
    let first: Vec<&VoiceEvent> = run.events.iter().take(2).map(|(_, event)| event).collect();
    assert!(
        matches!(first[..], [VoiceEvent::SpeechStarted { .. }, VoiceEvent::Partial { .. }]),
        "{first:?}"
    );
    // Settling at the offset adds the word of the last 4 windows.
    assert_eq!(run.partials(), [(20, words(2), false), (23, words(3), false)]);
    let VoiceEvent::EndOfTurn {
        text,
        smart_turn_pct,
        silence_ms,
        asr_confidence_pct,
        reason,
        source,
        ..
    } = run.end_of_turn()
    else {
        panic!("not an end of turn");
    };
    assert_eq!(text.get(), "turn lights off");
    assert_eq!((*smart_turn_pct, *silence_ms, *asr_confidence_pct), (98, 224, 87));
    assert_eq!((*reason, *source), (TurnEndReason::SmartTurn, 3));
    assert_eq!(run.open_turn(), None);
}

#[test]
fn the_recognizer_hears_300_ms_before_the_onset_then_only_speech() {
    let mut run = Run::new(quiet(12).chain(speech(10)));
    run.hear(12 + 10 + 40, 1_000, AudioFlags::NONE);
    // Windows 3 to 12 are the 320 ms before the onset at 13; speech stopped after 22.
    assert_eq!(run.listener.asr.heard, ids(3, 22));
    assert_eq!(PRE_ROLL, 10);
}

#[test]
fn speech_after_a_long_pause_brings_only_the_300_ms_before_it() {
    // A detector that never votes complete keeps the turn open through 12 quiet windows.
    let mut run = Run::unsure(speech(8).chain(quiet(12)).chain(speech(2)));
    run.hear(8 + 12 + 2 + 40, 1_000, AudioFlags::NONE);
    assert_eq!(
        run.moments(),
        [
            (8, "started", id(1)),
            (9, "ended", id(1)),
            (21, "started", id(1)),
            (23, "ended", id(1)),
            (60, "end of turn", id(1)),
        ]
    );
    // Quiet windows 9 and 10 fall outside the pre-roll before the onset at 21.
    let mut wanted = ids(1, 8);
    wanted.extend(ids(11, 22));
    assert_eq!(run.listener.asr.heard, wanted);
}

#[test]
fn a_run_shorter_than_the_opening_one_opens_no_turn() {
    let mut run = Run::new(speech(OPEN_AFTER - 1).chain(quiet(3)).chain(speech(OPEN_AFTER - 1)));
    run.hear(40, 1_000, AudioFlags::NONE);
    assert!(run.events.is_empty(), "{:?}", run.events);
    assert!(run.listener.asr.heard.is_empty(), "the recognizer heard nothing");
    assert_eq!(run.open_turn(), None);
}

#[test]
fn the_id_minted_at_a_runs_first_window_holds_the_cores_ring_until_the_run_fails() {
    let mut run = Run::new(speech(OPEN_AFTER - 1).chain(quiet(1)).chain(speech(OPEN_AFTER)));
    run.hear(1, 1_000, AudioFlags::NONE);
    assert_eq!(run.open_turn(), Some(id(1)), "reported from the run's first window");
    run.hear(OPEN_AFTER - 2, 1_000, AudioFlags::NONE);
    assert_eq!(run.open_turn(), Some(id(1)));
    run.hear(1, 1_000, AudioFlags::NONE);
    assert_eq!(run.open_turn(), None, "the short run's ID is dropped unsent");
    run.hear(1, 1_000, AudioFlags::NONE);
    assert_eq!(run.open_turn(), Some(id(2)));
    run.hear(OPEN_AFTER - 1 + 20, 1_000, AudioFlags::NONE);
    assert_eq!(
        run.moments(),
        [(16, "started", id(2)), (17, "ended", id(2)), (23, "end of turn", id(2))]
    );
}

#[test]
fn hysteresis_keeps_a_wavering_voice_in_one_stretch_of_speech() {
    // 0.45 does not start speech but keeps it going; 0.3 and NaN stop it.
    let probabilities = [0.45, 0.45]
        .into_iter()
        .chain(speech(8))
        .chain([0.45, 0.45, 0.36, 0.3])
        .chain(speech(1))
        .chain([f32::NAN]);
    let mut run = Run::new(probabilities);
    run.hear(20, 1_000, AudioFlags::NONE);
    assert_eq!(
        run.moments()[..4],
        [
            (10, "started", id(1)),
            (14, "ended", id(1)),
            (15, "started", id(1)),
            (16, "ended", id(1))
        ]
    );
}

#[test]
fn a_window_that_cannot_be_scored_reads_as_the_one_before_it() {
    let lost = || std::iter::repeat_n(LOST, 20);
    // Lost in quiet, then in speech, then in the pause that ends the turn at its seventh window.
    let mut run = Run::new(
        lost().chain(speech(9)).chain(lost()).chain(speech(1)).chain(quiet(2)).chain(lost()),
    );
    run.hear(72, 1_000, AudioFlags::NONE);
    assert_eq!(
        run.moments(),
        [(28, "started", id(1)), (51, "ended", id(1)), (57, "end of turn", id(1))]
    );
}

#[test]
fn speech_after_a_pause_continues_the_turn_and_the_next_turn_gets_a_new_id() {
    let probabilities =
        speech(8).chain(quiet(3)).chain(speech(2)).chain(quiet(20)).chain(speech(8));
    let mut run = Run::new(probabilities);
    run.hear(8 + 3 + 2 + 20 + 8 + 10, 1_000, AudioFlags::NONE);
    assert_eq!(
        run.moments(),
        [
            (8, "started", id(1)),
            (9, "ended", id(1)),
            (12, "started", id(1)),
            (14, "ended", id(1)),
            (20, "end of turn", id(1)),
            (41, "started", id(2)),
            (42, "ended", id(2)),
            (48, "end of turn", id(2)),
        ]
    );
    // The short pause comes back with the onset at 12; the second turn hears its own 320 ms.
    let heard = &run.listener.asr.heard;
    assert_eq!((&heard[..13], &heard[13..]), (&ids(1, 13)[..], &ids(24, 41)[..]));
}

#[test]
fn smart_turn_hears_the_turn_from_its_first_speech_window() {
    let mut run = Run::new(quiet(12).chain(speech(10)));
    run.hear(12 + 10 + 40, 1_000, AudioFlags::NONE);
    assert_eq!(run.detector.votes, [ids(13, 29)]);
}

#[test]
fn a_turn_whose_speech_began_in_a_replayed_window_says_so_at_every_start() {
    let probabilities =
        speech(8).chain(quiet(2)).chain(speech(1)).chain(quiet(20)).chain(speech(8));
    let mut run = Run::new(probabilities);
    run.hear(4, 1_000, AudioFlags::REPLAYED);
    run.hear(35, 1_000, AudioFlags::NONE);
    assert_eq!(run.starts(), [(id(1), true), (id(1), true), (id(2), false)]);
}

#[test]
fn a_break_drops_the_open_turn_unended() {
    let mut run = Run::new(speech(10).chain(quiet(2)).chain(speech(8)));
    run.hear(10, 1_000, AudioFlags::NONE);
    assert_eq!(run.open_turn(), Some(id(1)));
    run.hear(1, 1_000, AudioFlags::BREAK);
    assert_eq!(run.open_turn(), None);
    run.hear(30, 1_000, AudioFlags::NONE);
    assert_eq!((run.listener.vad.resets, run.listener.asr.resets), (1, 1));
    // The second turn's vote hears none of the first's audio.
    assert_eq!(run.detector.votes, [ids(13, 27)]);
    // No end of turn for the first; the second gets a new ID.
    assert_eq!(
        run.moments(),
        [
            (8, "started", id(1)),
            (20, "started", id(2)),
            (21, "ended", id(2)),
            (27, "end of turn", id(2))
        ]
    );
}

#[test]
fn a_break_empties_the_pre_roll_and_restarts_the_run() {
    let mut run = Run::new(quiet(6).chain(speech(10)));
    run.hear(5, 1_000, AudioFlags::NONE);
    run.hear(1, 1_000, AudioFlags::BREAK);
    run.hear(2, 1_000, AudioFlags::NONE);
    assert_eq!(run.open_turn(), Some(id(1)));
    // Speech carries on across the break, which starts a new run under a new ID.
    run.hear(1, 1_000, AudioFlags::BREAK);
    assert_eq!(run.open_turn(), Some(id(2)));
    run.hear(7, 1_000, AudioFlags::NONE);
    // The turn opens at window 16, hearing from the second break, not 300 ms before it.
    assert_eq!(run.moments()[..1], [(16, "started", id(2))]);
    assert_eq!(run.listener.asr.heard, ids(9, 16));
}

#[test]
fn a_partial_is_sent_when_its_words_or_its_stability_change_and_only_then() {
    let mut run = Run::new(speech(48).chain(quiet(20)));
    run.hear(48 + 20, 1_000, AudioFlags::NONE);
    assert_eq!(
        run.partials(),
        [
            (8, words(1), false),
            (16, words(2), false),
            (24, words(3), false),
            (32, words(4), false),
            (40, words(4), true),
        ]
    );
}

#[test]
fn words_the_recognizer_settles_in_a_pause_go_out_and_reach_the_vote() {
    // Eight windows give this recognizer no word until it settles at the offset (window 9).
    let mut run = Run::slow(speech(8).chain(quiet(40)));
    run.hear(8 + 40, 1_000, AudioFlags::NONE);
    assert_eq!(run.partials(), [(9, words(1), false)]);
    // With a word, the complete vote ends the turn at 224 ms, not the 1.2 s cap.
    let VoiceEvent::EndOfTurn { text, reason, silence_ms, .. } = run.end_of_turn() else {
        panic!("not an end of turn");
    };
    assert_eq!(
        (text.get().as_str(), *reason, *silence_ms),
        ("turn", TurnEndReason::SmartTurn, 224)
    );
}

#[test]
fn a_vote_ends_no_turn_while_the_recognizer_is_behind_the_audio() {
    let mut run = Run::new(speech(8).chain(quiet(20)));
    run.listener.asr.behind = true;
    run.hear(8 + 20, 1_000, AudioFlags::NONE);
    assert_eq!(run.detector.votes.len(), 1, "it was asked, and said the turn is over");
    assert_eq!(run.partials(), [(8, words(1), false)], "the core still sees the words");
    assert_eq!(run.moments().last(), Some(&(9, "ended", id(1))));
    run.listener.asr.behind = false;
    run.hear(1, 1_000, AudioFlags::NONE);
    assert_eq!(run.moments().last(), Some(&(29, "end of turn", id(1))));
}

#[test]
fn speech_past_the_longest_turn_goes_on_in_another_and_each_has_its_own_mark() {
    // 130 s without a pause, of which the last windows are live in the second run.
    for replayed in [4_063, 3_750] {
        let mut run = Run::unsure(speech(4_063));
        for window in 1..=4_063_usize {
            let flags = if window <= replayed { AudioFlags::REPLAYED } else { AudioFlags::NONE };
            run.hear(1, 1_000, flags);
            // The window that ends a turn is the last its end lets the core forget.
            assert_eq!(run.open_turn().is_some(), window != 3_750, "window {window}");
        }
        assert_eq!(
            run.moments(),
            [(8, "started", id(1)), (3_750, "end of turn", id(1)), (3_751, "started", id(2))]
        );
        assert_eq!(run.starts(), [(id(1), true), (id(2), replayed == 4_063)]);
        assert_eq!(run.listener.open_turn(), Some((3_751, id(2))), "from its first window");
        let VoiceEvent::EndOfTurn { reason, silence_ms, .. } = run.end_of_turn() else {
            panic!("not an end of turn");
        };
        assert_eq!((*reason, *silence_ms), (TurnEndReason::MaxLength, 0));
        assert_eq!(run.listener.asr.heard, ids(1, 4_063), "every window once");
    }
}

#[test]
fn speech_that_goes_on_past_the_longest_turn_is_heard_however_short_or_soft() {
    // Seven windows past the cut, fewer than a run that opens a turn; and 300 at 0.45, a voice
    // that counts inside a turn though it would not start one.
    for (tail, probability) in [(7, 0.9), (300, 0.45)] {
        let tail_speech = std::iter::repeat_n(probability, tail);
        let mut run = Run::unsure(speech(3_750).chain(tail_speech));
        run.hear(3_750 + tail, 1_000, AudioFlags::NONE);
        assert_eq!(
            run.moments(),
            [(8, "started", id(1)), (3_750, "end of turn", id(1)), (3_751, "started", id(2))],
            "{tail} windows at {probability}"
        );
        let last = i16::try_from(3_750 + tail).unwrap();
        assert_eq!(run.listener.asr.heard, ids(1, last), "{tail} windows at {probability}");
    }
}

#[test]
fn a_turn_that_reaches_its_longest_in_a_pause_leaves_the_next_to_a_run_of_its_own() {
    // The turn reaches 120 s at window 3,750, the fifth of a pause, and a click comes right after.
    let mut run = Run::unsure(speech(3_745).chain(quiet(5)).chain(speech(1)));
    run.hear(3_745 + 5 + 1 + 10, 1_000, AudioFlags::NONE);
    assert_eq!(run.moments()[1..], [(3_745 + 1, "ended", id(1)), (3_750, "end of turn", id(1))]);
    assert_eq!(run.listener.open_turn(), None, "one window, a click, opens nothing");
}

#[test]
fn a_break_takes_back_the_open_turn_and_leaves_an_end_that_waits() {
    let mut run = Run::new(speech(8).chain(quiet(7)).chain(speech(10)));
    let (there, words) = oneshot::channel();
    run.listener.asr.finals.push_back(Final::Awaited(words));
    run.hear(8 + 7 + 10, 1_000, AudioFlags::NONE);
    assert_eq!(run.listener.open_turn(), Some((16, id(2))), "the second turn is open");
    run.hear(1, 1_000, AudioFlags::BREAK);
    assert!(!there.is_closed(), "someone still waits for the first turn's words");
    there.send(Heard { text: "from the thread".to_owned(), confidence_pct: 61 }).unwrap();
    run.hear(3, 1_000, AudioFlags::NONE);
    assert_eq!(
        run.moments(),
        [(8, "started", id(1)), (9, "ended", id(1)), (15, "end of turn", id(1))],
        "nothing of the second turn, which will have no end"
    );
    let VoiceEvent::EndOfTurn { text, asr_confidence_pct, .. } = run.end_of_turn() else {
        panic!("not an end of turn");
    };
    assert_eq!((text.get().as_str(), *asr_confidence_pct), ("from the thread", 61));
}

#[test]
fn the_level_is_the_median_of_the_turns_speech_windows_in_dbfs() {
    // 3,277 is -20 dBFS and 1,036 is -30 dBFS. Five at -20 and four at -30 give -20; the
    // quiet windows after the speech do not count.
    let mut run = Run::new(speech(9).chain(quiet(20)));
    run.hear(5, 3_277, AudioFlags::NONE);
    run.hear(4, 1_036, AudioFlags::NONE);
    run.hear(20, 0, AudioFlags::NONE);
    assert_eq!(run.level(), -20);
}

#[test]
fn quiet_windows_before_the_onset_do_not_count_toward_the_level() {
    // The recognizer hears the loud pre-roll, but the level counts only the speech.
    let mut run = Run::new(quiet(10).chain(speech(9)).chain(quiet(20)));
    run.hear(10, 3_277, AudioFlags::NONE);
    run.hear(9, 1_036, AudioFlags::NONE);
    run.hear(20, 0, AudioFlags::NONE);
    assert_eq!(run.listener.asr.heard[..10], ids(1, 10));
    assert_eq!(run.level(), -30);
}

#[test]
fn an_even_count_takes_the_louder_middle_window() {
    let mut run = Run::new(speech(8).chain(quiet(20)));
    run.hear(4, 3_277, AudioFlags::NONE);
    run.hear(4, 1_036, AudioFlags::NONE);
    run.hear(20, 0, AudioFlags::NONE);
    assert_eq!(run.level(), -20);
}

#[test]
fn a_turn_twelve_db_quieter_reports_a_level_twelve_db_lower() {
    // WP4 acceptance 12's measurement, on synthetic windows: 4,000 and 1,005 differ by 12 dB.
    let level = |amplitude| {
        let mut run = Run::new(speech(10).chain(quiet(20)));
        run.hear(10, amplitude, AudioFlags::NONE);
        run.hear(20, 0, AudioFlags::NONE);
        run.level()
    };
    assert_eq!((level(4_000), level(1_005)), (-18, -30));
}

#[test]
fn digital_silence_counts_at_the_floor() {
    assert_eq!(super::level_below_full_scale(&[0; AUDIO_FRAME_SAMPLES]), 120);
    assert_eq!(super::level_below_full_scale(&[i16::MIN; AUDIO_FRAME_SAMPLES]), 0);
    assert_eq!(super::median_level(&[0; super::LEVELS]), -120);
}
