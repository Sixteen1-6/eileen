//! What the core is sent, on paused time, with the voice's thread played by hand: the test takes
//! each clause from the thread's queue and answers it.

use std::num::NonZeroUsize;

use eileen_contracts::ids::{TurnId, WallTime};
use eileen_contracts::speech::{Frame, FrameBody, FrameReader, SpeechCmd, SpeechCommandFrame};
use eileen_rt::channel::bounded;
use eileen_stdx::clock::ManualClock;
use tokio::time::{advance, timeout};

use super::*;
use crate::lane::Bell;
use crate::listen::MintTurn;
use crate::pipe::Stages as _;
use crate::stub::{Script, Stub};

mod connection;

/// A second of sound.
const SECOND: usize = 24_000;

fn seconds(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

fn utterance(n: u128) -> SpeakId {
    SpeakId::from_parts(1, n)
}

/// The turn every command here belongs to.
fn asked_by() -> TraceCtx {
    TraceCtx { turn: Some(TurnId::from_parts(5, 5)), ..TraceCtx::default() }
}

/// What the core was sent, with the utterance's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sent {
    Sound(u128, u16, usize),
    Ready(u128, u16, u32),
    Done(u128),
}

use Sent::{Done, Ready, Sound};

/// Speaking, and all around it.
struct Rig {
    /// `None` once it was dropped.
    speaking: Option<Speaking>,
    /// The thread's end.
    asked: Option<Receiver<Say>>,
    bell: Bell,
    beat: Beat,
    /// What times the runs. It moves only when a run is played.
    clock: Arc<ManualClock>,
    out: Vec<u8>,
    /// The samples of each clause sent so far and not ready yet.
    unready: usize,
}

impl Rig {
    fn new() -> Self {
        Self::with_repair_from(Instant::now())
    }

    fn with_repair_from(repair_from: Instant) -> Self {
        let clock = Arc::new(ManualClock::new(WallTime(0)));
        let (says, asked) = bounded("test.voice", NonZeroUsize::MIN);
        let (bell, beat) = (Bell::default(), Beat::new(Arc::<ManualClock>::clone(&clock)));
        let voice = Voice { says, bell: bell.clone(), beat: beat.clone(), cost: None };
        Self {
            speaking: Some(Speaking::new(Some(voice), repair_from)),
            asked: Some(asked),
            bell,
            beat,
            clock,
            out: Vec::new(),
            unready: 0,
        }
    }

    fn speaking(&mut self) -> &mut Speaking {
        self.speaking.as_mut().unwrap()
    }

    fn speak(&mut self, n: u128, clauses: &[&str]) {
        let clauses = clauses.iter().map(|&clause| clause.to_owned()).collect();
        let speaking = self.speaking.as_mut().unwrap();
        let mut to = Replies::stamped(7, &mut self.out);
        speaking.speak(asked_by(), utterance(n), "a_voice", clauses, &mut to);
    }

    fn cancel(&mut self, n: u128) {
        let speaking = self.speaking.as_mut().unwrap();
        speaking.cancel(utterance(n), &mut Replies::stamped(7, &mut self.out));
    }

    fn pump(&mut self) {
        let speaking = self.speaking.as_mut().unwrap();
        speaking.pump(&mut Replies::stamped(7, &mut self.out));
    }

    /// The clause the thread was given, if one was since the last.
    fn asked(&mut self) -> Option<Say> {
        self.asked.as_mut().unwrap().try_recv().ok()
    }

    /// Answers the clause the thread was given with one run of `samples`, as its last, and pumps.
    fn answer(&mut self, samples: usize) {
        let mut say = self.asked().expect("a clause was asked for");
        say.out.sound(vec![9; samples], true);
        self.end(say, Ok(()));
    }

    fn end(&mut self, say: Say, how: Result<(), SynthError>) {
        say.out.end(how);
        self.bell.ring();
        self.pump();
    }

    fn fail(&mut self) {
        let say = self.asked().expect("a clause was asked for");
        self.end(say, Err(SynthError::Failed("no memory".to_owned())));
    }

    /// Pumps each time there is something to do, until there is not for `time`.
    async fn run_for(&mut self, time: Duration) {
        while timeout(time, self.speaking().ready()).await.is_ok() {
            self.pump();
        }
    }

