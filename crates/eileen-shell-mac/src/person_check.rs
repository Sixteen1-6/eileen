//! The Mac's own check of the person, Touch ID or the account's password, behind
//! `eileen_platform::PersonCheck` (BUILD.md sections 2.5 and 3.4, decision D108).
//!
//! # From a question to its answer
//!
//! `ask` takes the one place that this process has for an open question, and a thread of its own
//! does the rest. It makes an `LAContext` for this question alone, hears from it whether the person
//! can be asked by which policy, and starts its evaluation, which brings up the window and returns
//! at once. The framework calls a block with the outcome, which keeps it with the time it came and
//! wakes the thread. Whatever comes first ends the question: the outcome, `take_back` or the
//! deadline. Then `invalidate` takes the window away, the place is free again, and an outcome that
//! came in time is the answer. An outcome has only its own question to go to, so one that comes
//! late, or never, changes nothing for the next.
//!
//! # Threads
//!
//! `ask` waits for up to two minutes, so it belongs on a thread that may block, never on `AppKit`'s
//! main thread or an async worker. `can_ask` waits too, for some milliseconds as a rule.
//! `take_back` waits for nothing and may come from any thread. Nothing needs a run loop: the
//! window belongs to another process, and the framework calls the block on a queue of its own.
//!
//! The framework is called on threads of this module's, because an `LAContext` that is made, set
//! up, looked at or ended waits for a service of the system's without a limit (read in macOS
//! 27.2.1, where making one took up to 14 ms), and a wait for another process has a deadline
//! (BUILD.md section 2.1). Past it the caller goes on and the thread is left behind with its place,
//! so a service that hangs keeps two threads at most, one for a question and one for a look. A
//! window that it leaves open counts for nothing, and once it is back, none comes up for a question
//! whose time is over.
//!
//! # Whether the person can be asked
//!
//! `canEvaluatePolicy` shows nothing. It does not see a locked screen, or another user's session in
//! front: there the evaluation itself fails with `notInteractive`, and `ask` refuses. That was read
//! in the framework and is still to be tried (docs/MACOS.md section 9). A session without a screen,
//! as over SSH, is known from the process's audit session.
//!
//! A look that the framework cancels gives no lasting reason, so `can_ask` says yes then, and `ask`
//! that it is busy, or refuses where it has to be a finger. Whether a question of another program's
//! that is open does that is still to be tried: by the framework's code it does not, and the later
//! of two questions closes the earlier (read in macOS 27.2.1).
//!
//! # The finger alone
//!
//! `CheckBy::Finger` becomes the usual question only before a window, and only where the framework
//! says that this computer has no sensor, none in a paired keyboard either, or that no finger is
//! enrolled. Every other reason refuses it, one that is not known here too, because somebody may
//! have brought it about to make the password the way in: the sensor is locked after too many
//! tries, its keyboard is disconnected, or the lid is closed.
//!
//! Under a closed lid the framework cancels the look for a finger. It does not say whether a
//! keyboard with a sensor is paired and only disconnected, and a question of the system's that goes
//! first, such as Apple Pay's, would have the same code (read, not tried). So the refusal says what
//! to do about either, the lid or the other question.
//!
//! One way round it stays: whoever knows the password can remove the fingers first, as
//! `bioutil -p` does once it has it (read, not tried), and then gets the usual question. Whether
//! removing a desktop Mac's keyboard in the Bluetooth settings is another is still to be tried
//! (docs/MACOS.md section 9).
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
//! Here a pass counts for one question only, a question ends in time also when its reply never
//! comes or the service hangs, a failure keeps its meaning, and the tests run the real framework
//! too, without its window.

use std::fmt;
use std::mem;
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use eileen_contracts::ids::MonoTime;
use eileen_platform::{
    CheckAnswer, CheckBy, CheckQuestion, CheckWords, Deadline, LONGEST_CHECK, PersonCheck,
    PlatformError,
};
use eileen_stdx::clock::{self, Clock};
use eileen_stdx::num;
use eileen_stdx::thread::spawn_named;

use crate::ffi::LocalAuthentication;

#[cfg(test)]
mod tests;

/// How long the framework may take beyond the time that a question is open.
#[derive(Debug, Clone, Copy)]
struct Patience {
    /// For its calls, which wait for a service.
    calls: Duration,
    /// For the reply of a question that is over, by which it lets go of it.
    reply: Duration,
}

/// A Mac busy with builds (a load of 860) took 1 s for five evaluations.
const PATIENCE: Patience =
    Patience { calls: Duration::from_secs(5), reply: Duration::from_secs(5) };

