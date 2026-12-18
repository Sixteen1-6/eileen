//! The threads the probe's walks run on, at most [`MAX_WALKS`] at once, and the mounts they read
//! (BUILD.md section 2.1 rule 2): a walk runs on a named thread within its call's deadline, and
//! past it the call answers `DeadlineExceeded` and leaves the walk to its thread, since a path on
//! an NFS or FUSE mount can hang and no read there can be interrupted.
//!
//! - **The cap.** A walk holds one of [`MAX_WALKS`] places from its thread's start to its end,
//!   however long its caller waits, so hung walks keep that many threads at most. A call that
//!   finds every place held waits for one within its own deadline, and past it answers
//!   `DeadlineExceeded` with no thread started.
//! - **One read at a time on each mount.** Each read that reaches a mount's file system (a lookup
//!   in a folder, a link's target, a file's link count or text) runs through [`Walking::on`]: a
//!   read on a mount where another runs waits for it within its own deadline. Once the read in
//!   flight has outlived its own call's deadline, the mount counts as hung until it returns, and
//!   a read on it answers `DeadlineExceeded` at once. So a hung mount keeps one thread, and the
//!   calls that reach it after that give their places back at once: a mount that hangs stalls
//!   no path on another while places are left.
//! - A walk past its call's deadline reads nothing more: its next read answers
//!   `DeadlineExceeded`, so a walk let go by a hung mount ends there.
//!
//! The probe is asked for many paths, often at once, so it takes this over `eileen-dbus-linux`'s
//! [`OneRead`](eileen_dbus_linux::bounded::OneRead), which the machine probe reads with: it runs
//! one read at a time, and there one hung walk would stall every path.
//!
//! # Traps
//!
//! - The places and the mounts are one probe's and its clones': two probes built apart keep
//!   their own.
//! - Walks on one local file system wait for each other's lookups, a few microseconds each while
//!   the kernel has the names cached, a disk read each when it has not.
//! - Until the read in flight outlives its call's deadline, the walks that wait for it hold their
//!   places, so a burst of calls on a mount that has just hung can hold every place until that
//!   read's deadline, when each answers at once.
//! - A lookup is charged to the mount of the folder it runs in, so a hang in crossing into a
//!   mount below would be charged to the folder's mount, `/` most often, and stall every walk.
//!   The one crossing known to wait is into an automount point while another process mounts it
//!   (`autofs`'s `d_manage`), and the walk refuses a component the mount table lists as one
//!   before it opens it (`walk`); a mount made after the walk read its table is not listed.
//! - The reads outside [`Walking::on`] (the mount table, this machine's name, a descriptor's own
//!   name in `/proc/self/fd`, and `statx` with `AT_STATX_DONT_SYNC`) ask no file server; one that
//!   hangs anyway keeps its place, within the cap.

use std::collections::BTreeMap;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_platform::{Deadline, PlatformError};
use eileen_stdx::clock::Clock;

/// The most walks that run at once, so the most threads hung walks keep.
pub(super) const MAX_WALKS: usize = 8;
/// The name of the walks' threads, within Linux's 15 bytes.
const THREAD: &str = "eileen-paths";
/// What a walk that ended without answering says: it panicked.
const ENDED: &str = "the walk ended without answering";

/// The probe's walks: the places they hold and the mounts they read. A clone shares both.
#[derive(Debug, Clone)]
pub(super) struct Walks(Arc<Shared>);

/// What the walks share, and the signal of its changes.
struct Shared {
    clock: &'static dyn Clock,
    state: Mutex<State>,
    /// Signalled as a walk gives its place back or a read leaves its mount.
    changed: Condvar,
}

/// The places held and the mounts read.
#[derive(Debug, Default)]
struct State {
    /// The walks whose threads run, from their start to their end.
    running: usize,
    /// Each mount a read runs on, with the end of that read's call's deadline, in clock
    /// nanoseconds.
    reading: BTreeMap<u64, u64>,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared").field("state", &self.state).finish_non_exhaustive()
    }
}

