//! What a change needs before it is made: the user's yes when work could be lost, and their leave
//! when it would get in their way.
//!
//! - **A yes is for what was shown.** A call that needs one does nothing and brings its [`Question`]
//!   back. The core shows that, and once the user has said yes it sends the call again with the
//!   question in it. The call is judged anew then, and is done only while the window still has the
//!   same title, or what is to be pressed still reads the same, and nothing speaks against it that
//!   the question did not say.
//! - **Nobody else gets in the user's way** ([`crate::show`]). What they have just asked for is done
//!   at once, and so is what they have just said yes to. Anybody else's idea, a worker's or a
//!   recipe's, waits for a pause of theirs when it would bring a window forward or change one of the
//!   app that is in front. So does what they allowed in advance ([`Yes::Before`]). In a call or a
//!   presentation other people may see the screen, and they listen by the volume, so neither that
//!   nor any window changes then.
//! - **Nothing comes in front of a question for the user's password that they have before them,**
//!   whoever asks, because they would type it into something else. Nobody but the user changes any
//!   window while they type it: the question goes away with the app that it is about. And nothing at
//!   all is pressed and no app is opened while one shows, also behind something else.
//! - **The last look is as late as it can be.** A handle can go to another window, a question can
//!   come up and the user can minimize the window or turn to it, all while a call is under way.
//! - **No change begins once nobody waits for the call.** The platform may have kept it for so long
//!   that its time is up, or the user has said stop. One that has begun goes on, and a caller whose
//!   time is up is told so.

use std::collections::BTreeMap;
use std::mem;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use eileen_contracts::desktop::{PresentationState, WindowInfo, WindowRef};
use eileen_contracts::ids::{MonoTime, Untrusted};
use eileen_contracts::jobs::{CallOrigin, Tier, TurnAuthority};
use eileen_contracts::tools::desktop::ElementRef;
use eileen_platform::PlatformError;

use super::desk::front;
use super::words::one_line;
use super::{Failure, LATE, Shared, lock, nanos};
use crate::guard::{Delivery, Event, Refusal};
use crate::show::{ShowConditions, decide, decide_behind};
use crate::specs::LONGEST;
use crate::state::reference_to;
use crate::tiers::Reason;

/// What a call would do once the user has said yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Deed {
    /// It closes the window.
    Close,
    /// It presses this in the window.
    Press(Control),
    /// It puts a text into this.
    Set {
        /// The field, which holds that text then and nothing else.
        field: Control,
        /// All of the text, as it goes there, without what cannot be read.
        text: Untrusted<String>,
    },
}

/// What a call would press, or put a text into, as its caller has seen it. Each text is on one line
/// and without what cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Control {
    /// How the call names it. A yes counts for no other read, and for nothing else in this one.
    pub element: ElementRef,
    /// What it is, such as `Button`.
    pub kind: Untrusted<String>,
    /// What it is called. Empty when it has no name.
    pub name: Untrusted<String>,
    /// What its row says when it is in one, such as the file that a `Delete` stands beside.
    pub row: Option<Untrusted<String>>,
}

/// What a call needs the user's yes for. Nothing was done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// What the call would do.
    pub deed: Deed,
    /// The window that it is about.
    pub window: WindowRef,
    /// Why it needs a yes.
    pub reasons: Vec<Reason>,
    /// The window's app, on one line and without what cannot be read.
    pub process: Untrusted<String>,
    /// The window's title, in the same way. A yes counts only while the window still has it, so it
    /// can be longer than what anybody shows of it: 4,000 characters.
    pub title: Untrusted<String>,
}

/// The user's yes to a [`Question`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Yes {
    /// They have just said it, so what comes of it is not in their way.
    Now(Question),
    /// They said it in advance, for a job or for a time. What it allows still waits for a pause of
    /// theirs.
    Before(Question),
}

impl Question {
    /// The question whether something may be done to this window.
    pub(super) fn about(window: &WindowInfo, deed: Deed, reasons: Vec<Reason>) -> Self {
        let shown = |text: &str| Untrusted::new(one_line(text));
        Self {
            deed,
            window: reference_to(window),
            reasons,
            process: shown(&window.process),
            title: shown(window.title.get()),
        }
    }

    /// How risky the call is.
    #[must_use]
    pub fn tier(&self) -> Tier {
        self.reasons.iter().map(|reason| reason.tier()).max().unwrap_or(Tier::Reversible)
    }