/// What a question takes as a yes, in the framework's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Policy {
    /// `LAPolicyDeviceOwnerAuthenticationWithBiometrics`: a finger.
    Finger,
    /// `LAPolicyDeviceOwnerAuthentication`: a finger, an Apple Watch or the account's password.
    Owner,
}

/// What became of an evaluation, `Ok` where the person passed the check, or whether one could be
/// passed now.
pub(crate) type Outcome = Result<(), Fault>;

/// Why an evaluation did not pass, or could not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// There is no such framework.
    Missing,
    /// This process belongs to no session that has the screen.
    NoScreen,
    /// The code of an `NSError` of `LocalAuthentication`'s, listed in `LAError.h` or not.
    Check(i64),
    /// The code of any other `NSError`, or 0 for no error at all.
    Other(i64),
}

/// What hears an evaluation's outcome, on any thread, and perhaps before the call that brings it
/// about returns.
pub(crate) type Reply = Box<dyn Fn(Outcome) + Send + Sync>;

/// One `LAContext`, for one evaluation.
pub(crate) trait Evaluation {
    /// Whether it could be passed now. It shows nothing.
    fn can_start(&self) -> Outcome;
    /// Starts it, which brings up its window, and returns at once.
    fn start(&self, words: &CheckWords, reply: Reply);
    /// Ends it, and takes its window away. A context that passed is of no use to another question
    /// after this.
    fn end(&self);
}

/// `LocalAuthentication`, or a test in its place.
pub(crate) trait Framework: Send + Sync {
    /// Whether this process belongs to a session that has the screen.
    fn has_screen(&self) -> bool;
    /// A context of its own for one evaluation, or `None` where there is no such framework.
    fn context(&self, policy: Policy) -> Option<Box<dyn Evaluation>>;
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
        Fault::Missing | Fault::NoScreen | Fault::Check(_) | Fault::Other(_) => Err(why(fault)),
    }
}

/// Why the person was not asked, or could not answer.
const fn why(fault: Fault) -> PlatformError {
    match fault {
        Fault::Missing => PlatformError::Unavailable { what: "the check of the person" },
        Fault::NoScreen => refused("this program runs where nobody sees its windows, as over SSH"),
        Fault::Check(code::SYSTEM_CANCEL) => refused(
            "the lid is closed over Touch ID, or another program is asking the person: open the \
             lid, or let the other one finish, then ask again",
        ),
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

/// Asks the person at this Mac through `LocalAuthentication`. By the framework's code its window
/// names an app by its bundle, and any other program by its file.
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
    patience: Patience,
    /// Taken by the open question.
    open: Arc<Place>,
    /// Taken by a look at whether the person can be asked.
    look: Arc<Place>,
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
        let open = *self.desk.open.lock();
        f.debug_struct("MacPersonCheck").field("open", &open).finish_non_exhaustive()
    }
}

impl PersonCheck for MacPersonCheck {
    fn can_ask(&self) -> Result<(), PlatformError> {
        let desk = Arc::clone(&self.desk);
        let limit = desk.patience.calls;
        let late = PlatformError::DeadlineExceeded { call: "can_ask" };
        let place = desk.look.take(limit).ok_or(late)?;
        within("can_ask", limit, place, move || match desk.context(CheckBy::Person) {
            // Cancelled is no lasting reason, so the person can be asked later.
            Ok(_) | Err(Fault::Check(code::SYSTEM_CANCEL)) => Ok(()),
            Err(fault) => Err(why(fault)),
        })
    }

    fn question(&self, words: CheckWords, by: CheckBy) -> Arc<dyn CheckQuestion> {
        let (desk, line) = (Arc::clone(&self.desk), Arc::default());
        Arc::new(Question { desk, words, by, line })
    }
}

impl Desk {
    fn new(framework: Box<dyn Framework>, clock: Arc<dyn Clock>, patience: Patience) -> Self {
        Self { framework, clock, patience, open: Arc::default(), look: Arc::default() }
    }

    /// A context that can ask for this yes now.
    fn context(&self, by: CheckBy) -> Result<Box<dyn Evaluation>, Fault> {
        if !self.framework.has_screen() {
            return Err(Fault::NoScreen);
        }
        if by == CheckBy::Finger {
            match self.looks(Policy::Finger) {
                // This computer has no sensor, or knows no finger, so it is the usual question.
                Err(Fault::Check(
                    code::BIOMETRY_NOT_AVAILABLE
                    | code::BIOMETRY_NOT_ENROLLED
                    | code::BIOMETRY_NOT_PAIRED,
                )) => {}
                // It can, or somebody may have seen to it that it cannot.
                finger => return finger,
            }
        }
        self.looks(Policy::Owner)
    }