impl Shared {
    /// The state. Nothing panics while holding it, and no change leaves it half made.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits for a change to `state`, at most `wait`.
    fn wait<'s>(&'s self, state: MutexGuard<'s, State>, wait: Duration) -> MutexGuard<'s, State> {
        self.changed.wait_timeout(state, wait).unwrap_or_else(PoisonError::into_inner).0
    }

    /// Makes `change` and signals it.
    fn change(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state());
        self.changed.notify_all();
    }

    fn now(&self) -> u64 {
        self.clock.mono().0
    }

    /// The time from now to `end`, none once it has passed.
    fn until(&self, end: u64) -> Duration {
        Duration::from_nanos(end.saturating_sub(self.now()))
    }
}

/// A walk's place, given back when dropped: as the walk ends, panics, or never starts because
/// its thread could not.
struct Place(Arc<Shared>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.change(|state| state.running = state.running.saturating_sub(1));
    }
}

/// Where a walk sends its answer, after it gives its place back, so a caller with the answer
/// finds the place free; a walk that panics sends none, and gives its place back first all the
/// same.
struct Answer<T> {
    place: Option<Place>,
    to_caller: mpsc::SyncSender<Result<T, PlatformError>>,
}

impl<T> Answer<T> {
    fn send(mut self, walked: Result<T, PlatformError>) {
        drop(self.place.take());
        let _ignored = self.to_caller.send(walked);
    }
}

impl<T> Drop for Answer<T> {
    fn drop(&mut self) {
        drop(self.place.take());
    }
}

/// A read's hold on its mount, let go when dropped: as the read returns or panics.
struct Reading<'w> {
    shared: &'w Shared,
    mount: u64,
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        let mount = self.mount;
        self.shared.change(|state| {
            state.reading.remove(&mount);
        });
    }
}

impl Default for Walks {
    fn default() -> Self {
        Self::on_clock(eileen_stdx::clock::system())
    }
}

impl Walks {
    /// Walks timed on `clock`.
    fn on_clock(clock: &'static dyn Clock) -> Self {
        let state = Mutex::new(State::default());
        Self(Arc::new(Shared { clock, state, changed: Condvar::new() }))
    }

    /// Runs `walk` on a named thread once a place is free, and answers what it answers, waiting
    /// at most `deadline` in all: past it, [`PlatformError::DeadlineExceeded`] naming `call`,
    /// the walk left to its thread if it started. The answer comes through a channel of one
    /// place, so the thread never waits to send it.
    pub(super) fn within<T: Send + 'static>(
        &self,
        call: &'static str,
        deadline: Deadline,
        walk: impl FnOnce(&Walking) -> Result<T, PlatformError> + Send + 'static,
    ) -> Result<T, PlatformError> {
        let budget = eileen_stdx::num::saturating_u64_from_u128(deadline.budget().as_nanos());
        let end = self.0.now().saturating_add(budget);
        let walking = Walking { shared: Arc::clone(&self.0), call, end };
        let (to_caller, answered) = mpsc::sync_channel(1);
        let answer = Answer { place: Some(self.place(&walking)?), to_caller };
        // Detached: the walk answers through `answered`, or no one waits for it.
        drop(
            eileen_stdx::thread::spawn_named(THREAD, move || answer.send(walk(&walking)))
                .map_err(|error| PlatformError::io(call, &error))?,
        );
        match answered.recv_timeout(self.0.until(end)) {
            Ok(walked) => walked,
            Err(RecvTimeoutError::Timeout) => Err(PlatformError::DeadlineExceeded { call }),
            Err(RecvTimeoutError::Disconnected) => {
                Err(PlatformError::Io { what: call, detail: ENDED.to_owned() })
            }
        }
    }

    /// Takes a place for `walking` once one is free, waiting at most to its call's deadline.
    fn place(&self, walking: &Walking) -> Result<Place, PlatformError> {
        let mut state = self.0.state();
        while state.running >= MAX_WALKS {
            let left = self.0.until(walking.end);
            if left.is_zero() {
                return Err(walking.past());
            }
            state = self.0.wait(state, left);
        }
        state.running += 1;
        drop(state);
        Ok(Place(Arc::clone(&self.0)))
    }
}

