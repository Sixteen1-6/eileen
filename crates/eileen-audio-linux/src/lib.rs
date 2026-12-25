//! The core and speech processes' audio implementations on Linux, as `eileen-audio-win`'s on
//! Windows (BUILD.md section 3.4; docs/LINUX.md section 4): real-time audio threads through
//! `RealtimeKit`, and the default endpoints and streams on the audio server.
//!
//! # Owns
//!
//! - [`RealtimeKit`], the client of `rtkit-daemon` on the system bus: its limits ([`RtLimits`]),
//!   promoting a thread to real-time or high priority ([`RealtimePolicy`], [`Promoted`],
//!   [`Promotion`]) and the revert, which leaves a thread changed since ([`Changed`]), with
//!   [`ThreadId`], its [`Scheduling`] and the bound on the process's `RLIMIT_RTTIME`.
//! - [`LinuxAudioEndpoints`]: `AudioEndpoints`, on the D-Bus bridge and the audio server's client;
//!   and [`AudioThreads`], which registers a host's audio threads while the host goes on.
//! - [`CaptureStream`] and [`RenderStream`]: the default microphone, loopback and speakers as a
//!   host opens, starts and drops them, with [`Lost`], why it is to open one again.
//!
//! # Does not own
//!
//! - The hosts that keep a stream open (`eileen-audio`, WP4); the audio server's client.
//! - `SystemVolume`, which the desktop process serves (`eileen-desktop-linux`, not built yet).
//! - The bridge, the buses and [`DbusError`] (re-exported) are `eileen-dbus-linux`'s; the trait,
//!   `ThreadTicket` and `PlatformError` are `eileen-platform`'s (WP0).
//!
//! # Invariants
//!
//! - Linux only (`cfg(target_os = "linux")`): an empty library elsewhere, as `-win` crates are.
//! - It never raises a limit (the `RLIMIT_RTTIME` bound only lowers), and never asks for more than
//!   `RealtimeKit` grants: a priority capped at `MaxRealtimePriority`, a nice level floored at
//!   `MinNiceLevel`, the revert's included. The fallback never asks for a nice level above the
//!   thread's own, which would lower it, and a thread already real-time is asked nothing.
//! - Real-time comes only through `RealtimeKit`. It starts no process (a call may let the bus
//!   start `rtkit-daemon`), needs no elevation, and changes only the threads registered.
//! - A request that rtkit may still grant after its call gave up, past the bridge's deadline or
//!   the method timeout, or over a failed connection, is reverted behind it (after a failed
//!   connection, over a new one), and a ticket reverts its thread when it drops.
//!   The promoter keeps the bridge until it has reverted, so no handle's drop cuts that short.
//!
//! # Boundaries
//!
//! - May depend on `eileen-platform` (the trait), `eileen-contracts` (`Personal`),
//!   `eileen-dbus-linux` (the bridge, `DbusError`), `eileen-audioserver-linux` (the client),
//!   `eileen-stdx` (a call's clock), `rustix` (`gettid`, `getpriority`, `getrlimit`, `setrlimit`),
//!   `tokio` (the promoter's task, its channels), `tracing` and `zbus`. `eileen-audio` and
//!   `eileen-speech` may take it in their Linux tables (BUILD.md section 3.1). Wire types: none.
//!
//! # Testing
//!
//! - Fast command: `cargo nextest run -p eileen-audio-linux`.
//! - Layers: unit and property tests for the limits, the bound and the promoter's hand-over;
//!   `tests/it/` against a fake `RealtimeKit` on the private bus, which serves in order, checks the
//!   caller's `RLIMIT_RTTIME` and keeps rtkit 0.14's record of a thread, and a fake audio server;
//!   the `AudioEndpoints` suite (`tests/conformance/`) on both; the streams on the desktop lane's
//!   (`tests/session/`). Neither the lane nor WSL2 has rtkit: `chrt -p` on a desktop.
//!
//! # Traps
//!
//! - A registration blocks its caller for seconds at worst: a host leaves it to [`AudioThreads`].
//! - An open loopback may stay on its sink after a new default, and nothing says so (`streams`).
//! - The `RLIMIT_RTTIME` bound is process-wide and permanent, and children inherit it. A real-time
//!   thread that runs `RTTimeUSecMax` without blocking kills the process: a record stream rests.
//! - rtkit refuses calls past its per-user limits (25 threads; 25 calls in 20 s), a revert
//!   included, and so does rtkit 0.14 while a suspend is under way, after which it makes the
//!   thread real-time again. So does a suspend between a revert's two calls, or once a ticket
//!   leaves its thread at a negative nice level, the one it had or one set by whatever took it
//!   off real-time. A thread that ends with its ticket escapes them all: rtkit checks start times.
//! - A thread already real-time (registered twice, or made so by another library) is left as it is:
//!   rtkit has no call that puts a real-time policy back. Its policy is read from procfs before the
//!   request, after a grant (`SCHED_FIFO` under `--scheduling-policy=FIFO`) and at the revert; one
//!   unread errs toward acting, costing a rare real-time thread its policy, not every thread its
//!   priority. A change after the revert's read is undone, as is a nice level set while real-time.
//! - rtkit's canary demotes every real-time thread when the system starves, which no ticket sees.
//!   Under Flatpak the Realtime portal replaces rtkit (phase L3).
//!
//! # Logs and tracing
//!
//! - INFO: each thread [`AudioThreads`] raised and its priority, and why a revert left its thread
//!   ([`RealtimeKit::leave`]). WARN: the first of a process left at normal priority.
//!
//! # Do not change without a decision record
//!
//! - The `RLIMIT_RTTIME` bound, and that real-time comes only through `RealtimeKit`.

#![cfg(target_os = "linux")]
#![forbid(unsafe_code)]

mod audio_threads;
mod endpoints;
mod rtkit;
mod streams;
mod thread;

pub use audio_threads::{AudioThreads, Raised};
pub use eileen_dbus_linux::DbusError;
pub use endpoints::{LinuxAudioEndpoints, LinuxAudioSettings, REVERT_WAIT};
pub use rtkit::{Changed, Promoted, Promotion, RealtimeKit, RealtimePolicy, RtLimits};
pub use streams::{CaptureStream, Lost, RenderStream};
pub use thread::{Scheduling, ThreadId};
