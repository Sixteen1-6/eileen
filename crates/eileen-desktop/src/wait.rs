//! What `desktop_wait_for` waits for, judged without a clock or a live desktop (BUILD.md
//! sections 2.6 and 3.3.9).
//!
//! [`Wait::check`] says what the wait needs next: the list of the windows, a read of one of them, or
//! time. The handler gets it, and tells what came of it ([`Wait::list`], [`Wait::read`]). A read is
//! searched where it was made ([`Search`]), because a long text takes a while.
//!
//! # What ends a wait
//!
//! - The first condition that holds, also when it held before the call. A model waits after the
//!   action that causes a change, and the change may come first. But what the very first look shows
//!   can also be old, such as another window of the same app, so [`Check::Matched`] says it.
//! - A window that closed, when no other condition can hold without it.
//! - Its time. What nobody could tell by then has a [`Doubt`].
//!
//! A window that the list lacks has closed, and so has one whose handle is another process's by
//! now. A packaged app's window that was started ahead of time stays cloaked until it shows, so a
//! cloaked window is not open. But one on another virtual desktop is cloaked too, so it counts when
//! the time is up and no other does, and the answer shows that it is cloaked. Eileen's own windows
//! are left out, and nobody waits for one.
//!
//! An element is there when the window holds one that the selector fits exactly
//! ([`crate::refind`]) and the query finds. One that only looks like it does not count: it may
//! have been there all the time.
//!
//! An element is gone when no read has shown it for [`GONE_AFTER_MS`], because a window can be
//! empty for a moment while it is drawn anew. One that was never there gets [`NEVER_THERE_MS`]
//! to appear. A read that a limit cut short does not show that anything is gone.
//!
//! # When it looks
//!
//! The windows are listed at once, and then again at gaps that double from [`FIRST_LIST_GAP_MS`] to
//! [`MAX_LIST_GAP_MS`]. The lists go on while a read is under way, because an app that does not
//! answer may have opened the window of an error.
//!
//! An app answers a read on the thread that draws its window, so reading all the time would slow
//! down the work that the wait is for. The first read comes at once. The gap after it is
//! [`FIRST_GAP_MS`], and each one after that is twice as long up to [`MAX_GAP_MS`]. A window that a
//! list shows with another title, or that has come to the front or left it, is read sooner. Every
//! gap is at least [`REST`] times as long as the look before it took.
//!
//! When the time is up, a last list and a last read begin, so that nothing is missed that happened
//! since the ones before. If the read is the first to lack an element that should go, one more
//! confirms that. So a wait can take three reads longer than the call asked for, and the platform
//! gives each a deadline.

use std::sync::Arc;

use eileen_contracts::desktop::{Selector, WindowInfo};
use eileen_contracts::ids::MonoTime;
use eileen_contracts::tools::desktop::{
    DesktopWaitFor, ElementQuery, IndexedElement, WaitCondition, WaitMatch,
};
use eileen_platform::ElementTree;

use crate::categories::process_key;
use crate::guard::Refusal;
use crate::refind::{self, TreeWindow};
use crate::tree::Query;

/// The longest wait a call may ask for.
pub const MAX_TIMEOUT_MS: u32 = 30_000;

/// The most conditions a call may have.
pub const MAX_CONDITIONS: usize = 4;

/// The gap after the first list of the windows. What a wait is for has often begun before it.
pub const FIRST_LIST_GAP_MS: u64 = 50;

/// The longest gap between two lists, unless they are slow.
pub const MAX_LIST_GAP_MS: u64 = 250;

/// The gap after the first read of a window's elements, and the shortest there is.
pub const FIRST_GAP_MS: u64 = 100;

/// The longest gap between two reads, unless they are slow.
pub const MAX_GAP_MS: u64 = 1_000;