/// What a walk's thread holds: its call's name and deadline, and the mounts the walks read.
#[derive(Debug)]
pub(super) struct Walking {
    shared: Arc<Shared>,
    call: &'static str,
    /// The end of the call's deadline, in clock nanoseconds.
    end: u64,
}

impl Walking {
    /// Runs `read`, which reaches the file system of the mount whose id is `mount`, once no
    /// other read runs on it, waiting at most to this call's deadline:
    /// [`PlatformError::DeadlineExceeded`] past it, and at once when the read on the mount has
    /// outlived its own call's deadline.
    pub(super) fn on<T>(
        &self,
        mount: u64,
        read: impl FnOnce() -> Result<T, PlatformError>,
    ) -> Result<T, PlatformError> {
        let mut state = self.shared.state();
        loop {
            let now = self.shared.now();
            if now >= self.end {
                return Err(self.past());
            }
            match state.reading.get(&mount) {
                None => break,
                Some(&other) if other <= now => return Err(self.past()),
                // Woken at the other's deadline too, past which the mount counts as hung.
                Some(&other) => {
                    state = self.shared.wait(state, self.shared.until(self.end.min(other)));
                }
            }
        }
        state.reading.insert(mount, self.end);
        drop(state);
        let _reading = Reading { shared: &self.shared, mount };
        read()
    }

    /// The answer past this call's deadline.
    const fn past(&self) -> PlatformError {
        PlatformError::DeadlineExceeded { call: self.call }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::thread::JoinHandle;
    use std::time::Duration;

    use eileen_contracts::ids::{MonoTime, WallTime};
    use eileen_platform::{Deadline, PlatformError};
    use eileen_stdx::clock::Clock;

    use super::{ENDED, MAX_WALKS, Walks};

    /// A deadline no walk in these tests comes near, unless it is held.
    const LONG: Deadline = Deadline::after(Duration::from_secs(30));
    /// The deadline of a call that waits: it passes whatever its length.
    const SHORT: Deadline = Deadline::after(Duration::from_millis(20));
    /// The mount the tests hold, standing for one that hangs.
    const HUNG: u64 = 7;

    /// The answer past `call`'s deadline.
    const fn past(call: &'static str) -> Result<(), PlatformError> {
        Err(PlatformError::DeadlineExceeded { call })
    }

    /// The system's clock, put ahead by what the test passes: past the deadline of a call that
    /// waits on a thread of its own, with no wait in the test.
    #[derive(Default)]
    struct Ahead(AtomicU64);

    impl Ahead {
        fn pass(&self, time: Duration) {
            self.0.fetch_add(u64::try_from(time.as_nanos()).unwrap(), Ordering::SeqCst);
        }
    }

    impl Clock for Ahead {
        fn mono(&self) -> MonoTime {
            let real = eileen_stdx::clock::system().mono().0;
            MonoTime(real + self.0.load(Ordering::SeqCst))
        }

        fn wall(&self) -> WallTime {
            WallTime(0)
        }
    }

    /// Walks on a clock of the test's own.
    fn walks() -> (Walks, &'static Ahead) {
        let clock: &'static Ahead = Box::leak(Box::default());
        (Walks::on_clock(clock), clock)
    }

    impl Walks {
        /// The places held.
        fn running(&self) -> usize {
            self.0.state().running
        }
    }

    /// Reads the test holds until it lets them all go, each telling the test as it starts.
    struct Held {
        started: Arc<AtomicUsize>,
        to_test: mpsc::SyncSender<()>,
        from_reads: mpsc::Receiver<()>,
        releases: Vec<mpsc::SyncSender<()>>,
    }

    impl Held {
        fn new() -> Self {
            // Room for every read the tests make, so none waits to tell the test.
            let (to_test, from_reads) = mpsc::sync_channel(8 * MAX_WALKS);
            Self { started: Arc::default(), to_test, from_reads, releases: Vec::new() }
        }

        /// A read held until [`Self::release`].
        fn read(&mut self) -> impl FnOnce() -> Result<(), PlatformError> + Send + 'static {
            let (release, released) = mpsc::sync_channel::<()>(0);
            self.releases.push(release);
            let (started, to_test) = (Arc::clone(&self.started), self.to_test.clone());
            move || {
                started.fetch_add(1, Ordering::SeqCst);
                let _ignored = to_test.send(());
                let _released = released.recv();
                Ok(())
            }
        }

        /// A call with a deadline no thread's start comes near, on a thread of its own, whose
        /// walk holds `mount` with a held read; it answers once the read has started.
        fn call_on(&mut self, walks: &Walks, mount: u64) -> JoinHandle<Result<(), PlatformError>> {
            let (walks, read) = (walks.clone(), self.read());
            let call = eileen_stdx::thread::spawn_named("held-call", move || {
                walks.within("final_path", LONG, move |walking| walking.on(mount, read))
            })
            .unwrap();
            self.from_reads.recv().unwrap();
            call
        }

        fn started(&self) -> usize {
            self.started.load(Ordering::SeqCst)
        }

        fn release(&mut self) {
            self.releases.clear();
        }
    }

