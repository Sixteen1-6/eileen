//! Bounded reads of local files: [`read`] and [`within`] run a read that another process can
//! hold on a thread of their own, and the call waits for its answer at most its deadline, as it
//! would for a D-Bus call. A FUSE daemon or a network file server can hold a read for as long as
//! it likes, and BUILD.md section 2.1 (rule 2) gives every call to another process a deadline.
//! Past it the call answers `DeadlineExceeded` and leaves the read to its thread, which ends when
//! the read does, if ever. No read runs on a runtime's blocking pool, which a hung read would
//! hold for good, unless its caller gives one to cap the threads that hung reads keep (as
//! `eileen-apps-linux`'s `LinuxApps::reading_files_on` does): there a read's wait for a free
//! thread counts against the same deadline. `eileen-apps-linux` reads its files with them, and
//! `eileen-shell-linux` walks paths with them.
//!
//! [`OneRead`] caps those threads with no pool: it runs reads of one kind one at a time, so from
//! the moment a read starts until it ends, any other call of that kind waits for it within its
//! own deadline rather than start another, and a hang keeps one thread however often it is
//! asked, and however the calls overlap. `eileen-shell-linux`'s machine probe reads its facts, its
//! power files and its watches' first display counts with it, and `eileen-apps-linux`'s
//! `LinuxRecent` its list, its watch's start and its thumbnails.
//!
//! # Traps
//!
//! - While a [`OneRead`]'s read is held, every call of its kind answers `DeadlineExceeded` at its
//!   deadline; the read's answer goes only to the call that started it, and the first call after
//!   it ends reads anew.
//! - Calls of one kind wait for each other even when no read hangs: a slow read delays the next
//!   call of its kind, out of that call's deadline.
//! - Every call here blocks its caller's thread until the answer or the deadline, so none is for
//!   a bridge job or other async code: on the bridge's one thread it would stall every call.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_platform::{Deadline, PlatformError};
use eileen_stdx::clock::Clock as _;
use tokio::runtime::Handle;

use crate::DEFAULT_DEADLINE;

/// The name of the threads [`read`] and [`within`] run on.
const THREAD: &str = "eileen-file-rd";
/// What a read that ended without answering says: it panicked, or the pool it was given had
/// shut down and dropped it unrun.
const ENDED: &str = "the read ended without answering";

/// Runs `reading` on a thread of its own, or on `pool`'s blocking pool when one is given, and
/// answers what it answers, waiting at most [`DEFAULT_DEADLINE`]: past it,
/// [`PlatformError::DeadlineExceeded`] naming `call`.
///
/// # Errors
///
/// As [`within`].
pub fn read<T: Send + 'static>(
    call: &'static str,
    pool: Option<&Handle>,
    reading: impl FnOnce() -> T + Send + 'static,
) -> Result<T, PlatformError> {
    within(call, DEFAULT_DEADLINE, pool, reading)
}

/// [`read`] with any deadline: past `deadline`, [`PlatformError::DeadlineExceeded`] naming
/// `call`. The answer comes through a channel of one place, so the thread never waits to send it:
/// tokio's channels give a thread outside a runtime no timed wait.
///
/// # Errors
///
/// [`PlatformError::DeadlineExceeded`] past the deadline; [`PlatformError::Io`] when the thread
/// cannot start, or the read ends without answering (it panicked, or the pool dropped it unrun).
pub fn within<T: Send + 'static>(
    call: &'static str,
    deadline: Deadline,
    pool: Option<&Handle>,
    reading: impl FnOnce() -> T + Send + 'static,
) -> Result<T, PlatformError> {
    let (answer, answered) = mpsc::sync_channel(1);
    let job = move || {
        let _ignored = answer.send(reading());
    };
    // Detached either way: the read answers through `answered`, or no one waits for it.
    match pool {
        Some(pool) => drop(pool.spawn_blocking(job)),
        None => drop(
            eileen_stdx::thread::spawn_named(THREAD, job)
                .map_err(|error| PlatformError::io(call, &error))?,
        ),
    }
    answered.recv_timeout(deadline.budget()).map_err(|error| match error {
        RecvTimeoutError::Timeout => PlatformError::DeadlineExceeded { call },
        RecvTimeoutError::Disconnected => {
            PlatformError::Io { what: call, detail: ENDED.to_owned() }
        }
    })
}

/// Reads of one kind, one at a time, each within its caller's deadline. A clone shares the one
/// read: a call on either waits for the other's.
#[derive(Debug, Clone)]
pub struct OneRead {
    /// The name of the threads the reads run on, within Linux's 15 bytes.
    thread: &'static str,
    /// Whether a read is running, which its thread clears as it ends.
    running: Arc<Running>,
}

