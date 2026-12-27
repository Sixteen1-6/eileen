//! The voice's thread, `eileen-voice`, which runs one [`Synth`] on one clause at a time.
//!
//! It takes a [`Say`], has it spoken into the clause's own channel, and rings the [`Bell`] after
//! each thing it puts there. That channel has a place for all a clause may bring, so the thread
//! never waits for room, and it knows nothing of replies, numbers or playback: those are
//! [`Speaking`](crate::speaking::Speaking)'s, on the connection's task. The quiet around the
//! clause is cut to a pause on the way there ([`Edges`]), the same for every engine. The engine marks each call
//! into its model with the [`Beat`], not this thread, which cannot tell a long clause from a call
//! that hangs.
//!
//! **How it ends.** Dropping `Speaking` stops the clause that is being spoken and closes the
//! queue, so the thread has nothing left to do; [`EngineThread::join_by`] then waits for it. The
//! engine is dropped on its thread before that is over, so no model session outlives `main`.

use std::io;
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::time::Duration;

use eileen_rt::channel::{Receiver, Sender, bounded};
use eileen_stdx::clock::Clock;

use crate::edges::Edges;
use crate::lane::{self, Beat, Bell, EngineThread, LoadFailed, Loading};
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
    #[cfg(test)]
    pub(crate) fn start(
        synth: impl Synth,
        clock: Arc<dyn Clock>,
    ) -> io::Result<(Self, EngineThread)> {
        let starting = Self::spawn(move || Ok(synth), clock)?;
        starting.wait(Duration::MAX).map_err(|(why, _)| io::Error::other(why))
    }

    /// Starts the thread, which loads and warms up its engine with `load` there, where it will
    /// run. `clock` times its runs.
    pub(crate) fn spawn<S: Synth>(
        load: impl FnOnce() -> Result<S, String> + Send + 'static,
        clock: Arc<dyn Clock>,
    ) -> io::Result<StartingVoice> {
        let (says, asked) = bounded("speech.voice", NonZeroUsize::MIN);
        let (bell, beat) = (Bell::default(), Beat::new(clock));
        let (loaded, loading) = lane::loading();
        let (rings, beats) = (bell.clone(), beat.clone());
        let thread = EngineThread::spawn("eileen-voice", "the voice", move || match load() {
            Ok(synth) => {
                tracing::info!(languages = ?synth.languages(), "the voice is ready");
                loaded.say(Ok(synth.measured_cost()));
                serve(synth, asked, &beats, &rings);
            }
            Err(why) => loaded.say(Err(why)),
        })?;
        let voice = Self { says, bell, beat, cost: None };
        Ok(StartingVoice { voice, thread, loading })
    }
}

/// The voice's thread while its engine loads.
pub(crate) struct StartingVoice {
    voice: Voice,
    thread: EngineThread,
    loading: Loading<Option<Duration>>,
}

impl StartingVoice {
    /// Waits for the engine, for at most `within`. On a failure the thread is handed back, so that
    /// whoever ends the process can wait for it.
    pub(crate) fn wait(
        self,
        within: Duration,
    ) -> Result<(Voice, EngineThread), (LoadFailed, EngineThread)> {
        let Self { mut voice, thread, loading } = self;
        match loading.wait(within) {
            Ok(cost) => {
                voice.cost = cost;
                Ok((voice, thread))
            }
            // Dropping the queue lets a thread that loaded late end at once.
            Err(why) => Err((why, thread)),
        }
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
            let mut edges = Edges::of(&clause.text);
            synth.say(&clause, beat, &stop, &mut |samples, last| {
                let more = edges.take(&samples, last).is_none_or(|sound| {
                    let more = out.sound(sound, last);
                    bell.ring();
                    more
                });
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

#[cfg(test)]
pub(crate) mod conformance;
#[cfg(test)]
pub(crate) mod scripted;
#[cfg(test)]
mod tests;