/// How many times as long as a look the gap after it is, at least. The window has three quarters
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Cannot {
    /// No condition can hold without a window that closed.
    #[error("the window is closed, so nothing more can happen in it")]
    WindowClosed,
    /// Nor without this one, which no list had.
    #[error("no window has the hwnd {0} now: list the windows again")]
    NoWindow(i64),
    /// A condition names a window that is left alone.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// A selector names another process or window class than its window's.
    #[error("the selector is for a window of another app or of another kind")]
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
        /// Whether the very first look found it, so that it can have held for long.
        at_first: bool,
    },
    /// There is nothing to wait for.
    Cannot(Cannot),
    /// The time is up.
    TimedOut,
    /// List the windows now, and give them to [`Wait::list`].
    List,
    /// Start to read the window's elements now, and give what comes of it to [`Wait::read`].
    Read {
        /// The window.
        hwnd: i64,
    },
    /// Check again when the read under way ends.
    Reading,
    /// Check again at this time, or when the read under way ends, if there is one.
    Until(MonoTime),
}

/// Why a condition that did not hold needs a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doubt {
    /// Its element was not in the last read, and the window holds more than that.
    Unread,
    /// Its window has closed, or never was one.
    NoWindow(i64),
}

/// The elements that a wait is for, by condition.
#[derive(Debug, Clone)]
pub struct Search(Vec<Option<Sought>>);

/// The element that a condition is about.
#[derive(Debug, Clone)]
struct Sought {
    query: Option<Query>,
    selector: Option<Selector>,
}

/// What a read of the window shows of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sight {
    /// The process of the window that was read.
    pid: u32,
    /// Whether the window holds more than was read.
    is_cut: bool,
    /// By condition, the first element that it is about. An error when no window like this one has
    /// what a condition is about.
    elements: Result<Vec<Option<IndexedElement>>, Cannot>,
}

/// One `desktop_wait_for` call in progress.
#[derive(Debug, Clone)]
pub struct Wait {
    conditions: Vec<Condition>,
    search: Arc<Search>,
    deadline: MonoTime,
    /// When to list the windows, or `None` after the last time.
    next_list: Option<MonoTime>,
    /// The gap after that, which is [`FIRST_LIST_GAP_MS`] for the first list only.
    list_gap_ms: u64,
    /// `None` when no condition is about an element, and after the last read.
    reads: Option<Reads>,
    /// Why there is no use in waiting, once a look showed it.
    cannot: Option<Cannot>,
}

/// When to read the window whose elements a wait is for.
#[derive(Debug, Clone)]
struct Reads {
    hwnd: i64,
    /// What the last list said of the window: its title, and whether it is in front.
    listed: Option<(String, bool)>,
    next: MonoTime,
    /// The soonest a change may bring the next one forward to.
    soonest: MonoTime,
    /// The gap after the next one, which is [`FIRST_GAP_MS`] for the first only.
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
    /// The window's process, once a look had it.
    owner: Option<u32>,
    /// Whether it closed. A handle that comes back is another window's, so this stays.
    is_closed: bool,
    /// What a look found, and whether that was the first one.
    found: Option<(WaitMatch, bool)>,
    /// Whether a read has shown the element that is to go.
    was_there: bool,
    /// When the first read began that lacked it, of those since one showed it.
    missing_since: Option<MonoTime>,
    /// Whether the last read lacked the element and did not take all of the window.
    is_unread: bool,
}

