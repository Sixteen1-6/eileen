//! The voice's thread with a scripted voice: real threads, waited for by what they answer.

use std::pin::pin;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Wake, Waker};

use eileen_contracts::ids::WallTime;
use eileen_contracts::speech::LanguageSupport;
use eileen_stdx::clock::ManualClock;
use tokio::sync::mpsc::error::TryRecvError;
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::conformance::Ids;
use super::scripted::{Fault, NAME, Scripted, Streamed, sound};
use super::*;
use crate::synth::{Clause, Piece, Pieces, Stop, SynthError};

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

fn start(synth: Scripted) -> (Voice, EngineThread) {
    Voice::start(synth, Arc::new(ManualClock::new(WallTime(0)))).unwrap()
}

fn ask(voice: &Voice, text: &str, stop: &Stop) -> Receiver<Piece> {
    let (out, pieces) = Pieces::new();
    let clause = Clause { text: text.to_owned(), voice: NAME.to_owned(), ids_max: 60 };
    voice.says.try_send(Say { clause, stop: stop.clone(), out }).unwrap();
    pieces
}

/// All of a clause, once the thread is done with it.
fn all(mut pieces: Receiver<Piece>) -> Vec<Piece> {
    std::iter::from_fn(|| pieces.blocking_recv()).collect()
}

fn piece(run: usize, ids: usize, last: bool) -> Piece {
    Piece::Sound { samples: sound(run, ids), last }
}

/// Runs `test` where a thread can be waited for, on the real clock.
fn wait<T>(test: impl Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    runtime.block_on(test)
}

/// Checks `synth` with a clock that only its model moves.
fn check(synth: &mut dyn Synth, ids: Ids, model: &Arc<ManualClock>) -> Result<(), &'static str> {
    conformance::check(synth, NAME, ids, Arc::<ManualClock>::clone(model))
}

#[test]
fn a_scripted_voice_keeps_every_promise_and_each_broken_one_is_named() {
    let clock = Arc::new(ManualClock::new(WallTime(0)));
    let scripted = |fault| Scripted { model: Some(Arc::clone(&clock)), ..Scripted::new(fault) };
    assert_eq!(check(&mut scripted(Fault::None), Ids::Kept, &clock), Ok(()));
    for (fault, rule) in [
        (Fault::SpeaksNoLanguage, "it names its languages"),
        (Fault::FailsIn(0), "it speaks"),
        (Fault::NeverLast, "the last run and no other is called the last"),
        (Fault::LastTwice, "the last run and no other is called the last"),
        (Fault::SaysNothingAloud, "it can be heard"),
        (Fault::HalfTheRate, "its sound is about 24 kHz mono"),
        (Fault::IgnoresTheLimit, "no run is longer than its limit"),
        (Fault::AlwaysInShortRuns, "a higher limit gives fewer runs"),
        (Fault::BackToFront, "its runs come in the clause's order"),
        (Fault::SwapsTheFirstTwo, "its runs come in the clause's order"),
        (Fault::NoBeat, "its model is called through the beat, and never the sink"),
        (Fault::OneBeatForAll, "its model is called through the beat, and never the sink"),
        (Fault::BeatsOnlyTheFirstRun, "its model is called through the beat, and never the sink"),
        (Fault::NeverHooks, "a stop ends the clause soon"),
        (Fault::FailsOnNothing, "words that make no sound are no failure"),
        (Fault::SoundForNothing, "words that make no sound have none"),
        (Fault::GoesOnUnwanted, "it goes on only while more is wanted"),
        (Fault::CallsAStopAFailure, "a stop is no failure"),
        (Fault::GoesOnAfterAStop, "nothing comes after a stop"),
        (Fault::MarksTheLastOfAStoppedClause, "nothing comes after a stop"),
        (Fault::AnyVoiceWillDo, "a voice it does not have is refused as that"),
        (Fault::CutsWhatFollowsAStop, "a clause is whole whatever became of the last"),
    ] {
        assert_eq!(check(&mut scripted(fault), Ids::Kept, &clock), Err(rule), "{fault:?}");
    }
    // Without runs of ids to count, a run is still not heard before the model was called.
    let unbeaten = check(&mut scripted(Fault::NoBeat), Ids::Unused, &clock);
    assert_eq!(unbeaten, Err("its model is called through the beat, and never the sink"));
}

#[test]
fn a_voice_that_streams_frames_keeps_every_promise_too() {
    let clock = Arc::new(ManualClock::new(WallTime(0)));
    let streamed = |letting_go, ends_after_a_stop| Streamed {
        model: Arc::clone(&clock),
        letting_go,
        ends_after_a_stop,
    };
    let quick = Duration::from_millis(10);
    assert_eq!(check(&mut streamed(quick, false), Ids::Unused, &clock), Ok(()));
    let slow = check(&mut streamed(Duration::from_secs(1), false), Ids::Unused, &clock);
    assert_eq!(slow, Err("a stop ends the clause soon"), "letting go of the stream takes a second");
    let late = check(&mut streamed(quick, true), Ids::Unused, &clock);
    assert_eq!(late, Err("nothing comes after a stop"), "a stop on the stream's last call");
}

