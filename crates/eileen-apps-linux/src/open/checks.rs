//! Where the opener's checks of paths and files run, and the cap on the threads they hold: at
//! most [`CHECK_THREADS`] checks hold a thread at once for every opener given the same
//! [`Checks`], however many calls come. A check keeps its thread until it returns, if ever, so one
//! that a hung FUSE daemon or network file server holds keeps it past its caller's bound, and
//! without a cap each call to a hung mount would keep one more thread for good. A call that finds
//! every place taken waits for one within its bound, as it waits for its check's answer, and past
//! the bound answers what a check past it answers, [`OpenError::DeadlineExceeded`] naming the file
//! check, with its own check never started. `LinuxApps` gives one [`Checks`] to every opener it
//! makes, one for each call.
//!
//! The cap is a tokio semaphore, awaited, because the checks are awaited inside the D-Bus bridge's
//! jobs, which share its one thread: `eileen-dbus-linux`'s `bounded` waits block their caller's
//! thread, which there would stall every call. A runtime's blocking pool is not the cap, since
//! dropping a runtime waits for the blocking tasks it runs, a hung check's included. Each permit
//! goes with its check to the check's thread and is given back as the check returns, before the
//! answer is sent, or as a job that never runs is dropped.

use std::sync::Arc;
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::{Semaphore, oneshot};

use super::{FILE, OpenError};
use crate::FileError;

/// The most checks that hold a thread at once, for one [`Checks`] and its clones: enough that a
/// mount whose server hangs leaves files elsewhere still opening, few enough that hung checks
/// cannot pile up threads.
pub(crate) const CHECK_THREADS: usize = 4;

/// The name of the threads the checks run on.
const CHECK_THREAD: &str = "eileen-file-chk";
/// What a call whose checks pass their bound names as past its deadline.
const FILE_CHECK: &str = "file check";
/// What a check that ended without answering says: it panicked, or the pool it was given had
/// shut down and dropped it unrun.
const CHECK_ENDED: &str = "the check ended without answering";

/// Where the checks of paths and files run, and the places on the threads they may hold. A clone
/// shares the places.
#[derive(Debug, Clone)]
pub(crate) struct Checks {
    /// One permit for each check that may hold a thread, taken before the check starts and given
    /// back as it returns.
    places: Arc<Semaphore>,
    /// The runtime whose blocking pool runs the checks, if not a thread for each.
    pool: Option<Handle>,
}

impl Checks {
    /// Checks on threads of their own, at most [`CHECK_THREADS`] at once.
    pub(crate) fn new() -> Self {
        Self { places: Arc::new(Semaphore::new(CHECK_THREADS)), pool: None }
    }

    /// The same checks, still within the same places, run on `pool`'s blocking pool instead.
    pub(crate) fn on(self, pool: Handle) -> Self {
        Self { pool: Some(pool), ..self }
    }

