//! The `DesktopState` cache (BUILD.md section 2.6, `DesktopState`): one object that says what the
//! user is looking at, filled from the platform's reads and kept current by the changes its event
//! hooks send, for whoever follows the desktop between calls. `desktop_state` itself asks the
//! platform at every call ([`crate::server`]).
//!
//! A field the cache cannot vouch for is listed in `degraded`, never reported as empty. It keeps
//! its last value for context. That is every field until its first value, a field the backend
//! reports lost ([`StateCache::lose`]), and one that newer facts contradict. A decision that must
//! not act on a stale value checks [`StateCache::is_known`] or reads the value through an accessor
//! that gives `None` while it is degraded. The caller reads a degraded field again.
//!
//! # One rule
//!
//! When two facts disagree, the older one lapses. A change is as old as its arrival. A read is as
//! old as its beginning ([`StateCache::begin_read`]), because the hooks' thread goes on reporting
//! while a slow read is under way, so a read never undoes a change that came meanwhile. The facts
//! that have to agree:
//!
//! - The focused element is in the foreground window. The focus also lapses when it was known
//!   before the foreground moved, since Chromium and Electron windows send no focus event when
//!   they come forward. The selection and the caret lapse when the focus moves.
//! - The foreground window and the focused one are in the window list. A window that comes forward
//!   without being listed shows that the list missed it opening.
//! - The window list agrees with what a single change says: a handle it holds has not gone to
//!   another process, a window that changed was listed, and as many windows are above it.
//!
//! A full read of the windows is the only thing that makes the list whole again, because single
//! changes cannot show what else was missed. It decides which windows there are, their order and
//! which one is in front. The newer details of the windows that changed while it ran stay. When
//! a window opened, closed or moved meanwhile, neither the read nor the changes show the order of
//! all of them, so the read is refused and the caller reads again.
//!
//! The backend names windows as the list does: a foreground window that it does not list (the
//! taskbar, the desktop) as none, and a menu's or drop-down's elements by the window that opened
//! it.
//!
//! The windows stay in z-order without gaps, at most [`MAX_WINDOWS`] of them, and `is_foreground`
//! holds for the window the cache vouches is in the foreground and for no other. The recent
//! references keep the newest [`MAX_REFERENCES`], one entry a thing. `now_playing` is the core's
//! to merge, so a snapshot leaves it empty.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use eileen_contracts::desktop::{
    DesktopChange, DesktopState, ElementInfo, Monitor, PresentationState, Rect, Reference,
    Selection, WindowInfo, WindowRef,
};
use eileen_contracts::ids::WallTime;

use crate::show::ShowConditions;

/// The most windows the cache holds. One more drops the bottom one and degrades the list.
pub const MAX_WINDOWS: usize = 512;

/// The most recent references a state carries (section 3.3.9).
pub const MAX_REFERENCES: usize = 8;

/// A field of `DesktopState` the cache can be unsure of, named as `degraded` lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field {
    /// `monitors`.
    Monitors,
    /// `windows`.
    Windows,
    /// `foreground`.
    Foreground,
    /// `focused_element`.
    FocusedElement,
    /// `selection`.
    Selection,
    /// `caret`.
    Caret,
    /// `presentation`.
    Presentation,
    /// `mic_in_use_elsewhere`.
    MicInUseElsewhere,
}

impl Field {
    /// Every field, in `DesktopState`'s order.
    pub const ALL: [Self; 8] = [
        Self::Monitors,
        Self::Windows,
        Self::Foreground,
        Self::FocusedElement,
        Self::Selection,
        Self::Caret,
        Self::Presentation,
        Self::MicInUseElsewhere,
    ];

    /// Its name in `DesktopState` and in `degraded`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Monitors => "monitors",
            Self::Windows => "windows",
            Self::Foreground => "foreground",
            Self::FocusedElement => "focused_element",
            Self::Selection => "selection",
            Self::Caret => "caret",
            Self::Presentation => "presentation",
            Self::MicInUseElsewhere => "mic_in_use_elsewhere",
        }
    }

    /// The fields that say something about this one's value, and so lapse with it.
    const fn dependents(self) -> &'static [Self] {
        match self {
            Self::Foreground => &[Self::FocusedElement, Self::Selection, Self::Caret],
            Self::FocusedElement => &[Self::Selection, Self::Caret],
            Self::Monitors
            | Self::Windows
            | Self::Selection
            | Self::Caret
            | Self::Presentation
            | Self::MicInUseElsewhere => &[],
        }
    }
}