/// Whether a read is running, and the signal of its end.
#[derive(Debug, Default)]
struct Running {
    /// True from a read's start to its end, however long its caller waits.
    read: Mutex<bool>,
    /// Signalled as a read ends.
    ended: Condvar,
}

impl Running {
    /// The flag. Nothing panics while holding it, and a bool cannot be left half written.
    fn flag(&self) -> MutexGuard<'_, bool> {
        self.read.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Clears the flag and signals the end when dropped: as a read ends, panics, or never starts
/// because its thread could not.
struct Ends(Arc<Running>);

impl Drop for Ends {
    fn drop(&mut self) {
        *self.0.flag() = false;
        self.0.ended.notify_all();
    }
}

impl OneRead {
    /// Reads on threads named `thread`, which Linux cuts to its first 15 bytes.
    #[must_use]
    pub fn new(thread: &'static str) -> Self {
        Self { thread, running: Arc::default() }
    }

    /// Runs `reading` on a thread of its own and answers what it answers, waiting at most
    /// `deadline`: past it, [`PlatformError::DeadlineExceeded`] naming `call`. While another
    /// call's read is running, this call waits for it to end instead, and reads anew once it
    /// does within the deadline. The answer comes through a channel of one place, so the
    /// thread never waits to send it.
    ///
    /// # Errors
    ///
    /// [`PlatformError::DeadlineExceeded`] past the deadline, the wait for another call's read
    /// included; [`PlatformError::Io`] when the thread cannot start, or the read ends without
    /// answering (it panicked).
    pub fn within<T: Send + 'static>(
        &self,
        call: &'static str,
        deadline: Deadline,
        reading: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, PlatformError> {
        let clock = eileen_stdx::clock::system();
        self.within_on(&|| Duration::from_nanos(clock.mono().0), call, deadline, reading)
    }

    /// [`Self::within`], timing the wait for another call's read by `now`, the monotonic time:
    /// that wait comes out of the wait for this call's own answer, so the call answers within
    /// `deadline` in all.
    fn within_on<T: Send + 'static>(
        &self,
        now: &dyn Fn() -> Duration,
        call: &'static str,
        deadline: Deadline,
        reading: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, PlatformError> {
        let start = now();
        let ends = self.start(call, deadline)?;
        let spent = now().saturating_sub(start);
        let (answer, answered) = mpsc::sync_channel(1);
        // Detached: the read answers through `answered`, or no one waits for it. Its end is
        // signalled before its answer, so a caller with the answer finds no read running.
        drop(
            eileen_stdx::thread::spawn_named(self.thread, move || {
                let read = reading();
                drop(ends);
                let _ignored = answer.send(read);
            })
            .map_err(|error| PlatformError::io(call, &error))?,
        );
        match answered.recv_timeout(deadline.budget().saturating_sub(spent)) {
            Ok(answer) => Ok(answer),
            Err(RecvTimeoutError::Timeout) => Err(PlatformError::DeadlineExceeded { call }),
            Err(RecvTimeoutError::Disconnected) => {
                Err(PlatformError::Io { what: call, detail: ENDED.to_owned() })
            }
        }
    }

    /// Marks a read running once none is, waiting at most `deadline` for the one that is; the
    /// guard it answers clears the mark when dropped.
    fn start(&self, call: &'static str, deadline: Deadline) -> Result<Ends, PlatformError> {
        let (mut running, _waited) = self
            .running
            .ended
            .wait_timeout_while(self.running.flag(), deadline.budget(), |running| *running)
            .unwrap_or_else(PoisonError::into_inner);
        if *running {
            return Err(PlatformError::DeadlineExceeded { call });
        }
        *running = true;
        drop(running);
        Ok(Ends(Arc::clone(&self.running)))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use eileen_platform::{Deadline, PlatformError};

    use super::{ENDED, within};

    /// A deadline no read in these tests comes near, unless it is held.
    const LONG: Deadline = Deadline::after(Duration::from_secs(30));
    /// The deadline of a held read: it passes whatever its length.
    const SHORT: Deadline = Deadline::after(Duration::from_millis(20));

    /// The name of the current thread.
    fn thread_name() -> Option<String> {
        std::thread::current().name().map(str::to_owned)
    }

    #[test]
    fn a_read_answers_through_its_thread() {
        let thread = within("a read", LONG, None, thread_name);
        assert_eq!(thread, Ok(Some("eileen-file-rd".to_owned())), "on a named thread of its own");
    }

    #[test]
    fn a_read_held_past_its_deadline_is_left_to_its_thread() {
        let (release, released) = mpsc::sync_channel::<()>(0);
        let (ended, end) = mpsc::sync_channel(1);
        let held = within("a held read", SHORT, None, move || {
            let _released = released.recv();
            let _ignored = ended.send(());
        });
        assert_eq!(held, Err(PlatformError::DeadlineExceeded { call: "a held read" }), "held");
        drop(release);
        assert_eq!(end.recv(), Ok(()), "the read went on, and ended once released");
    }

    #[test]
    fn a_read_that_panics_answers_io() {
        let read = within("a read", LONG, None, || -> u32 {
            panic!("a read that fails a soft assertion")
        });
        assert_eq!(read, Err(PlatformError::Io { what: "a read", detail: ENDED.to_owned() }));
    }

    /// A runtime whose blocking threads are named `name`.
    fn pool(name: &str) -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().thread_name(name).build().unwrap()
    }

