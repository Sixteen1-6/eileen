//! The Mac's own check of the person, Touch ID or the account's password, behind
//! `eileen_platform::PersonCheck` (BUILD.md sections 2.5 and 3.4, decision D108).
//!
//! # From a question to its answer
//!
//! `ask` takes the one place that this process has for an open question, and looks, without a
//! window, whether the person can be asked and by which policy. It makes an `LAContext` for this
//! question alone and starts its evaluation, which brings up the window and returns at once. The
//! framework calls a block with the outcome, which keeps it with the time it came and wakes `ask`.
//! Whatever comes first ends the question: the outcome, `take_back` or the deadline. Then
//! `invalidate` takes the window away, the place is free again, and an outcome that came in time
//! is the answer. An outcome has only its own question to go to, so one that comes late, or never,
//! changes nothing for the next.
//!
//! # Threads
//!
//! Nothing here starts a thread or needs a run loop: the window belongs to another process, and
//! the framework calls the block on a queue of its own. `ask` waits for up to two minutes, so it
//! belongs on a thread that may block, never on `AppKit`'s main thread or an async worker.
//! `can_ask` waits too, for some milliseconds as a rule. `take_back` waits for nothing and may come
//! from any thread.
//!
//! One wait has no deadline: `LAContext`'s `init` calls the system's service and waits for it (read
//! in macOS 27.2.1; it took 1 to 14 ms). If that service hangs, so does `ask`, and so do the Mac's
//! own password windows.
//!
//! # Looking without a window
//!
//! An evaluation that may not interact fails with `notInteractive` where the person can be asked,
//! and with the reason where not, as Apple's own `pam_tid` uses it. `canEvaluatePolicy` does the
//! same inside, but gives its caller no deadline. Neither sees a locked screen, or another user's
//! session in front: there the real evaluation fails with that same `notInteractive`, and `ask`
//! refuses. That was read in the framework and is still to be tried (docs/MACOS.md section 9). A
//! session without a screen, as over SSH, is known from the process's audit session.
//!
//! # The finger alone
//!
//! `CheckBy::Finger` falls back to the usual question only before a window, and only where nobody
//! has a finger to give. A sensor that is locked, or whose keyboard is disconnected, refuses,
//! because any program can bring that about. Whoever knows the password can still remove the
//! fingers first, as `bioutil -p` does once it has it (read, not tried), and then gets the usual
//! question.
//!
//! # Prior art
//!
//! - robius-authentication (`crates/authentication/src/sys/apple.rs` at `f5dec091`) also makes a
//!   context for each question. It never calls `invalidate`, so a question cannot be taken back
//!   and has no deadline, and it leaves the reuse duration as it is.
//! - Secretive (`SecretAgentKit/AuthenticationHandler.swift` at `4a543993`) takes a question back
//!   with `invalidate` and keeps one open at a time, by looking every 100 ms. It has no deadline,
//!   makes every failure a no, and lets a context that passed answer for a while, on purpose.
//! - Bitwarden (`desktop_native/objc/.../user_verification.m` at `6fdd01bf`) calls three ways to
//!   be cancelled one, and nothing holds the context until the reply, which Apple asks for.
//!
//! Here a pass counts for one question only, a question ends in time also when no reply comes, a
//! failure keeps its meaning, and the tests run the real framework without a window.

use std::fmt;
use std::mem;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::ids::MonoTime;
use eileen_platform::{
    CheckAnswer, CheckBy, CheckQuestion, CheckWords, Deadline, LONGEST_CHECK, PersonCheck,
    PlatformError,
};
use eileen_stdx::clock::{self, Clock};
use eileen_stdx::num;

use crate::ffi;

#[cfg(test)]
mod tests;

/// How long the framework has to say whether the person can be asked, and to let go of a question
/// that is over. A Mac busy with builds (a load of 860) took 1 s for five evaluations.
const PATIENCE: Duration = Duration::from_secs(5);

/// What a question takes as a yes, in the framework's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Policy {
    /// `LAPolicyDeviceOwnerAuthenticationWithBiometrics`: a finger.
    Finger,
    /// `LAPolicyDeviceOwnerAuthentication`: a finger, an Apple Watch or the account's password.
    Owner,
}