#[test]
fn clauses_are_spoken_one_after_the_other_and_each_ends() {
    let (voice, thread) = start(Scripted::new(Fault::None));
    let first = ask(&voice, &"a".repeat(130), &Stop::default());
    let expected = [piece(0, 60, false), piece(1, 60, false), piece(2, 10, true)];
    let ended = Piece::End(Ok(()));
    assert_eq!(all(first), [&expected[..], std::slice::from_ref(&ended)].concat());
    let second = ask(&voice, "Yes.", &Stop::default());
    assert_eq!(all(second), [piece(0, 4, true), ended]);
    drop(voice);
    assert!(wait(async { thread.join_by(Instant::now() + HANG).await }));
}

#[test]
fn a_clause_nobody_reads_never_holds_the_thread_up() {
    let (voice, _thread) = start(Scripted::new(Fault::None));
    let unread = ask(&voice, &"a".repeat(60 * 40), &Stop::default());
    // The next is spoken though the one before fills its channel to the last place.
    let next = loop {
        let (out, pieces) = Pieces::new();
        let clause = Clause { text: "Yes.".to_owned(), voice: NAME.to_owned(), ids_max: 60 };
        wait(voice.bell.rung());
        if voice.says.try_send(Say { clause, stop: Stop::default(), out }).is_ok() {
            break pieces;
        }
    };
    assert_eq!(all(next), [piece(0, 4, true), Piece::End(Ok(()))]);
    assert_eq!(all(unread).len(), 33, "32 runs and the end");
}

/// Waits for the bell.
fn rung(voice: &Voice) {
    wait(async { tokio::time::timeout(HANG, voice.bell.rung()).await }).expect("the bell rings");
}

#[test]
fn the_bell_rings_for_each_run_and_for_the_end() {
    let (voice, _thread) = start(Scripted::new(Fault::RunsUntilStopped(1)));
    let stop = Stop::default();
    let mut pieces = ask(&voice, &"a".repeat(130), &stop);
    rung(&voice);
    assert_eq!(pieces.try_recv(), Ok(piece(0, 60, false)), "though the next has not come");
    stop.stop();
    rung(&voice);
    assert_eq!(pieces.try_recv(), Ok(Piece::End(Ok(()))));
}

/// Looks at a clause's channel as the bell rings, on the thread that rings it.
struct Looks {
    pieces: Mutex<Receiver<Piece>>,
    saw: Mutex<Option<TryRecvError>>,
}

impl Wake for Looks {
    fn wake(self: Arc<Self>) {
        let seen = self.pieces.lock().unwrap().try_recv();
        *self.saw.lock().unwrap() = seen.err();
    }
}

#[test]
fn a_thread_that_dies_in_a_clause_rings_once_its_channel_has_closed() {
    let (voice, thread) = start(Scripted::new(Fault::Panics));
    let (out, pieces) = Pieces::new();
    let looks = Arc::new(Looks { pieces: Mutex::new(pieces), saw: Mutex::new(None) });
    let (bell, waker) = (voice.bell.clone(), Waker::from(Arc::clone(&looks)));
    let mut rung = pin!(bell.rung());
    assert_eq!(rung.as_mut().poll(&mut Context::from_waker(&waker)), Poll::Pending);
    let clause = Clause { text: "Yes.".to_owned(), voice: NAME.to_owned(), ids_max: 60 };
    voice.says.try_send(Say { clause, stop: Stop::default(), out }).unwrap();
    assert!(wait(async { thread.join_by(Instant::now() + HANG).await }), "it is over all the same");
    let saw = *looks.saw.lock().unwrap();
    assert_eq!(saw, Some(TryRecvError::Disconnected), "or whoever answers the bell finds nothing");
}

/// A voice that does as it is told.
struct Does<F>(F);

impl<F> Synth for Does<F>
where
    F: FnMut(&Stop, &mut dyn FnMut(Vec<i16>, bool) -> bool) + Send + 'static,
{
    fn say(
        &mut self,
        _clause: &Clause,
        _beat: &Beat,
        stop: &Stop,
        sink: &mut dyn FnMut(Vec<i16>, bool) -> bool,
    ) -> Result<(), SynthError> {
        (self.0)(stop, sink);
        Ok(())
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Listed(Vec::new())
    }

    fn measured_cost(&self) -> Option<Duration> {
        Some(Duration::from_millis(500))
    }
}

#[test]
fn an_engine_hears_that_no_more_is_wanted_of_a_clause_stopped_or_not_listened_to() {
    let told = Arc::new(Mutex::new(Vec::new()));
    let telling = Arc::clone(&told);
    let synth = Does(move |stop: &Stop, sink: &mut dyn FnMut(Vec<i16>, bool) -> bool| {
        let before = sink(vec![1_000; 4_800], false);
        stop.stop();
        telling.lock().unwrap().push((before, sink(vec![2_000; 4_800], false)));
    });
    let (voice, thread) = Voice::start(synth, Arc::new(ManualClock::new(WallTime(0)))).unwrap();
    assert_eq!(all(ask(&voice, "Yes.", &Stop::default())).len(), 3, "both runs and the end");
    let (out, pieces) = Pieces::new();
    drop(pieces);
    let clause = Clause { text: "Yes.".to_owned(), voice: NAME.to_owned(), ids_max: 60 };
    voice.says.try_send(Say { clause, stop: Stop::default(), out }).unwrap();
    drop(voice);
    assert!(wait(async { thread.join_by(Instant::now() + HANG).await }));
    assert_eq!(*told.lock().unwrap(), [(true, false), (false, false)]);
}

