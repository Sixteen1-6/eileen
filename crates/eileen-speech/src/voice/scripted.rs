//! A voice without a model, for the tests: what it says can be told apart, and it can be made to
//! break each rule a voice has to keep.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use eileen_contracts::speech::LanguageSupport;
use eileen_stdx::clock::ManualClock;
use tokio::sync::oneshot;

use crate::lane::Beat;
use crate::synth::{Clause, Stop, Synth, SynthError};

/// The voice it has.
pub(crate) const NAME: &str = "test_voice";

/// The samples of one phoneme id, which is a character here: 15 a second.
pub(crate) const PER_ID: usize = 1_600;

/// What the model takes for one id, on [`Scripted::model`]: a run of 60 ids takes 1.2 s, longer
/// than a stop may wait, so a voice with no hook on the stop is seen.
const MODEL_PER_ID: Duration = Duration::from_millis(20);

/// What the voice does wrong, or what happens to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// Nothing.
    None,
    /// The model fails in this run of each clause, counted from 0.
    FailsIn(usize),
    /// The model panics.
    Panics,
    /// This run of each clause goes on until the clause is stopped.
    RunsUntilStopped(usize),
    /// The first run goes on whatever happens, until the gate opens.
    RunsUntilLetGo,
    // From here on, the rules of `Synth` it breaks.
    SpeaksNoLanguage,
    HalfTheRate,
    BackToFront,
    SwapsTheFirstTwo,
    SaysNothingAloud,
    IgnoresTheLimit,
    AlwaysInShortRuns,
    NeverLast,
    LastTwice,
    OneBeatForAll,
    BeatsOnlyTheFirstRun,
    NoBeat,
    NeverHooks,
    GoesOnAfterAStop,
    GoesOnUnwanted,
    CallsAStopAFailure,
    MarksTheLastOfAStoppedClause,
    AnyVoiceWillDo,
    SoundForNothing,
    FailsOnNothing,
    CutsWhatFollowsAStop,
}

/// The voice. Each run is a square wave whose height tells which run it is.
pub(crate) struct Scripted {
    pub(crate) fault: Fault,
    /// Holds the runs of [`Fault::RunsUntilLetGo`].
    pub(crate) gate: Option<oneshot::Receiver<()>>,
    /// Told when the first run has begun.
    pub(crate) began: Option<oneshot::Sender<()>>,
    /// How often [`Synth::say`] was called.
    pub(crate) said: Arc<AtomicUsize>,
    /// A clause was stopped, which matters to [`Fault::CutsWhatFollowsAStop`] alone.
    pub(crate) stopped: bool,
    /// Moved on by the model's time in each run that is not cut short by its hook.
    pub(crate) model: Option<Arc<ManualClock>>,
}

impl Scripted {
    pub(crate) fn new(fault: Fault) -> Self {
        let said = Arc::new(AtomicUsize::new(0));
        Self { fault, gate: None, began: None, said, stopped: false, model: None }
    }

    /// One run of the model: the sound of `span` of `text`, or `None` when it was stopped.
    fn run(
        &mut self,
        run: usize,
        text: &[char],
        span: Range<usize>,
        stop: &Stop,
    ) -> Option<Vec<i16>> {
        let (stopping, is_stopped) = oneshot::channel::<()>();
        if self.fault != Fault::NeverHooks {
            stop.hook(move || {
                let _nobody_waits_in_most_runs = stopping.send(());
            });
        }
        if let Some(began) = self.began.take() {
            began.send(()).unwrap();
        }
        assert!(self.fault != Fault::Panics, "a bug in the engine");
        if self.fault == Fault::RunsUntilStopped(run) {
            is_stopped.blocking_recv().unwrap();
        } else if self.fault == Fault::RunsUntilLetGo
            && let Some(gate) = self.gate.take()
        {
            gate.blocking_recv().unwrap();
        }
        let hooked = stop.stopped() && self.fault != Fault::NeverHooks;
        if let Some(model) = self.model.as_ref().filter(|_| !hooked) {
            model.advance(MODEL_PER_ID * u32::try_from(span.len()).unwrap());
        }
        if stop.stopped() && self.fault != Fault::GoesOnAfterAStop {
            return None;
        }
        let rate = if self.fault == Fault::HalfTheRate { 2 } else { 1 };
        let mut samples = speech(text, span, run, rate);
        if self.fault == Fault::SaysNothingAloud {
            samples.fill(0);
        }
        Some(samples)
    }

    /// Speaks `text` in runs of the given spans.
    fn runs(
        &mut self,
        text: &[char],
        spans: &[Range<usize>],
        beat: &Beat,
        stop: &Stop,
        sink: &mut dyn FnMut(Vec<i16>, bool) -> bool,
    ) -> Result<(), SynthError> {
        for (run, span) in spans.iter().enumerate() {
            if self.fault == Fault::FailsIn(run) {
                return Err(SynthError::Failed("no memory".to_owned()));
            }
            let unbeaten = matches!(self.fault, Fault::NoBeat | Fault::OneBeatForAll)
                || (self.fault == Fault::BeatsOnlyTheFirstRun && run > 0);
            let samples = if unbeaten {
                self.run(run, text, span.clone(), stop)
            } else {
                beat.call(|| self.run(run, text, span.clone(), stop))
            };
            let marked = if self.fault == Fault::LastTwice { 2 } else { 1 };
            let last = self.fault != Fault::NeverLast && run + marked >= spans.len();
            let Some(samples) = samples else {
                self.stopped = true;
                if self.fault == Fault::MarksTheLastOfAStoppedClause {
                    sink(Vec::new(), true);
                }
                return if self.fault == Fault::CallsAStopAFailure {
                    Err(SynthError::Failed("the run was terminated".to_owned()))
                } else {
                    Ok(())
                };
            };
            if !sink(samples, last) && self.fault != Fault::GoesOnUnwanted {
                return Ok(());
            }
        }
        Ok(())
    }
}

