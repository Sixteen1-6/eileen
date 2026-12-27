//! Synthetic recognizer partials and votes. A cut in the middle of a sentence can score
//! just as high as the whole sentence (voice-stack report, section 5).

use std::time::Duration;

use eileen_contracts::speech::{AUDIO_FRAME_SAMPLES, LanguageSupport, TurnEndReason};
use eileen_trace::test_support::capture;
use tokio::sync::oneshot;

use super::{Ballot, End, Turn, TurnDetector, Vote};

const VOICE: [i16; AUDIO_FRAME_SAMPLES] = [1_000; AUDIO_FRAME_SAMPLES];
const QUIET: [i16; AUDIO_FRAME_SAMPLES] = [0; AUDIO_FRAME_SAMPLES];
const COMPLETE: Vote = Vote { complete: true, smart_turn_pct: 98 };
const UNFINISHED: Vote = Vote { complete: false, smart_turn_pct: 17 };

struct Detector {
    answer: Vote,
    /// The answer to the next question, in place of `answer`, when it takes its time.
    late: Option<oneshot::Receiver<Vote>>,
    calls: usize,
    audio: Vec<i16>,
    partial: String,
}

impl Detector {
    fn new(answer: Vote) -> Self {
        Self { answer, late: None, calls: 0, audio: Vec::new(), partial: String::new() }
    }
}