    #[test]
    fn a_walk_answers_through_a_named_thread_of_its_own() {
        let thread = Walks::default().within("final_path", LONG, |walking| {
            walking.on(1, || Ok(std::thread::current().name().map(str::to_owned)))
        });
        assert_eq!(thread, Ok(Some("eileen-paths".to_owned())), "on the named thread");
    }

    #[test]
    fn the_cap_holds_however_many_calls_find_every_place_held() {
        let (walks, _) = walks();
        let mut held = Held::new();
        // Each on a mount of its own, so none waits for another's read.
        let calls: Vec<_> =
            (0_u64..).take(MAX_WALKS).map(|mount| held.call_on(&walks, mount)).collect();
        assert_eq!(walks.running(), MAX_WALKS, "every place held");
        for _ in 0..3 * MAX_WALKS {
            let read = held.read();
            let call = walks.within("link_names", SHORT, move |walking| walking.on(99, read));
            assert_eq!(call, past("link_names"), "past the cap, answered within its deadline");
        }
        assert_eq!(held.started(), MAX_WALKS, "no walk started past the cap");
        assert_eq!(walks.running(), MAX_WALKS, "no thread past the cap");

        held.release();
        for call in calls {
            assert_eq!(call.join().unwrap(), Ok(()), "each held walk answers once let go");
        }
        let anew = walks.within("final_path", LONG, |walking| walking.on(0, || Ok("read")));
        assert_eq!(anew, Ok("read"), "the walks recover once the held ones return");
        assert_eq!(walks.running(), 0, "and keep no thread");
    }

    #[test]
    fn a_read_waits_within_its_deadline_for_the_one_in_flight_on_its_mount() {
        let (walks, _) = walks();
        let mut held = Held::new();
        let holder = held.call_on(&walks, HUNG);
        let system = eileen_stdx::clock::system();
        let before = system.mono();
        let read = held.read();
        assert_eq!(
            walks.within("final_path", SHORT, move |w| w.on(HUNG, read)),
            past("final_path")
        );
        let took = Duration::from_nanos(system.mono().0 - before.0);
        assert!(took >= SHORT.budget(), "it waited to its deadline, took {took:?}");
        assert_eq!(held.started(), 1, "its read never ran beside the one in flight");
        let other = walks.within("final_path", LONG, |walking| walking.on(HUNG + 1, || Ok(2)));
        assert_eq!(other, Ok(2), "a read on another mount runs meanwhile");

        held.release();
        assert_eq!(holder.join().unwrap(), Ok(()));
        let anew = walks.within("final_path", LONG, |walking| walking.on(HUNG, || Ok(3)));
        assert_eq!(anew, Ok(3), "the mount is read again once its read returns");
    }