    /// Whether there is something to do without any time passing. Asked once, as `serve` does in a
    /// replay.
    fn is_ready(&mut self) -> bool {
        use std::task::{Context, Waker};
        let speaking = self.speaking.as_ref().unwrap();
        std::pin::pin!(speaking.ready()).poll(&mut Context::from_waker(Waker::noop())).is_ready()
    }

    /// What the core was sent since the last look. The core's side is held to what it relies on:
    /// each clause is as long as its sound, no frame is over a second, and at least 0.1 s of a
    /// clause that has sound comes with the word that it is ready.
    fn sent(&mut self) -> Vec<Sent> {
        let sent = read(&std::mem::take(&mut self.out));
        for (at, &item) in sent.iter().enumerate() {
            match item {
                Sound(_, _, samples) => {
                    assert!((1..=SECOND).contains(&samples), "{samples} in one frame");
                    self.unready += samples;
                }
                Ready(speak, clause, samples) => {
                    let sound = std::mem::take(&mut self.unready);
                    assert_eq!(usize::try_from(samples).unwrap(), sound, "clause {clause}");
                    let before = at.checked_sub(1).map(|before| sent[before]);
                    let with_sound = matches!(before, Some(Sound(of, number, tail))
                        if (of, number) == (speak, clause) && tail >= 2_400);
                    assert!(samples == 0 || with_sound, "clause {clause} after {before:?}");
                }
                Done(_) => {}
            }
        }
        sent
    }
}

fn read(mut bytes: &[u8]) -> Vec<Sent> {
    let mut reader = FrameReader::for_core_after_hello();
    let mut sent = Vec::new();
    while !bytes.is_empty() {
        let (taken, frame) = reader.feed(bytes).unwrap();
        bytes = &bytes[taken..];
        sent.extend(frame.and_then(|frame| sent_as(&frame)));
    }
    sent
}

/// A frame of speech; `None` for any other.
fn sent_as(frame: &Frame) -> Option<Sent> {
    if let FrameBody::Pcm { header, samples } = &frame.body {
        assert_eq!(header.sample_rate, 24_000);
        return Some(Sound(header.speak.ulid().random(), header.clause, samples.len()));
    }
    let FrameBody::Event(SpeechEventFrame { ctx, event, .. }) = &frame.body else { return None };
    assert_eq!(*ctx, asked_by(), "it belongs to the turn that asked");
    if let VoiceEvent::ClauseReady { speak, clause, samples, .. } = *event {
        return Some(Ready(speak.ulid().random(), clause, samples));
    }
    let VoiceEvent::SpeakDone { speak } = *event else { panic!("{event:?}") };
    Some(Done(speak.ulid().random()))
}

#[tokio::test(start_paused = true)]
async fn each_clause_has_its_sound_and_then_is_ready_and_numbers_go_on() {
    let mut rig = Rig::new();
    rig.speak(1, &["It is nine.", "Anything else?"]);
    rig.speak(1, &["No?"]);
    rig.speak(2, &["Bye."]);
    for samples in [5_000, 6_000, 7_000, 8_000] {
        rig.answer(samples);
    }
    let expected = [
        [Sound(1, 0, 5_000), Ready(1, 0, 5_000)].as_slice(),
        &[Sound(1, 1, 6_000), Ready(1, 1, 6_000), Done(1)],
        &[Sound(1, 2, 7_000), Ready(1, 2, 7_000), Done(1)],
        &[Sound(2, 0, 8_000), Ready(2, 0, 8_000), Done(2)],
    ];
    assert_eq!(rig.sent(), expected.concat());
}

#[derive(Default)]
struct NoTurns;

impl MintTurn for NoTurns {
    fn mint(&mut self) -> TurnId {
        TurnId::from_parts(1, 1)
    }
}

#[tokio::test(start_paused = true)]
async fn the_stub_and_the_voice_number_the_same_commands_the_same_way() {
    let commands: [(u128, &[&str]); 5] =
        [(1, &["One.", "Two."]), (1, &["Three."]), (2, &[]), (2, &["Four."]), (1, &["Five."])];
    let numbers = |sent: Vec<Sent>| -> Vec<Sent> {
        let plain = |sent| match sent {
            Sound(speak, clause, _) => Sound(speak, clause, 0),
            Ready(speak, clause, _) => Ready(speak, clause, 0),
            Done(speak) => Done(speak),
        };
        sent.into_iter().map(plain).collect()
    };
    let (mut rig, mut out) = (Rig::new(), Vec::new());
    let mut stub = Stub::new(Script::default(), NoTurns);
    for (n, clauses) in commands {
        rig.speak(n, clauses);
        for _ in clauses {
            rig.answer(5_000);
        }
        let clauses = clauses.iter().map(|&clause| clause.to_owned()).collect();
        let (speak, voice) = (utterance(n), "a_voice".to_owned());
        let cmd = SpeechCmd::Speak { speak, voice, clauses, whole_line: String::new() };
        let frame = SpeechCommandFrame { ctx: asked_by(), span: 0, cmd };
        stub.command(frame, &mut Replies::stamped(7, &mut out));
    }
    assert_eq!(numbers(rig.sent()), numbers(read(&out)));
}