    /// A context for this policy, if an evaluation could be passed now.
    fn looks(&self, policy: Policy) -> Result<Box<dyn Evaluation>, Fault> {
        let context = self.framework.context(policy).ok_or(Fault::Missing)?;
        context.can_start().map(|()| context)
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

/// Room for one thread that calls the framework.
#[derive(Default)]
struct Place {
    taken: Mutex<bool>,
    freed: Condvar,
}

/// A [`Place`] that is taken, and free again when this goes.
struct Taken(Arc<Place>);

impl Place {
    fn lock(&self) -> MutexGuard<'_, bool> {
        self.taken.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes it, or gives `None` where it is not free before `limit` has passed.
    fn take(self: &Arc<Self>, limit: Duration) -> Option<Taken> {
        let waited = self.freed.wait_timeout_while(self.lock(), limit, |taken| *taken);
        let mut taken = waited.unwrap_or_else(PoisonError::into_inner).0;
        let is_free = !mem::replace(&mut *taken, true);
        drop(taken);
        is_free.then(|| Taken(Arc::clone(self)))
    }
}

impl Drop for Taken {
    fn drop(&mut self) {
        *self.0.lock() = false;
        self.0.freed.notify_one();
    }
}

/// Does `work` on a thread of its own and answers as it does, or with
/// [`PlatformError::DeadlineExceeded`] naming `call` once `limit` has passed. The thread is then
/// left behind, and keeps `place` until the framework comes back to it.
fn within<T: Send + 'static>(
    call: &'static str,
    limit: Duration,
    place: Taken,
    work: impl FnOnce() -> Result<T, PlatformError> + Send + 'static,
) -> Result<T, PlatformError> {
    let (answer, answered) = mpsc::sync_channel(1);
    let thread = spawn_named("eileen-person", move || {
        let worked = work();
        // Free before the answer is out, so that whoever has it can ask again.
        drop(place);
        let _left_behind = answer.send(worked);
    });
    drop(thread.map_err(|error| PlatformError::io(call, &error))?);
    answered.recv_timeout(limit).unwrap_or(Err(PlatformError::DeadlineExceeded { call }))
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

#[derive(Clone)]
struct Question {
    desk: Arc<Desk>,
    words: CheckWords,
    by: CheckBy,
    line: Arc<Line>,
}

impl Question {
    /// Shows the window, once, and waits for what comes first.
    fn show(&self, end: MonoTime) -> Result<CheckAnswer, PlatformError> {
        const TOO_LATE: PlatformError = PlatformError::DeadlineExceeded { call: "ask" };
        let (desk, line) = (&self.desk, &self.line);
        let context = match desk.context(self.by) {
            Ok(context) => context,
            // Something that passes goes first. The look for the finger also fails like this under
            // a closed lid, so that question is refused, with what to do.
            Err(Fault::Check(code::SYSTEM_CANCEL)) if self.by == CheckBy::Person => {
                return Ok(CheckAnswer::Busy);
            }
            Err(fault) => return Err(why(fault)),
        };
        // The service may have held this thread until long after `ask` gave up.
        if desk.until(end).is_zero() {
            return Err(TOO_LATE);
        }
        if !line.opens() {
            return Ok(CheckAnswer::Closed);
        }
        context.start(&self.words, line.reply(&desk.clock));
        let came = line.wait(desk.until(end), |state| state.taken_back);
        context.end();
        // The framework lets go of this question before the next one has the place.
        line.wait(desk.patience.reply, |_| false);
        match came {
            Some((outcome, at)) if at < end => answer(outcome),
            Some(_) | None => Err(TOO_LATE),
        }
    }
}

impl CheckQuestion for Question {
    fn ask(&self, deadline: Deadline) -> Result<CheckAnswer, PlatformError> {
        let desk = &self.desk;
        let end = desk.after(deadline.min(LONGEST_CHECK).budget());
        if self.line.lock().asked {
            return Ok(CheckAnswer::Closed);
        }
        let Patience { calls, reply } = desk.patience;
        let (question, limit) = (self.clone(), desk.until(end) + calls + reply);
        let answer = match desk.open.take(Duration::ZERO) {
            Some(place) => within("ask", limit, place, move || question.show(end)),
            None => Ok(CheckAnswer::Busy),
        };
        if self.line.lock().taken_back { Ok(CheckAnswer::Closed) } else { answer }
    }

    fn take_back(&self) {
        self.line.lock().taken_back = true;
        self.line.changed.notify_all();
    }
}