/// When a read of a field began ([`StateCache::begin_read`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadStart {
    field: Field,
    at: u64,
}

/// A full read of the windows that is under way.
#[derive(Debug, Clone)]
struct WindowsRead {
    start: ReadStart,
    /// The windows named since it began: as a change last described them, or `None` for one that
    /// was only said to be in front or to have the focus, and that the list lacks.
    named: BTreeMap<i64, Option<WindowInfo>>,
    /// Whether a window closed since it began, or too many were named.
    overtaken: bool,
}

/// The desktop as the platform last described it.
#[derive(Debug, Clone)]
pub struct StateCache {
    monitors: Vec<Monitor>,
    windows: Vec<WindowInfo>,
    foreground: Option<WindowRef>,
    focused_element: Option<ElementInfo>,
    selection: Option<Selection>,
    caret: Option<Rect>,
    references: Vec<Reference>,
    presentation: PresentationState,
    mic_in_use_elsewhere: bool,
    degraded: BTreeSet<Field>,
    /// Counts the changes, the losses and the reads begun.
    clock: u64,
    /// The clock when each field's value was seen or lost. For the windows, when the list last
    /// showed that a window is not there: at a close, or when a full read began.
    seen: BTreeMap<Field, u64>,
    windows_read: Option<WindowsRead>,
}

impl Default for StateCache {
    fn default() -> Self {
        Self::new()
    }
}

impl StateCache {
    /// A cache that knows nothing yet: every field is degraded.
    #[must_use]
    pub fn new() -> Self {
        Self {
            monitors: Vec::new(),
            windows: Vec::new(),
            foreground: None,
            focused_element: None,
            selection: None,
            caret: None,
            references: Vec::new(),
            presentation: PresentationState::Normal,
            mic_in_use_elsewhere: false,
            degraded: Field::ALL.into_iter().collect(),
            clock: 0,
            seen: BTreeMap::new(),
            windows_read: None,
        }
    }

    /// Applies one change from the platform's hooks. Returns whether the state changed, a field
    /// turning known or degraded included, so an identical change need not be passed on.
    pub fn apply(&mut self, change: DesktopChange) -> bool {
        let now = self.tick();
        self.take(change, now)
    }

    /// Notes that a read of a field begins. Call it before the platform is asked, and hand what it
    /// gives to [`StateCache::read`] or, for the windows, to [`StateCache::set_windows`]. To read
    /// the foreground and the focus together, begin with the foreground.
    pub fn begin_read(&mut self, field: Field) -> ReadStart {
        let start = ReadStart { field, at: self.tick() };
        if field == Field::Windows {
            self.windows_read =
                Some(WindowsRead { start, named: BTreeMap::new(), overtaken: false });
        }
        start
    }

    /// Takes the value a read found, given as the change that carries it. Returns whether the
    /// state changed. The value is dropped when a newer one arrived or was lost since.
    pub fn read(&mut self, start: ReadStart, value: DesktopChange) -> bool {
        !self.is_overtaken(start) && self.take(value, start.at)
    }