#[test]
fn the_quiet_around_a_clause_is_cut_and_a_quiet_run_is_not_sent() {
    let more = Arc::new(Mutex::new(Vec::new()));
    let told = Arc::clone(&more);
    let synth = Does(move |stop: &Stop, sink: &mut dyn FnMut(Vec<i16>, bool) -> bool| {
        let mut told = told.lock().unwrap();
        told.push(sink(vec![0; 2_400], false));
        told.push(sink([vec![0; 1_200], vec![1_000; 4_800]].concat(), false));
        stop.stop();
        told.push(sink(vec![0; 14_400], false));
        told.push(sink(vec![0; 2_400], true));
    });
    let (voice, _thread) = Voice::start(synth, Arc::new(ManualClock::new(WallTime(0)))).unwrap();
    let pieces = all(ask(&voice, "Yes.", &Stop::default()));
    let lengths: Vec<_> = pieces
        .iter()
        .map(|piece| match piece {
            Piece::Sound { samples, last } => Some((samples.len(), *last)),
            Piece::End(_) => None,
        })
        .collect();
    // 30 ms before the sound, and with the next clause's 30 ms the 0.3 s of a full stop after it.
    assert_eq!(lengths, [Some((720 + 4_800, false)), Some((6_480, true)), None]);
    assert_eq!(*more.lock().unwrap(), [true, true, false, false], "a quiet run hears of a stop");
}

#[test]
fn a_clause_stopped_before_its_turn_never_reaches_the_engine() {
    let synth = Scripted::new(Fault::None);
    let said = Arc::clone(&synth.said);
    let (voice, _thread) = start(synth);
    let stop = Stop::default();
    stop.stop();
    assert_eq!(all(ask(&voice, "Yes.", &stop)), [Piece::End(Ok(()))]);
    assert_eq!(said.load(Ordering::Relaxed), 0);
}

#[test]
fn a_clause_is_stopped_in_the_middle_of_a_run_and_the_next_is_spoken() {
    let (began, has_begun) = oneshot::channel();
    let synth = Scripted { began: Some(began), ..Scripted::new(Fault::RunsUntilStopped(0)) };
    let (voice, _thread) = start(synth);
    let stop = Stop::default();
    let pieces = ask(&voice, "Yes.", &stop);
    has_begun.blocking_recv().unwrap();
    stop.stop();
    assert_eq!(all(pieces), [Piece::End(Ok(()))], "it is not waited for to its end");
}

#[test]
fn a_failure_is_the_clause_s_and_not_the_thread_s() {
    let (voice, _thread) = start(Scripted::new(Fault::FailsIn(1)));
    let failed = Piece::End(Err(SynthError::Failed("no memory".to_owned())));
    for _ in 0..2 {
        let pieces = ask(&voice, &"a".repeat(130), &Stop::default());
        assert_eq!(all(pieces), [piece(0, 60, false), failed.clone()]);
    }
}

/// Notes that it was dropped.
struct Dropped(Arc<AtomicBool>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[test]
fn the_engine_is_gone_once_the_thread_is_joined() {
    let gone = Arc::new(AtomicBool::new(false));
    let session = Dropped(Arc::clone(&gone));
    let synth = Does(move |_: &Stop, _: &mut dyn FnMut(Vec<i16>, bool) -> bool| {
        assert!(!session.0.load(Ordering::SeqCst), "it is still there");
    });
    let (voice, thread) = Voice::start(synth, Arc::new(ManualClock::new(WallTime(0)))).unwrap();
    assert_eq!(voice.cost, Some(Duration::from_millis(500)), "what a run may take comes of it");
    assert_eq!(all(ask(&voice, "Yes.", &Stop::default())), [Piece::End(Ok(()))]);
    drop(voice);
    assert!(wait(async { thread.join_by(Instant::now() + HANG).await }));
    assert!(gone.load(Ordering::SeqCst), "its session ended with it");
}

#[tokio::test(start_paused = true)]
async fn a_thread_that_stays_in_its_model_is_left_at_the_time_given() {
    let ((began, has_begun), (let_go, gate)) = (oneshot::channel(), oneshot::channel());
    let fault = Fault::RunsUntilLetGo;
    let synth = Scripted { began: Some(began), gate: Some(gate), ..Scripted::new(fault) };
    let (voice, thread) = start(synth);
    let _pieces = ask(&voice, "Yes.", &Stop::default());
    has_begun.await.unwrap();
    drop(voice);
    let asked = Instant::now();
    let within = Duration::from_millis(1_500);
    assert!(!thread.join_by(asked + within).await);
    assert_eq!(asked.elapsed(), within);
    let_go.send(()).unwrap();
}