#[tokio::test(start_paused = true)]
async fn the_thread_is_told_the_words_and_the_voice() {
    let mut rig = Rig::new();
    rig.speak(1, &["Grüße."]);
    let say = rig.asked().unwrap();
    assert_eq!((say.clause.text.as_str(), say.clause.voice.as_str()), ("Grüße.", "a_voice"));
    rig.end(say, Ok(()));
    let mut reader = FrameReader::for_core_after_hello();
    let (_, frame) = reader.feed(&rig.out).unwrap();
    let FrameBody::Event(event) = frame.unwrap().body else { panic!("not an event") };
    let ready = VoiceEvent::ClauseReady { speak: utterance(1), clause: 0, chars: 6, samples: 0 };
    assert_eq!(event.event, ready, "its characters are counted, not its bytes");
}

#[tokio::test(start_paused = true)]
async fn only_the_end_of_the_last_run_waits_for_the_end_of_the_clause() {
    let mut rig = Rig::new();
    rig.speak(1, &["A long one."]);
    let mut say = rig.asked().unwrap();
    say.out.sound(vec![9; 30_000], false);
    rig.bell.ring();
    rig.run_for(seconds(1)).await;
    assert_eq!(rig.sent(), [Sound(1, 0, SECOND), Sound(1, 0, 6_000)], "a run that is not the last");
    // One sample over a second, so a cut at the second would leave nothing worth keeping.
    say.out.sound(vec![9; SECOND + 1], true);
    rig.bell.ring();
    rig.run_for(seconds(1)).await;
    assert_eq!(rig.sent(), [Sound(1, 0, SECOND + 1 - 2_400)]);
    say.out.end(Ok(()));
    rig.bell.ring();
    rig.run_for(seconds(1)).await;
    assert_eq!(rig.sent(), [Sound(1, 0, 2_400), Ready(1, 0, 54_001), Done(1)]);
}

#[tokio::test(start_paused = true)]
async fn a_clause_that_ends_with_nothing_kept_back_ends_in_silence() {
    // The voice failed after a run that was not its last, was cut short, or its last run is short
    // or empty: nothing or too little is here to go with the word that the clause is ready.
    for (last, how) in [
        (None, Err(SynthError::Failed("no memory".to_owned()))),
        (None, Ok(())),
        (Some(0), Ok(())),
        (Some(100), Ok(())),
    ] {
        let mut rig = Rig::new();
        rig.speak(1, &["A long one."]);
        let mut say = rig.asked().unwrap();
        say.out.sound(vec![9; 10_000], false);
        rig.bell.ring();
        rig.run_for(seconds(2)).await;
        assert_eq!(rig.sent(), [Sound(1, 0, 10_000)], "all of it has played by now");
        if let Some(samples) = last {
            say.out.sound(vec![9; samples], true);
        }
        rig.end(say, how);
        let out = rig.out.clone();
        assert_eq!(rig.sent(), [Sound(1, 0, 2_400), Ready(1, 0, 12_400), Done(1)], "{last:?}");
        let (_, frame) = FrameReader::for_core_after_hello().feed(&out).unwrap();
        let FrameBody::Pcm { samples, .. } = frame.unwrap().body else { panic!("not sound") };
        let heard = samples.iter().filter(|&&sample| sample != 0).count();
        assert_eq!(heard, last.unwrap_or(0), "the rest is silence");
    }
}

