//! The voice's thread, `eileen-voice`, which runs one [`Synth`] on one clause at a time.
//!
//! It takes a [`Say`], has it spoken into the clause's own channel, and rings the [`Bell`] after
//! each thing it puts there. That channel has a place for all a clause may bring, so the thread
//! never waits for room, and it knows nothing of replies, numbers or playback: those are
//! [`Speaking`](crate::speaking::Speaking)'s, on the connection's task. The engine marks each call
//! into its model with the [`Beat`], not this thread, which cannot tell a long clause from a call
//! that hangs.
//!
//! **How it ends.** Dropping `Speaking` stops the clause that is being spoken and closes the
//! queue, so the thread has nothing left to do; [`VoiceThread::join_by`] then waits for it. The
//! engine is dropped on its thread before that is over, so no model session outlives `main`.

#![cfg_attr(not(test), expect(dead_code, reason = "the run starts it once an engine is there"))]

use std::io;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_rt::channel::{Receiver, Sender, bounded};
use eileen_stdx::clock::Clock;
use eileen_stdx::thread::spawn_named;
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout_at};

use crate::lane::{Beat, Bell};
use crate::synth::{Say, Synth};

/// The connection's task's end of the voice's thread.
pub(crate) struct Voice {
    /// The thread's queue, of one: the next clause goes once the one before has ended.
    pub(crate) says: Sender<Say>,
    /// Rung after each piece of a clause, and once its channel has closed.
    pub(crate) bell: Bell,
    pub(crate) beat: Beat,
    /// What [`Synth::measured_cost`] said.
    pub(crate) cost: Option<Duration>,
}

impl Voice {
    /// Starts the thread on `synth`, which is loaded and warmed up. `clock` times its runs.
    pub(crate) fn start(
        synth: impl Synth,
        clock: Arc<dyn Clock>,
    ) -> io::Result<(Self, VoiceThread)> {
        let (says, asked) = bounded("speech.voice", NonZeroUsize::MIN);
        let (bell, beat) = (Bell::default(), Beat::new(clock));
        let voice =
            Self { says, bell: bell.clone(), beat: beat.clone(), cost: synth.measured_cost() };
        let (over, is_over) = oneshot::channel();
        let thread = spawn_named("eileen-voice", move || {
            // Dropped last, also when the engine panics.
            let _over: oneshot::Sender<()> = over;
            serve(synth, asked, &beat, &bell);
        })?;
        Ok((voice, VoiceThread { is_over, thread }))
    }
}

/// Speaks clauses until [`Voice`] is gone.
fn serve(mut synth: impl Synth, mut asked: Receiver<Say>, beat: &Beat, bell: &Bell) {
    while let Some(Say { clause, stop, out }) = asked.blocking_recv() {
        // Dropped after `out`, so that a clause whose engine panicked is heard of too.
        let _rings = Rings(bell);
        let mut out = out;
        let how = if stop.stopped() {
            Ok(())
        } else {
            synth.say(&clause, beat, &stop, &mut |samples, last| {
                let more = out.sound(samples, last);
                bell.ring();
                more && !stop.stopped()
            })
        };
        out.end(how);
    }
}

/// Rings the bell when it is dropped.
struct Rings<'a>(&'a Bell);

impl Drop for Rings<'_> {
    fn drop(&mut self) {
        self.0.ring();
    }
}

/// The thread itself, for whoever ends the process.
pub(crate) struct VoiceThread {
    /// Closes as the thread ends.
    is_over: oneshot::Receiver<()>,
    thread: JoinHandle<()>,
}

impl VoiceThread {
    /// Waits for the thread to end, until `by` at most; `Speaking` has to be dropped first. All
    /// engines' threads are stopped before the first is waited for, and share one `by`, so
    /// together they take no longer than one. False, and logged, when the thread is still in its
    /// model: then the process has to leave without running exit handlers, which would take the
    /// session from under it.
    pub(crate) async fn join_by(self, by: Instant) -> bool {
        // Nothing is ever sent, so it closes or the time is up.
        if timeout_at(by, self.is_over).await.is_err() {
            tracing::warn!("the voice's thread does not come out of its model; leaving without it");
            return false;
        }
        if self.thread.join().is_err() {
            tracing::error!("the voice's thread panicked");
        }
        true
    }
}

#[cfg(test)]
pub(crate) mod conformance;
#[cfg(test)]
pub(crate) mod scripted;
#[cfg(test)]
mod tests;
