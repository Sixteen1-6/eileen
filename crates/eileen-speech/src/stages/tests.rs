//! The listening stages fed audio frames directly, with fake engines whose voice activity
//! hears any window with non-zero samples after the first, and the replies read back with the
//! core's codec.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Waker};
use std::time::Duration;

use eileen_contracts::ids::{SpeakId, TraceCtx, TurnId};
use eileen_contracts::speech::{
    AUDIO_FRAME_SAMPLES, AudioFlags, FrameBody, LanguageSupport, SpeechCmd, SpeechCommandFrame,
    VoiceEvent,
};
use tokio::sync::oneshot;

use super::{Engines, Listening, MAX_SOURCES};
use crate::lane::{Bell, Unfit};
use crate::listen::{Final, Heard, MintTurn, Partial, Recognizer, VoiceActivity};
use crate::pipe::{AudioIn, Replies, Stages, decode};
use crate::turn::{Ballot, TurnDetector, Vote};

mod core;
mod deaf;

/// Speech wherever a window has sound after its first sample, which holds the window's number.
/// It claims the failures the test gives its source.
#[derive(Default)]
struct Loud {
    failures: Rc<Cell<u32>>,
}

impl VoiceActivity for Loud {
    fn speech_probability(&mut self, window: &[i16; AUDIO_FRAME_SAMPLES]) -> f32 {
        if window[1] == 0 { 0.0 } else { 0.9 }
    }

    fn failures(&self) -> u32 {
        self.failures.get()
    }

    fn reset(&mut self) {}

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

/// Hears "go" from its first window. Its finals are the ones the test gives all sources, then its
/// own.
#[derive(Default)]
struct Go {
    text: String,
    finals: Rc<RefCell<VecDeque<Final>>>,
}

impl Recognizer for Go {
    fn accept(&mut self, _window: &[i16; AUDIO_FRAME_SAMPLES]) {
        "go".clone_into(&mut self.text);
    }

    fn settle(&mut self) {}

    fn partial(&mut self) -> Partial {
        Partial { text: self.text.clone(), stable: false, current: true }
    }

    fn finish(&mut self) -> Final {
        let text = std::mem::take(&mut self.text);
        let given = self.finals.borrow_mut().pop_front();
        given.unwrap_or(Final::Ready(Heard { text, confidence_pct: 90 }))
    }