    /// Takes a full read of the windows, front to back by `z_order`. Returns `false` when the read
    /// was refused and the caller should read again: a later one has begun, or a window opened,
    /// closed or moved while it ran. More than [`MAX_WINDOWS`] windows leave the list degraded.
    #[must_use = "a refused read leaves the list as it was"]
    pub fn set_windows(&mut self, start: ReadStart, mut read: Vec<WindowInfo>) -> bool {
        let Some(under_way) = self.windows_read.take_if(|under_way| under_way.start == start)
        else {
            return false;
        };
        let found: BTreeMap<_, _> = read.iter().map(|w| (w.hwnd, w.z_order)).collect();
        let settled = under_way.named.iter().all(|(hwnd, window)| {
            let place = found.get(hwnd);
            place.is_some() && window.as_ref().is_none_or(|window| place == Some(&window.z_order))
        });
        if under_way.overtaken || !settled {
            return false;
        }
        read.sort_by_key(|window| window.z_order);
        let mut newer = under_way.named;
        let mut listed = BTreeSet::new();
        self.windows = read
            .into_iter()
            .filter(|window| listed.insert(window.hwnd))
            .map(|window| newer.remove(&window.hwnd).flatten().unwrap_or(window))
            .collect();
        if self.windows.len() > MAX_WINDOWS {
            self.windows.truncate(MAX_WINDOWS);
            self.degraded.insert(Field::Windows);
        } else {
            self.degraded.remove(&Field::Windows);
        }
        self.seen.insert(Field::Windows, start.at);
        let front = self.windows.iter().find(|window| window.is_foreground).map(reference_to);
        if !self.is_overtaken(ReadStart { field: Field::Foreground, ..start }) {
            if front.is_some() {
                self.set_foreground(front, start.at);
            } else if self.foreground.is_some() {
                self.lapse(Field::Foreground, start.at);
            }
        }
        self.settle();
        self.renumber();
        true
    }

    /// Marks a field degraded because its read failed, unless a newer value arrived since.
    /// Returns whether it was known before.
    pub fn read_failed(&mut self, start: ReadStart) -> bool {
        let newer = if start.field == Field::Windows {
            self.windows_read.as_ref().is_none_or(|under_way| under_way.start != start)
        } else {
            self.is_overtaken(start)
        };
        !newer && self.lose(start.field)
    }

    /// Marks a field degraded because the hook that kept it current stopped, with what depends on
    /// it: the focus on the foreground, and the selection and the caret on the focus. Returns
    /// whether it was known before.
    pub fn lose(&mut self, field: Field) -> bool {
        let was_known = self.is_known(field);
        let now = self.tick();
        if field == Field::Windows {
            self.windows_read = None;
        }
        self.lapse(field, now);
        self.renumber();
        was_known
    }

    /// Whether the cache vouches for a field.
    #[must_use]
    pub fn is_known(&self, field: Field) -> bool {
        !self.degraded.contains(&field)
    }

    /// The windows front to back, whether or not the cache vouches for the list
    /// ([`StateCache::is_known`] with [`Field::Windows`] tells).
    #[must_use]
    pub fn windows(&self) -> &[WindowInfo] {
        &self.windows
    }

    /// The presentation state, or `None` while it is degraded.
    #[must_use]
    pub fn presentation(&self) -> Option<PresentationState> {
        self.is_known(Field::Presentation).then_some(self.presentation)
    }

    /// Whether another app is using the microphone, or `None` while it is degraded.
    #[must_use]
    pub fn mic_in_use_elsewhere(&self) -> Option<bool> {
        self.is_known(Field::MicInUseElsewhere).then_some(self.mic_in_use_elsewhere)
    }

    /// The foreground window, or `None` while it is degraded or no window has it
    /// ([`StateCache::is_known`] tells the two apart).
    #[must_use]
    pub fn foreground(&self) -> Option<WindowRef> {
        self.foreground.filter(|_| self.is_known(Field::Foreground))
    }

    /// What `Show` needs from the desktop, with the caller's physical idle time.
    #[must_use]
    pub fn show_conditions(&self, idle: Option<Duration>) -> ShowConditions {
        ShowConditions {
            idle,
            call: self.mic_in_use_elsewhere(),
            presentation: self.presentation(),
        }
    }

    /// The state as one object, captured at the caller's wall time.
    #[must_use]
    pub fn snapshot(&self, captured_at: WallTime) -> DesktopState {
        DesktopState {
            captured_at,
            monitors: self.monitors.clone(),
            windows: self.windows.clone(),
            foreground: self.foreground,
            focused_element: self.focused_element.clone(),
            selection: self.selection.clone(),
            caret: self.caret,
            recent_references: self.references.clone(),
            presentation: self.presentation,
            mic_in_use_elsewhere: self.mic_in_use_elsewhere,
            now_playing: None,
            degraded: self.degraded.iter().map(|field| field.name().to_owned()).collect(),
        }
    }

