//! What `desktop_wait_for` waits for, judged without a clock or a live desktop (BUILD.md
//! sections 2.6 and 3.3.9).
//!
//! [`Wait::check`] says what the wait needs next. The handler tells it what happens: each change
//! to the desktop, which it gives to the [`StateCache`] too ([`Wait::observe`]), and what came of
//! each read of the window's elements ([`Wait::read`]).
//!
//! # What ends a wait
//!
//! - The first condition that holds, also when it held before the call. A model waits after the
//!   action that causes a change, and the change may come first.
//! - A window that closed, when no other condition can hold without it.
//! - Its time.
//!
//! A window counts as open or in front while the cache vouches for that, and the handler reads a
//! degraded field again. A packaged app's window that was started ahead of time stays cloaked
//! until it shows, so a cloaked window is not open. But one on another virtual desktop is cloaked
//! too, so it counts when the time is up, and the answer shows that it is cloaked. A window that
//! the cache has not listed is not taken for a closed one, because `desktop_launch_app` can return
//! a window before the cache hears of it. The handler asks the system once whether the windows a
//! call names are there, and reports one that is not as closed.
//!
//! An element is there when the window holds one that the selector fits exactly
//! ([`crate::refind`]) and the query finds. One that only looks like it does not count: it may
//! have been there all the time.
//!
//! An element is gone when no read has shown it for [`GONE_AFTER_MS`], because a window can be
//! empty for a moment while it is drawn anew. One that was never there gets [`NEVER_THERE_MS`]
//! to appear. A read that a limit cut short does not show that anything is gone.
//!
//! # When it reads the window
//!
//! An app answers a read on the thread that draws its window, so reading all the time would slow
//! down the work that the wait is for. The first read comes at once. The gap after it is
//! [`FIRST_GAP_MS`], each one after that is twice as long up to [`MAX_GAP_MS`], and all are at
//! least [`REST`] times as long as the read before them took. A change to the window (its title,
//! its focus, its coming forward) brings the next read forward.
//!
//! When the time is up, a last read begins, so that nothing is missed that happened since the one
//! before. If it is the first to lack an element that should go, one more confirms that. So a wait
//! can take three reads longer than the call asked for, and the platform gives each a deadline.

use eileen_contracts::desktop::{DesktopChange, Selector, WindowInfo};
use eileen_contracts::ids::MonoTime;
use eileen_contracts::tools::desktop::{
    DesktopWaitFor, ElementQuery, IndexedElement, WaitCondition, WaitMatch,
};
use eileen_platform::ElementTree;

use crate::categories::process_key;
use crate::refind::{self, TreeWindow};
use crate::state::{Field, StateCache};
use crate::tree::Query;

/// The longest wait a call may ask for.
pub const MAX_TIMEOUT_MS: u32 = 30_000;

/// The most conditions a call may have.
pub const MAX_CONDITIONS: usize = 4;

/// The gap after the first read of a window's elements, and the shortest there is.
pub const FIRST_GAP_MS: u64 = 100;

/// The longest gap between two reads, unless they are slow.
pub const MAX_GAP_MS: u64 = 1_000;

/// How many times as long as a read the gap after it is, at least. The window has three quarters
/// of the time to itself.
pub const REST: u64 = 3;

/// How long an element has to be missing to be gone.
pub const GONE_AFTER_MS: u64 = FIRST_GAP_MS;

/// How long one that no read has shown has to be missing.
pub const NEVER_THERE_MS: u64 = 500;

const NANOS_PER_MS: u64 = 1_000_000;

/// Why a wait cannot start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WaitError {
    /// The call asks for longer than [`MAX_TIMEOUT_MS`].
    #[error("a wait lasts at most {MAX_TIMEOUT_MS} ms, and this one asks for {0} ms")]
    TooLong(u32),
    /// The call has no condition, or more than [`MAX_CONDITIONS`].
    #[error("a wait has 1 to {MAX_CONDITIONS} conditions, and this one has {0}")]
    Conditions(usize),
    /// Nothing says which element a condition is about.
    #[error("a condition about an element needs a query or a selector")]
    NoElement,
    /// The conditions about elements name more than one window.
    #[error("a wait reads one window: name the same one in each condition about an element")]
    TwoWindows,
}