    #[test]
    fn a_hung_mount_keeps_one_thread_and_answers_at_once_while_other_mounts_are_served() {
        let (walks, clock) = walks();
        let mut held = Held::new();
        let holder = held.call_on(&walks, HUNG);
        // The held read has outlived its call's deadline.
        clock.pass(LONG.budget());
        for _ in 0..3 * MAX_WALKS {
            let read = held.read();
            let call = walks.within("final_path", LONG, move |walking| walking.on(HUNG, read));
            assert_eq!(call, past("final_path"), "answered at once, not at its 30 s deadline");
        }
        assert_eq!(held.started(), 1, "no other read on the hung mount");
        assert_eq!(walks.running(), 1, "the hung mount keeps one thread");
        let others: Vec<_> =
            (100_u64..).take(MAX_WALKS - 1).map(|mount| held.call_on(&walks, mount)).collect();
        assert_eq!(walks.running(), MAX_WALKS, "every other place serves another mount");

        held.release();
        // Its caller waits in real time, which the test's clock does not put ahead.
        assert_eq!(holder.join().unwrap(), Ok(()), "the held walk answers once let go");
        for other in others {
            assert_eq!(other.join().unwrap(), Ok(()));
        }
        let anew = walks.within("final_path", LONG, |walking| walking.on(HUNG, || Ok("read")));
        assert_eq!(anew, Ok("read"), "the mount is read again once its read returns");
    }

    #[test]
    fn a_read_waiting_on_a_mount_answers_once_the_read_in_flight_outlives_its_deadline() {
        let walks = Walks::default();
        // A read in flight on the mount, whose call's deadline ends 250 ms from now, recorded as
        // `Walking::on` records it. A held call would have to start its read within a short
        // deadline, and its caller wake at it, which a loaded machine does not always do; the
        // 250 ms leave the waiter's thread time to start and wait on the mount.
        let window = Duration::from_millis(250).as_nanos();
        let in_flight = walks.0.now() + eileen_stdx::num::saturating_u64_from_u128(window);
        walks.0.change(|state| {
            state.reading.insert(HUNG, in_flight);
        });
        let mut held = Held::new();
        let read = held.read();
        let system = eileen_stdx::clock::system();
        let before = system.mono();
        let waiter = walks.within("link_names", LONG, move |walking| walking.on(HUNG, read));
        let took = Duration::from_nanos(system.mono().0 - before.0);
        assert_eq!(waiter, past("link_names"), "the mount counts as hung");
        // At the read in flight's deadline: not before it, nor at its own 30 s one.
        assert!(walks.0.now() >= in_flight, "it waited for the read in flight's deadline");
        assert!(took < LONG.budget() / 2, "it answered at the other's deadline, took {took:?}");
        assert_eq!(held.started(), 0, "its read never ran");

        // The read in flight returns, as its `Reading` lets the mount go.
        walks.0.change(|state| {
            state.reading.remove(&HUNG);
        });
        let anew = walks.within("final_path", LONG, |walking| walking.on(HUNG, || Ok(1)));
        assert_eq!(anew, Ok(1), "the mount is read again once its read returns");
    }

    #[test]
    fn a_walk_past_its_deadline_reads_nothing_more() {
        let (walks, clock) = walks();
        let mut held = Held::new();
        let (read, more) = (held.read(), Arc::new(AtomicUsize::new(0)));
        let call = {
            let (walks, more) = (walks.clone(), Arc::clone(&more));
            eileen_stdx::thread::spawn_named("held-call", move || {
                walks.within("final_path", LONG, move |walking| {
                    walking.on(HUNG, read)?;
                    walking.on(HUNG + 1, || Ok(more.fetch_add(1, Ordering::SeqCst)))?;
                    Ok(())
                })
            })
            .unwrap()
        };
        held.from_reads.recv().unwrap();
        clock.pass(LONG.budget());
        held.release();
        assert_eq!(call.join().unwrap(), past("final_path"), "its next read answered");
        assert_eq!(more.load(Ordering::SeqCst), 0, "and never ran");
        assert_eq!(walks.running(), 0, "its thread has ended");
    }

    #[test]
    fn a_walk_that_panics_answers_io_and_gives_its_place_and_mount_back() {
        let walks = Walks::default();
        let walk = walks.within("final_path", LONG, |walking| -> Result<(), PlatformError> {
            walking.on(HUNG, || panic!("a read that fails an assertion"))
        });
        let ended = PlatformError::Io { what: "final_path", detail: ENDED.to_owned() };
        assert_eq!(walk, Err(ended));
        assert_eq!(walks.running(), 0, "its place given back");
        let anew = walks.within("final_path", LONG, |walking| walking.on(HUNG, || Ok(1)));
        assert_eq!(anew, Ok(1), "its mount let go");
    }
}