/// Whether an evaluation may bring up the system's window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shows {
    /// It may not, and fails where it would have to.
    Nothing,
    /// It may.
    Window,
}

/// What became of an evaluation: `Ok` where the person passed the check.
pub(crate) type Outcome = Result<(), Fault>;

/// Why an evaluation did not pass: the code of its `NSError`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// A code of `LocalAuthentication`'s own, listed in `LAError.h` or not.
    Check(i64),
    /// A code of anything else, or 0 for no error at all.
    Other(i64),
}

/// What hears an evaluation's outcome, on any thread, and perhaps before the call that brings it
/// about returns.
pub(crate) type Reply = Box<dyn Fn(Outcome) + Send + Sync>;

/// One `LAContext`, for one evaluation.
pub(crate) trait Evaluation {
    /// Starts the evaluation and returns at once.
    fn start(&self, words: &CheckWords, reply: Reply);
    /// Ends it, and takes its window away. A context that passed is of no use to another question
    /// after this.
    fn end(&self);
}

/// `LocalAuthentication`, or a test in its place.
trait Framework: Send + Sync {
    /// Whether this process belongs to a session that has the screen.
    fn has_screen(&self) -> bool;
    /// A context of its own for one evaluation, or `None` where there is no such framework.
    fn context(&self, policy: Policy, shows: Shows) -> Option<Box<dyn Evaluation>>;
}

struct LocalAuthentication;

impl Framework for LocalAuthentication {
    fn has_screen(&self) -> bool {
        ffi::has_screen()
    }

    fn context(&self, policy: Policy, shows: Shows) -> Option<Box<dyn Evaluation>> {
        let context = ffi::Context::new(policy, shows)?;
        Some(Box::new(context))
    }
}

/// The codes of `LAError.h` that this module tells apart.
mod code {
    pub(super) const AUTHENTICATION_FAILED: i64 = -1;
    pub(super) const USER_CANCEL: i64 = -2;
    pub(super) const USER_FALLBACK: i64 = -3;
    pub(super) const SYSTEM_CANCEL: i64 = -4;
    pub(super) const PASSCODE_NOT_SET: i64 = -5;
    pub(super) const BIOMETRY_NOT_AVAILABLE: i64 = -6;
    pub(super) const BIOMETRY_NOT_ENROLLED: i64 = -7;
    pub(super) const BIOMETRY_LOCKOUT: i64 = -8;
    pub(super) const APP_CANCEL: i64 = -9;
    pub(super) const INVALID_CONTEXT: i64 = -10;
    pub(super) const BIOMETRY_NOT_PAIRED: i64 = -12;
    pub(super) const BIOMETRY_DISCONNECTED: i64 = -13;
    pub(super) const NOT_INTERACTIVE: i64 = -1004;
}

/// A refusal of the check, which says what the person can do about it where they can.
const fn refused(reason: &'static str) -> PlatformError {
    PlatformError::Refused { what: "the check of the person", reason }
}

const NO_SCREEN: PlatformError =
    refused("this program runs where nobody sees its windows, as over SSH");

/// What an outcome means for the question. Only a pass is a yes, and only the person's cancel, the
/// button that says no, is a no.
const fn answer(outcome: Outcome) -> Result<CheckAnswer, PlatformError> {
    let fault = match outcome {
        Ok(()) => return Ok(CheckAnswer::Allowed),
        Err(fault) => fault,
    };
    match fault {
        Fault::Check(code::USER_CANCEL) => Ok(CheckAnswer::Denied),
        Fault::Check(code::AUTHENTICATION_FAILED) => Ok(CheckAnswer::NotRecognized),
        Fault::Check(
            code::SYSTEM_CANCEL | code::APP_CANCEL | code::INVALID_CONTEXT | code::USER_FALLBACK,
        ) => Ok(CheckAnswer::Closed),
        Fault::Check(_) | Fault::Other(_) => Err(why(fault)),
    }
}

