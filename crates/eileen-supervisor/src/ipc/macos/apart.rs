//! Keeps a child from inheriting a socket that is not marked to close on exec yet.
//!
//! macOS has no `SOCK_CLOEXEC` and no `accept4`: a socket exists before it can be marked, and a
//! child that another thread starts in between keeps a copy of it for its whole life. Of a
//! connection just accepted, that copy is an end the child can read and write, and one its
//! client never sees close. Of a socket about to listen, it takes the server's clients.
//!
//! So the two take turns: a child starts [`alone`], and a socket is made and marked while none
//! starts. The turn is the whole process's, since a new child copies every descriptor the process
//! has, whoever opened it. Starts take turns with each other too: Rust makes the pipes of a
//! child's standard handles in the same two steps, inside the start (`std/src/sys/pipe/unix.rs`,
//! 1.99.0), so a second child would hold the first one's stdin open.
//!
//! # A start that takes long
//!
//! `posix_spawn` took under 1 ms at most, even for a program of 32 MB that had never run. One of
//! a program or a working folder on a file system that has stopped answering takes as long as
//! that does, and nothing can end it. Until it has:
//!
//! - an [`accept`] waits as for a client, without its thread, so a deadline or a stop beside it
//!   still counts. Its clients wait in the backlog, on every pipe and on the loopback;
//! - another start, and a socket to be made, waits on its thread for up to [`TURN_WITHIN`] in all
//!   and then fails, since what it could inherit or hand down cannot be ruled out. Its wait has one
//!   deadline, however often other starts take the turn before it;
//! - at most [`AT_ONCE`] calls are in [`alone`], waiting or starting, and one more fails at once;
//! - those that can wait without a thread go on to [`alone`] one by one, however many come at the
//!   same moment ([`in_line`]), and fail when their turn has not come within [`LINE_WITHIN`];
//! - the thread that made the start is held, and only it.
//!
//! A wait for the turn and the start itself both block their thread, so on a tokio worker of a
//! multi-thread runtime [`alone`] first hands the worker's other tasks, its timers and accept
//! loops among them, to another thread (`tokio::task::block_in_place`). That thread comes from
//! the runtime's blocking pool, and while the pool is full the hand-off waits, and the worker's
//! tasks with it. Eileen's core has 16 there, and [`AT_ONCE`] keeps [`alone`] to a quarter of them.
//! So a stalled start costs the task that asked for it, a start that waits costs its task up to
//! 2 s, and while the pool has room for the hand-offs the runtime keeps all its workers. On a
//! current-thread runtime there is no other thread, and a start blocks it as any blocking call
//! does.
//!
//! Accepts that a start kept out go before the next start if they poll within 5 ms, or children
//! started without a pause would shut them out. Tests give way for 200 ms, so the real 5 ms is
//! not tested.
//!
//! The turn is also how a run ends: from [`the_last`] on, no child starts in this process and no
//! socket is made, so what it has started by then is all it ever will.
//!
//! # Prior art
//!
//! - Go's `syscall.ForkLock` (`src/syscall/exec_unix.go`, 0066243b) is the same lock, and on
//!   macOS its forks exclude each other for the same pipes (`src/syscall/forkpipe.go`), where a
//!   system with `pipe2` lets them run at once and only makes way for a waiting reader
//!   (`forkpipe2.go`). Its accept on macOS goes without the lock
//!   (`src/internal/poll/sys_cloexec.go`), as a listener there may block. None here does, so an
//!   accept is covered too. A goroutine that waits for the lock parks, and one stuck in the fork
//!   has its processor handed to another thread (`handoffp` and `retake` in
//!   `src/runtime/proc.go`): that is what `block_in_place` does here, at once rather than after
//!   the 20 us Go's monitor waits.
//! - libuv takes its loop's `cloexec_lock` for writing around a fork, and tokio's
//!   `Command::spawn` calls std's (`src/process/mod.rs`, 1.53.3), both on the thread that asked:
//!   a start that hangs holds the event loop, or the worker and every task queued on it.
//! - None of these refuses a start because others are under way, and three have a line that costs
//!   the caller no thread, as [`in_line`] is one: Go parks the goroutine; Erlang queues the start
//!   for a program of its own that forks (`erts/emulator/sys/unix/erl_child_setup.c`, 297479a5),
//!   so that an `exec` from a file server that is gone holds nobody up; Swift's Subprocess hands it
//!   to one thread that works all of them off (`Sources/Subprocess/Thread.swift`, ce9539d9).
//! - Chromium (`base/process/launch_mac.cc`, 8ea731f8) and libuv (`src/unix/process.c`,
//!   a60e2b55) start a child with `POSIX_SPAWN_CLOEXEC_DEFAULT`, which gives it the descriptors
//!   named for it and no other. That needs no turns, and is what to use once Rust's `Command`
//!   can ask for it; that of 1.99 cannot.