#[tokio::test(start_paused = true)]
async fn the_next_clause_is_made_while_the_one_before_plays_in_runs_as_long_as_it_allows() {
    let mut rig = Rig::new();
    rig.speak(1, &["One.", "Two.", "Three.", "Four."]);
    let mut ids = Vec::new();
    for samples in [3 * SECOND, 3 * SECOND, SECOND] {
        let mut say = rig.asked().unwrap();
        ids.push(say.clause.ids_max);
        assert!(rig.asked().is_none(), "one at a time");
        say.out.sound(vec![9; samples], true);
        rig.bell.ring();
        rig.pump();
        assert!(rig.asked().is_none(), "not before the one before has ended");
        rig.end(say, Ok(()));
    }
    ids.push(rig.asked().unwrap().clause.ids_max);
    assert_eq!(ids, [60, 120, 200, 200], "with 0, 3, 6 and 7 s still to play");
}

#[tokio::test(start_paused = true)]
async fn sound_goes_at_most_15_s_ahead_and_never_late() {
    let mut rig = Rig::new();
    // What was played long ago gives nobody leave to send more now.
    rig.speak(2, &["Hm."]);
    rig.answer(SECOND);
    rig.sent();
    sleep(seconds(60)).await;
    let start = Instant::now();
    rig.speak(1, &["A very long one.", "Two."]);
    let mut say = rig.asked().unwrap();
    for run in 0..4 {
        say.out.sound(vec![9; 10 * SECOND], run == 3);
    }
    say.out.end(Ok(()));
    rig.bell.ring();
    let mut sent = 0;
    while sent < 40 * SECOND {
        rig.speaking().ready().await;
        rig.pump();
        for item in rig.sent() {
            sent += if let Sound(_, _, samples) = item { samples } else { 0 };
        }
        let ahead = sounds_for(sent).saturating_sub(start.elapsed());
        assert!(ahead <= seconds(15), "{ahead:?}");
        assert!(ahead >= seconds(13), "{ahead:?}: more could have gone");
        assert_eq!(rig.asked.as_ref().unwrap().len(), usize::from(sent == 40 * SECOND));
    }
}

#[tokio::test(start_paused = true)]
async fn a_pause_keeps_the_sound_after_it_back_for_as_long() {
    let mut rig = Rig::new();
    rig.speak(1, &["A very long one."]);
    let mut say = rig.asked().unwrap();
    say.out.sound(vec![9; 25 * SECOND], false);
    rig.pump();
    assert_eq!(rig.sent().len(), 15);
    let sent_at = Instant::now();
    rig.speaking().resume(utterance(2));
    rig.speaking().ready().await;
    assert_eq!(sent_at.elapsed(), seconds(1), "another utterance's pause is not this one's");
    rig.pump();
    assert_eq!(rig.sent().len(), 1);
    rig.speaking().resume(utterance(1));
    rig.speaking().resume(utterance(1));
    rig.speaking().ready().await;
    assert_eq!(sent_at.elapsed(), Duration::from_millis(3_200), "0.6 s for each");
}

#[tokio::test(start_paused = true)]
async fn a_cancel_takes_back_what_is_said_and_all_that_is_owed_of_it() {
    let mut rig = Rig::new();
    rig.speak(1, &["One.", "Two."]);
    rig.answer(10 * SECOND);
    rig.sent();
    let mut say = rig.asked().unwrap();
    say.out.sound(vec![9; SECOND], false);
    rig.cancel(1);
    assert!(say.stop.stopped());
    rig.speak(2, &["Three."]);
    assert!(rig.asked().is_none(), "the thread has not come back yet");
    say.out.sound(vec![9; SECOND], true);
    rig.bell.ring();
    rig.run_for(seconds(1)).await;
    assert_eq!(rig.sent(), [], "nobody waits for any of it");
    // Engines report a run they had to abandon as a failure now and then.
    rig.end(say, Err(SynthError::Failed("terminated".to_owned())));
    let say = rig.asked().expect("it is back");
    assert_eq!(say.clause.ids_max, 60, "playback was stopped, so nothing is left to play");
    assert_eq!(rig.speaking().health.failures, 0, "a clause taken back is no failure");
    rig.end(say, Ok(()));
    assert_eq!(rig.sent(), [Ready(2, 0, 0), Done(2)]);
}