    const fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// When a field's value was last seen or lost.
    fn seen(&self, field: Field) -> u64 {
        self.seen.get(&field).copied().unwrap_or(0)
    }

    /// Whether a field's value was seen or lost after a read of it began.
    fn is_overtaken(&self, start: ReadStart) -> bool {
        self.seen(start.field) > start.at
    }

    /// Takes a value seen at `at`; whether the state changed.
    fn take(&mut self, change: DesktopChange, at: u64) -> bool {
        let degraded = self.degraded.clone();
        let changed = match change {
            DesktopChange::WindowOpened(window) => self.place(window, true),
            DesktopChange::WindowChanged(window) => self.place(window, false),
            DesktopChange::WindowClosed { hwnd } => self.close(hwnd),
            DesktopChange::Foreground(window) => self.set_foreground(window, at),
            DesktopChange::Focus(element) => self.set_focus(element, at),
            DesktopChange::Selection(selection) => {
                self.vouch(Field::Selection, at);
                replace(&mut self.selection, selection)
            }
            DesktopChange::Caret(caret) => {
                self.vouch(Field::Caret, at);
                replace(&mut self.caret, caret)
            }
            DesktopChange::Monitors(monitors) => {
                self.vouch(Field::Monitors, at);
                replace(&mut self.monitors, monitors)
            }
            DesktopChange::Presentation(state) => {
                self.vouch(Field::Presentation, at);
                replace(&mut self.presentation, state)
            }
            DesktopChange::MicInUseElsewhere(in_use) => {
                self.vouch(Field::MicInUseElsewhere, at);
                replace(&mut self.mic_in_use_elsewhere, in_use)
            }
            DesktopChange::Reference(reference) => self.refer(reference),
        };
        self.settle();
        self.renumber();
        changed || self.degraded != degraded
    }

    /// Vouches for a field's value, seen at `at`.
    fn vouch(&mut self, field: Field, at: u64) {
        self.degraded.remove(&field);
        self.seen.insert(field, at);
    }

    /// No longer vouches for a field, nor for the dependents that are older than `at`, by what was
    /// seen then.
    fn lapse(&mut self, field: Field, at: u64) {
        self.degraded.insert(field);
        self.seen.insert(field, at);
        for dependent in field.dependents() {
            if self.seen(*dependent) < at {
                self.degraded.insert(*dependent);
                self.seen.insert(*dependent, at);
            }
        }
    }

    fn set_foreground(&mut self, window: Option<WindowRef>, at: u64) -> bool {
        let moved = !self.is_known(Field::Foreground) || self.foreground != window;
        self.vouch(Field::Foreground, at);
        let focus = self.focused_element.as_ref().map(|element| element.window);
        let kept = self.is_known(Field::FocusedElement) && focus == window;
        if moved && !kept && self.seen(Field::FocusedElement) < at {
            self.lapse(Field::FocusedElement, at);
        }
        replace(&mut self.foreground, window)
    }

    fn set_focus(&mut self, element: Option<ElementInfo>, at: u64) -> bool {
        if self.focused_element != element {
            self.lapse(Field::FocusedElement, at);
        }
        self.vouch(Field::FocusedElement, at);
        replace(&mut self.focused_element, element)
    }

    /// Lets the older of two facts lapse where they disagree.
    fn settle(&mut self) {
        let focus = self.focused_element.as_ref().map(|element| element.window);
        for (field, window) in
            [(Field::Foreground, self.foreground), (Field::FocusedElement, focus)]
        {
            let Some(window) = window.filter(|window| self.is_known(field) && !self.holds(*window))
            else {
                continue;
            };
            if self.seen(field) < self.seen(Field::Windows) {
                self.lapse(field, self.seen(Field::Windows));
            } else {
                self.degraded.insert(Field::Windows);
                self.note(window.hwnd, None);
            }
        }
        let both = self.is_known(Field::Foreground) && self.is_known(Field::FocusedElement);
        if both && focus.is_some() && focus != self.foreground {
            let (front, focused) = (self.seen(Field::Foreground), self.seen(Field::FocusedElement));
            let older = if focused < front { Field::FocusedElement } else { Field::Foreground };
            self.lapse(older, focused.max(front));
        }
    }