    /// Whether a yes to this one is a yes to `other` too.
    fn covers(&self, other: &Self) -> bool {
        let has_said = |reason: &Reason| {
            self.reasons.contains(reason)
                || *reason == Reason::MaybeUnsavedWork
                    && self.reasons.contains(&Reason::UnsavedWork)
        };
        self.deed == other.deed
            && self.window == other.window
            && self.process == other.process
            && self.title == other.title
            && other.reasons.iter().all(has_said)
    }
}

/// What a change does to what the user has in front of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Touch<'a> {
    /// It leaves the window where it is among the others, unless the window is minimized.
    Stays,
    /// It brings the window forward, or can do so on the way.
    Raises,
    /// It brings the window forward for the user to look at. Whoever asks, that is not what they
    /// have asked for themselves.
    Shows,
    /// It closes the window, which was judged by this title. Its app can ask something then, in
    /// front of the others.
    Closes {
        title: &'a str,
        /// Whether the user has just said yes to it.
        is_wanted: bool,
    },
    /// It presses something in the window, which stays where it is among the others.
    Presses {
        /// Whether the user has just said yes to it.
        is_wanted: bool,
        /// Whether this has brought a window forward before.
        raises: bool,
    },
}

/// How far a change has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Nothing is changed yet.
    Waits,
    /// Something is being changed, or has been.
    Began,
    /// Nobody waits for it any more.
    Over,
}

/// Who asks for a change, and what the user has said yes to.
pub(super) struct Asker {
    caller: CallOrigin,
    yes: Option<Yes>,
    stage: Arc<Mutex<Stage>>,
    /// The change once it has begun.
    change: OnceLock<Change>,
}

/// The changes of windows, and the presses in them, whoever makes them.
#[derive(Debug, Default)]
pub(super) struct Changes(Mutex<Begun>);

#[derive(Debug, Default)]
struct Begun {
    /// How many have begun.
    count: u64,
    /// Those that are not over, with the time from which each counts as over all the same: a
    /// platform that hangs may never be done with one.
    under_way: BTreeMap<u64, MonoTime>,
}

/// A change that has begun. It is over when this is gone.
struct Change {
    all: Arc<Changes>,
    number: u64,
    /// Whether no other was under way when it began.
    is_alone: bool,
}

impl Changes {
    /// One begins that takes no longer than this.
    fn begin(self: &Arc<Self>, now: MonoTime, longest: Duration) -> Change {
        let mut begun = lock(&self.0);
        begun.under_way.retain(|_, until| now < *until);
        let is_alone = begun.under_way.is_empty();
        begun.count += 1;
        let number = begun.count;
        begun.under_way.insert(number, MonoTime(now.0.saturating_add(nanos(longest))));
        drop(begun);
        Change { all: Arc::clone(self), number, is_alone }
    }
}

impl Change {
    fn is_alone(&self) -> bool {
        self.is_alone && lock(&self.all.0).count == self.number
    }
}

impl Drop for Change {
    fn drop(&mut self) {
        lock(&self.all.0).under_way.remove(&self.number);
    }
}

/// Whether the user is in a call, and whether they present.
type Company = (Option<bool>, Option<PresentationState>);

/// Held by whoever waits for a change. No change begins once it is gone.
pub(super) struct Waits(Arc<Mutex<Stage>>);

impl Waits {
    /// From now on nobody waits. Says whether a change had begun.
    fn end(&self) -> bool {
        mem::replace(&mut *lock(&self.0), Stage::Over) == Stage::Began
    }

    /// What came of the work. Whoever got no answer from it hears that a change had begun.
    pub(super) fn ended<T>(self, done: Result<T, Failure>) -> Result<T, Failure> {
        match done {
            Err(Failure::Slow) if self.end() => Err(Failure::Unsure(LATE.to_owned())),
            Err(failure @ Failure::Broken) if self.end() => {
                Err(Failure::Unsure(failure.to_string()))
            }
            done => done,
        }
    }
}

impl Drop for Waits {
    fn drop(&mut self) {
        self.end();
    }
}

impl Asker {
    pub(super) fn new(caller: CallOrigin, yes: Option<Yes>) -> (Self, Waits) {
        let waits = Arc::new(Mutex::new(Stage::Waits));
        let stage = Arc::clone(&waits);
        (Self { caller, yes, stage, change: OnceLock::new() }, Waits(waits))
    }

    /// Who asks.
    pub(super) const fn caller(&self) -> &CallOrigin {
        &self.caller
    }