use std::collections::BTreeMap;
use std::future::poll_fn;
use std::io;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use eileen_stdx::clock::{self, Clock as _};
use eileen_stdx::num;
use tokio::runtime::{Handle, RuntimeFlavor};

use crate::watch::with_deadline;

/// The longest [`alone`] waits for its turn in all, two thousand times what a start was seen to
/// take.
const TURN_WITHIN: Duration = Duration::from_secs(2);

/// How long a start leaves the turn to the accepts an earlier one kept out. One that has not
/// polled by then waits for a thread, perhaps for the one the start is on. Under tests it is
/// 200 ms, so that a test's stand-in start takes the turn within it on a loaded machine.
const GIVES_WAY: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5 });

/// The most calls in [`alone`] at once. Each may hold a thread of the blocking pool, so a start
/// that hangs and those waiting behind it leave the rest of the pool to the runtime.
pub(crate) const AT_ONCE: usize = 4;

/// The calls in [`alone`] now.
static IN_ALONE: AtomicUsize = AtomicUsize::new(0);

/// The longest a child waits [`in_line`]: far above what a computer needs to start all that Eileen
/// may ask of it at the same moment, and an end behind a start that hangs.
pub(crate) const LINE_WITHIN: Duration = Duration::from_mins(1);

/// Those that wait in [`in_line`], in the order in which they came.
static LINE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Whose turn it is. An accept holds the lock while it polls.
pub(crate) static TURN: Mutex<Turn> =
    Mutex::new(Turn { taken: false, over: false, kept_out: BTreeMap::new() });

/// Told whenever a turn ends, and when the last accept that was kept out has polled.
static FREE: Condvar = Condvar::new();

/// How often [`alone`] was called, by which a test tells that a call waits in it.
#[cfg(test)]
pub(crate) static ASKED: AtomicU64 = AtomicU64::new(0);

/// How often a call in [`alone`] began to give way to the accepts kept out, for the same.
#[cfg(test)]
pub(crate) static GIVING_WAY: AtomicU64 = AtomicU64::new(0);

/// What [`TURN`] guards.
#[derive(Debug)]
pub(crate) struct Turn {
    /// Whether something runs in [`alone`].
    pub(crate) taken: bool,
    /// Whether [`the_last`] has run, and nothing runs in [`alone`] any more.
    over: bool,
    /// Each accept that polled while something did, and has not polled since, by its number. A
    /// waker alone would not tell whose it is: one need not equal its own clone.
    pub(crate) kept_out: BTreeMap<u64, Waker>,
}

impl Turn {
    /// The accept `number` is not kept out any more: it polls now, or was dropped.
    fn lets_in(&mut self, number: u64) {
        if self.kept_out.remove(&number).is_some() && self.kept_out.is_empty() {
            FREE.notify_all();
        }
    }
}

fn turn() -> MutexGuard<'static, Turn> {
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits while `held` says so of the turn, for up to `within`; `true` when it still does then.
fn wait_while(
    turn: MutexGuard<'static, Turn>,
    within: Duration,
    held: fn(&mut Turn) -> bool,
) -> (MutexGuard<'static, Turn>, bool) {
    let (turn, waited) =
        FREE.wait_timeout_while(turn, within, held).unwrap_or_else(PoisonError::into_inner);
    (turn, waited.timed_out())
}

/// Runs `act`, which starts a child, or makes a socket and marks it, while nothing else in this
/// process does either. It is [`io::ErrorKind::TimedOut`], and `act` never runs, when the turn
/// is not free within [`TURN_WITHIN`], and [`io::ErrorKind::ResourceBusy`] at once when
/// [`AT_ONCE`] calls are in it already.
pub(crate) fn alone<T>(act: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    let _counted = Counted::in_alone()?;
    off_the_workers(|| in_turn(act))
}

/// Waits, without a thread, until all calls that came before have let go of what this gives, for a
/// caller that then goes on to [`alone`]. So of the [`AT_ONCE`] places there these take one, and
/// leave the others to the calls that cannot wait. It is [`io::ErrorKind::TimedOut`] when the turn
/// has not come `within` that time. Dropping the future gives the place in the line up.
pub(crate) async fn in_line(within: Duration) -> io::Result<tokio::sync::MutexGuard<'static, ()>> {
    with_deadline("child.line", within, LINE.lock()).await.map_err(|_late| {
        let why = "the children that were to start before it have not finished starting";
        io::Error::new(io::ErrorKind::TimedOut, why)
    })
}