/// Why a wait has nothing left to wait for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cannot {
    /// No condition can hold without a window that closed.
    WindowClosed,
    /// A selector names another process or window class than its window's.
    OtherWindow,
}

/// Where a wait stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// A condition holds.
    Matched {
        /// Which one, counted from 0.
        condition: u8,
        /// What it found.
        found: WaitMatch,
    },
    /// There is nothing to wait for.
    Cannot(Cannot),
    /// The time is up.
    TimedOut,
    /// Read the window's elements now, and give what comes of it to [`Wait::read`].
    Read {
        /// The window.
        hwnd: i64,
    },
    /// A read is under way: check again when it ends or at the next change.
    Reading,
    /// Check again at the next change, and at this time at the latest.
    Until(MonoTime),
}

/// One `desktop_wait_for` call in progress.
#[derive(Debug, Clone)]
pub struct Wait {
    conditions: Vec<Condition>,
    deadline: MonoTime,
    /// `None` when no condition is about an element, and after the last read.
    reads: Option<Reads>,
    /// Whether a selector turned out to be for another window.
    is_mistaken: bool,
}

/// When to read the window whose elements a wait is for.
#[derive(Debug, Clone, Copy)]
struct Reads {
    hwnd: i64,
    next: MonoTime,
    /// The soonest a change may bring the next one forward to.
    soonest: MonoTime,
    /// The gap after the next one.
    gap_ms: u64,
    is_under_way: bool,
    /// Whether the window changed since the last one began.
    has_changed: bool,
    /// Whether the last look has been, and the next one only confirms it.
    has_looked_last: bool,
}

/// One condition, with what the wait has seen of it.
#[derive(Debug, Clone)]
struct Condition {
    /// The window it names. One that is to open has none.
    hwnd: Option<i64>,
    wanted: Wanted,
    /// The window's process, once the cache has listed it.
    owner: Option<u32>,
    /// Whether it closed. A handle that comes back is another window's, so this stays.
    is_closed: bool,
    /// What a read found.
    found: Option<WaitMatch>,
    /// Whether a read has shown the element that is to go.
    was_there: bool,
    /// When the first read began that lacked it, of those since one showed it.
    missing_since: Option<MonoTime>,
}

#[derive(Debug, Clone)]
enum Wanted {
    Open { process: String, title: Option<Query> },
    Closed,
    Front,
    Element { is_to_go: bool, query: Option<Query>, selector: Option<Selector> },
}

impl Wait {
    /// Starts a call's wait at `now`.
    ///
    /// # Errors
    ///
    /// [`WaitError`] for a call that cannot be judged.
    pub fn start(call: DesktopWaitFor, now: MonoTime) -> Result<Self, WaitError> {
        if call.timeout_ms > MAX_TIMEOUT_MS {
            return Err(WaitError::TooLong(call.timeout_ms));
        }
        if !(1..=MAX_CONDITIONS).contains(&call.conditions.len()) {
            return Err(WaitError::Conditions(call.conditions.len()));
        }
        let conditions: Vec<Condition> =
            call.conditions.into_iter().map(Condition::new).collect::<Result<_, _>>()?;
        let is_read = |condition: &&Condition| matches!(condition.wanted, Wanted::Element { .. });
        let mut windows = conditions.iter().filter(is_read).filter_map(|condition| condition.hwnd);
        let window = windows.next();
        if windows.any(|other| Some(other) != window) {
            return Err(WaitError::TwoWindows);
        }
        let reads = window.map(|hwnd| Reads {
            hwnd,
            next: now,
            soonest: now,
            gap_ms: FIRST_GAP_MS,
            is_under_way: false,
            has_changed: false,
            has_looked_last: false,
        });
        let deadline = after(now, nanos(u64::from(call.timeout_ms)));
        Ok(Self { conditions, deadline, reads, is_mistaken: false })
    }