    #[test]
    fn a_read_given_a_pool_runs_on_its_blocking_threads() {
        let pool = pool("a blocking pool");
        let thread = within("a read", LONG, Some(pool.handle()), thread_name);
        assert_eq!(thread, Ok(Some("a blocking pool".to_owned())), "not a thread of its own");
    }

    #[test]
    fn a_read_given_a_pool_that_has_shut_down_answers_io_at_once() {
        let pool = pool("a blocking pool");
        let handle = pool.handle().clone();
        drop(pool);
        assert_eq!(
            within("a read", LONG, Some(&handle), || 1),
            Err(PlatformError::Io { what: "a read", detail: ENDED.to_owned() }),
            "dropped unrun by the pool, so answered before the deadline"
        );
    }

    /// [`OneRead`](super::OneRead)'s tests, moved here with it from `eileen-shell-linux`.
    mod one_read {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
        use std::sync::{Arc, Mutex, mpsc};
        use std::time::Duration;

        use eileen_platform::{Deadline, PlatformError};
        use eileen_stdx::clock::Clock as _;

        use super::super::{ENDED, OneRead};
        use super::{LONG, SHORT, thread_name};

        #[test]
        fn a_read_answers_through_a_named_thread_of_its_own() {
            let thread = OneRead::new("eileen-facts").within("a read", LONG, thread_name);
            assert_eq!(thread, Ok(Some("eileen-facts".to_owned())), "on the named thread");
        }

        #[test]
        fn a_read_held_past_its_deadline_is_left_to_its_thread() {
            let (release, released) = mpsc::sync_channel::<()>(0);
            let (ended, end) = mpsc::sync_channel(1);
            let held = OneRead::new("eileen-facts").within("a held read", SHORT, move || {
                let _released = released.recv();
                let _ignored = ended.send(());
            });
            assert_eq!(held, Err(PlatformError::DeadlineExceeded { call: "a held read" }), "held");
            drop(release);
            assert_eq!(end.recv(), Ok(()), "the read went on, and ended once released");
        }

        /// A read that counts itself in `started`, says so to the test, and answers the count
        /// once released.
        type CountedRead = Box<dyn FnOnce() -> u32 + Send>;

        /// What makes a [`CountedRead`], and the release and count of the reads it makes.
        struct Counted {
            started: Arc<AtomicU32>,
            to_test: mpsc::SyncSender<()>,
            released: Arc<Mutex<mpsc::Receiver<()>>>,
        }

        impl Counted {
            /// Reads released by `release`, each saying it started to `from_read`.
            fn new() -> (Self, mpsc::SyncSender<()>, mpsc::Receiver<()>) {
                // Room for every read that could start, so none waits to report it, and for
                // the two releases a test sends.
                let (to_test, from_read) = mpsc::sync_channel(3);
                let (release, released) = mpsc::sync_channel::<()>(2);
                let released = Arc::new(Mutex::new(released));
                (Self { started: Arc::default(), to_test, released }, release, from_read)
            }

            fn read(&self) -> CountedRead {
                let (started, released, to_test) =
                    (Arc::clone(&self.started), Arc::clone(&self.released), self.to_test.clone());
                Box::new(move || {
                    let count = started.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ignored = to_test.send(());
                    let _released = released.lock().map(|released| released.recv());
                    count
                })
            }

            fn started(&self) -> u32 {
                self.started.load(Ordering::SeqCst)
            }
        }

        #[test]
        fn while_a_read_is_held_later_calls_wait_for_it_and_start_none() {
            let reads = OneRead::new("eileen-facts");
            let (counted, release, from_read) = Counted::new();
            let held = Err(PlatformError::DeadlineExceeded { call: "a held read" });
            assert_eq!(reads.within("a held read", SHORT, counted.read()), held, "the first call");
            // However late its thread runs, the first read has started before the second call.
            from_read.recv().unwrap();
            assert_eq!(reads.within("a held read", SHORT, counted.read()), held, "the second");
            assert_eq!(counted.started(), 1, "one read, which the second call waited on");

            release.send(()).unwrap();
            release.send(()).unwrap();
            assert_eq!(reads.within("a read", LONG, counted.read()), Ok(2), "once it ends, anew");
        }

