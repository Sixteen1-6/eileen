//! A voice without a model, for the tests: what it says can be told apart, and it can be made to
//! break each rule a voice has to keep.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use eileen_contracts::speech::LanguageSupport;
use tokio::sync::oneshot;

use crate::lane::Beat;
use crate::synth::{Clause, Stop, Synth, SynthError};

/// The voice it has.
pub(crate) const NAME: &str = "test_voice";

/// The samples of one phoneme id, which is a character here: 15 a second.
pub(crate) const PER_ID: usize = 1_600;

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
    SaysNothingAloud,
    IgnoresTheLimit,
    AlwaysInShortRuns,
    NeverLast,
    LastTwice,
    OneBeatForAll,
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
}

impl Scripted {
    pub(crate) fn new(fault: Fault) -> Self {
        let said = Arc::new(AtomicUsize::new(0));
        Self { fault, gate: None, began: None, said, stopped: false }
    }

    /// One run of the model: `ids` of sound, or `None` when it was stopped.
    fn run(&mut self, run: usize, ids: usize, stop: &Stop) -> Option<Vec<i16>> {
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
        if stop.stopped() && self.fault != Fault::GoesOnAfterAStop {
            return None;
        }
        let ids = if self.fault == Fault::HalfTheRate { 2 * ids } else { ids };
        let silent = self.fault == Fault::SaysNothingAloud;
        Some(if silent { vec![0; ids * PER_ID] } else { sound(run, ids) })
    }

    /// Speaks runs of the given lengths.
    fn runs(
        &mut self,
        lengths: &[usize],
        beat: &Beat,
        stop: &Stop,
        sink: &mut dyn FnMut(Vec<i16>, bool) -> bool,
    ) -> Result<(), SynthError> {
        for (run, &ids) in lengths.iter().enumerate() {
            if self.fault == Fault::FailsIn(run) {
                return Err(SynthError::Failed("no memory".to_owned()));
            }
            let unbeaten = matches!(self.fault, Fault::NoBeat | Fault::OneBeatForAll);
            let samples = if unbeaten {
                self.run(run, ids, stop)
            } else {
                beat.call(|| self.run(run, ids, stop))
            };
            let marked = if self.fault == Fault::LastTwice { 2 } else { 1 };
            let last = self.fault != Fault::NeverLast && run + marked >= lengths.len();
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

/// The sound of one run: `run + 1` hundreds high.
pub(crate) fn sound(run: usize, ids: usize) -> Vec<i16> {
    let height = i16::try_from((run + 1) * 100).unwrap() + 3_000;
    (0..ids * PER_ID).map(|at| if at / 50 % 2 == 0 { height } else { -height }).collect()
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
        let ids = clause.text.chars().count();
        let limit = if self.fault == Fault::IgnoresTheLimit { ids } else { clause.ids_max };
        let ids_max = if self.fault == Fault::AlwaysInShortRuns { 60 } else { limit };
        let mut lengths = vec![ids_max; ids / ids_max];
        lengths.extend((!ids.is_multiple_of(ids_max)).then_some(ids % ids_max));
        if self.fault == Fault::CutsWhatFollowsAStop && self.stopped {
            lengths.truncate(1);
        }
        if self.fault == Fault::BackToFront {
            lengths.reverse();
        }
        if self.fault == Fault::OneBeatForAll {
            return beat.call(|| self.runs(&lengths, beat, stop, sink));
        }
        self.runs(&lengths, beat, stop, sink)
    }

    fn languages(&self) -> LanguageSupport {
        let speaks = (self.fault != Fault::SpeaksNoLanguage).then(|| "en".to_owned());
        LanguageSupport::Listed(speaks.into_iter().collect())
    }

    fn measured_cost(&self) -> Option<Duration> {
        None
    }
}
