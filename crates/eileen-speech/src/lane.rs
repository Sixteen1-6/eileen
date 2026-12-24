//! What an engine's own thread and the connection's task share. That task runs the heartbeat,
//! reads the core's audio and decides when Eileen is talked over, so it never waits for a model.
//! A slow engine works on a thread of its own, rings a [`Bell`] when it has something, and marks
//! each call into its model with a [`Beat`]. The task takes what is there
//! ([`Stages::pump`](crate::pipe::Stages::pump)) and asks, each second and after each audio frame
//! and each pump, whether the engines still work ([`Stages::fit`](crate::pipe::Stages::fit)); the
//! answer that they do not is [`Unfit`].
//!
//! `Beat` follows Chromium's `HangWatcher`: the watched thread only notes a time, and another one
//! compares. Chromium has to guess whether a PC that slept in between is to blame; here nothing
//! that `Beat` says is final, so a call that comes back is forgiven (docs/wp/WP4-voice.md).

use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::thread::JoinHandle;
use std::time::Duration;

use eileen_stdx::clock::Clock;
use eileen_stdx::thread::spawn_named;
use tokio::sync::{Notify, oneshot};
use tokio::time::{Instant, timeout_at};

/// What an engine's thread rings when it has something for the connection's task. A ring nobody
/// waits for is kept, and any number of them count as one, so whoever answers takes all there is.
#[derive(Debug, Clone, Default)]
pub(crate) struct Bell(Arc<Notify>);

impl Bell {
    /// Never waits.
    pub(crate) fn ring(&self) {
        self.0.notify_one();
    }

    /// Waits for a ring, or takes the one that was kept. Cancel safe: a wait that is dropped
    /// leaves its ring for the next. One task at a time waits, since a ring wakes one.
    pub(crate) async fn rung(&self) {
        self.0.notified().await;
    }
}

/// No call is running.
const IDLE: u64 = u64::MAX;

/// When the call into a model that runs now began. Only the call counts, never the time its work
/// spent in a queue: a long queue is an engine that is behind, not one that hangs.
#[derive(Clone)]
pub(crate) struct Beat {
    clock: Arc<dyn Clock>,
    /// The clock's nanoseconds, or [`IDLE`].
    began: Arc<AtomicU64>,
}

impl Beat {
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock, began: Arc::new(AtomicU64::new(IDLE)) }
    }

    /// Makes one call into the model, on the engine's thread. A call that panics is over too.
    pub(crate) fn call<T>(&self, call: impl FnOnce() -> T) -> T {
        self.began.store(self.clock.mono().0, Ordering::Relaxed);
        let _over = Over(&self.began);
        call()
    }

    /// How long the call that runs now has taken, asked from any thread.
    pub(crate) fn running(&self) -> Option<Duration> {
        let began = self.began.load(Ordering::Relaxed);
        let taken = self.clock.mono().0.saturating_sub(began);
        (began != IDLE).then(|| Duration::from_nanos(taken))
    }
}

impl fmt::Debug for Beat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Beat").field(&self.running()).finish()
    }
}

/// Marks the call over when it is dropped.
struct Over<'a>(&'a AtomicU64);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(IDLE, Ordering::Relaxed);
    }
}

/// Why the engines cannot go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unfit {
    /// The engine answers, but only with failures. The process ends, and the core starts it again.
    ///
    /// Whatever was said and has not left yet goes with the connection, a turn that ended in the
    /// same step included: the next process hears its sound again, which is right for a recognizer
    /// that failed on it. An engine that heard nothing wrong, such as a voice, may give this only
    /// once no turn was open and nothing was said for longer than
    /// [`WRITE_WITHIN`](crate::pipe::WRITE_WITHIN), or it swallows what the user just said.
    Failing {
        /// The engine, as the log names it.
        engine: &'static str,
        /// What went wrong, for the log.
        why: String,
    },
    /// A call into the engine has run past its limit. No thread can be made to give a call up, so
    /// the `Pong`s stop until it comes back; the core ends the process when that takes too long.
    Stuck {
        /// The engine, as the log names it.
        engine: &'static str,
    },
}

/// The word an engine's thread sends once its model is loaded and warmed up there, or why not.
/// It says it once, so its queue of one is never full.
pub(crate) struct Loaded<T>(SyncSender<Result<T, String>>);

impl<T> Loaded<T> {
    pub(crate) fn say(self, loaded: Result<T, String>) {
        // Nobody listens once the load was given up.
        drop(self.0.try_send(loaded));
    }
}

/// The other end: whoever waits for the load.
pub(crate) struct Loading<T>(Receiver<Result<T, String>>);

/// Why a load gave nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum LoadFailed {
    #[error("{0}")]
    Failed(String),
    #[error("it was not loaded in time")]
    Late,
    #[error("its thread ended before it was loaded")]
    Gone,
}

pub(crate) fn loading<T>() -> (Loaded<T>, Loading<T>) {
    let (said, heard) = sync_channel(1);
    (Loaded(said), Loading(heard))
}