#[tokio::test(start_paused = true)]
async fn a_cancel_of_another_utterance_leaves_this_one_alone() {
    let mut rig = Rig::new();
    rig.speak(1, &["One.", "Two."]);
    rig.speak(2, &["Three."]);
    let mut say = rig.asked().unwrap();
    rig.cancel(2);
    rig.cancel(9);
    assert!(!say.stop.stopped());
    say.out.sound(vec![9; 5_000], true);
    rig.end(say, Ok(()));
    rig.answer(6_000);
    let expected =
        [Sound(1, 0, 5_000), Ready(1, 0, 5_000), Sound(1, 1, 6_000), Ready(1, 1, 6_000), Done(1)];
    assert_eq!(rig.sent(), expected);
    // Its sound has left, so only the pace holds back what is next.
    rig.speak(1, &["Four."]);
    rig.answer(20 * SECOND);
    rig.sent();
    rig.speak(2, &["Five."]);
    assert!(rig.asked().is_none(), "the end of the one before waits for its time");
    rig.cancel(1);
    assert!(rig.asked().is_some(), "no bell rings for it, so the cancel gives the next");
}

#[tokio::test(start_paused = true)]
async fn clauses_over_the_most_that_may_wait_are_ready_at_once_without_sound() {
    let mut rig = Rig::new();
    rig.speak(1, &["Hm."; 255]);
    assert_eq!(rig.sent(), []);
    rig.speak(1, &["Hm."; 3]);
    assert_eq!(rig.sent(), [Ready(1, 256, 0), Ready(1, 257, 0)], "256 are owed");
    rig.speak(1, &["Hm."; 2]);
    assert_eq!(rig.sent(), [Ready(1, 258, 0), Ready(1, 259, 0), Done(1)], "none of them waits");
    for _ in 0..256 {
        rig.answer(100);
        rig.run_for(seconds(1)).await;
    }
    let sent = rig.sent();
    let ready = |item: &Sent| if let Ready(_, clause, _) = item { Some(*clause) } else { None };
    assert_eq!(sent.iter().filter_map(ready).collect::<Vec<_>>(), (0..256).collect::<Vec<_>>());
    assert_eq!(sent.iter().filter(|&&item| item == Done(1)).count(), 2);
    assert!(matches!(sent[sent.len() - 2..], [Ready(1, 255, _), Done(1)]), "{sent:?}");
    rig.speak(1, &["Hm."]);
    rig.answer(5_000);
    assert_eq!(rig.sent(), [Sound(1, 260, 5_000), Ready(1, 260, 5_000), Done(1)]);
}

#[tokio::test(start_paused = true)]
async fn words_without_clauses_never_pile_up() {
    let mut rig = Rig::new();
    rig.speak(1, &["Hm."]);
    (0..1_000).for_each(|_| rig.speak(1, &[]));
    assert_eq!(rig.speaking().owed.len(), 2);
    assert_eq!(rig.sent().len(), 1_000, "they are answered at once");
}

#[tokio::test(start_paused = true)]
async fn a_speak_is_done_only_after_its_own_clauses_however_much_waits() {
    let mut rig = Rig::new();
    rig.speak(1, &["Hm."; 256]);
    (0..255).for_each(|_| rig.speak(1, &["Hm."]));
    rig.answer(5_000);
    rig.sent();
    rig.speak(1, &["Yes."]);
    assert_eq!(rig.sent(), [], "its clause waits, and so does its end");
}

#[tokio::test(start_paused = true)]
async fn a_clause_the_voice_fails_on_is_ready_without_sound_and_the_next_is_spoken() {
    let mut rig = Rig::new();
    rig.speak(1, &["One.", "Two.", "Three.", "Four."]);
    rig.fail();
    rig.fail();
    rig.answer(5_000);
    rig.fail();
    let expected = [Ready(1, 0, 0), Ready(1, 1, 0), Sound(1, 2, 5_000), Ready(1, 2, 5_000)];
    assert_eq!(rig.sent(), [&expected[..], &[Ready(1, 3, 0), Done(1)]].concat());
    rig.speak(1, &["Five."]);
    assert!(rig.asked().is_some(), "three failures, but not in a row");
}

#[tokio::test(start_paused = true)]
async fn after_three_failures_in_a_row_the_voice_is_not_asked_any_more() {
    let mut rig = Rig::new();
    rig.speak(1, &["One.", "...", "Two.", "Three.", "Four.", "Five."]);
    rig.fail();
    let say = rig.asked().unwrap();
    rig.end(say, Ok(()));
    rig.fail();
    rig.fail();
    assert!(rig.asked().is_none());
    let ready: Vec<Sent> = (0..6).map(|clause| Ready(1, clause, 0)).chain([Done(1)]).collect();
    assert_eq!(rig.sent(), ready, "nothing to say in one of them says nothing of the voice");
    rig.speak(2, &["Six."]);
    assert_eq!(rig.sent(), [Ready(2, 0, 0), Done(2)], "at once");
}