/// Why the person was not asked, or could not answer.
const fn why(fault: Fault) -> PlatformError {
    match fault {
        Fault::Check(code::PASSCODE_NOT_SET) => {
            refused("this account has no password, and System Settings can give it one")
        }
        Fault::Check(code::BIOMETRY_LOCKOUT) => refused(
            "Touch ID is locked after too many tries: lock the screen, unlock it with the \
             password, then ask again",
        ),
        Fault::Check(code::BIOMETRY_DISCONNECTED) => {
            refused("the keyboard with Touch ID is not connected: connect it, then ask again")
        }
        Fault::Check(
            code::BIOMETRY_NOT_AVAILABLE | code::BIOMETRY_NOT_ENROLLED | code::BIOMETRY_NOT_PAIRED,
        ) => refused("Touch ID cannot be used now"),
        Fault::Check(code::NOT_INTERACTIVE) => {
            refused("nobody would see its window: the screen is locked, or another user has it")
        }
        Fault::Check(code) | Fault::Other(code) => {
            PlatformError::Os { call: "evaluatePolicy", code }
        }
    }
}

/// Asks the person at this Mac through `LocalAuthentication`. A program that is no app is named
/// in the window by its file, and an app by its bundle.
///
/// The desktop server's lock file (`person-check.lock`) is not taken here: whoever asks holds it.
#[derive(Clone)]
pub struct MacPersonCheck {
    desk: Arc<Desk>,
}

/// What every question of a process shares.
struct Desk {
    framework: Box<dyn Framework>,
    clock: Arc<dyn Clock>,
    /// Whether a question is open.
    taken: AtomicBool,
    patience: Duration,
}

impl MacPersonCheck {
    /// The check of this Mac. All of a process's are one, since one question is open at a time.
    #[must_use]
    pub fn system() -> Self {
        static DESK: LazyLock<Arc<Desk>> = LazyLock::new(|| {
            let clock = Arc::new(*clock::system());
            Arc::new(Desk::new(Box::new(LocalAuthentication), clock, PATIENCE))
        });
        Self { desk: Arc::clone(&DESK) }
    }
}

impl fmt::Debug for MacPersonCheck {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let open = self.desk.taken.load(Ordering::SeqCst);
        f.debug_struct("MacPersonCheck").field("open", &open).finish_non_exhaustive()
    }
}

impl PersonCheck for MacPersonCheck {
    fn can_ask(&self) -> Result<(), PlatformError> {
        let desk = &self.desk;
        desk.policy(CheckBy::Person, desk.after(desk.patience)).map(drop)
    }

    fn question(&self, words: CheckWords, by: CheckBy) -> Arc<dyn CheckQuestion> {
        let (desk, line) = (Arc::clone(&self.desk), Arc::default());
        Arc::new(Question { desk, words, by, line })
    }
}

impl Desk {
    fn new(framework: Box<dyn Framework>, clock: Arc<dyn Clock>, patience: Duration) -> Self {
        Self { framework, clock, taken: AtomicBool::new(false), patience }
    }

    /// By which policy this yes can be asked for now, or why nobody can be asked, known by `end`.
    fn policy(&self, by: CheckBy, end: MonoTime) -> Result<Policy, PlatformError> {
        if !self.framework.has_screen() {
            return Err(NO_SCREEN);
        }
        if by == CheckBy::Finger {
            match self.look(Policy::Finger, end)? {
                Ok(()) => return Ok(Policy::Finger),
                // Nobody has a finger to give here, so it is the usual question.
                Err(Fault::Check(
                    code::BIOMETRY_NOT_AVAILABLE
                    | code::BIOMETRY_NOT_ENROLLED
                    | code::BIOMETRY_NOT_PAIRED,
                )) => {}
                // Locked, or its keyboard switched off: a program can bring either about, and the
                // password must not become the way in by that.
                Err(fault) => return Err(why(fault)),
            }
        }
        self.look(Policy::Owner, end)?.map(|()| Policy::Owner).map_err(why)
    }

    /// Whether an evaluation by this policy could be passed now, from one that shows nothing.
    fn look(&self, policy: Policy, end: MonoTime) -> Result<Outcome, PlatformError> {
        let context = self.context(policy, Shows::Nothing)?;
        let line = Arc::new(Line::default());
        context.start(&CheckWords::new("ask you something")?, line.reply(&self.clock));
        let came = line.wait(self.until(end).min(self.patience), |_| false);
        context.end();
        match came {
            // It would need its window, so there is one to show.
            Some((Err(Fault::Check(code::NOT_INTERACTIVE)), _)) => Ok(Ok(())),
            Some((outcome, _)) => Ok(outcome),
            None => Err(PlatformError::DeadlineExceeded { call: "evaluatePolicy" }),
        }
    }