/// The sound of `span` of `text` as run `run`, `rate` times as long as it should be: [`sound`],
/// silent for a character that ends a sentence another follows, as a voice pauses there.
pub(crate) fn speech(text: &[char], span: Range<usize>, run: usize, rate: usize) -> Vec<i16> {
    let per = rate * PER_ID;
    let mut samples = sound(run, rate * span.len());
    for (at, pair) in text.windows(2).enumerate() {
        if span.contains(&at) && pair[0] == '.' && pair[1].is_whitespace() {
            let from = (at - span.start) * per;
            samples[from..from + per].fill(0);
        }
    }
    samples
}

/// The sound of one run: `run + 1` hundreds high.
pub(crate) fn sound(run: usize, ids: usize) -> Vec<i16> {
    let height = i16::try_from((run + 1) * 100).unwrap() + 3_000;
    (0..ids * PER_ID).map(|at| if at / 50 % 2 == 0 { height } else { -height }).collect()
}

/// What the model takes for a frame of [`Streamed`].
const MODEL_PER_FRAME: Duration = Duration::from_millis(5);

/// A voice shaped like one that streams: it calls its model once to start, once a frame of 80 ms
/// and once to let go, sends pieces that grow from a frame to a second with the rest held back for
/// the last, has no runs of ids and sets no hook, since each call is short. It reads the stop
/// after each call, so a stop that lands on the call which ends the stream sends no last piece.
pub(crate) struct Streamed {
    /// Moved on by the model's time in each call.
    pub(crate) model: Arc<ManualClock>,
    /// What letting go of the stream takes, as a stream's workers are joined.
    pub(crate) letting_go: Duration,
    /// Sends the last piece though the stop landed on the call that ended the stream, the one
    /// call a stop can fall on and still be missed.
    pub(crate) ends_after_a_stop: bool,
}

impl Synth for Streamed {
    fn say(
        &mut self,
        clause: &Clause,
        beat: &Beat,
        stop: &Stop,
        sink: &mut dyn FnMut(Vec<i16>, bool) -> bool,
    ) -> Result<(), SynthError> {
        if clause.voice != NAME {
            return Err(SynthError::NoVoice);
        }
        if !clause.text.contains(char::is_alphanumeric) {
            return Ok(());
        }
        let text: Vec<char> = clause.text.chars().collect();
        let sound = speech(&text, 0..text.len(), 0, 1);
        let mut frames = beat.call(|| sound.chunks(1_920).map(<[i16]>::to_vec));
        let (mut held, mut piece) = (Vec::new(), 1_920);
        loop {
            let frame = beat.call(|| {
                self.model.advance(MODEL_PER_FRAME);
                frames.next()
            });
            if stop.stopped() && (frame.is_some() || !self.ends_after_a_stop) {
                break;
            }
            let Some(frame) = frame else {
                sink(held, true);
                break;
            };
            held.extend(frame);
            if held.len() > piece {
                let rest = held.split_off(piece);
                if !sink(std::mem::replace(&mut held, rest), false) {
                    break;
                }
                piece = (2 * piece).min(24_000);
            }
        }
        beat.call(|| {
            self.model.advance(self.letting_go);
            drop(frames);
        });
        Ok(())
    }

    fn languages(&self) -> LanguageSupport {
        LanguageSupport::Listed(vec!["en".to_owned()])
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}

impl Synth for Scripted {
    fn say(
        &mut self,
        clause: &Clause,
        beat: &Beat,
        stop: &Stop,
        sink: &mut dyn FnMut(Vec<i16>, bool) -> bool,
    ) -> Result<(), SynthError> {
        self.said.fetch_add(1, Ordering::Relaxed);
        if clause.voice != NAME && self.fault != Fault::AnyVoiceWillDo {
            return Err(SynthError::NoVoice);
        }
        if !clause.text.contains(char::is_alphanumeric) {
            if self.fault == Fault::SoundForNothing {
                sink(sound(0, 5), true);
            }
            let fails = self.fault == Fault::FailsOnNothing;
            return if fails { Err(SynthError::Failed("no ids".to_owned())) } else { Ok(()) };
        }
        let text: Vec<char> = clause.text.chars().collect();
        let ids = text.len();
        let limit = if self.fault == Fault::IgnoresTheLimit { ids } else { clause.ids_max };
        let ids_max = if self.fault == Fault::AlwaysInShortRuns { 60 } else { limit };
        let mut lengths = vec![ids_max; ids / ids_max];
        lengths.extend((!ids.is_multiple_of(ids_max)).then_some(ids % ids_max));
        let mut spans: Vec<Range<usize>> = lengths
            .iter()
            .scan(0, |start, &length| {
                *start += length;
                Some(*start - length..*start)
            })
            .collect();
        if self.fault == Fault::CutsWhatFollowsAStop && self.stopped {
            spans.truncate(1);
        }
        if self.fault == Fault::BackToFront {
            spans.reverse();
        }
        if self.fault == Fault::SwapsTheFirstTwo && spans.len() > 1 {
            spans.swap(0, 1);
        }
        if self.fault == Fault::OneBeatForAll {
            return beat.call(|| self.runs(&text, &spans, beat, stop, sink));
        }
        self.runs(&text, &spans, beat, stop, sink)
    }

    fn languages(&self) -> LanguageSupport {
        let speaks = (self.fault != Fault::SpeaksNoLanguage).then(|| "en".to_owned());
        LanguageSupport::Listed(speaks.into_iter().collect())
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}