#[tokio::test(start_paused = true)]
async fn a_voice_that_is_not_there_is_no_broken_engine() {
    let mut rig = Rig::new();
    rig.speak(1, &["Hm."; 10]);
    for _ in 0..10 {
        let say = rig.asked().expect("another voice may be there");
        rig.end(say, Err(SynthError::NoVoice));
    }
    rig.run_for(seconds(60)).await;
    assert_eq!(rig.speaking().fit(true), Ok(()));
}

#[tokio::test(start_paused = true)]
async fn the_process_ends_for_its_voice_only_after_10_s_of_quiet_and_not_too_soon() {
    let start = Instant::now();
    let mut rig = Rig::with_repair_from(start + seconds(60));
    rig.speak(1, &["Hm."; 4]);
    rig.answer(10 * SECOND);
    rig.fail();
    rig.fail();
    assert_eq!(rig.speaking().fit(true), Ok(()));
    rig.fail();
    let why = "the voice model failed: no memory".to_owned();
    let failing = Unfit::Failing { engine: "the voice", why };
    // Every second, as the pipe asks, until it says no.
    let ended_at = async |rig: &mut Rig, quiet: bool, until: u64| {
        while start.elapsed() < seconds(until) {
            if let Err(unfit) = rig.speaking().fit(quiet) {
                assert_eq!(unfit, failing);
                return Some(start.elapsed().as_secs());
            }
            sleep(seconds(1)).await;
        }
        None
    };
    assert_eq!(ended_at(&mut rig, true, 55).await, None, "too soon after the last time");
    rig.speak(2, &["Hm."]);
    assert_eq!(ended_at(&mut rig, true, 100).await, Some(65), "10 s after the last word");
    assert_eq!(ended_at(&mut rig, false, 71).await, None, "someone speaks");
    let end_of_turn = "the end of what they said has to leave first";
    assert_eq!(ended_at(&mut rig, true, 100).await, Some(80), "{end_of_turn}");
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_came_late_leaves_before_the_process_ends() {
    let mut rig = Rig::new();
    rig.speak(1, &["One."]);
    let _never_comes_back = rig.asked().unwrap();
    let (beat, clock) = (rig.beat.clone(), Arc::clone(&rig.clock));
    sleep(seconds(20)).await;
    beat.call(|| {
        clock.advance(seconds(20));
        rig.pump();
    });
    assert_eq!(rig.sent(), [Ready(1, 0, 0), Done(1)]);
    sleep(Duration::from_millis(9_999)).await;
    assert_eq!(rig.speaking().fit(true), Ok(()));
    sleep(Duration::from_millis(1)).await;
    assert!(rig.speaking().fit(true).is_err());
}

#[tokio::test(start_paused = true)]
async fn what_still_plays_is_heard_to_its_end_before_the_process_ends() {
    let mut rig = Rig::new();
    rig.speak(1, &["Hm."; 4]);
    rig.answer(12 * SECOND);
    for _ in 0..3 {
        rig.fail();
    }
    sleep(seconds(21)).await;
    assert_eq!(rig.speaking().fit(true), Ok(()));
    sleep(seconds(1)).await;
    assert!(rig.speaking().fit(true).is_err());
}

#[tokio::test(start_paused = true)]
async fn a_run_past_its_limit_costs_its_clause_and_those_that_come_before_it_is_back() {
    let mut rig = Rig::new();
    rig.speak(1, &["One.", "Two."]);
    let mut say = rig.asked().unwrap();
    say.out.sound(vec![9; 5_000], false);
    rig.pump();
    rig.sent();
    let (beat, clock) = (rig.beat.clone(), Arc::clone(&rig.clock));
    beat.call(|| {
        clock.advance(Duration::from_millis(19_999));
        rig.pump();
        assert_eq!((rig.sent(), say.stop.stopped()), (vec![], false), "it has 20 s");
        clock.advance(Duration::from_millis(1));
        rig.pump();
        assert!(say.stop.stopped());
        let given_up = [Sound(1, 0, 2_400), Ready(1, 0, 7_400), Ready(1, 1, 0), Done(1)];
        assert_eq!(rig.sent(), given_up);
        rig.speak(2, &["Three."]);
        assert_eq!(rig.sent(), [Ready(2, 0, 0), Done(2)], "at once");
        assert!(rig.asked().is_none());
        assert!(!rig.is_ready(), "only its end is news, however late it is");
    });
    say.out.sound(vec![9; 5_000], true);
    rig.end(say, Ok(()));
    assert_eq!(rig.sent(), [], "what it brought at last is not wanted");
    rig.speak(3, &["Four."]);
    rig.answer(5_000);
    assert_eq!(rig.sent(), [Sound(3, 0, 5_000), Ready(3, 0, 5_000), Done(3)], "it is asked again");
}

#[tokio::test(start_paused = true)]
async fn a_run_that_never_comes_back_ends_the_process_and_is_never_stuck() {
    let mut rig = Rig::new();
    rig.speak(1, &["One."]);
    let say = rig.asked().unwrap();
    let (beat, clock) = (rig.beat.clone(), Arc::clone(&rig.clock));
    // Nor when it is a clause that was taken back which does not come out of its run.
    rig.cancel(1);
    beat.call(|| {
        clock.advance(seconds(20));
        rig.pump();
    });
    assert_eq!(rig.speaking().fit(true), Ok(()));
    sleep(QUIET_FOR).await;
    let why = "a run of its model does not come back".to_owned();
    assert_eq!(rig.speaking().fit(true), Err(Unfit::Failing { engine: "the voice", why }));
    rig.end(say, Ok(()));
    assert_eq!(rig.speaking().fit(true), Ok(()), "it did after all");
}

#[tokio::test(start_paused = true)]
async fn three_runs_past_their_limit_are_enough() {
    let mut rig = Rig::new();
    for n in 1..=3 {
        rig.speak(n, &["Hm."]);
        let say = rig.asked().expect("it came back");
        let (beat, clock) = (rig.beat.clone(), Arc::clone(&rig.clock));
        beat.call(|| {
            clock.advance(seconds(20));
            rig.pump();
        });
        assert_eq!(rig.sent(), [Ready(n, 0, 0), Done(n)]);
        rig.end(say, Ok(()));
    }
    rig.speak(4, &["Hm."]);
    assert!(rig.asked().is_none());
}

#[tokio::test(start_paused = true)]
async fn a_thread_that_hangs_outside_its_model_is_given_up_too() {
    let mut rig = Rig::new();
    let start = Instant::now();
    rig.speak(1, &["One."]);
    let mut say = rig.asked().unwrap();
    sleep(seconds(5)).await;
    say.out.sound(vec![9; 5_000], true);
    rig.bell.ring();
    // Woken by time alone: nothing rings.
    while !say.stop.stopped() {
        rig.speaking().ready().await;
        rig.pump();
    }
    assert_eq!(start.elapsed(), seconds(35), "30 s after its last word");
    assert_eq!(rig.sent(), [Sound(1, 0, 5_000), Ready(1, 0, 5_000), Done(1)], "what is here goes");
}

#[tokio::test(start_paused = true)]
async fn a_thread_that_is_gone_leaves_no_clause_without_an_answer_and_is_noticed_at_once() {
    // While it speaks, while it still has a clause that was taken back, and before it is asked.
    for when in ["speaking", "taken back", "idle"] {
        let mut rig = Rig::new();
        rig.speak(1, &["One."]);
        if when == "idle" {
            rig.answer(5_000);
        } else {
            let say = rig.asked().unwrap();
            if when == "taken back" {
                rig.cancel(1);
            }
            drop(say);
            rig.bell.ring();
            rig.pump();
            let answered = [Ready(1, 0, 0), Done(1)];
            let answered = if when == "speaking" { &answered[..] } else { &[] };
            assert_eq!(rig.sent(), answered, "{when}");
            sleep(seconds(60)).await;
            assert!(rig.speaking().fit(true).is_err(), "{when}: before the next is asked for");
        }
        rig.sent();
        rig.asked = None;
        rig.speak(1, &["Two."]);
        assert_eq!(rig.sent(), [Ready(1, 1, 0), Done(1)], "{when}");
        sleep(seconds(60)).await;
        assert!(rig.speaking().fit(true).is_err(), "{when}");
    }
}

/// More than the pipe lets wait: there is no room.
const FULL: usize = 2 * 1024 * 1024 + 1;

#[tokio::test(start_paused = true)]
async fn the_process_never_ends_for_its_voice_while_an_answer_is_owed() {
    let mut rig = Rig::new();
    rig.speak(1, &["Hm."; 3]);
    (0..3).for_each(|_| rig.fail());
    rig.sent();
    rig.out = vec![0; FULL];
    rig.speak(2, &["Owed."]);
    sleep(seconds(60)).await;
    assert_eq!(rig.speaking().fit(true), Ok(()), "its answer has not left");
    rig.out.clear();
    rig.pump();
    assert_eq!(rig.sent(), [Ready(2, 0, 0), Done(2)]);
    sleep(seconds(10)).await;
    assert!(rig.speaking().fit(true).is_err(), "10 s after its answer");
}

#[tokio::test(start_paused = true)]
async fn without_room_everything_waits_and_nothing_is_lost() {
    let mut rig = Rig::new();
    rig.speak(1, &["One.", "Two."]);
    rig.out = vec![0; FULL];
    let mut say = rig.asked().unwrap();
    say.out.sound(vec![9; 30_000], false);
    say.out.sound(vec![9; 30_000], true);
    say.out.end(Ok(()));
    rig.bell.ring();
    for _ in 0..3 {
        assert!(rig.is_ready(), "or nobody would call again");
        rig.pump();
        // Long enough for a thread that says nothing to be given up.
        sleep(seconds(40)).await;
    }
    assert_eq!(rig.out.len(), FULL);
    // Room for one frame more, and the core takes it all before each next look.
    let mut sent = Vec::new();
    while sent.len() < 5 {
        rig.out = vec![0; FULL - 1];
        assert!(rig.is_ready());
        rig.pump();
        rig.out.drain(..FULL - 1);
        sent.extend(rig.sent());
    }
    let first = [Sound(1, 0, SECOND), Sound(1, 0, 6_000), Sound(1, 0, SECOND)];
    assert_eq!(sent, [&first[..], &[Sound(1, 0, 6_000), Ready(1, 0, 60_000)]].concat());
    assert!(rig.asked().is_none() && rig.is_ready(), "the next has yet to be asked for");
    rig.pump();
    assert!(rig.asked().is_some());
}

#[tokio::test(start_paused = true)]
async fn what_waits_for_its_time_is_ready_at_once_when_the_time_has_come() {
    let mut rig = Rig::new();
    rig.speak(1, &["A very long one."]);
    let mut say = rig.asked().unwrap();
    say.out.sound(vec![9; 25 * SECOND], false);
    rig.pump();
    assert!(!rig.is_ready());
    // Between two ticks of tokio's timers, which count whole milliseconds.
    advance(Duration::from_micros(1_000_500)).await;
    assert!(rig.is_ready(), "a replay asks once between two reads, and never waits");
}

#[tokio::test(start_paused = true)]
async fn speaking_that_is_dropped_stops_its_clause_and_closes_the_queue() {
    // Also one that was taken back and has not ended.
    for cancelled in [false, true] {
        let mut rig = Rig::new();
        rig.speak(1, &["One.", "Two."]);
        let say = rig.asked().unwrap();
        if cancelled {
            rig.cancel(1);
        }
        rig.speaking = None;
        assert!(say.stop.stopped());
        let queue = rig.asked.as_mut().unwrap();
        assert!(matches!(queue.try_recv(), Err(TryRecvError::Disconnected)));
    }
}

#[tokio::test(start_paused = true)]
async fn without_a_voice_every_reply_is_shown_and_the_process_stays() {
    let mut rig = Rig::new();
    rig.speaking = Some(Speaking::new(None, Instant::now()));
    rig.speak(1, &["One.", "Two."]);
    assert_eq!(rig.sent(), [Ready(1, 0, 0), Ready(1, 1, 0), Done(1)]);
    assert!(timeout(seconds(3_600), rig.speaking().ready()).await.is_err());
    assert_eq!(rig.speaking().fit(true), Ok(()), "loading it again would not find it");
}

#[test]
fn a_run_may_take_a_few_times_what_its_length_took_when_measured() {
    let limit = |cost: u64, ids| run_max(Some(Duration::from_millis(cost)), ids).as_millis();
    assert_eq!(limit(500, 60), 10_000, "never less than 10 s");
    assert_eq!(limit(500, 200), 10_000);
    assert_eq!(limit(800, 200), 16_000, "0.8 s for 60 ids, 6 times 2.67 s for 200");
    assert_eq!(limit(2_900, 60), 17_400);
    assert_eq!(limit(2_900, 200), 20_000, "never more than 20 s");
    assert_eq!(run_max(None, 60), seconds(20), "when nobody measured it");
}