    fn context(&self, policy: Policy, shows: Shows) -> Result<Box<dyn Evaluation>, PlatformError> {
        let missing = PlatformError::Unavailable { what: "the check of the person" };
        self.framework.context(policy, shows).ok_or(missing)
    }

    /// The time on the clock when `time` has passed.
    fn after(&self, time: Duration) -> MonoTime {
        let nanos = num::saturating_u64_from_u128(time.as_nanos());
        MonoTime(self.clock.mono().0.saturating_add(nanos))
    }

    /// How long it is until `end`.
    fn until(&self, end: MonoTime) -> Duration {
        Duration::from_nanos(end.0.saturating_sub(self.clock.mono().0))
    }
}

/// The place of the open question, free again when this goes.
struct Place<'a>(&'a AtomicBool);

impl<'a> Place<'a> {
    fn take(taken: &'a AtomicBool) -> Option<Self> {
        // Made only where it was free, since one that goes frees it.
        (!taken.swap(true, Ordering::SeqCst)).then(|| Self(taken))
    }
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// What the thread that asks, whoever takes the question back and the framework's block share.
/// Nothing calls the framework while it holds the lock, because the block may come on that thread.
#[derive(Default)]
struct Line {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    /// The framework has it, so it is not asked again.
    asked: bool,
    taken_back: bool,
    /// The outcome and when it came.
    came: Option<(Outcome, MonoTime)>,
}

impl Line {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the framework may have it now: it was neither asked nor taken back yet.
    fn opens(&self) -> bool {
        let mut state = self.lock();
        !mem::replace(&mut state.asked, true) && !state.taken_back
    }

    /// The outcome, as soon as it is there. `None` after `limit`, or when `stop` says so.
    fn wait(&self, limit: Duration, stop: fn(&State) -> bool) -> Option<(Outcome, MonoTime)> {
        let waits = |state: &mut State| state.came.is_none() && !stop(state);
        let waited = self.changed.wait_timeout_while(self.lock(), limit, waits);
        waited.unwrap_or_else(PoisonError::into_inner).0.came
    }

    /// What the framework is to call with the outcome.
    fn reply(self: &Arc<Self>, clock: &Arc<dyn Clock>) -> Reply {
        let (line, clock) = (Arc::clone(self), Arc::clone(clock));
        Box::new(move |outcome| {
            let at = clock.mono();
            line.lock().came.get_or_insert((outcome, at));
            line.changed.notify_all();
        })
    }
}

struct Question {
    desk: Arc<Desk>,
    words: CheckWords,
    by: CheckBy,
    line: Arc<Line>,
}

impl Question {
    /// Shows the window, once, and waits for what comes first.
    fn show(&self, end: MonoTime) -> Result<CheckAnswer, PlatformError> {
        let (desk, line) = (&self.desk, &self.line);
        let Some(_place) = Place::take(&desk.taken) else {
            return Ok(CheckAnswer::Busy);
        };
        let context = desk.context(desk.policy(self.by, end)?, Shows::Window)?;
        if !line.opens() {
            return Ok(CheckAnswer::Closed);
        }
        context.start(&self.words, line.reply(&desk.clock));
        let came = line.wait(desk.until(end), |state| state.taken_back);
        context.end();
        // The framework lets go of this question before the next one has the place.
        line.wait(desk.patience, |_| false);
        match came {
            Some((outcome, at)) if at < end => answer(outcome),
            Some(_) | None => Err(PlatformError::DeadlineExceeded { call: "ask" }),
        }
    }
}

impl CheckQuestion for Question {
    fn ask(&self, deadline: Deadline) -> Result<CheckAnswer, PlatformError> {
        let end = self.desk.after(deadline.min(LONGEST_CHECK).budget());
        if self.line.lock().asked {
            return Ok(CheckAnswer::Closed);
        }
        let answer = self.show(end);
        if self.line.lock().taken_back { Ok(CheckAnswer::Closed) } else { answer }
    }

    fn take_back(&self) {
        self.line.lock().taken_back = true;
        self.line.changed.notify_all();
    }
}