    /// Notes a change to the desktop.
    pub fn observe(&mut self, change: &DesktopChange) {
        let changed = match change {
            DesktopChange::WindowClosed { hwnd } => {
                for condition in self.conditions.iter_mut().filter(|c| c.hwnd == Some(*hwnd)) {
                    condition.is_closed = true;
                }
                None
            }
            DesktopChange::WindowOpened(window) | DesktopChange::WindowChanged(window) => {
                Some(window.hwnd)
            }
            DesktopChange::Foreground(window) => window.map(|window| window.hwnd),
            DesktopChange::Focus(element) => element.as_ref().map(|element| element.window.hwnd),
            DesktopChange::Selection(_)
            | DesktopChange::Caret(_)
            | DesktopChange::Monitors(_)
            | DesktopChange::Presentation(_)
            | DesktopChange::MicInUseElsewhere(_)
            | DesktopChange::Reference(_) => None,
        };
        if let Some(reads) = self.reads.as_mut().filter(|reads| Some(reads.hwnd) == changed) {
            reads.has_changed = true;
            reads.next = reads.next.min(reads.soonest);
        }
    }

    /// Notes what came of the read that [`Check::Read`] asked for: when it began, when it ended
    /// and, unless it failed, the tree and the window it was read from.
    pub fn read(
        &mut self,
        began: MonoTime,
        now: MonoTime,
        tree: Option<(&ElementTree, TreeWindow<'_>)>,
    ) {
        let Some(reads) = &mut self.reads else { return };
        // A window that does not answer any more would not answer a last look.
        let is_last = began >= self.deadline || (now >= self.deadline && tree.is_none());
        let mut needs_one_more = false;
        if let Some((tree, window)) = tree {
            for condition in &mut self.conditions {
                match condition.look(tree, window, began, is_last) {
                    Look::Decided => {}
                    Look::OneMore => needs_one_more = true,
                    Look::OtherWindow => self.is_mistaken = true,
                }
            }
        }
        if is_last && (reads.has_looked_last || !needs_one_more) {
            self.reads = None;
            return;
        }
        let rest = now.0.saturating_sub(began.0).saturating_mul(REST);
        let (rest, latest) = if is_last { (0, MonoTime(u64::MAX)) } else { (rest, self.deadline) };
        let next = |gap_ms| after(now, nanos(gap_ms).max(rest)).min(latest);
        let is_soon = reads.has_changed || needs_one_more;
        reads.soonest = next(FIRST_GAP_MS);
        reads.next = if is_soon { reads.soonest } else { next(reads.gap_ms) };
        reads.gap_ms = (reads.gap_ms * 2).min(MAX_GAP_MS);
        reads.is_under_way = false;
        reads.has_looked_last = is_last;
    }

    /// Judges the conditions at `now`, and says what the wait needs next.
    pub fn check(&mut self, now: MonoTime, cache: &StateCache) -> Check {
        if let Some(matched) = self.matched(cache, false) {
            return matched;
        }
        if self.is_mistaken {
            return Check::Cannot(Cannot::OtherWindow);
        }
        if self.conditions.iter().all(|condition| condition.is_closed) {
            return Check::Cannot(Cannot::WindowClosed);
        }
        let conditions = &self.conditions;
        let is_open = |reads: &&mut Reads| {
            conditions.iter().all(|c| c.hwnd != Some(reads.hwnd) || !c.is_closed)
        };
        match self.reads.as_mut().filter(is_open) {
            Some(reads) if reads.is_under_way => Check::Reading,
            Some(reads) if reads.next <= now => {
                reads.is_under_way = true;
                reads.has_changed = false;
                Check::Read { hwnd: reads.hwnd }
            }
            Some(reads) => Check::Until(reads.next),
            None if now < self.deadline => Check::Until(self.deadline),
            None => self.matched(cache, true).unwrap_or(Check::TimedOut),
        }
    }

    /// The first condition that holds.
    fn matched(&mut self, cache: &StateCache, is_over: bool) -> Option<Check> {
        (0_u8..).zip(&mut self.conditions).find_map(|(at, condition)| {
            let found = condition.judge(cache, is_over)?;
            Some(Check::Matched { condition: at, found })
        })
    }
}

/// What a read says about an element.
enum Look {
    /// The condition holds, or it does not.
    Decided,
    /// The element is missing, and one more read will tell whether it is gone.
    OneMore,
    /// The selector is for another window.
    OtherWindow,
}

impl Condition {
    fn new(wanted: WaitCondition) -> Result<Self, WaitError> {
        let element = |is_to_go: bool, wanted: ElementQuery| {
            let query = wanted.query.as_deref().and_then(Query::new);
            if query.is_none() && wanted.selector.is_none() {
                return Err(WaitError::NoElement);
            }
            Ok((Some(wanted.hwnd), Wanted::Element { is_to_go, query, selector: wanted.selector }))
        };
        let (hwnd, wanted) = match wanted {
            WaitCondition::WindowOpen { process, title_contains } => {
                let title = title_contains.as_deref().and_then(Query::new);
                (None, Wanted::Open { process: process_key(&process), title })
            }
            WaitCondition::WindowClosed { hwnd } => (Some(hwnd), Wanted::Closed),
            WaitCondition::Foreground { hwnd } => (Some(hwnd), Wanted::Front),
            WaitCondition::Element(wanted) => element(false, wanted)?,
            WaitCondition::ElementGone(wanted) => element(true, wanted)?,
        };
        Ok(Self {
            hwnd,
            wanted,
            owner: None,
            is_closed: false,
            found: None,
            was_there: false,
            missing_since: None,
        })
    }