        #[test]
        fn a_clone_shares_the_one_read() {
            let reads = OneRead::new("eileen-facts");
            let (counted, release, from_read) = Counted::new();
            let held = Err(PlatformError::DeadlineExceeded { call: "a held read" });
            assert_eq!(reads.within("a held read", SHORT, counted.read()), held, "the first call");
            from_read.recv().unwrap();
            let clone = reads.clone();
            assert_eq!(clone.within("a held read", SHORT, counted.read()), held, "the clone's");
            assert_eq!(counted.started(), 1, "no read beside the one the clone waited on");
            assert_eq!(
                OneRead::new("eileen-facts").within("a read", LONG, || 7),
                Ok(7),
                "a new one of the same name is another kind"
            );

            release.send(()).unwrap();
            release.send(()).unwrap();
            drop(clone);
            assert_eq!(reads.within("a read", LONG, counted.read()), Ok(2), "once it ends, anew");
        }

        #[test]
        fn a_call_while_another_waits_on_its_read_starts_none() {
            let reads = Arc::new(OneRead::new("eileen-facts"));
            let started = Arc::new(AtomicU32::new(0));
            let (to_test, from_read) = mpsc::sync_channel(1);
            let (release, released) = mpsc::sync_channel::<()>(0);
            let first = {
                let (reads, started) = (Arc::clone(&reads), Arc::clone(&started));
                let read = move || {
                    started.fetch_add(1, Ordering::SeqCst);
                    let _ignored = to_test.send(());
                    let _released = released.recv();
                };
                eileen_stdx::thread::spawn_named("first-call", move || {
                    reads.within("a held read", LONG, read)
                })
                .unwrap()
            };
            from_read.recv().unwrap();
            // The first call waits for its read's answer meanwhile, as long as its deadline allows.
            let second = {
                let started = Arc::clone(&started);
                reads.within("a held read", SHORT, move || {
                    started.fetch_add(1, Ordering::SeqCst);
                })
            };
            assert_eq!(second, Err(PlatformError::DeadlineExceeded { call: "a held read" }));
            assert_eq!(started.load(Ordering::SeqCst), 1, "no read beside the one in flight");
            drop(release);
            assert_eq!(first.join().unwrap(), Ok(()), "the first call has its read's answer");
        }

        /// How long the call under test waits for another call's read, of its 10 s deadline.
        const WAITED: Duration = Duration::from_millis(9_900);

        #[test]
        fn the_wait_for_another_calls_read_comes_out_of_the_wait_for_the_answer() {
            let reads = Arc::new(OneRead::new("eileen-facts"));
            let done = Arc::new(AtomicBool::new(false));
            let (to_test, other_started) = mpsc::sync_channel(1);
            let (release_other, other_released) = mpsc::sync_channel::<()>(1);
            let other = {
                let (reads, done) = (Arc::clone(&reads), Arc::clone(&done));
                eileen_stdx::thread::spawn_named("other-call", move || {
                    reads.within("another call's read", LONG, move || {
                        let _ignored = to_test.send(());
                        let _released = other_released.recv();
                        done.store(true, Ordering::SeqCst);
                    })
                })
                .unwrap()
            };
            other_started.recv().unwrap();
            // A time that reads 0 until the other call's read has ended, as `done` marks, and
            // 9.9 s from then on. Its first reading releases that read, so a call whose readings
            // do not span its wait for the read waits for it to its own deadline. This call
            // reads it at 0 before it waits, and at 9.9 s once the read has ended: its own read
            // has 100 ms left of its 10 s, not 10 s.
            let release_other = Mutex::new(Some(release_other));
            let now = || {
                let now = if done.load(Ordering::SeqCst) { WAITED } else { Duration::ZERO };
                let release = release_other.lock().unwrap().take();
                if let Some(release) = release {
                    let _ignored = release.send(());
                }
                now
            };
            let deadline = Deadline::after(Duration::from_secs(10));
            let (release, released) = mpsc::sync_channel::<()>(0);
            let real = eileen_stdx::clock::system();
            let before = real.mono();
            let held = reads.within_on(&now, "a held read", deadline, move || {
                let _released = released.recv();
            });
            let took = Duration::from_nanos(real.mono().0.saturating_sub(before.0));
            // Releases the other call's read too, had this call never read the time.
            drop(release_other);
            drop(release);
            assert_eq!(held, Err(PlatformError::DeadlineExceeded { call: "a held read" }), "held");
            assert!(took < deadline.budget() / 2, "answered within the deadline in all: {took:?}");
            assert_eq!(other.join().unwrap(), Ok(()), "the other call has its read's answer");
        }

        #[test]
        fn a_read_that_panics_answers_io() {
            let read = OneRead::new("eileen-facts")
                .within("a read", LONG, || -> u32 { panic!("a read that fails an assertion") });
            assert_eq!(read, Err(PlatformError::Io { what: "a read", detail: ENDED.to_owned() }));
        }
    }
}