/// Runs `act` [`alone`], as the last thing that does until [`from_now_on`]: every later call fails,
/// and every child this process started before is one `act` can see.
pub(super) fn the_last<T>(act: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    alone(|| {
        turn().over = true;
        act()
    })
}

/// Lets children start, in a process whose earlier run was over.
pub(super) fn from_now_on() {
    turn().over = false;
}

/// One of the calls in [`alone`], counted while it lives.
struct Counted;

impl Counted {
    fn in_alone() -> io::Result<Self> {
        let more = IN_ALONE.fetch_add(1, Ordering::AcqRel) < AT_ONCE;
        let counted = Self;
        if more {
            return Ok(counted);
        }
        let why = "too many children are waiting to start, behind one that has not finished";
        Err(io::Error::new(io::ErrorKind::ResourceBusy, why))
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        IN_ALONE.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Runs `blocks`, which may wait on its thread, with the tasks of the tokio worker it is called
/// on handed to another thread first, so a wait or a start that hangs holds only the task that
/// asked. A current-thread runtime has no other thread to hand them to.
fn off_the_workers<T>(blocks: impl FnOnce() -> T) -> T {
    let many = Handle::try_current()
        .is_ok_and(|runtime| runtime.runtime_flavor() == RuntimeFlavor::MultiThread);
    if many { tokio::task::block_in_place(blocks) } else { blocks() }
}

/// [`alone`] on the thread it is called on. Its waits share one deadline.
fn in_turn<T>(act: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    #[cfg(test)]
    ASKED.fetch_add(1, Ordering::Relaxed);
    let by = clock::system()
        .mono()
        .0
        .saturating_add(num::saturating_u64_from_u128(TURN_WITHIN.as_nanos()));
    let left = || Duration::from_nanos(by.saturating_sub(clock::system().mono().0));
    let mut now = turn();
    loop {
        let late;
        (now, late) = wait_while(now, left(), |turn| turn.taken);
        if late {
            let why = "a child that was started earlier has not finished starting";
            return Err(io::Error::new(io::ErrorKind::TimedOut, why));
        }
        if now.kept_out.is_empty() {
            break;
        }
        #[cfg(test)]
        GIVING_WAY.fetch_add(1, Ordering::Relaxed);
        let late;
        let within = GIVES_WAY.min(left());
        (now, late) = wait_while(now, within, |turn| !turn.taken && !turn.kept_out.is_empty());
        if late {
            break;
        }
    }
    if now.over {
        return Err(io::Error::other("this run of Eileen is over, so it starts nothing more"));
    }
    now.taken = true;
    drop(now);
    let _over = Over;
    act()
}

/// Takes the turn, or frees it, in place of a start, and tells those waiting for it.
#[cfg(test)]
pub(crate) fn hold_turn(taken: bool) {
    turn().taken = taken;
    FREE.notify_all();
}

/// Ends the turn, however what ran in it ended.
struct Over;

impl Drop for Over {
    fn drop(&mut self) {
        let mut now = turn();
        now.taken = false;
        let kept_out = now.kept_out.clone();
        drop(now);
        FREE.notify_all();
        kept_out.into_values().for_each(Waker::wake);
    }
}

/// The number of one [`accept`], which is kept out no longer than it lives.
struct Number(u64);

impl Drop for Number {
    fn drop(&mut self) {
        turn().lets_in(self.0);
    }
}

/// What `poll`, a listener's `poll_accept`, gives once it is ready, polled only while no child
/// starts. `poll` must not block, nor start a child: a start waits for it.
pub(crate) async fn accept<T>(mut poll: impl FnMut(&mut Context<'_>) -> Poll<T>) -> T {
    static ACCEPTS: AtomicU64 = AtomicU64::new(0);
    let number = Number(ACCEPTS.fetch_add(1, Ordering::Relaxed));
    poll_fn(|cx| {
        let mut now = turn();
        if now.taken {
            now.kept_out.insert(number.0, cx.waker().clone());
            return Poll::Pending;
        }
        now.lets_in(number.0);
        // Held while it polls: no child starts until the connection it gives closes on exec.
        let ready = poll(cx);
        drop(now);
        ready
    })
    .await
}
