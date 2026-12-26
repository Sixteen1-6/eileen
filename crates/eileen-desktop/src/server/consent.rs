//! What a change needs before it is made: the user's leave when it would get in their way.
//!
//! - **Nobody else gets in the user's way** ([`crate::show`]). What they have just asked for is done
//!   at once. Anybody else's idea, a worker's or a recipe's, waits for a pause of theirs when it
//!   would bring a window forward or change one of the app that is in front. In a call or a
//!   presentation other people may see the screen, so it waits then wherever its window is.
//! - **Nothing comes in front of a question for the user's password that they have before them,**
//!   whoever asks, because they would type it into something else. Nobody but the user changes any
//!   window while they type it: the question goes away with the app that it is about.
//! - **The last look is as late as it can be.** A handle can go to another window, a question can
//!   come up and the user can minimize the window or turn to it, all while a call is under way.
//! - **No change begins once nobody waits for the call.** The platform may have kept it for so long
//!   that its time is up, or the user has said stop. One that has begun goes on, and a caller whose
//!   time is up is told so.

use std::mem;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_contracts::desktop::{WindowInfo, WindowRef};
use eileen_contracts::jobs::{CallOrigin, Tier, TurnAuthority};

use super::desk::front;
use super::{Failure, Shared, lock};
use crate::guard::{Delivery, Event, Refusal};
use crate::show::{ShowConditions, decide, decide_behind};
use crate::state::reference_to;

/// What a change does to what the user has in front of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Touch {
    /// It leaves the window where it is among the others, unless the window is minimized.
    Stays,
    /// It brings the window forward, or can do so on the way.
    Raises,
    /// It brings the window forward for the user to look at. Whoever asks, that is not what they
    /// have asked for themselves.
    Shows,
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

/// Who asks for a change.
pub(super) struct Asker {
    caller: CallOrigin,
    stage: Arc<Mutex<Stage>>,
}

/// Held by whoever waits for a change. No change begins once it is gone.
pub(super) struct Waits(Arc<Mutex<Stage>>);

impl Waits {
    /// From now on nobody waits. Says whether a change had begun.
    pub(super) fn end(&self) -> bool {
        mem::replace(&mut *lock(&self.0), Stage::Over) == Stage::Began
    }
}

impl Drop for Waits {
    fn drop(&mut self) {
        self.end();
    }
}

impl Asker {
    pub(super) fn new(caller: CallOrigin) -> (Self, Waits) {
        let stage = Arc::new(Mutex::new(Stage::Waits));
        (Self { caller, stage: Arc::clone(&stage) }, Waits(stage))
    }

    /// Whether the user has just asked for this themselves, in words or with a click. The core
    /// changes a window on its own only when they have clicked on something of Eileen's, such as
    /// her Back button.
    const fn is_the_user(&self) -> bool {
        matches!(
            self.caller,
            CallOrigin::Brain { authority: TurnAuthority::Addressed, .. }
                | CallOrigin::FastPath { .. }
                | CallOrigin::Core
        )
    }

    /// That somebody still waits. A change begins now.
    fn begin(&self) -> Result<(), Failure> {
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
        touch: Touch,
    ) -> Result<Option<WindowRef>, Failure> {
        // The system can take a while to answer these, so they come before the last look.
        let is_wanted = touch != Touch::Shows && by.is_the_user();
        let others = (!is_wanted).then(|| (self.desk.is_in_call(), self.desk.presentation()));
        let windows = self.still(named)?;
        let front = front(&windows);
        let is_asked = self.is_asked_for_the_person(&windows);
        // A window comes out of being minimized over the others.
        let is_named = |window: &&WindowInfo| window.hwnd == named.hwnd;
        let is_minimized = windows.iter().find(is_named).is_some_and(|window| window.is_minimized);
        let is_raised = touch != Touch::Stays || is_minimized;
        if is_raised && is_asked {
            return Err(Failure::PersonCheck);
        }
        if let Some((call, presentation)) = others {
            // The user can begin to type at any moment, so this is asked last.
            let idle = self.input.user_idle_ms().ok();
            let now = ShowConditions {
                idle: idle.map(|ms| Duration::from_millis(ms.into())),
                call: call.ok(),
                presentation: presentation.ok().map(|state| self.or_recording(state, &windows)),
            };
            // A dialog of the app is a window of its own. While nobody knows what is in front, it
            // may be this one.
            let is_its_own = front.is_none_or(|front| reference_to(front).pid == named.pid);
            let is_at_it = is_asked || is_its_own;
            if is_raised || is_at_it { decide(&now) } else { decide_behind(&now) }?;
        }
        by.begin()?;
        Ok(front.map(reference_to))
    }

    /// Whether the user has a question of the system for their finger or password before them. While
    /// nothing says what is in front, it is any that shows.
    fn is_asked_for_the_person(&self, windows: &[WindowInfo]) -> bool {
        let asks = |window: &WindowInfo| self.desk.protects(window) == Some(Refusal::PersonCheck);
        let shows = |window: &WindowInfo| !window.is_minimized && !window.is_cloaked;
        front(windows).map_or_else(|| windows.iter().any(|it| shows(it) && asks(it)), asks)
    }
}
