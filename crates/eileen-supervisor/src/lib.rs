//! How Eileen starts every child process (BUILD.md section 2.1): supervised in a kill-on-close
//! Job Object with no console window and stderr into tracing ([`spawn`]), the guard's detached
//! spawn ([`spawn_detached`]), deadlines, heartbeats and bounded restarts ([`watch`]), what keeps
//! Windows from slowing Eileen down ([`qos`]), and the pipes ([`ipc`]).
//!
//! # Owns
//!
//! - The one `Command::new` for every child of the running product, and how it is wrapped (on
//!   Linux, LINUX.md section 5: own session, parent-death signal, tree and group kills).
//! - [`spawn_detached`] for `eileen-guard.exe`: `CREATE_BREAKAWAY_FROM_JOB`, null handles;
//!   [`run_in_place`], for a command that is only another program's name; and `user_launch`, which
//!   has macOS open an app for the user. That one is in no job of Eileen's (`tests::user_launch`).
//! - [`watch`] (deadlines, heartbeats, backoff), [`qos`] (`EcoQoS`, MMCSS), [`files`], [`ipc`].
//!
//! # Does not own
//!
//! - The guard (`eileen-guard`), cargo (`eileen-buildguard`), worker flags (`eileen-harness`).
//!
//! # Invariants
//!
//! - Killing a child's own Job Object kills its grandchildren, and it leaves [`ipc::Jobs`] when
//!   the [`Child`] drops (`tests::killing_the_job_kills_the_grandchild`, `tests::jobs`).
//! - [`spawn`] forwards stderr at once, holding no runtime thread, so a full pipe never blocks a
//!   child (`tests::a_chatty_child_exits_*`, `tests::a_quiet_child_leaves_the_blocking_pool_free`);
//!   it survives bytes that are not UTF-8 and keeps at most [`MAX_STDERR_LINE`] bytes of a line
//!   (`tests::hostile_stderr_keeps_forwarding_with_lines_cut`).
//! - On Linux and macOS a child leads its own session, with no terminal to type into, and its
//!   group dies on a drop or kill while unreaped; on Linux before every reap, on `wait`, a reaping
//!   `try_wait` and with its spawner, from any thread, ending first what runs below it in any
//!   session. A Claude session runs ten nice steps down, idle I/O (`tests::linux`, `tests::macos`).
//! - The detached spawn outlives its parent (on Windows) and is reaped once it exits (on Unix):
//!   `tests::the_guard_spawn_outlives_its_parent` and `tests::linux::the_guard_spawn_is_reaped`.
//! - A failing child restarts at most `max_restarts` times per window
//!   (`watch::tests::restarts_back_off_and_give_up_inside_the_window`).
//! - Unsafe code only in the private `ffi` module (`src/ffi/linux.rs` on Linux,
//!   `src/ffi/macos.rs` on macOS), one operation per block (the `undocumented_unsafe_blocks` and
//!   `multiple_unsafe_ops_per_block` lints, and check 10).
//! - A child's stderr reaches the log files only as length and hash, in `pii.line` (test
//!   `tests::stderr_lines_become_child_stderr_events`), and a [`ChildSpec`]'s `Debug` names its
//!   environment without the values (`tests::a_spec_never_shows_its_environment_values_in_debug`).
//!
//! # Boundaries
//!
//! - Called by `eileen-runtime`, `eileen-harness`, `eileen-cli`, `eileen-scenarios`, the sidecars.
//! - May depend on `eileen-contracts` (job keys), `eileen-rt`, `eileen-stdx`, `eileen-trace`,
//!   `process-wrap`, `thiserror`, `tokio` (`net`), `tracing`; `windows`; `rustix`; `libc` on Linux.
//! - Wire types: none; the protocols on the pipes belong to their crates.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-supervisor`.
//! - Layers: unit and property tests for the watch logic and Linux's `/proc` parsers; process
//!   tests that run the test binary again as a helper child (Job Objects on Windows, sessions,
//!   groups and parent death on Linux, stderr on every OS, real pipes and sockets for `ipc`).
//! - A bug here starts as an orphaned process after Eileen exits, or a restart storm.
//!
//! # Traps
//!
//! - A [`Child`] kills its tree when dropped (its Job Object, on Unix its process group, on Linux
//!   up to 256 processes below it, holding the thread 100 ms at most): keep it while needed.
//! - On Linux [`Child::wait`] kills what is left of the group once the child exits; descendants in
//!   others outlive that, or a crash. A set-user-ID program loses its parent-death signal.
//! - [`spawn`] needs a tokio runtime with I/O (process driver, stderr task, Linux pidfd): with
//!   none it fails before the child starts, without I/O it panics or fails after (see [`spawn`]).
//!   A [`ChildSpec::raw_stderr`] caller must read stderr.
//! - On Linux nice counts only in a CPU cgroup or autogroup, idle I/O on some disks (`child.rs`).
//! - The detached spawn falls back to a plain spawn when the parent's job refuses breakaway
//!   ([`Detached::broke_away`] says which); its handles are null, so it cannot log to stderr.
//! - Paused-time tests need tokio's `test-util`, which is not in the workspace feature union.
//! - [`qos::AudioBoost`] is not `Send` on any OS: MMCSS is reverted on the thread that joined.
//!
//! # Logs and tracing
//!
//! - Emits `child.spawned`, `child.stderr` (the line in `pii.line`), `child.exited` and
//!   `deadline.passed`; `supervisor.restart` is of the runtime, which drives [`watch::Restarts`].
//!
//! # Do not change without a decision record
//!
//! - The one `#[expect]`ed `Command::new` and the flags every child gets (its own session, on
//!   Linux also its parent-death signal and the fork thread); the breakaway rule.

mod child;
mod detached;
#[cfg(windows)]
#[expect(unsafe_code, reason = "the Win32 calls for EcoQoS, MMCSS, pipes and process liveness")]
mod ffi;
#[cfg(target_os = "linux")]
#[expect(
    unsafe_code,
    reason = "a Linux child's setup between fork and exec, its pidfd, and its I/O priority in tests"
)]
#[path = "ffi/linux.rs"]
mod ffi;
#[cfg(target_os = "macos")]
#[expect(
    unsafe_code,
    reason = "a macOS child's setsid between fork and exec, and the libSystem calls that say who is at a connection's end"
)]
#[path = "ffi/macos.rs"]
mod ffi;
pub mod files;
#[cfg(target_os = "linux")]
#[doc(hidden)]
pub mod fuzz_entry;
mod in_place;
pub mod ipc;
#[cfg(target_os = "linux")]
mod linux;
pub mod qos;
#[cfg(test)]
mod tests;
#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
pub mod user_launch;
pub mod watch;

pub use child::{Child, ChildClass, ChildSpec, MAX_STDERR_LINE, spawn};
pub use detached::{Detached, spawn_detached};
pub use in_place::run_in_place;

/// Why a child could not be started.
#[derive(Debug, thiserror::Error)]
pub enum SupervisorError {
    /// The OS refused to start it.
    #[error("could not start {program}: {source}")]
    Spawn {
        /// The program.
        program: String,
        /// The OS's error.
        source: std::io::Error,
    },
}
