//! What the voice's thread is given and what it drives: a [`Say`] for each clause, answered in
//! [`Piece`]s, and the [`Synth`] that turns it into sound, which is the real model or a tone.
//!
//! The thread knows nothing of replies, numbers or playback; those are the connection's task's,
//! which hands it one clause at a time. The next `Say` goes only once the [`Piece::End`] of the
//! one before is there, so a queue of one never refuses it.

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::speech::LanguageSupport;
use eileen_rt::channel::{Receiver, Sender, bounded};

use crate::lane::Beat;

/// The runs of sound one clause may have; it is cut off after them.
const RUNS_MAX: usize = 32;

/// Why a clause was not spoken, or not to its end.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SynthError {
    #[error("the voice asked for is not there")]
    NoVoice,
    #[error("the voice model failed: {0}")]
    Failed(String),
}

/// A voice engine. Its calls take as long as the model does, so they run on its thread.
pub(crate) trait Synth: Send + 'static {
    /// Speaks `clause`: 24 kHz mono, in order, in runs. A run is one call of `sink`, which takes
    /// its sound and whether it is the last, and says whether anyone wants more; after a no, or a
    /// stop, no run follows. A clause that `stop` or `sink` cut short is no failure, also when the
    /// model reports the run it had to abandon as one. Each call into the model is one
    /// [`Beat::call`] of `beat`, made here and not around `say`, and `sink` is never called inside
    /// one: only the engine knows where a call ends. A call that a stop finds running ends soon:
    /// one that is short anyway needs nothing more, and one that is long sets a hook on `stop`
    /// that reaches into it. A run may be one model run or a piece of a stream.
    fn say(
        &mut self,
        clause: &Clause,
        beat: &Beat,
        stop: &Stop,
        sink: &mut dyn FnMut(Vec<i16>, bool) -> bool,
    ) -> Result<(), SynthError>;
    /// The languages the engine speaks.
    fn languages(&self) -> LanguageSupport;
    /// The time a short clause takes, once measured.
    fn measured_cost(&self) -> Option<Duration>;
}

/// What to say, and how.
pub(crate) struct Clause {
    pub(crate) text: String,
    pub(crate) voice: String,
    /// The longest run of the model in phoneme ids, from [`run_ids`], for an engine whose model
    /// runs over ids; one that streams frames need not use it.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "since D101 no voice runs over ids; the voice suite still holds one to it"
        )
    )]
    pub(crate) ids_max: usize,
}

/// One clause for the voice's thread.
pub(crate) struct Say {
    pub(crate) clause: Clause,
    pub(crate) stop: Stop,
    /// Where the sound goes.
    pub(crate) out: Pieces,
}

/// The voice's thread's end of one clause's own channel, which has a place for every run of
/// [`RUNS_MAX`] and one for the end: nothing is said after a clause that never ends, so no sound
/// takes that place. Nothing here waits.
///
/// [`Stop::stop`] takes a clause back, not dropping the receiver: the next `Say` has to wait for
/// this one's [`Piece::End`], so whoever takes it back reads on and throws away what comes. A
/// receiver is dropped only when the process ends.
pub(crate) struct Pieces {
    out: Sender<Piece>,
    runs: usize,
}

impl Pieces {
    pub(crate) fn new() -> (Self, Receiver<Piece>) {
        let places = NonZeroUsize::MIN.saturating_add(RUNS_MAX);
        let (out, pieces) = bounded("speech.voice.pieces", places);
        (Self { out, runs: 0 }, pieces)
    }

    /// Sends one run's sound, and says whether anyone wants more, as [`Synth::say`]'s `sink` does.
    /// The last run there is a place for goes out as the clause's last, whatever was to follow.
    pub(crate) fn sound(&mut self, samples: Vec<i16>, last: bool) -> bool {
        if self.runs == RUNS_MAX {
            return false;
        }
        self.runs += 1;
        let cut = self.runs == RUNS_MAX && !last;
        if cut {
            tracing::warn!(runs = RUNS_MAX, "a clause goes on for too long and is cut off");
        }
        self.out.try_send(Piece::Sound { samples, last: last || cut }).is_ok() && !cut
    }

    /// Ends the clause.
    pub(crate) fn end(self, how: Result<(), SynthError>) {
        // There is room for it, so a refusal is a clause that was taken back.
        drop(self.out.try_send(Piece::End(how)));
    }
}

/// What comes back of a [`Say`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Piece {
    /// One run's sound.
    Sound {
        samples: Vec<i16>,
        /// Nothing follows but the end, so whoever sends it on can keep its end back for the
        /// word that the clause is done, and need not keep back that of any run before it.
        last: bool,
    },
    /// The clause is over. A channel that closes without one is a thread that died. A clause that
    /// was stopped, or whose model failed in a later run, ends with no sound marked `last`: all of
    /// it may have played by then, so whoever kept no end back sends a little silence of the clause
    /// before the word that it is done, or the core may never see the reply end.
    End(Result<(), SynthError>),
}

/// The longest run of the model, in phoneme ids, when `ahead` of sound still waits to play. The
/// model gives nothing until a run is done, so with little ahead a short run keeps Eileen from
/// falling silent; with enough, a long one keeps the sentence's melody whole.
pub(crate) const fn run_ids(ahead: Duration) -> usize {
    match ahead.as_millis() {
        0..2_000 => 60,
        2_000..5_000 => 120,
        _ => 200,
    }
}

