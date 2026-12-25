//! Scheduling quality of service (section 2.1 rule 6): what Eileen keeps running is opted out of
//! `EcoQoS` execution-speed throttling (with it one Kokoro run took 27.8 s instead of 2.4 s), and
//! audio threads register with MMCSS.
//!
//! [`spawn`](crate::spawn) opts a sidecar out before its first instruction, and
//! [`spawn_detached`](crate::spawn_detached) the guard, so neither can forget it. A process that
//! something else starts calls [`opt_out_of_ecoqos`] itself: the core, a Mesh node, the shim, and
//! a command a person runs that speaks or listens. Agent sessions and tools are left to Windows.

use std::fmt;
use std::marker::PhantomData;
#[cfg(windows)]
use std::os::windows::io::BorrowedHandle;

#[cfg(windows)]
use eileen_trace::names;

/// A quality-of-service call failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{call} failed: {detail}")]
pub struct QosError {
    /// The Win32 call.
    pub call: &'static str,
    /// The OS's message.
    pub detail: String,
}

/// Opts this process out of `EcoQoS` execution-speed throttling. Off Windows it does nothing.
#[cfg_attr(
    not(windows),
    expect(
        clippy::missing_const_for_fn,
        clippy::unnecessary_wraps,
        reason = "the signature is the Windows one; off Windows there is nothing to opt out of"
    )
)]
pub fn opt_out_of_ecoqos() -> Result<(), QosError> {
    #[cfg(windows)]
    {
        crate::ffi::opt_out_of_ecoqos()
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

/// Opts the child `name` out, which goes on when Windows refuses it.
#[cfg(windows)]
pub(crate) fn opt_child_out(name: &'static str, process: BorrowedHandle<'_>) {
    if let Err(error) = crate::ffi::opt_out(process) {
        tracing::warn!(name: names::QOS_REFUSED, child = name, error = %error);
    }
}

/// Whether Windows may not slow the process `pid` down as one in the background, because it is
/// opted out. Off Windows always, since nothing is slowed down that way.
///
/// # Errors
///
/// When there is no such process, and on a Windows before 11 22H2, which does not say.
#[cfg_attr(
    not(windows),
    expect(
        unused_variables,
        clippy::missing_const_for_fn,
        clippy::unnecessary_wraps,
        reason = "the signature is the Windows one; off Windows there is nothing to ask"
    )
)]
pub fn is_opted_out(pid: u32) -> Result<bool, QosError> {
    #[cfg(windows)]
    {
        crate::ffi::is_opted_out(pid)
    }
    #[cfg(not(windows))]
    {
        Ok(true)
    }
}

/// The calling thread's MMCSS registration; dropping it reverts the thread.
///
/// Not `Send` on any OS: MMCSS must be reverted on the thread that joined it, and the marker
/// keeps Linux to the Windows rule, so code that moves a boost to another thread fails on the
/// Linux lane as it would on Windows.
pub struct AudioBoost {
    #[cfg(windows)]
    _handle: crate::ffi::MmcssHandle,
    task: &'static str,
    _thread_bound: PhantomData<*const ()>,
}

impl fmt::Debug for AudioBoost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioBoost").field("task", &self.task).finish_non_exhaustive()
    }
}

impl AudioBoost {
    /// The MMCSS task the thread joined.
    #[must_use]
    pub const fn task(&self) -> &'static str {
        self.task
    }
}

/// Registers the calling thread with MMCSS as `Pro Audio`. Off Windows it returns a boost
/// that does nothing.
#[cfg_attr(
    not(windows),
    expect(
        clippy::missing_const_for_fn,
        clippy::unnecessary_wraps,
        reason = "the signature is the Windows one; off Windows the boost does nothing"
    )
)]
pub fn boost_audio_thread() -> Result<AudioBoost, QosError> {
    const TASK: &str = "Pro Audio";
    #[cfg(windows)]
    {
        Ok(AudioBoost {
            _handle: crate::ffi::MmcssHandle::join(TASK)?,
            task: TASK,
            _thread_bound: PhantomData,
        })
    }
    #[cfg(not(windows))]
    {
        Ok(AudioBoost { task: TASK, _thread_bound: PhantomData })
    }
}

#[cfg(test)]
mod tests {
    use std::process::id;

    use super::{boost_audio_thread, is_opted_out, opt_out_of_ecoqos};

    /// Each test has a process of its own, so nothing opted this one out before.
    #[test]
    fn a_process_is_opted_out_of_ecoqos_once_it_asked_to_be() {
        assert_eq!(is_opted_out(id()), Ok(cfg!(not(windows))), "Windows may slow it down");
        opt_out_of_ecoqos().unwrap();
        assert_eq!(is_opted_out(id()), Ok(true));
    }

    #[cfg(windows)]
    #[test]
    fn a_refusal_is_logged_and_changes_nothing() {
        use std::os::windows::io::AsHandle as _;

        // Who has it may only ask about the process.
        let asks = crate::ffi::peer::open_process(id()).unwrap();
        let ((), captured) = eileen_trace::test_support::capture(|| {
            super::opt_child_out("test.asks", asks.as_handle());
        });
        let refused = captured.events_named(eileen_trace::names::QOS_REFUSED);
        assert_eq!(refused.len(), 1, "it is logged");
        assert_eq!(is_opted_out(id()), Ok(false), "and it goes on as it was");
    }

    #[test]
    fn an_audio_boost_reverts_on_drop() {
        // Windows Server runners may have no audio service; a refusal must come back as a
        // typed error, and a boost must revert cleanly.
        match boost_audio_thread() {
            Ok(boost) => {
                assert_eq!(boost.task(), "Pro Audio", "task");
                // The boost reverts as this arm ends. Off Windows it holds nothing to drop, so
                // an explicit `drop` would fail `clippy::drop_non_drop` on the Linux lane.
            }
            Err(e) => assert_eq!(e.call, "AvSetMmThreadCharacteristicsW", "typed error: {e}"),
        }
    }
}