#[derive(Debug, Clone)]
enum Wanted {
    Open { process: String, title: Option<Query> },
    Closed,
    Front,
    Element { is_to_go: bool },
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
        let conditions = call.conditions.into_iter().map(Condition::new);
        let (conditions, sought): (Vec<_>, _) =
            conditions.collect::<Result<Vec<_>, _>>()?.into_iter().unzip();
        let is_read = |condition: &&Condition| matches!(condition.wanted, Wanted::Element { .. });
        let mut windows = conditions.iter().filter(is_read).filter_map(|condition| condition.hwnd);
        let window = windows.next();
        if windows.any(|other| Some(other) != window) {
            return Err(WaitError::TwoWindows);
        }
        let reads = window.map(|hwnd| Reads {
            hwnd,
            listed: None,
            next: now,
            soonest: now,
            gap_ms: FIRST_GAP_MS,
            is_under_way: false,
            has_changed: false,
            has_looked_last: false,
        });
        Ok(Self {
            conditions,
            search: Arc::new(Search(sought)),
            deadline: after(now, nanos(u64::from(call.timeout_ms))),
            next_list: Some(now),
            list_gap_ms: FIRST_LIST_GAP_MS,
            reads,
            cannot: None,
        })
    }

    /// What to look for in a read of the window.
    #[must_use]
    pub fn search(&self) -> Arc<Search> {
        Arc::clone(&self.search)
    }

    /// Notes what came of the list that [`Check::List`] asked for: when it began, when it ended
    /// and, unless it failed, the windows, front to back.
    pub fn list(&mut self, began: MonoTime, now: MonoTime, windows: Option<&[WindowInfo]>) {
        let is_last = began >= self.deadline;
        let at_first = self.list_gap_ms == FIRST_LIST_GAP_MS;
        if let Some(windows) = windows {
            self.see(windows, is_last, at_first);
        }
        let gap = nanos(self.list_gap_ms).max(rest(began, now));
        self.next_list = (!is_last).then(|| after(now, gap).min(self.deadline));
        self.list_gap_ms = (self.list_gap_ms * 2).min(MAX_LIST_GAP_MS);
    }

    fn see(&mut self, windows: &[WindowInfo], is_last: bool, at_first: bool) {
        for condition in &mut self.conditions {
            if let Err(cannot) = condition.see(windows, is_last, at_first) {
                self.cannot = Some(cannot);
            }
        }
        if let Some(reads) = &mut self.reads {
            let window = windows.iter().find(|window| window.hwnd == reads.hwnd);
            let listed = window.map(|window| (window.title.get().clone(), window.is_foreground));
            if reads.listed != listed {
                reads.has_changed = true;
                reads.next = reads.next.min(reads.soonest);
            }
            reads.listed = listed;
        }
    }

    /// Notes what came of the read that [`Check::Read`] asked for: when it began, when it ended
    /// and, unless it failed, what [`Self::search`] found in it.
    pub fn read(&mut self, began: MonoTime, now: MonoTime, sight: Option<Sight>) {
        let Some(reads) = &mut self.reads else { return };
        // Between two lists the handle can have become another window's.
        let is_of = |pid| {
            let mut own = self.conditions.iter().filter(|it| it.hwnd == Some(reads.hwnd));
            own.all(|condition| condition.owner.is_none_or(|owner| owner == pid))
        };
        let sight = sight.filter(|sight| is_of(sight.pid));
        // A window that does not answer any more would not answer a last look.
        let is_last = began >= self.deadline || (now >= self.deadline && sight.is_none());
        let at_first = reads.gap_ms == FIRST_GAP_MS;
        let mut needs_one_more = false;
        if let Some(Sight { pid, is_cut, elements }) = sight {
            let elements = elements.unwrap_or_else(|cannot| {
                self.cannot = Some(cannot);
                Vec::new()
            });
            for (condition, element) in self.conditions.iter_mut().zip(elements) {
                if matches!(condition.wanted, Wanted::Element { .. }) {
                    condition.owner = Some(pid);
                    let look = Look { element, is_cut, began, is_last, at_first };
                    needs_one_more |= condition.look(look);
                }
            }
        }
        if is_last && (reads.has_looked_last || !needs_one_more) {
            self.reads = None;
            return;
        }
        let (rest, latest) =
            if is_last { (0, MonoTime(u64::MAX)) } else { (rest(began, now), self.deadline) };
        let next = |gap_ms| after(now, nanos(gap_ms).max(rest)).min(latest);
        let is_soon = reads.has_changed || needs_one_more;
        reads.soonest = next(FIRST_GAP_MS);
        reads.next = if is_soon { reads.soonest } else { next(reads.gap_ms) };
        reads.gap_ms = (reads.gap_ms * 2).min(MAX_GAP_MS);
        reads.is_under_way = false;
        reads.has_looked_last = is_last;
    }

    /// Says at `now` how the wait ended, or what it needs next.
    pub fn check(&mut self, now: MonoTime) -> Check {
        let mut conditions = (0_u8..).zip(&mut self.conditions);
        let found = conditions.find_map(|(at, condition)| Some((at, condition.found.take()?)));
        if let Some((condition, (found, at_first))) = found {
            return Check::Matched { condition, found, at_first };
        }
        if let Some(cannot) = self.cannot.or_else(|| self.without_windows()) {
            return Check::Cannot(cannot);
        }
        if self.next_list.is_some_and(|next| next <= now) {
            return Check::List;
        }
        let conditions = &self.conditions;
        let is_open = |reads: &&mut Reads| {
            conditions.iter().all(|c| c.hwnd != Some(reads.hwnd) || !c.is_closed)
        };
        let next_read = match self.reads.as_mut().filter(is_open) {
            Some(reads) if reads.is_under_way => {
                return self.next_list.map_or(Check::Reading, Check::Until);
            }
            Some(reads) if reads.next <= now => {
                reads.is_under_way = true;
                reads.has_changed = false;
                return Check::Read { hwnd: reads.hwnd };
            }
            reads => reads.map(|reads| reads.next),
        };
        let next = self.next_list.into_iter().chain(next_read).min();
        next.map_or(Check::TimedOut, Check::Until)
    }

    /// Whether each condition is about a window that is not there.
    fn without_windows(&self) -> Option<Cannot> {
        if !self.conditions.iter().all(|condition| condition.is_closed) {
            return None;
        }
        let has_closed = self.conditions.iter().any(|condition| condition.owner.is_some());
        let named = self.conditions.iter().find_map(|condition| condition.hwnd);
        named.filter(|_| !has_closed).map(Cannot::NoWindow).or(Some(Cannot::WindowClosed))
    }

    /// The conditions, by number, of which it takes more than [`Check::TimedOut`] to say that they
    /// did not hold.
    #[must_use]
    pub fn doubts(&self) -> Vec<(u8, Doubt)> {
        let doubt = |condition: &Condition| {
            let closed = condition.hwnd.filter(|_| condition.is_closed).map(Doubt::NoWindow);
            closed.or_else(|| condition.is_unread.then_some(Doubt::Unread))
        };
        let numbered = (0_u8..).zip(&self.conditions);
        numbered.filter_map(|(at, condition)| Some((at, doubt(condition)?))).collect()
    }
}