    /// Puts a window where its `z_order` says, replacing an earlier one of its handle; whether the
    /// list changed.
    fn place(&mut self, mut window: WindowInfo, opened: bool) -> bool {
        let this = reference_to(&window);
        let mut old = self.windows.iter().position(|held| held.hwnd == window.hwnd);
        let mut missed = !opened && old.is_none();
        if old.is_some() && !self.holds(this) {
            self.close(window.hwnd);
            (old, missed) = (None, true);
        }
        let others = self.windows.len() - usize::from(old.is_some());
        let above = usize::try_from(window.z_order).unwrap_or(usize::MAX);
        if missed || above > others {
            self.degraded.insert(Field::Windows);
        }
        self.note(window.hwnd, Some(&window));
        if window.is_foreground && self.is_known(Field::Foreground) && self.foreground != Some(this)
        {
            self.lapse(Field::Foreground, self.clock);
        }
        let at = above.min(others);
        window.z_order = u32::try_from(at).unwrap_or(u32::MAX);
        window.is_foreground = self.foreground() == Some(this);
        if let Some(index) = old {
            if index == at && self.windows.get(index) == Some(&window) {
                return false;
            }
            self.windows.remove(index);
        }
        self.windows.insert(at, window);
        if self.windows.len() > MAX_WINDOWS {
            self.windows.truncate(MAX_WINDOWS);
            self.degraded.insert(Field::Windows);
        }
        true
    }

    /// Drops a closed window; whether the list held it. The foreground and the focus lapse when
    /// they were in it, since the list is now newer.
    fn close(&mut self, hwnd: i64) -> bool {
        self.seen.insert(Field::Windows, self.clock);
        if let Some(under_way) = &mut self.windows_read {
            under_way.overtaken = true;
        }
        let held = self.windows.len();
        self.windows.retain(|window| window.hwnd != hwnd);
        self.windows.len() != held
    }

    /// Notes for a full read under way that a window was named, and how a change described it.
    fn note(&mut self, hwnd: i64, window: Option<&WindowInfo>) {
        if let Some(under_way) = self.windows_read.as_mut().filter(|read| !read.overtaken) {
            under_way.named.insert(hwnd, window.cloned());
            under_way.overtaken = under_way.named.len() > MAX_WINDOWS;
        }
    }

    /// Puts a reference first, dropping an earlier entry for the same thing and the oldest past
    /// [`MAX_REFERENCES`].
    fn refer(&mut self, reference: Reference) -> bool {
        let same = |r: &Reference| {
            r.kind == reference.kind
                && r.label == reference.label
                && r.window == reference.window
                && r.path == reference.path
        };
        if self.references.first() == Some(&reference) {
            return false;
        }
        self.references.retain(|r| !same(r));
        self.references.insert(0, reference);
        self.references.truncate(MAX_REFERENCES);
        true
    }

    /// Whether the list holds a window, by handle and process.
    fn holds(&self, window: WindowRef) -> bool {
        self.windows.iter().any(|held| reference_to(held) == window)
    }

    /// Sets every window's `z_order` to its position and `is_foreground` to whether the cache
    /// vouches it is the foreground window.
    fn renumber(&mut self) {
        let foreground = self.foreground();
        for (index, window) in self.windows.iter_mut().enumerate() {
            window.z_order = u32::try_from(index).unwrap_or(u32::MAX);
            window.is_foreground = foreground == Some(reference_to(window));
        }
    }
}

/// A window by its handle and process.
pub(crate) const fn reference_to(window: &WindowInfo) -> WindowRef {
    WindowRef { hwnd: window.hwnd, pid: window.pid }
}

/// Stores a value; whether it is another one.
fn replace<T: PartialEq>(slot: &mut T, value: T) -> bool {
    let changed = *slot != value;
    *slot = value;
    changed
}

#[cfg(test)]
mod tests;