    /// Runs `check` on a thread of its own, or on the pool, once a place is free, and waits at
    /// most `bound` for the place and the answer together. Past it, the answer is
    /// [`OpenError::DeadlineExceeded`] naming [`FILE_CHECK`], and a check that started is left to
    /// finish, keeping its place until it does. Any other failure is the check's [`FileError`].
    pub(crate) async fn run<T: Send + 'static>(
        &self,
        bound: Duration,
        check: impl FnOnce() -> Result<T, FileError> + Send + 'static,
    ) -> Result<T, OpenError> {
        match tokio::time::timeout(bound, self.start(check)).await {
            Ok(answer) => Ok(answer?),
            Err(_elapsed) => Err(OpenError::DeadlineExceeded { call: FILE_CHECK }),
        }
    }

    /// Takes a place, then starts `check` with it and waits for the answer.
    async fn start<T: Send + 'static>(
        &self,
        check: impl FnOnce() -> Result<T, FileError> + Send + 'static,
    ) -> Result<T, FileError> {
        let ended = || FileError::Io { what: FILE, detail: CHECK_ENDED.to_owned() };
        // Nothing closes the semaphore, so the wait ends only with a permit.
        let place = Arc::clone(&self.places).acquire_owned().await.map_err(|_closed| ended())?;
        let (answer, answered) = oneshot::channel();
        let job = move || {
            let checked = check();
            // Given back first, so that a caller with the answer finds the place free.
            drop(place);
            let _ignored = answer.send(checked);
        };
        // Detached either way: the check answers through `answered`, or no one waits for it.
        match &self.pool {
            Some(pool) => drop(pool.spawn_blocking(job)),
            None => drop(
                eileen_stdx::thread::spawn_named(CHECK_THREAD, job)
                    .map_err(|error| FileError::io(FILE, &error))?,
            ),
        }
        answered.await.unwrap_or_else(|_ended| Err(ended()))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{self, SyncSender};
    use std::time::Duration;

    use super::{CHECK_ENDED, CHECK_THREADS, Checks, FILE_CHECK};
    use crate::{FileError, OpenError};

    /// The bound of a call whose check hangs, or that finds every place taken: it passes, whatever
    /// its length.
    const SHORT: Duration = Duration::from_millis(20);
    /// A bound no check in these tests comes near, unless it is held.
    const LONG: Duration = Duration::from_secs(30);

    /// What a call answers past its bound: its deadline passed, as the trait says it.
    fn timed_out() -> Result<u32, OpenError> {
        Err(OpenError::DeadlineExceeded { call: FILE_CHECK })
    }

    /// Checks that hang until [`Self::release`], as a stat does on a mount whose server hangs, and
    /// how many are alive: made and not yet dropped. Once the calls given them have answered, that
    /// is how many threads hold one, since a call that never started its check dropped it as it
    /// answered. Dropping it releases them too, so a test that panics leaves none hung.
    #[derive(Debug, Default)]
    pub(crate) struct Hangs {
        alive: Arc<AtomicUsize>,
        releases: Vec<SyncSender<()>>,
    }

    impl Hangs {
        /// A check that hangs until released, then answers 0.
        pub(crate) fn check(&mut self) -> impl FnOnce() -> Result<u32, FileError> + Send + 'static {
            let (release, released) = mpsc::sync_channel::<()>(0);
            self.releases.push(release);
            let alive = Alive::new(&self.alive);
            move || {
                let _released = released.recv();
                drop(alive);
                Ok(0)
            }
        }

        /// How many of the checks are alive.
        pub(crate) fn alive(&self) -> usize {
            self.alive.load(Ordering::SeqCst)
        }

        /// Lets every hung check return.
        pub(crate) fn release(&mut self) {
            self.releases.clear();
        }
    }

    /// One check alive, counted from its making to its drop.
    #[derive(Debug)]
    struct Alive(Arc<AtomicUsize>);

    impl Alive {
        fn new(count: &Arc<AtomicUsize>) -> Self {
            count.fetch_add(1, Ordering::SeqCst);
            Self(Arc::clone(count))
        }
    }

    impl Drop for Alive {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn hung_checks_hold_no_more_threads_than_the_cap_however_many_calls_come() {
        let checks = Checks::new();
        let clone = checks.clone();
        let mut hangs = Hangs::default();
        for call in 0..3 * CHECK_THREADS {
            let on = if call % 2 == 0 { &checks } else { &clone };
            assert_eq!(on.run(SHORT, hangs.check()).await, timed_out(), "call {call}");
        }
        assert_eq!(
            hangs.alive(),
            CHECK_THREADS,
            "the first calls' checks hang on their threads, and every later one, past the cap, \
             was dropped unstarted, a clone's calls included"
        );
        hangs.release();
        assert_eq!(checks.run(LONG, || Ok(7)).await, Ok(7), "served again once hung checks return");
    }

    #[tokio::test]
    async fn a_call_past_the_cap_waits_for_a_place_within_its_bound() {
        let checks = Checks::new();
        let mut hangs = Hangs::default();
        for _ in 0..CHECK_THREADS {
            assert_eq!(checks.run(SHORT, hangs.check()).await, timed_out(), "a hung check");
        }
        let waiting = checks.run(LONG, || Ok(7));
        tokio::pin!(waiting);
        assert!(
            tokio::time::timeout(SHORT, &mut waiting).await.is_err(),
            "every place taken: the call waits, though its check would answer at once"
        );
        hangs.release();
        assert_eq!(waiting.await, Ok(7), "given a place once the hung checks return");
    }

    #[tokio::test]
    async fn a_check_that_panics_gives_its_place_back() {
        let checks = Checks::new();
        let ended = FileError::Io { what: "file to open", detail: CHECK_ENDED.to_owned() };
        let ended = Err(OpenError::File(ended));
        for call in 0..=CHECK_THREADS {
            let panicked = checks.run(LONG, || -> Result<u32, FileError> {
                panic!("a check that fails a soft assertion")
            });
            assert_eq!(panicked.await, ended, "call {call}: one more call than places");
        }
        assert_eq!(checks.run(LONG, || Ok(7)).await, Ok(7), "every place given back");
    }

    #[tokio::test]
    async fn a_check_that_fails_in_time_answers_its_own_error_not_a_passed_deadline() {
        let checks = Checks::new();
        // A soft NFS mount that gives up answers ETIMEDOUT: the check failed, within its bound.
        let failed = FileError::io("file to open", &io::Error::from(io::ErrorKind::TimedOut));
        let answer = checks.run(LONG, {
            let failed = failed.clone();
            move || -> Result<u32, FileError> { Err(failed) }
        });
        assert_eq!(answer.await, Err(OpenError::File(failed)), "the check's own error");
        let mut hangs = Hangs::default();
        assert_eq!(checks.run(SHORT, hangs.check()).await, timed_out(), "its bound passed");
        hangs.release();
    }
}