impl Search {
    /// Looks for the elements in all that was read of a window.
    #[must_use]
    pub fn look(&self, window: &WindowInfo, tree: &ElementTree) -> Sight {
        let of = TreeWindow { process: &window.process, class: &window.class };
        let first = |sought: &Option<Sought>| {
            sought.as_ref().map_or(Ok(None), |sought| sought.first_of(of, tree))
        };
        let elements = self.0.iter().map(first).collect();
        Sight { pid: window.pid, is_cut: tree.truncated, elements }
    }
}

impl Sought {
    fn first_of(
        &self,
        window: TreeWindow<'_>,
        tree: &ElementTree,
    ) -> Result<Option<IndexedElement>, Cannot> {
        let fits = match &self.selector {
            None => (0_u32..).zip(&tree.nodes).map(|(index, _)| index).collect(),
            Some(selector) => {
                refind::exact_matches(tree, window, selector).ok_or(Cannot::OtherWindow)?
            }
        };
        Ok(fits.into_iter().find_map(|index| {
            let info = &tree.nodes.get(usize::try_from(index).ok()?)?.info;
            let is_it = self.query.as_ref().is_none_or(|query| query.finds(info));
            is_it.then(|| IndexedElement { index, parent: None, info: info.clone(), value: None })
        }))
    }
}

/// What a read says about the element of a condition.
struct Look {
    element: Option<IndexedElement>,
    is_cut: bool,
    began: MonoTime,
    /// Whether it may be the last read.
    is_last: bool,
    at_first: bool,
}

