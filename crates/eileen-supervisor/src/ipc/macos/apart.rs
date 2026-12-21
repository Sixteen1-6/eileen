//! Keeps a child from inheriting a socket that is not marked to close on exec yet.
//!
//! macOS has no `SOCK_CLOEXEC` and no `accept4`: a socket exists before it can be marked, and a
//! child that another thread starts in between keeps a copy of it for its whole life. Of a
//! connection just accepted, that copy is an end the child can read and write, and one its
//! client never sees close. Of a socket about to listen, it takes the server's clients.
//!
//! So one lock keeps the two apart: a child starts [`alone`], and a socket is made and marked
//! while none starts. It is the whole process's, since a new child copies every descriptor the
//! process has, whoever opened it. An [`accept`] holds it for one poll, never across an await.
//!
//! What was measured, on macOS 27.2.1 (arm64), with two other processes connecting without a
//! pause while 4000 children started: 42 and 49 children held an accepted connection without the
//! lock, and none did with it. `posix_spawn` took under 1 ms at most, even for a program of 32 MB
//! that had never run, so an accept waits about that long, on its runtime thread. It queues for
//! the lock rather than trying it again and again: against 16 tasks that start children without
//! a pause it waited 4 ms at most, where one that only tried was kept out for the whole run. A
//! program on a file system that has stopped answering holds up the accepts with whoever starts
//! it.
//!
//! # Prior art
//!
//! - Go's `syscall.ForkLock` (`src/syscall/exec_unix.go`, 0066243b) is this lock, but its accept
//!   on macOS goes without it (`src/internal/poll/sys_cloexec.go`), as a listener there may
//!   block. None here does, so an accept is covered too.
//! - Chromium (`base/process/launch_mac.cc`, 8ea731f8) and libuv (`src/unix/process.c`,
//!   a60e2b55) start a child with `POSIX_SPAWN_CLOEXEC_DEFAULT`, which gives it the descriptors
//!   named for it and no other. That needs no lock, and is what to use once Rust's `Command`
//!   can ask for it; that of 1.99 cannot.

use std::future::poll_fn;
use std::sync::{PoisonError, RwLock};
use std::task::{Context, Poll};

/// Held for writing by [`alone`], and for reading by an accept while it polls.
pub(crate) static STARTING: RwLock<()> = RwLock::new(());

/// How often [`accept`] polled, by which a test tells that a server's accepts go through it.
#[cfg(test)]
pub(crate) static POLLS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Runs `act`, which starts a child, or makes a socket and marks it, while nothing else in this
/// process does either.
pub(crate) fn alone<T>(act: impl FnOnce() -> T) -> T {
    let _alone = STARTING.write().unwrap_or_else(PoisonError::into_inner);
    act()
}

/// What `poll`, a listener's `poll_accept`, gives once it is ready, polled only while no child
/// starts. `poll` must not block, since a start waits for it.
pub(crate) async fn accept<T>(mut poll: impl FnMut(&mut Context<'_>) -> Poll<T>) -> T {
    poll_fn(|cx| {
        let _none_starts = STARTING.read().unwrap_or_else(PoisonError::into_inner);
        #[cfg(test)]
        POLLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        poll(cx)
    })
    .await
}
