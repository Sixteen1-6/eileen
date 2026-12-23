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
//! - another start, and a socket to be made, waits on its thread for up to [`TURN_WITHIN`] and
//!   then fails, since what it could inherit or hand down cannot be ruled out;
//! - the thread that made the start is held, and only it.
//!
//! A wait for the turn and the start itself both block their thread, so on a tokio worker of a
//! multi-thread runtime [`alone`] first hands the worker's other tasks, its timers and accept
//! loops among them, to another thread (`tokio::task::block_in_place`). A stalled start then
//! costs the task that asked for it, and a start that waits costs its task up to 2 s; the
//! runtime keeps all its workers. On a current-thread runtime there is no other thread, and a
//! start blocks it as any blocking call does.
//!
//! Accepts that a start kept out go before the next start, or children started without a pause
//! would shut them out.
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
//! - Chromium (`base/process/launch_mac.cc`, 8ea731f8) and libuv (`src/unix/process.c`,
//!   a60e2b55) start a child with `POSIX_SPAWN_CLOEXEC_DEFAULT`, which gives it the descriptors
//!   named for it and no other. That needs no turns, and is what to use once Rust's `Command`
//!   can ask for it; that of 1.99 cannot.

use std::collections::BTreeMap;
use std::future::poll_fn;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use tokio::runtime::{Handle, RuntimeFlavor};

/// The longest [`alone`] waits for its turn, two thousand times what a start was seen to take.
const TURN_WITHIN: Duration = Duration::from_secs(2);

/// How long a start leaves the turn to the accepts an earlier one kept out. One that has not
/// polled by then waits for a thread, perhaps for the one the start is on.
const GIVES_WAY: Duration = Duration::from_millis(5);

/// Whose turn it is. An accept holds the lock while it polls.
pub(crate) static TURN: Mutex<Turn> = Mutex::new(Turn { taken: false, kept_out: BTreeMap::new() });

/// Told whenever a turn ends, and when the last accept that was kept out has polled.
static FREE: Condvar = Condvar::new();

/// How often [`alone`] was called, by which a test tells that a call waits in it.
#[cfg(test)]
pub(crate) static ASKED: AtomicU64 = AtomicU64::new(0);

/// What [`TURN`] guards.
#[derive(Debug)]
pub(crate) struct Turn {
    /// Whether something runs in [`alone`].
    pub(crate) taken: bool,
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
/// is not free within [`TURN_WITHIN`].
pub(crate) fn alone<T>(act: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    off_the_workers(|| in_turn(act))
}

/// Runs `blocks`, which may wait on its thread, with the tasks of the tokio worker it is called
/// on handed to another thread first, so a wait or a start that hangs holds only the task that
/// asked. A current-thread runtime has no other thread to hand them to.
fn off_the_workers<T>(blocks: impl FnOnce() -> T) -> T {
    let many = Handle::try_current()
        .is_ok_and(|runtime| runtime.runtime_flavor() == RuntimeFlavor::MultiThread);
    if many { tokio::task::block_in_place(blocks) } else { blocks() }
}

/// [`alone`] on the thread it is called on.
fn in_turn<T>(act: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    #[cfg(test)]
    ASKED.fetch_add(1, Ordering::Relaxed);
    let mut now = turn();
    loop {
        let late;
        (now, late) = wait_while(now, TURN_WITHIN, |turn| turn.taken);
        if late {
            let why = "a child that was started earlier has not finished starting";
            return Err(io::Error::new(io::ErrorKind::TimedOut, why));
        }
        if now.kept_out.is_empty() {
            break;
        }
        let late;
        (now, late) = wait_while(now, GIVES_WAY, |turn| !turn.taken && !turn.kept_out.is_empty());
        if late {
            break;
        }
    }
    now.taken = true;
    drop(now);
    let _over = Over;
    act()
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