impl<T> Loading<T> {
    /// Waits for the word, for at most `within`. A thread that panicked or returned without a
    /// word is [`LoadFailed::Gone`].
    pub(crate) fn wait(self, within: Duration) -> Result<T, LoadFailed> {
        match self.0.recv_timeout(within) {
            Ok(loaded) => loaded.map_err(LoadFailed::Failed),
            Err(RecvTimeoutError::Timeout) => Err(LoadFailed::Late),
            Err(RecvTimeoutError::Disconnected) => Err(LoadFailed::Gone),
        }
    }
}

/// A thread that holds an engine's model, for whoever ends the process: each is waited for, so
/// that its session is gone before `main` returns (ruling 2 of the engines design). One that is
/// dropped without that wait is logged, since the process may then leave while it is in its model.
pub(crate) struct EngineThread {
    /// The engine, as the log names it.
    engine: &'static str,
    /// `None` once [`EngineThread::join_by`] has taken it.
    running: Option<Running>,
}

/// The thread, and a channel that closes as it ends.
struct Running {
    is_over: oneshot::Receiver<()>,
    thread: JoinHandle<()>,
}

impl EngineThread {
    /// Starts `run` on a thread called `name`, which holds `engine`.
    pub(crate) fn spawn(
        name: &str,
        engine: &'static str,
        run: impl FnOnce() + Send + 'static,
    ) -> io::Result<Self> {
        let (over, is_over) = oneshot::channel();
        let thread = spawn_named(name, move || {
            // Dropped after `run` and all it held, also when the engine panics.
            let _over: oneshot::Sender<()> = over;
            run();
        })?;
        Ok(Self { engine, running: Some(Running { is_over, thread }) })
    }

    /// Waits for the thread to end, until `by` at most; whatever feeds it has to be dropped first.
    /// All engines' threads are stopped before the first is waited for, and share one `by`, so
    /// together they take no longer than one. False, and logged, when the thread is still in its
    /// model: the process then leaves without it, and its exit handlers run while that session is
    /// still in use.
    pub(crate) async fn join_by(mut self, by: Instant) -> bool {
        let engine = self.engine;
        let Some(Running { is_over, thread }) = self.running.take() else { return true };
        // Nothing is ever sent, so it closes or the time is up.
        if timeout_at(by, is_over).await.is_err() {
            tracing::warn!(
                engine,
                "an engine's thread does not come out of its model; leaving without it"
            );
            return false;
        }
        if thread.join().is_err() {
            tracing::error!(engine, "an engine's thread panicked");
        }
        true
    }
}

impl Drop for EngineThread {
    /// A thread nobody waits for: said, so that a way out that forgets one is seen in the log.
    fn drop(&mut self) {
        let Some(Running { is_over, .. }) = self.running.as_mut() else { return };
        // Closed when the thread has already ended: nothing was left behind.
        if matches!(is_over.try_recv(), Err(oneshot::error::TryRecvError::Empty)) {
            tracing::warn!(
                engine = self.engine,
                "an engine's thread was let go without waiting for it; it may outlive the process's end"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::pin::pin;
    use std::sync::Arc;
    use std::task::{Context, Poll, Waker};
    use std::time::Duration;

    use eileen_contracts::ids::WallTime;
    use eileen_stdx::clock::ManualClock;

    use super::{Beat, Bell};

    /// Asks once whether the bell has rung.
    fn has_rung(bell: &Bell) -> bool {
        pin!(bell.rung()).poll(&mut Context::from_waker(Waker::noop())).is_ready()
    }

    #[test]
    fn a_ring_waits_for_whoever_comes_next_and_many_count_as_one() {
        let bell = Bell::default();
        assert!(!has_rung(&bell), "before any ring");
        let engine = bell.clone();
        engine.ring();
        engine.ring();
        assert!(has_rung(&bell), "it rang while nobody waited");
        assert!(!has_rung(&bell), "the second ring was the same news");
    }

    #[test]
    fn a_wait_given_up_as_the_bell_rings_leaves_the_ring_for_the_next() {
        let bell = Bell::default();
        let mut wait = Box::pin(bell.rung());
        let first = wait.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        assert_eq!(first, Poll::Pending);
        bell.ring();
        drop(wait);
        assert!(has_rung(&bell));
    }

    #[test]
    fn a_beat_counts_a_call_and_nothing_around_it() {
        let clock = Arc::new(ManualClock::new(WallTime(0)));
        let beat = Beat::new(Arc::<ManualClock>::clone(&clock));
        let watcher = beat.clone();
        clock.advance(Duration::from_secs(60));
        assert_eq!(watcher.running(), None, "work that waits in a queue is no call");
        let answer = beat.call(|| {
            assert_eq!(watcher.running(), Some(Duration::ZERO));
            clock.advance(Duration::from_secs(31));
            assert_eq!(watcher.running(), Some(Duration::from_secs(31)));
            7
        });
        assert_eq!((answer, watcher.running()), (7, None));
        beat.call(|| assert_eq!(watcher.running(), Some(Duration::ZERO), "each call from its own"));
    }

    #[test]
    fn a_call_that_panics_is_over() {
        let beat = Beat::new(Arc::new(ManualClock::new(WallTime(0))));
        let panicked = catch_unwind(AssertUnwindSafe(|| beat.call(|| panic!("a bug"))));
        assert!(panicked.is_err());
        assert_eq!(beat.running(), None);
    }
}
