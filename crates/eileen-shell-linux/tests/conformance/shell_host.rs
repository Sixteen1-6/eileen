//! The conformance suite of `ShellHost` (BUILD.md section 3.4; docs/LINUX.md section 6), for the
//! parts that the Linux desktop lane reaches on real services: toasts, keeping the session awake,
//! the session's lock state and the request to lock it. One case per rule of the trait's docs,
//! each named after its rule, generic over the trait and run on a [`ShellStage`], the place it runs
//! in. It names no type of any one OS and takes and gives plain data, so it moves to
//! `eileen-platform` unchanged, for every implementation to run.
//!
//! A case ends at the first step that breaks its rule or that its stage lacks. A stage whose
//! services answer in their own time waits for the state a step expects, with no timer of its
//! own: a state that never comes holds the case until the test harness's timeout.

use eileen_contracts::core_io::Toast;
use eileen_platform::ShellHost;

use super::verdict::{Lacks, Verdict, check, failed, verdict};

/// Where a case runs: the implementation, and the desktop's services around it, which the stage
/// reads, and drives as the session's own programs would.
pub trait ShellStage {
    /// The implementation under test.
    type Shell: ShellHost;

    /// The implementation.
    fn shell(&self) -> &Self::Shell;

    /// The title and body of the last toast the desktop's notification surface took, `None`
    /// before any. A stage whose surface reports in its own time waits for the next one.
    fn last_toast(&mut self) -> Result<Option<(String, String)>, Lacks>;

    /// How many of Eileen's power requests keep the system from sleeping. A stage whose service
    /// counts in its own time waits until it reads `settled`; one that reads at once answers what
    /// it reads.
    fn system_holds(&mut self, settled: u32) -> Result<u32, Lacks>;

    /// How many of Eileen's power requests keep the display on, as [`Self::system_holds`] counts.
    fn display_holds(&mut self, settled: u32) -> Result<u32, Lacks>;

    /// The session locks, or unlocks, as its screen locker does.
    fn session_locks(&mut self, locked: bool) -> Result<(), Lacks>;

    /// How many times the session has been asked to lock.
    fn lock_asks(&mut self) -> Result<u32, Lacks>;
}

/// How a stage counts holds: [`ShellStage::system_holds`] or [`ShellStage::display_holds`].
type Holds<S> = fn(&mut S, u32) -> Result<u32, Lacks>;

/// `toast`: "Shows a toast." The desktop's notification surface takes it, with its title and its
/// body.
pub fn toast_shows_the_toast<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let toast = Toast {
            title: "Build finished".to_owned(),
            body: "All 12 tests passed".to_owned(),
            job: None,
        };
        stage.shell().toast(&toast).map_err(failed("toast"))?;
        let shown = stage.last_toast()?;
        let sent = (toast.title, toast.body);
        check(shown.as_ref() == Some(&sent), || format!("the surface took {shown:?}, not {sent:?}"))
    })
}

/// `keep_awake`: "a display-required and system-required power request", which `PowerRequest`
/// releases when it drops. The system does not sleep while it lives, and may once it drops.
pub fn keep_awake_holds_the_system_until_the_request_drops<S: ShellStage>(
    stage: &mut S,
) -> Verdict {
    held_until_dropped(stage, S::system_holds, "system holds")
}

/// `keep_awake`, display required: the display stays on while the request lives, and may turn
/// off once it drops.
pub fn keep_awake_holds_the_display_until_the_request_drops<S: ShellStage>(
    stage: &mut S,
) -> Verdict {
    held_until_dropped(stage, S::display_holds, "display holds")
}

/// `PowerRequest`: dropping it "releases the request", that one: a request taken beside it holds
/// on.
pub fn dropping_a_power_request_releases_it_alone<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let first = stage.shell().keep_awake().map_err(failed("keep_awake"))?;
        let second = stage.shell().keep_awake().map_err(failed("keep_awake"))?;
        holding(stage, S::system_holds, 2, "system holds with two requests")?;
        drop(first);
        holding(stage, S::system_holds, 1, "system holds once the first dropped")?;
        drop(second);
        holding(stage, S::system_holds, 0, "system holds once both dropped")
    })
}

/// `session_locked`: "Whether the session is locked." It reads the session's state as the session
/// changes it, unlocked and locked.
pub fn session_locked_reads_the_session_lock_state<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        for locked in [false, true] {
            stage.session_locks(locked)?;
            let read = stage.shell().session_locked().map_err(failed("session_locked"))?;
            check(read == locked, || format!("a session locked {locked} read locked {read}"))?;
        }
        Ok(())
    })
}

/// `lock_workstation`: "Locks the workstation." The session is asked to lock, once for the call;
/// its screen locker does the locking.
pub fn lock_workstation_asks_the_session_to_lock<S: ShellStage>(stage: &mut S) -> Verdict {
    verdict(|| {
        let before = stage.lock_asks()?;
        stage.shell().lock_workstation().map_err(failed("lock_workstation"))?;
        let after = stage.lock_asks()?;
        check(after == before + 1, || format!("{before} lock requests, then {after}"))
    })
}

/// The hold case's steps: none held, one while a request lives, none once it drops.
fn held_until_dropped<S: ShellStage>(stage: &mut S, holds: Holds<S>, what: &str) -> Verdict {
    verdict(|| {
        holding(stage, holds, 0, &format!("{what} before any request"))?;
        let request = stage.shell().keep_awake().map_err(failed("keep_awake"))?;
        holding(stage, holds, 1, &format!("{what} while the request lives"))?;
        drop(request);
        holding(stage, holds, 0, &format!("{what} once the request dropped"))
    })
}

/// A step that holds when the stage counts `expected` holds.
fn holding<S: ShellStage>(
    stage: &mut S,
    holds: Holds<S>,
    expected: u32,
    what: &str,
) -> Result<(), Verdict> {
    let counted = holds(stage, expected)?;
    check(counted == expected, || format!("{counted} {what}, not {expected}"))
}