    /// Whether the user has just asked for this themselves, in words or with a click. The core
    /// changes a window on its own only when they have clicked on something of Eileen's, such as
    /// her Back button.
    pub(super) const fn is_the_user(&self) -> bool {
        matches!(
            self.caller,
            CallOrigin::Brain { authority: TurnAuthority::Addressed, .. }
                | CallOrigin::FastPath { .. }
                | CallOrigin::Core
        )
    }

    /// Whether this may have a muted computer sound again. The user may, and so may a recipe, whose
    /// steps they have agreed to.
    pub(super) const fn may_unmute(&self) -> bool {
        self.is_the_user() || matches!(self.caller, CallOrigin::Replay { .. })
    }

    /// Whether the user has just said yes to this. When there is a reason to ask and they have said
    /// no yes at all, the call ends with the question.
    pub(super) fn has_just_agreed(&self, question: Question) -> Result<bool, Failure> {
        match &self.yes {
            Some(Yes::Now(yes)) if yes.covers(&question) => Ok(true),
            Some(Yes::Before(yes)) if yes.covers(&question) => Ok(false),
            _ if question.reasons.is_empty() => Ok(false),
            Some(_) => Err(Failure::AsksAgain(Box::new(question))),
            None => Err(Failure::Asks(Box::new(question))),
        }
    }

    /// Whether nothing else that Eileen has changed can have led to what is there now: no other
    /// change was under way when this one began, and none has begun since.
    pub(super) fn is_alone(&self) -> bool {
        self.change.get().is_some_and(Change::is_alone)
    }

    /// That somebody still waits. A change begins now.
    pub(super) fn begin(&self) -> Result<(), Failure> {
        let mut stage = lock(&self.stage);
        if *stage == Stage::Over {
            return Err(Failure::Slow);
        }
        *stage = Stage::Began;
        drop(stage);
        Ok(())
    }
}

impl Shared {
    /// The windows as they are now, when the one that was judged is still there and may be changed.
    pub(super) fn still(&self, named: WindowRef) -> Result<Vec<WindowInfo>, Failure> {
        let windows = self.desk.windows()?;
        self.desk.check(&Event {
            named,
            frame: None,
            window: windows.iter().find(|window| window.hwnd == named.hwnd),
            delivery: Delivery::Background,
            front: front(&windows).map(reference_to),
            allowed: Tier::Reversible,
            tier: Tier::Reversible,
        })?;
        Ok(windows)
    }

    /// Whether a change may be made right now: the window is still the one that was judged, the
    /// user does not mind, and somebody waits for it. It begins with that. Gives the window in
    /// front.
    pub(super) fn ready(
        &self,
        named: WindowRef,
        by: &Asker,
        touch: Touch<'_>,
    ) -> Result<Option<WindowRef>, Failure> {
        let windows = self.leave(named, by, touch)?;
        self.begin(by)?;
        Ok(front(&windows).map(reference_to))
    }

    /// A change begins, when somebody still waits for it. It is under way until the call is done
    /// with.
    pub(super) fn begin(&self, by: &Asker) -> Result<(), Failure> {
        self.begin_for(by, LONGEST)
    }

    /// The same for one that can take this long.
    pub(super) fn begin_for(&self, by: &Asker, longest: Duration) -> Result<(), Failure> {
        by.begin()?;
        by.change.get_or_init(|| self.changes.begin(self.now(), longest));
        Ok(())
    }

    /// The windows as they are now, when the one that was judged is still there and the user does
    /// not mind the change.
    pub(super) fn leave(
        &self,
        named: WindowRef,
        by: &Asker,
        touch: Touch<'_>,
    ) -> Result<Vec<WindowInfo>, Failure> {
        // The system can take a while to answer these, so they come before the last look.
        let is_wanted = match touch {
            Touch::Shows => false,
            Touch::Closes { is_wanted: true, .. } | Touch::Presses { is_wanted: true, .. } => true,
            Touch::Stays | Touch::Raises | Touch::Closes { .. } | Touch::Presses { .. } => {
                by.is_the_user()
            }
        };
        let company = (!is_wanted).then(|| self.company());
        let windows = self.still(named)?;
        let window = windows.iter().find(|window| window.hwnd == named.hwnd);
        let window = window.ok_or(Refusal::Closed)?;
        if let Touch::Closes { title, .. } = touch
            && window.title.get() != title
        {
            return Err(Failure::Unsettled);
        }
        let front = front(&windows);
        let is_asked = self.is_asked_for_the_person(&windows);
        let is_raised = match touch {
            // A window comes out of being minimized over the others.
            Touch::Stays => window.is_minimized,
            Touch::Raises | Touch::Shows | Touch::Closes { .. } => true,
            Touch::Presses { raises, .. } => raises,
        };
        let is_press = matches!(touch, Touch::Presses { .. });
        if is_raised && is_asked || is_press && self.asks_for_the_person(&windows) {
            return Err(Failure::PersonCheck);
        }
        if let Some(company) = company {
            let now = self.conditions_now(company, &windows);
            // A dialog of the app is a window of its own. While nobody knows what is in front, it
            // may be this one.
            let is_its_own = front.is_none_or(|front| reference_to(front).pid == named.pid);
            let is_at_it = is_asked || is_its_own;
            if is_raised || is_at_it { decide(&now) } else { decide_behind(&now) }?;
        }
        Ok(windows)
    }