impl Condition {
    /// The condition, with the element to look for if it is about one.
    fn new(wanted: WaitCondition) -> Result<(Self, Option<Sought>), WaitError> {
        let mut sought = None;
        let mut element = |is_to_go: bool, ElementQuery { hwnd, query, selector }: ElementQuery| {
            let query = query.as_deref().and_then(Query::new);
            if query.is_none() && selector.is_none() {
                return Err(WaitError::NoElement);
            }
            sought = Some(Sought { query, selector });
            Ok((Some(hwnd), Wanted::Element { is_to_go }))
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
        let condition = Self {
            hwnd,
            wanted,
            owner: None,
            is_closed: false,
            found: None,
            was_there: false,
            missing_since: None,
            is_unread: false,
        };
        Ok((condition, sought))
    }

    /// Notes what a list of the windows shows. `is_over` says that the time is up.
    fn see(&mut self, windows: &[WindowInfo], is_over: bool, at_first: bool) -> Result<(), Cannot> {
        let window = windows.iter().find(|window| Some(window.hwnd) == self.hwnd);
        if window.is_some_and(|window| window.is_eileen) {
            return Err(Refusal::EileensWindow.into());
        }
        self.owner = self.owner.or_else(|| window.map(|window| window.pid));
        let is_there = window.is_some_and(|window| Some(window.pid) == self.owner);
        self.is_closed |= self.hwnd.is_some() && !is_there;
        let closed = self.hwnd.filter(|_| self.is_closed);
        let closed = closed.map(|hwnd| WaitMatch::WindowClosed { hwnd });
        let found = match &self.wanted {
            Wanted::Open { process, title } => {
                let fits = |window: &&WindowInfo| {
                    let is_called = |title: &Query| title.is_in(window.title.get());
                    !window.is_eileen
                        && process_key(&window.process) == *process
                        && title.as_ref().is_none_or(is_called)
                };
                let mut open = windows.iter().filter(fits);
                let shows = open.clone().find(|window| !window.is_cloaked);
                let found = shows.or_else(|| open.next().filter(|_| is_over));
                found.cloned().map(WaitMatch::Window)
            }
            Wanted::Closed => closed,
            Wanted::Front => {
                let front = window.filter(|window| window.is_foreground && !self.is_closed);
                front.cloned().map(WaitMatch::Window)
            }
            Wanted::Element { is_to_go } => closed.filter(|_| *is_to_go),
        };
        if let Some(found) = found {
            self.found = Some((found, at_first));
        }
        Ok(())
    }

    /// Notes what a read shows of the element, and says whether it takes one more to tell that it
    /// is gone.
    fn look(&mut self, look: Look) -> bool {
        let Look { element, is_cut, began, is_last, at_first } = look;
        self.is_unread = is_cut && element.is_none();
        if !matches!(self.wanted, Wanted::Element { is_to_go: true }) {
            self.found = element.map(|element| (WaitMatch::Element(element), at_first));
            return false;
        }
        if element.is_some() {
            self.was_there = true;
            self.missing_since = None;
        }
        if element.is_some() || is_cut {
            return false;
        }
        let since = *self.missing_since.get_or_insert(began);
        let one_more = self.was_there || is_last;
        let enough = if one_more { GONE_AFTER_MS } else { NEVER_THERE_MS };
        if began.0.saturating_sub(since.0) < nanos(enough) {
            return one_more;
        }
        let gone = |hwnd| WaitMatch::ElementGone { hwnd, was_there: self.was_there };
        self.found = self.hwnd.map(|hwnd| (gone(hwnd), false));
        false
    }
}

const fn nanos(ms: u64) -> u64 {
    ms.saturating_mul(NANOS_PER_MS)
}

/// How long nobody looks after a look from `began` to `now`, at least.
const fn rest(began: MonoTime, now: MonoTime) -> u64 {
    now.0.saturating_sub(began.0).saturating_mul(REST)
}

const fn after(time: MonoTime, nanos: u64) -> MonoTime {
    MonoTime(time.0.saturating_add(nanos))
}

#[cfg(test)]
mod tests;