impl TurnDetector for Detector {
    fn vote(&mut self, audio: &[i16], partial: &str) -> Ballot {
        self.calls += 1;
        self.audio = audio.to_vec();
        partial.clone_into(&mut self.partial);
        self.late.take().map_or(Ballot::Cast(self.answer), Ballot::Awaited)
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

fn speak(turn: &mut Turn, detector: &mut Detector, partial: &str) {
    assert_eq!(turn.frame(&VOICE, true, partial, true, detector), None, "still speaking");
}

fn wait(turn: &mut Turn, detector: &mut Detector, partial: &str, frames: u32) {
    for frame in 1..=frames {
        assert_eq!(
            turn.frame(&QUIET, false, partial, true, detector),
            None,
            "ended during frame {frame} of a {frames}-frame pause after {partial:?}"
        );
    }
}

#[test]
fn a_high_vote_cannot_cut_off_a_half_finished_sentence() {
    for (cut, whole) in [
        ("open the editor and", "open the editor and start a project"),
        ("show me the", "show me the last render"),
        ("jump to", "jump to fifteen thirty"),
        ("write a", "write a note"),
        ("start an", "start an export"),
        ("use this one OR...", "use this one or the other one"),
        ("go back, but", "go back, but keep my changes"),
        ("move this from", "move this from here to the other screen"),
        ("send it WITH…  ", "send it with the attachment"),
        ("Save that as", "Save that as a test"),
        ("What's the best place to eat near", "What's the best place to eat near me?"),
        ("put it on", "put it on the left screen"),
        ("I was looking at", "I was looking at the photo"),
        ("I was working on", "I was working on a video"),
    ] {
        let mut turn = Turn::default();
        let mut detector = Detector::new(COMPLETE);
        speak(&mut turn, &mut detector, cut);
        wait(&mut turn, &mut detector, cut, 78); // 2,496 ms, well past the ordinary cap.
        assert_eq!(detector.calls, 1, "one vote for the pause after {cut:?}");

        speak(&mut turn, &mut detector, whole);
        wait(&mut turn, &mut detector, whole, 6);
        assert_eq!(detector.calls, 1, "192 ms is still short of the next vote");
        assert_eq!(
            turn.frame(&QUIET, false, whole, true, &mut detector),
            Some(End { reason: TurnEndReason::SmartTurn, silence_ms: 224, smart_turn_pct: 98 }),
            "the complete sentence can finish"
        );
        assert_eq!(detector.calls, 2, "a fresh vote after the rest of the sentence");
        assert_eq!(detector.partial, whole, "the detector hears the latest words");
    }
}

#[test]
fn silence_caps_end_the_turn_once_with_the_original_score() {
    for (partial, vote, frames, silence_ms) in [
        ("open the editor", UNFINISHED, 38, 1_216),
        ("What am I looking at?", UNFINISHED, 38, 1_216),
        ("", COMPLETE, 38, 1_216),
        ("___", COMPLETE, 38, 1_216),
        ("open the", UNFINISHED, 79, 2_528),
        ("open the", COMPLETE, 79, 2_528),
        ("jump to _", COMPLETE, 79, 2_528),
    ] {
        let mut turn = Turn::default();
        let mut detector = Detector::new(vote);
        wait(&mut turn, &mut detector, "", 100);
        assert_eq!(detector.calls, 0, "idle silence has no turn to end");
        speak(&mut turn, &mut detector, partial);
        wait(&mut turn, &mut detector, partial, frames - 1);
        assert_eq!(
            turn.frame(&QUIET, false, partial, true, &mut detector),
            Some(End {
                reason: TurnEndReason::Silence,
                silence_ms,
                smart_turn_pct: vote.smart_turn_pct
            }),
            "first frame at the cap after {partial:?}"
        );
        wait(&mut turn, &mut detector, partial, 100);
        assert_eq!(detector.calls, 1, "no further votes during the same silence");
    }
}

#[test]
fn only_a_final_whole_word_can_hold_a_complete_turn() {
    let mut turn = Turn::default();
    let mut detector = Detector::new(COMPLETE);
    for partial in [
        "play the band",
        "open Auto.",
        "let me breathe",
        "open save_as",
        "what time is it?",
        "go on",
        "What am I looking at?",
        "Eileen, WHAT am I looking AT?",
        "open the file I was working on",
        "what are you built on?",
    ] {
        speak(&mut turn, &mut detector, partial);
        let calls = detector.calls;
        wait(&mut turn, &mut detector, partial, 6);
        assert_eq!(detector.calls, calls, "no vote before 200 ms");
        assert_eq!(
            turn.frame(&QUIET, false, partial, true, &mut detector),
            Some(End { reason: TurnEndReason::SmartTurn, silence_ms: 224, smart_turn_pct: 98 }),
            "the request {partial:?} is complete"
        );
        assert_eq!(detector.calls, calls + 1, "a new turn has its own vote");
        assert_eq!(detector.audio.len(), 8 * AUDIO_FRAME_SAMPLES, "no previous turn's audio");
    }
}

#[test]
fn a_revised_partial_can_finish_the_pause_without_a_second_vote() {
    let mut turn = Turn::default();
    let mut detector = Detector::new(COMPLETE);
    speak(&mut turn, &mut detector, "");
    wait(&mut turn, &mut detector, "  ... ", 7);
    assert_eq!(detector.calls, 1, "the detector has already voted");
    wait(&mut turn, &mut detector, "jump to", 3);
    assert_eq!(
        turn.frame(&QUIET, false, "jump to ten seconds", true, &mut detector),
        Some(End { reason: TurnEndReason::SmartTurn, silence_ms: 352, smart_turn_pct: 98 }),
        "the recognizer caught up while the user was quiet"
    );
    assert_eq!(detector.calls, 1, "only the words changed");
}

#[test]
fn the_latest_partial_selects_the_cap_without_restarting_the_pause() {
    let mut turn = Turn::default();
    let mut detector = Detector::new(UNFINISHED);
    speak(&mut turn, &mut detector, "put it");
    wait(&mut turn, &mut detector, "put it", 37);
    wait(&mut turn, &mut detector, "put it on", 3);
    assert_eq!(
        turn.frame(&QUIET, false, "put it on repeat", true, &mut detector),
        Some(End { reason: TurnEndReason::Silence, silence_ms: 1_312, smart_turn_pct: 17 }),
        "the ordinary cap has already passed"
    );
    assert_eq!(detector.calls, 1, "one vote across both revisions");
}

#[test]
fn resumed_speech_clears_a_negative_vote_and_restarts_silence() {
    let mut turn = Turn::default();
    let mut detector = Detector::new(UNFINISHED);
    speak(&mut turn, &mut detector, "make that");
    wait(&mut turn, &mut detector, "make that", 37);
    detector.answer = COMPLETE;
    speak(&mut turn, &mut detector, "make that bigger");
    wait(&mut turn, &mut detector, "make that bigger", 6);
    assert_eq!(
        turn.frame(&QUIET, false, "make that bigger", true, &mut detector),
        Some(End { reason: TurnEndReason::SmartTurn, silence_ms: 224, smart_turn_pct: 98 }),
        "only the second pause counts"
    );
    assert_eq!(detector.calls, 2, "fresh vote");
    assert_eq!(detector.audio.len(), 46 * AUDIO_FRAME_SAMPLES, "both parts of the turn");
}

#[test]
fn a_break_discards_the_pause_and_the_audio() {
    let mut turn = Turn::default();
    let mut detector = Detector::new(UNFINISHED);
    speak(&mut turn, &mut detector, "move it to");
    wait(&mut turn, &mut detector, "move it to", 40);
    turn.reset();
    wait(&mut turn, &mut detector, "", 80);
    detector.answer = COMPLETE;
    speak(&mut turn, &mut detector, "stop");
    wait(&mut turn, &mut detector, "stop", 6);
    let end = turn.frame(&QUIET, false, "stop", true, &mut detector).expect("new turn ends");
    assert_eq!(end.reason, TurnEndReason::SmartTurn, "no stale vote");
    assert_eq!(detector.calls, 2, "each side of the break gets one vote");
    assert_eq!(detector.audio.len(), 8 * AUDIO_FRAME_SAMPLES, "nothing from before the break");
}

#[test]
fn the_vote_hears_only_the_last_eight_seconds_in_order() {
    let mut turn = Turn::default();
    let mut detector = Detector::new(COMPLETE);
    for value in 1..=300 {
        let frame = [value; AUDIO_FRAME_SAMPLES];
        assert_eq!(turn.frame(&frame, true, "still talking", true, &mut detector), None, "voice");
    }
    wait(&mut turn, &mut detector, "finished", 6);
    assert_eq!(detector.calls, 0, "no vote during speech or a short pause");
    let end = turn.frame(&QUIET, false, "finished", true, &mut detector).expect("turn ends");
    assert_eq!(end.silence_ms, 224, "the last seven windows were quiet");
    assert_eq!(detector.audio.len(), 8 * 16_000, "bounded context");
    let (frames, remainder) = detector.audio.as_chunks::<AUDIO_FRAME_SAMPLES>();
    assert!(remainder.is_empty(), "only whole frames");
    // Seven quiet frames leave the last 243 of the 300 voiced frames.
    for (frame, value) in frames.iter().zip((58..=300).chain([0; 7])) {
        assert_eq!(*frame, [value; AUDIO_FRAME_SAMPLES], "the frame at {value}");
    }
}

#[test]
fn a_vote_on_its_way_holds_nothing_back_and_counts_once_it_is_there() {
    let mut turn = Turn::default();
    let mut detector = Detector::new(UNFINISHED);
    let (answer, late) = oneshot::channel();
    detector.late = Some(late);
    speak(&mut turn, &mut detector, "open the editor");
    wait(&mut turn, &mut detector, "open the editor", 10);
    answer.send(COMPLETE).unwrap();
    // The words can still veto it, and it is not lost by the time they no longer do.
    wait(&mut turn, &mut detector, "open the editor and", 2);
    assert_eq!(
        turn.frame(&QUIET, false, "open the editor", true, &mut detector),
        Some(End { reason: TurnEndReason::SmartTurn, silence_ms: 416, smart_turn_pct: 98 }),
        "the first window after the answer that the words allow"
    );
    assert_eq!(detector.calls, 1, "asked once");
}

#[test]
fn an_answer_that_never_comes_leaves_the_turn_to_the_silence_cap() {
    for engine_gone in [false, true] {
        let mut turn = Turn::default();
        let mut detector = Detector::new(COMPLETE);
        let (answer, late) = oneshot::channel();
        detector.late = Some(late);
        let mut answer = Some(answer);
        speak(&mut turn, &mut detector, "open the editor");
        wait(&mut turn, &mut detector, "open the editor", 20);
        if engine_gone {
            answer = None;
        }
        wait(&mut turn, &mut detector, "open the editor", 17);
        let (end, log) =
            capture(|| turn.frame(&QUIET, false, "open the editor", true, &mut detector));
        assert_eq!(
            end,
            Some(End { reason: TurnEndReason::Silence, silence_ms: 1_216, smart_turn_pct: 0 }),
            "engine gone: {engine_gone}"
        );
        // A model that is always too slow looks like a score of 0 but for this line.
        assert_eq!(log.events.len(), usize::from(!engine_gone), "engine gone: {engine_gone}");
        assert_eq!(detector.calls, 1, "not asked again");
        drop(answer);
    }
}

#[test]
fn speaking_on_or_a_break_takes_the_question_back() {
    let mut turn = Turn::default();
    let mut detector = Detector::new(UNFINISHED);
    let (answer, late) = oneshot::channel();
    detector.late = Some(late);
    speak(&mut turn, &mut detector, "my number is five five");
    wait(&mut turn, &mut detector, "my number is five five", 8);
    assert!(!answer.is_closed(), "the pause goes on");
    speak(&mut turn, &mut detector, "my number is five five five");
    assert!(answer.is_closed(), "the engine can see that nobody waits any more");
    assert_eq!(answer.send(COMPLETE).unwrap_err().smart_turn_pct, 98);
    wait(&mut turn, &mut detector, "my number is five five five", 37);
    assert_eq!(detector.calls, 2, "the second pause has its own vote");

    let (answer, late) = oneshot::channel();
    detector.late = Some(late);
    speak(&mut turn, &mut detector, "and");
    wait(&mut turn, &mut detector, "and", 8);
    turn.reset();
    assert!(answer.is_closed(), "a break in capture ends the turn unheard");
}

#[test]
fn words_that_are_behind_choose_the_cap_and_no_vote_ends_the_turn_on_them() {
    // The last partial of a turn that is still being decoded, and the silence that ends it.
    for (partial, frames, silence_ms) in
        [("open the editor", 38, 1_216), ("open the", 79, 2_528), ("", 38, 1_216)]
    {
        let mut turn = Turn::default();
        let mut detector = Detector::new(COMPLETE);
        speak(&mut turn, &mut detector, partial);
        for frame in 1..frames {
            let end = turn.frame(&QUIET, false, partial, false, &mut detector);
            assert_eq!(end, None, "frame {frame} after {partial:?}");
        }
        assert_eq!(
            turn.frame(&QUIET, false, partial, false, &mut detector),
            Some(End { reason: TurnEndReason::Silence, silence_ms, smart_turn_pct: 98 }),
            "after {partial:?}"
        );
    }
    let mut turn = Turn::default();
    let mut detector = Detector::new(COMPLETE);
    speak(&mut turn, &mut detector, "open");
    for _ in 0..9 {
        assert_eq!(turn.frame(&QUIET, false, "open", false, &mut detector), None, "behind");
    }
    assert_eq!(
        turn.frame(&QUIET, false, "open the editor", true, &mut detector),
        Some(End { reason: TurnEndReason::SmartTurn, silence_ms: 320, smart_turn_pct: 98 }),
        "the vote it had counts once the words are all there"
    );
    assert_eq!(detector.calls, 1, "asked once");
}

#[test]
fn a_turn_ends_at_120_s_whatever_is_being_said() {
    let max = |silence_ms, smart_turn_pct| {
        Some(End { reason: TurnEndReason::MaxLength, silence_ms, smart_turn_pct })
    };
    let mut turn = Turn::default();
    let mut detector = Detector::new(UNFINISHED);
    // 3,750 windows of 32 ms, each turn counted from its own first one.
    for _ in 0..2 {
        for _ in 1..3_750 {
            speak(&mut turn, &mut detector, "and");
        }
        assert_eq!(turn.frame(&VOICE, true, "and", true, &mut detector), max(0, 0), "speaking");
        wait(&mut turn, &mut detector, "", 100);
    }
    // In a pause it says how long the pause was and how it was scored.
    for _ in 0..3_740 {
        speak(&mut turn, &mut detector, "open the editor");
    }
    wait(&mut turn, &mut detector, "open the editor", 9);
    assert_eq!(turn.frame(&QUIET, false, "", true, &mut detector), max(320, 17), "in a pause");
    // A pause that ends the turn on that very window is still why it ended.
    for _ in 0..3_712 {
        speak(&mut turn, &mut detector, "open the editor");
    }
    wait(&mut turn, &mut detector, "open the editor", 37);
    assert_eq!(
        turn.frame(&QUIET, false, "open the editor", true, &mut detector),
        Some(End { reason: TurnEndReason::Silence, silence_ms: 1_216, smart_turn_pct: 17 })
    );
}
