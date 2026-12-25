//! [`AudioThreads`]: a higher priority for the threads that run the audio callbacks, asked for
//! while they run, by their ids. It is what a host of streams takes, so that it knows of no bus.
//!
//! [`AudioThreads::raise`] never waits. A registration makes a few calls on the system bus, and one
//! that starts `rtkit-daemon`, or asks a policy agent that is slow, can take its whole deadline of
//! seconds ([`LinuxAudioEndpoints::register_thread`]). The audio thread has a period to keep, and
//! the device thread that opened its stream has a mute to serve and a lost device to open again. So
//! each registration has a thread of its own, `eileen-rt-ask`, which keeps the ticket (it is not
//! `Send`) until the [`Raised`] that `raise` gave is dropped, and then drops it, which reverts the
//! thread. Nothing is shared with the audio thread: no lock, no flag, no queue. There is one such
//! thread for each open stream, idle but for those calls.
//!
//! Only the ids given to `raise` are ever registered, and a host gives those its streams tell it.
//! An id is asked for only while a thread of this process has it, and not once its `Raised` has
//! dropped. So a host drops the `Raised` first and the stream after it: the kernel may give an ended
//! thread's id to another, and a registration that has not begun once the stream closes never does.
//!
//! Without a priority sound goes on: a refusal, no system bus, no `rtkit-daemon` or a deadline that
//! passed leaves the thread as it was, and the first is logged, for all the threads of the run. A
//! stream opened later asks again. A thread that ended meanwhile is no failure.

use std::convert::Infallible;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};

use eileen_dbus_linux::Bridge;
use eileen_platform::{PlatformError, ThreadTicket};
use eileen_stdx::thread::spawn_named;

use crate::{LinuxAudioEndpoints, LinuxAudioSettings, ThreadId};

/// The name of the thread that asks for an audio thread's priority and keeps its ticket.
const THREAD: &str = "eileen-rt-ask";

/// Registers the thread of this process that a kernel id names.
type Register = Box<dyn Fn(u64) -> Result<ThreadTicket, PlatformError> + Send + Sync>;

/// Raises audio threads, for the hosts of the streams they run (the module's doc). Its clones are
/// one: they tell one failure between them.
#[derive(Clone)]
pub struct AudioThreads(Arc<Asks>);

struct Asks {
    register: Register,
    /// A thread left at normal priority has been told of.
    told: AtomicBool,
}

impl fmt::Debug for AudioThreads {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioThreads").finish_non_exhaustive()
    }
}

impl AudioThreads {
    /// Threads raised through `RealtimeKit` on `bridge`, a clone of the process's one bridge
    /// ([`LinuxAudioEndpoints::register_thread`]).
    #[must_use]
    pub fn on(bridge: Bridge) -> Self {
        let endpoints = LinuxAudioEndpoints::new(bridge, LinuxAudioSettings::default());
        Self::raised_by(move |id| endpoints.register_thread(ThreadId::of_this_process(id)?))
    }

    /// Threads raised by `register`, which takes a thread's kernel id and may block: each call is
    /// on a thread of its own.
    #[must_use]
    pub fn raised_by(
        register: impl Fn(u64) -> Result<ThreadTicket, PlatformError> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Asks { register: Box::new(register), told: AtomicBool::new(false) }))
    }

    /// Asks for a higher priority for the thread whose kernel id is `thread`, until the [`Raised`]
    /// returned drops. It returns at once, with no word of the answer.
    #[must_use = "dropping it lets the priority go"]
    pub fn raise(&self, thread: u64) -> Raised {
        let (kept, let_go) = sync_channel(0);
        let asks = Arc::clone(&self.0);
        if let Err(error) = spawn_named(THREAD, move || asks.hold(thread, &let_go)) {
            self.0.tell(&PlatformError::io(THREAD, &error));
        }
        Raised { _kept: kept }
    }
}

/// What keeps an audio thread's priority. Dropping it lets the priority go and waits for nothing.
/// Drop it before the stream, whose end frees the thread's id (the module's doc).
#[derive(Debug)]
pub struct Raised {
    _kept: SyncSender<Infallible>,
}