/// Takes one clause back, from any thread. The flag is read between runs; the hook reaches into
/// the one that is running, as ONNX Runtime's `RunOptions` let another thread do.
#[derive(Clone, Default)]
pub(crate) struct Stop(Arc<Mutex<Stopping>>);

#[derive(Default)]
struct Stopping {
    stopped: bool,
    hook: Option<Box<dyn FnOnce() + Send>>,
}

impl Stop {
    /// Stops the clause for good, and runs the hook. Of several callers the first runs it, and the
    /// others do not wait for it.
    pub(crate) fn stop(&self) {
        let hook = {
            let mut stopping = self.lock();
            stopping.stopped = true;
            stopping.hook.take()
        };
        if let Some(hook) = hook {
            hook();
        }
    }

    pub(crate) fn stopped(&self) -> bool {
        self.lock().stopped
    }

    /// Sets what stops the run about to start, in place of the last run's hook. It runs at once
    /// when the clause is already stopped, as a .NET `CancellationToken`'s does, so a stop that
    /// comes between two runs is never missed. A hook must not hold this `Stop`: the two would
    /// keep each other, and the run's options, for good.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "no engine has a run another thread can stop yet (docs/wp/WP4-voice.md)"
        )
    )]
    pub(crate) fn hook(&self, hook: impl FnOnce() + Send + 'static) {
        let mut stopping = self.lock();
        if stopping.stopped {
            drop(stopping);
            hook();
        } else {
            stopping.hook = Some(Box::new(hook));
        }
    }

    /// No hook runs under the lock, so none holds up whoever else asks.
    fn lock(&self) -> MutexGuard<'_, Stopping> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use eileen_stdx::thread::spawn_named;

    use super::{Piece, Pieces, Stop, run_ids};

    /// A hook that counts its runs, and the count.
    fn counter() -> (impl FnOnce() + Send + 'static, impl Fn() -> usize) {
        let runs = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&runs);
        (
            move || {
                runs.fetch_add(1, Ordering::Relaxed);
            },
            move || count.load(Ordering::Relaxed),
        )
    }

    #[test]
    fn a_stop_from_another_thread_runs_the_hook_once() {
        let stop = Stop::default();
        let (hook, runs) = counter();
        stop.hook(hook);
        assert_eq!((stop.stopped(), runs()), (false, 0));
        let other = stop.clone();
        spawn_named("eileen-test-stop", move || (other.stop(), other.stop()))
            .unwrap()
            .join()
            .unwrap();
        assert_eq!((stop.stopped(), runs()), (true, 1));
    }

    #[test]
    fn a_hook_set_after_the_stop_runs_at_once() {
        let stop = Stop::default();
        stop.stop();
        for _ in 0..2 {
            let (hook, runs) = counter();
            stop.hook(hook);
            assert_eq!(runs(), 1, "the next run would go on otherwise");
        }
    }

    #[test]
    fn only_the_run_that_goes_on_is_reached() {
        let stop = Stop::default();
        let ((first, first_runs), (second, second_runs)) = (counter(), counter());
        stop.hook(first);
        stop.hook(second);
        stop.stop();
        assert_eq!((first_runs(), second_runs()), (0, 1));
    }

    #[test]
    fn a_hook_that_runs_holds_up_nobody() {
        let stop = Stop::default();
        let (others, (hook, runs)) = (Arc::downgrade(&stop.0), counter());
        stop.hook(move || {
            // What another thread does meanwhile.
            let other = Stop(others.upgrade().unwrap());
            other.stop();
            if other.stopped() {
                hook();
            }
        });
        stop.stop();
        assert_eq!(runs(), 1);
    }

    #[test]
    fn a_clause_with_too_much_to_say_is_cut_off_and_still_ends() {
        let (mut out, mut pieces) = Pieces::new();
        let taken = (0..40).map(|run| out.sound(vec![run], false)).filter(|&more| more).count();
        out.end(Ok(()));
        let got: Vec<Piece> = std::iter::from_fn(|| pieces.try_recv().ok()).collect();
        assert_eq!((taken, got.len()), (31, 33), "no run is made only to be thrown away");
        assert_eq!(got[30], Piece::Sound { samples: vec![30], last: false });
        assert_eq!(got[31], Piece::Sound { samples: vec![31], last: true });
        assert_eq!(got[32], Piece::End(Ok(())));
    }

    #[test]
    fn a_clause_that_was_taken_back_wants_no_more() {
        let (mut out, pieces) = Pieces::new();
        assert!(out.sound(vec![1], false));
        drop(pieces);
        assert!(!out.sound(vec![2], true));
        out.end(Ok(()));
    }

    #[test]
    fn a_run_is_shorter_the_less_sound_is_left_to_play() {
        let expected = [(0, 60), (1_999, 60), (2_000, 120), (4_999, 120), (5_000, 200)];
        for (ahead, ids) in expected {
            assert_eq!(run_ids(Duration::from_millis(ahead)), ids, "{ahead} ms ahead");
        }
        assert_eq!(run_ids(Duration::MAX), 200);
    }
}