    /// What holds the condition now, by what the cache knows and what the reads found. `is_over`
    /// says that the time is up.
    fn judge(&mut self, cache: &StateCache, is_over: bool) -> Option<WaitMatch> {
        let is_whole = cache.is_known(Field::Windows);
        let window = cache.windows().iter().find(|window| Some(window.hwnd) == self.hwnd);
        self.owner = self.owner.or_else(|| window.map(|window| window.pid));
        self.is_closed |= match window {
            Some(window) => self.owner != Some(window.pid),
            None => is_whole && self.owner.is_some(),
        };
        let closed = self.hwnd.filter(|_| self.is_closed);
        let closed = closed.map(|hwnd| WaitMatch::WindowClosed { hwnd });
        match &self.wanted {
            Wanted::Open { process, title } => {
                let opens = |window: &&WindowInfo| {
                    let is_called = |title: &Query| title.is_in(window.title.get());
                    is_whole
                        && (is_over || !window.is_cloaked)
                        && process_key(&window.process) == *process
                        && title.as_ref().is_none_or(is_called)
                };
                cache.windows().iter().find(opens).cloned().map(WaitMatch::Window)
            }
            Wanted::Closed => closed,
            Wanted::Front => {
                let front = cache.foreground().filter(|front| Some(front.hwnd) == self.hwnd);
                let window = front.and(window).filter(|_| closed.is_none());
                window.cloned().map(WaitMatch::Window)
            }
            Wanted::Element { is_to_go, .. } => {
                self.found.take().or_else(|| closed.filter(|_| *is_to_go))
            }
        }
    }

    /// Looks for the element in a read that began at `began`, which may be the last.
    fn look(
        &mut self,
        tree: &ElementTree,
        window: TreeWindow<'_>,
        began: MonoTime,
        is_last: bool,
    ) -> Look {
        let Wanted::Element { is_to_go, query, selector } = &self.wanted else {
            return Look::Decided;
        };
        let fits = match selector {
            None => (0_u32..).zip(&tree.nodes).map(|(index, _)| index).collect(),
            Some(selector) => match refind::exact_matches(tree, window, selector) {
                Some(fits) => fits,
                None => return Look::OtherWindow,
            },
        };
        let found = fits.into_iter().find_map(|index| {
            let info = &tree.nodes.get(usize::try_from(index).ok()?)?.info;
            let is_it = query.as_ref().is_none_or(|query| query.finds(info));
            is_it.then(|| IndexedElement { index, parent: None, info: info.clone(), value: None })
        });
        if !is_to_go {
            self.found = found.map(WaitMatch::Element);
        } else if found.is_some() {
            self.was_there = true;
            self.missing_since = None;
        } else if !tree.truncated {
            let since = *self.missing_since.get_or_insert(began);
            let one_more = self.was_there || is_last;
            let enough = if one_more { GONE_AFTER_MS } else { NEVER_THERE_MS };
            if began.0.saturating_sub(since.0) >= nanos(enough) {
                let gone = |hwnd| WaitMatch::ElementGone { hwnd, was_there: self.was_there };
                self.found = self.hwnd.map(gone);
            } else if one_more {
                return Look::OneMore;
            }
        }
        Look::Decided
    }
}

const fn nanos(ms: u64) -> u64 {
    ms.saturating_mul(NANOS_PER_MS)
}

const fn after(time: MonoTime, nanos: u64) -> MonoTime {
    MonoTime(time.0.saturating_add(nanos))
}

#[cfg(test)]
mod tests;