impl Asks {
    /// Registers `thread` and keeps its ticket until `let_go`'s other end drops.
    fn hold(&self, thread: u64, let_go: &Receiver<Infallible>) {
        let over = || let_go.try_recv() == Err(TryRecvError::Disconnected);
        if over() {
            return;
        }
        match (self.register)(thread) {
            Ok(ticket) => {
                tracing::info!(thread, priority = ticket.task(), "an audio thread was registered");
                // Nothing is sent: it ends when the other end drops.
                let _dropped = let_go.recv();
                drop(ticket);
            }
            Err(_) if over() || ThreadId::of_this_process(thread).is_err() => {}
            Err(error) => self.tell(&error),
        }
    }

    /// Says once that an audio thread stays at normal priority, and why.
    fn tell(&self, error: &PlatformError) {
        if !self.told.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                %error,
                "audio threads run at normal priority: sound may crackle while this computer is busy"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicU32;
    use std::time::Duration;

    use eileen_trace::test_support::capture;
    use tokio::time::Instant;

    use super::*;

    const REFUSED: PlatformError = PlatformError::Refused { what: "rtkit", reason: "refused" };

    /// The calling thread's id, which stands for an audio thread's.
    fn this_thread() -> u64 {
        ThreadId::current().get()
    }

    /// The id of a thread that has ended. `join` returns a little before the kernel takes the
    /// thread out of `/proc/self/task`, so this waits until its id names no thread, for 5 s at most.
    fn ended_thread() -> u64 {
        let id = spawn_named("ended", this_thread).unwrap().join().unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while ThreadId::of_this_process(id).is_ok() {
            assert!(Instant::now() < until, "thread {id} is still listed 5 s after its join");
            std::thread::yield_now();
        }
        id
    }

    #[test]
    fn threads_left_at_normal_priority_are_told_of_once_and_not_for_one_that_ended() {
        let threads = AudioThreads::raised_by(|_| Err(REFUSED));
        let (kept, let_go) = sync_channel(0);
        let ((), log) = capture(|| threads.0.hold(ended_thread(), &let_go));
        assert_eq!(log.events, [], "its stream has ended: nothing to tell");
        let again = threads.clone();
        let ((), log) = capture(|| {
            for asks in [&threads.0, &again.0, &threads.0] {
                asks.hold(this_thread(), &let_go);
            }
        });
        assert_eq!(log.events.len(), 1, "one line for them all: {:?}", log.events);
        assert_eq!(log.events[0].level, "WARN");
        assert_eq!(log.events[0].fields["error"].as_str(), Some(&*REFUSED.to_string()));
        drop(kept);
    }

    #[test]
    fn a_stream_closed_while_its_thread_is_registered_has_its_ticket_dropped_and_no_failure_told() {
        for refused in [false, true] {
            let (kept, let_go) = sync_channel(0);
            let (kept, reverted) = (Mutex::new(Some(kept)), Arc::new(AtomicU32::new(0)));
            let reverts = Arc::clone(&reverted);
            let threads = AudioThreads::raised_by(move |_| {
                drop(kept.lock().unwrap().take());
                let reverts = Arc::clone(&reverts);
                let ticket = ThreadTicket::new("a test's", move || {
                    reverts.fetch_add(1, Ordering::Relaxed);
                });
                if refused { Err(REFUSED) } else { Ok(ticket) }
            });
            let ((), log) = capture(|| threads.0.hold(this_thread(), &let_go));
            let warned = log.events.iter().any(|event| event.level == "WARN");
            assert!(!warned, "closed: nothing to tell ({refused}): {:?}", log.events);
            assert_eq!(reverted.load(Ordering::Relaxed), 1, "its ticket is dropped ({refused})");
        }
    }

    #[test]
    fn a_stream_closed_before_its_threads_turn_is_not_asked_for() {
        let asked = Arc::new(AtomicU32::new(0));
        let asks = Arc::clone(&asked);
        let threads = AudioThreads::raised_by(move |_| {
            asks.fetch_add(1, Ordering::Relaxed);
            Err(REFUSED)
        });
        let (kept, let_go) = sync_channel(0);
        drop(kept);
        threads.0.hold(this_thread(), &let_go);
        assert_eq!(asked.load(Ordering::Relaxed), 0);
    }
}