    fn reset(&mut self) {
        self.text.clear();
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Any
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

/// Opens [`Loud`] and [`Go`] streams and keeps the sources it opened them for, with the count of
/// failures each claims.
#[derive(Default)]
struct Fakes {
    opened: Vec<u16>,
    failures: Vec<Rc<Cell<u32>>>,
    finals: Rc<RefCell<VecDeque<Final>>>,
    bell: Bell,
    unfit: RefCell<Option<Unfit>>,
}

impl Engines for Fakes {
    type Vad = Loud;
    type Asr = Go;

    fn streams(&mut self, source: u16) -> (Loud, Go) {
        self.opened.push(source);
        let loud = Loud::default();
        self.failures.push(Rc::clone(&loud.failures));
        (loud, Go { finals: Rc::clone(&self.finals), ..Go::default() })
    }

    fn ready(&self) -> impl Future<Output = ()> {
        self.bell.rung()
    }

    fn fit(&self) -> Result<(), Unfit> {
        self.unfit.borrow().clone().map_or(Ok(()), Err)
    }
}

struct Complete;

impl TurnDetector for Complete {
    fn vote(&mut self, _audio: &[i16], _partial: &str) -> Ballot {
        Ballot::Cast(Vote { complete: true, smart_turn_pct: 97 })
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

struct Run {
    stages: Listening<Fakes, Complete, Counter>,
    seq: u64,
    /// What the stages sent: each event with the audio frame its frame was stamped with.
    sent: Vec<(u64, VoiceEvent)>,
}

impl Run {
    fn new() -> Self {
        let stages = Listening::new(Fakes::default(), Complete, Counter::default());
        Self { stages, seq: 0, sent: Vec::new() }
    }

    /// The next `count` frames, from `source`, with sound or without.
    fn hear(&mut self, source: u16, count: usize, loud: bool) {
        self.hear_with(source, count, loud, AudioFlags::NONE);
    }

    fn hear_with(&mut self, source: u16, count: usize, loud: bool, flags: AudioFlags) {
        for _ in 0..count {
            self.seq += 1;
            let mut samples = Box::new([if loud { 1_000 } else { 0 }; AUDIO_FRAME_SAMPLES]);
            samples[0] = i16::try_from(self.seq).unwrap();
            let frame = AudioIn { flags, source, seq: self.seq, samples };
            let mut out = Vec::new();
            self.stages.audio(frame, &mut Replies::stamped(self.seq, &mut out));
            self.read(&out);
        }
    }

    /// Lets the stages send what is ready between two frames.
    fn pump(&mut self) {
        let mut out = Vec::new();
        assert_eq!(self.stages.pump(&mut Replies::stamped(self.seq, &mut out)), Ok(()));
        self.read(&out);
    }

    fn read(&mut self, out: &[u8]) {
        for frame in decode(out) {
            let FrameBody::Event(event) = frame.body else { panic!("not an event") };
            assert_eq!((event.ctx, event.span), (TraceCtx::default(), 0));
            self.sent.push((frame.seq, event.event));
        }
    }

    /// The next turn's words come when the test sends them.
    fn next_words_late(&self) -> oneshot::Sender<Heard> {
        let (there, words) = oneshot::channel();
        self.stages.engines.finals.borrow_mut().push_back(Final::Awaited(words));
        there
    }

    /// Whether the stages say they have something to send.
    fn ready(&self) -> bool {
        pin!(self.stages.ready()).poll(&mut Context::from_waker(Waker::noop())).is_ready()
    }

    /// The events without partials: the frame each was stamped with, its kind, turn and source.
    fn moments(&self) -> Vec<(u64, &'static str, TurnId, Option<u16>)> {
        self.sent
            .iter()
            .filter_map(|(seq, event)| {
                if let VoiceEvent::SpeechStarted { turn, source, .. } = event {
                    Some((*seq, "started", *turn, Some(*source)))
                } else if let VoiceEvent::SpeechEnded { turn } = event {
                    Some((*seq, "ended", *turn, None))
                } else if let VoiceEvent::EndOfTurn { turn, source, .. } = event {
                    Some((*seq, "end of turn", *turn, Some(*source)))
                } else {
                    None
                }
            })
            .collect()
    }
}

#[test]
fn events_go_out_stamped_with_the_audio_frame_that_caused_them() {
    let mut run = Run::new();
    run.hear(0, 8, true);
    run.hear(0, 20, false);
    assert_eq!(
        run.moments(),
        [
            (8, "started", id(1), Some(0)),
            (9, "ended", id(1), None),
            (15, "end of turn", id(1), Some(0)),
        ]
    );
    let partials: Vec<u64> = run
        .sent
        .iter()
        .filter_map(|(seq, event)| matches!(event, VoiceEvent::Partial { .. }).then_some(*seq))
        .collect();
    assert_eq!(partials, [8]);
    // The core hears the turn start before its first words.
    let first: Vec<&VoiceEvent> = run.sent.iter().take(2).map(|(_, event)| event).collect();
    assert!(
        matches!(first[..], [VoiceEvent::SpeechStarted { .. }, VoiceEvent::Partial { .. }]),
        "{first:?}"
    );
}

#[test]
fn each_source_gets_its_own_streams_and_turns() {
    let mut run = Run::new();
    // Source 0 speaks first; source 3 starts while source 0's turn is open.
    run.hear(0, 4, true);
    run.hear(3, 1, false);
    run.hear(0, 4, true);
    run.hear(3, 8, true);
    run.hear(0, 1, false);
    run.hear(3, 1, false);
    assert_eq!(run.stages.engines.opened, [0, 3]);
    assert_eq!(
        run.moments(),
        [
            (9, "started", id(1), Some(0)),
            (17, "started", id(2), Some(3)),
            (18, "ended", id(1), None),
            (19, "ended", id(2), None),
        ]
    );
}

#[test]
fn each_pong_reports_a_turn_while_any_source_has_one() {
    let mut run = Run::new();
    assert_eq!(run.stages.open_turn(), None);
    run.hear(0, 1, true);
    assert_eq!(run.stages.open_turn(), Some(id(1)), "from the run's first window");
    run.hear(3, 1, true);
    run.hear(0, 8, true);
    // Source 0 falls quiet and its turn ends; source 3's run goes on, so the Pongs after it
    // keep its later audio. Its earlier frames are another matter: the end of source 0's turn
    // confirms the ring through frame 17 (docs/wp/WP4-voice.md).
    run.hear(0, 7, false);
    assert_eq!(run.moments().last().map(|moment| moment.1), Some("end of turn"));
    assert_eq!(run.stages.open_turn(), Some(id(2)));
    run.hear(3, 1, false);
    assert_eq!(run.stages.open_turn(), None, "source 3's single window opened no turn");
}

#[test]
fn a_source_past_the_limit_is_not_heard() {
    let mut run = Run::new();
    for source in 0..u16::try_from(MAX_SOURCES).unwrap() {
        run.hear(source, 1, false);
    }
    run.hear(100, 20, true);
    assert_eq!(run.stages.engines.opened.len(), MAX_SOURCES);
    assert!(run.sent.is_empty(), "{:?}", run.sent);
    assert_eq!(run.stages.open_turn(), None);
    // The sources already heard still are.
    run.hear(7, 8, true);
    assert_eq!(run.moments(), [(36, "started", id(1), Some(7))]);
}

#[test]
fn a_break_on_one_source_leaves_the_others_alone() {
    let mut run = Run::new();
    run.hear(0, 8, true);
    run.hear(3, 3, true);
    assert_eq!(run.stages.open_turn(), Some(id(1)));
    // Source 0's capture breaks: its turn is dropped, and source 3's run carries on.
    run.hear_with(0, 1, false, AudioFlags::BREAK);
    assert_eq!(run.stages.open_turn(), Some(id(2)));
    run.hear(3, 5, true);
    assert_eq!(run.moments(), [(8, "started", id(1), Some(0)), (17, "started", id(2), Some(3))]);
}

#[test]
fn a_command_is_taken_and_answered_with_nothing_until_synthesis_lands() {
    let mut run = Run::new();
    let speak: SpeakId = "speak_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F".parse().unwrap();
    let cmd = SpeechCmd::Cancel { speak };
    let frame = SpeechCommandFrame { ctx: TraceCtx::default(), span: 7, cmd };
    let mut out = Vec::new();
    run.stages.command(frame, &mut Replies::stamped(0, &mut out));
    assert!(out.is_empty(), "replied {out:?}");
}

#[test]
fn a_source_whose_voice_activity_fails_for_a_second_makes_the_stages_unfit() {
    let mut run = Run::new();
    assert_eq!(run.stages.fit(), Ok(()), "before any source");
    run.hear(0, 1, false);
    run.hear(3, 1, false);
    run.stages.engines.failures[1].set(29);
    assert_eq!(run.stages.fit(), Ok(()));
    // One deaf source is enough, whatever the others hear.
    run.stages.engines.failures[1].set(30);
    let why = "it could not score 30 windows in a row".to_owned();
    assert_eq!(run.stages.fit(), Err(Unfit::Failing { engine: "voice activity", why }));
    run.stages.engines.failures[1].set(0);
    assert_eq!(run.stages.fit(), Ok(()));
}

#[test]
fn the_recognizers_thread_is_heard_through_the_stages() {
    let run = Run::new();
    assert!(!run.ready());
    run.stages.engines.bell.ring();
    assert!(run.ready());
    let stuck = Unfit::Stuck { engine: "the recognizer" };
    *run.stages.engines.unfit.borrow_mut() = Some(stuck.clone());
    assert_eq!(run.stages.fit(), Err(stuck));
}

#[test]
fn words_that_come_between_two_frames_go_out_before_the_next_turn_starts() {
    let mut run = Run::new();
    let there = run.next_words_late();
    run.hear(0, 8, true);
    run.hear(0, 10, false);
    run.hear(0, 10, true); // the next turn starts at frame 26
    assert_eq!(run.moments().last().map(|moment| moment.1), Some("ended"), "the end waits");
    assert!(!run.ready(), "for the bell, not for room");
    there.send(Heard { text: "go on".to_owned(), confidence_pct: 70 }).unwrap();
    run.pump();
    assert_eq!(
        run.moments()[2..],
        [(15, "end of turn", id(1), Some(0)), (26, "started", id(2), Some(0))]
    );
}

#[test]
fn an_end_nobody_answers_stays_while_the_recognizer_hangs() {
    let mut run = Run::new();
    drop(run.next_words_late());
    *run.stages.engines.unfit.borrow_mut() = Some(Unfit::Stuck { engine: "the recognizer" });
    run.hear(0, 8, true);
    run.hear(0, 20, false);
    run.pump();
    // The connection goes on, so nothing but this keeps an empty end from the core.
    assert_eq!(run.moments().last().map(|moment| moment.1), Some("ended"));
    assert_eq!(run.stages.open_turn(), Some(id(1)));
    *run.stages.engines.unfit.borrow_mut() = None;
    run.pump();
    assert_eq!(run.moments().last(), Some(&(15, "end of turn", id(1), Some(0))));
}

#[test]
fn each_pong_names_the_oldest_turn_the_core_has_no_end_of() {
    let mut run = Run::new();
    // Source 3 speaks first, and its turn has the lower ID here only because it does.
    let there = run.next_words_late();
    run.hear(3, 8, true);
    run.hear(0, 8, true);
    assert_eq!(run.stages.open_turn(), Some(id(1)), "source 3's, though source 0 is listed first");
    run.hear(3, 7, false);
    assert_eq!(run.stages.open_turn(), Some(id(1)), "over, but its words are on their way");
    run.hear(3, 8, true);
    run.hear(0, 7, false);
    assert_eq!(run.stages.open_turn(), Some(id(1)));
    there.send(Heard::default()).unwrap();
    run.pump();
    assert_eq!(run.stages.open_turn(), Some(id(3)), "source 3's second");
    run.hear(3, 7, false);
    assert_eq!(run.stages.open_turn(), None);
}

#[test]
fn what_is_left_for_lack_of_room_needs_no_bell() {
    let mut run = Run::new();
    run.hear(0, 7, true);
    // The core has taken none of the last megabytes.
    let mut out = vec![0; 3 * 1024 * 1024];
    let samples = Box::new([1_000; AUDIO_FRAME_SAMPLES]);
    let frame = AudioIn { flags: AudioFlags::NONE, source: 0, seq: 8, samples };
    run.stages.audio(frame, &mut Replies::stamped(8, &mut out));
    assert_eq!(out.len(), 3 * 1024 * 1024);
    assert!(run.ready());
    run.pump();
    assert_eq!(run.moments(), [(8, "started", id(1), Some(0))]);
    assert!(!run.ready());
}