    /// The windows as they are now, when an app may come forward over all of them. It has no window
    /// yet by which that could be judged.
    ///
    /// Nothing when nobody may look at them, as on a Mac without the user's permission. What the user
    /// has just asked for opens then all the same. `Apps::launch` sees a question for their password
    /// without that.
    pub(super) fn may_come_forward(&self, by: &Asker) -> Result<Option<Vec<WindowInfo>>, Failure> {
        // The system can take a while to answer this, so it comes before the last look.
        let company = (!by.is_the_user()).then(|| self.company());
        let windows = match self.desk.windows() {
            Err(PlatformError::Refused { .. }) if company.is_none() => return Ok(None),
            windows => windows?,
        };
        if self.asks_for_the_person(&windows) {
            return Err(Failure::PersonCheck);
        }
        if let Some(company) = company {
            decide(&self.conditions_now(company, &windows))?;
        }
        Ok(Some(windows))
    }

    /// Whether the volume may change now. In a call or a presentation the user, and others with
    /// them, listen by it, so nobody else changes it then.
    pub(super) fn may_change_the_volume(&self, by: &Asker) -> Result<(), Failure> {
        if by.is_the_user() {
            return Ok(());
        }
        let company = self.company();
        Ok(decide_behind(&self.conditions(company, &self.desk.windows()?))?)
    }

    /// Whether the user is in a call and whether they present, as far as the system says.
    fn company(&self) -> Company {
        (self.desk.is_in_call().ok(), self.desk.presentation().ok())
    }

    /// The same with an app that records the screen, among these windows.
    fn conditions(&self, (call, state): Company, windows: &[WindowInfo]) -> ShowConditions {
        let presentation = state.map(|state| self.or_recording(state, windows));
        ShowConditions { idle: None, call, presentation }
    }

    /// The same with how long the user has touched nothing. They can begin to type at any moment, so
    /// this is asked last.
    fn conditions_now(&self, company: Company, windows: &[WindowInfo]) -> ShowConditions {
        let idle = self.input.user_idle_ms().ok();
        let idle = idle.map(|ms| Duration::from_millis(ms.into()));
        ShowConditions { idle, ..self.conditions(company, windows) }
    }

    /// Whether the user has a question of the system for their finger or password before them. While
    /// nothing says what is in front, it is any that shows.
    fn is_asked_for_the_person(&self, windows: &[WindowInfo]) -> bool {
        front(windows).map_or_else(
            || self.asks_for_the_person(windows),
            |front| self.desk.protects(front) == Some(Refusal::PersonCheck),
        )
    }

    /// Whether any window shows in which the system asks for that.
    pub(super) fn asks_for_the_person(&self, windows: &[WindowInfo]) -> bool {
        let mut shown = windows.iter().filter(|it| !it.is_minimized && !it.is_cloaked);
        shown.any(|window| self.desk.protects(window) == Some(Refusal::PersonCheck))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use eileen_contracts::ids::MonoTime;
    use eileen_contracts::jobs::CallOrigin;

    use super::{Asker, Changes};

    #[test]
    fn a_change_is_alone_when_no_other_is_under_way_and_none_has_begun_since() {
        let all = Arc::new(Changes::default());
        let begin = |at| all.begin(MonoTime(at), Duration::from_nanos(10));
        let first = begin(0);
        assert!(first.is_alone());
        let second = begin(1);
        assert!(!first.is_alone() && !second.is_alone());
        drop(first);
        assert!(!second.is_alone(), "the first was under way when it began");
        drop(second);
        let third = begin(2);
        assert!(third.is_alone());
        assert!(!begin(11).is_alone(), "that one can still be under way");
        assert!(begin(21).is_alone(), "it can no more, though nobody has heard of its end");
        let (asker, _waits) = Asker::new(CallOrigin::Core, None);
        assert!(!asker.is_alone(), "it has not begun, so nothing is its doing");
    }
}
