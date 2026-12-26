//! The visible intent: what the user sees before input lands on a window, and the wait in which
//! they can stop it (BUILD.md section 2.6, "Visible intent").
//!
//! [`intent`] says where an action lands and names it, for the HUD to show
//! ([`BusEvent::DesktopIntent`]). [`IntentWait`] then runs `desktop.visible_intent_ms`. After a
//! cancel, [`alternatives`] gives the elements that "no, the other one" can mean.
//!
//! # What shows
//!
//! - Nothing, and no wait, for a window the user cannot see: one that is minimized or cloaked, on
//!   no monitor, or wholly behind the window in front. Only the front window counts as hiding
//!   another, because it has the keyboard focus, which the see-through overlays of games and
//!   recorders do not take. What is not known never skips the wait.
//! - The outline is a small square around the point an action names, else the part of the element
//!   that is in the window, else the window. A drag spans its start and its end.
//! - The label names the action and its target. What is typed never shows, only how much of it,
//!   and for a password field not even that. The element's name is the app's own text, so it
//!   stands in quotes and cannot pass for Eileen's words, and it is the name that is cut when the
//!   label is long, not its end quote or the app. The app is named when no name of an element says
//!   where the action goes, or when another window lies over the target. Its name is never read
//!   from the window's title, which a page can write.
//!
//! # A word begun in time counts
//!
//! People need a moment to see the outline and speak, and a word is recognized only after it was
//! said, so a stop word would come too late for most waits. So speech that begins during the wait
//! holds the action ([`IntentWait::hold`]) until the core has said whether it was meant for Eileen,
//! as it does when someone talks over an answer (section 2.8). When the core does not say so in
//! [`ANSWER_MS`], the action does not happen.

use eileen_contracts::bus::BusEvent;
use eileen_contracts::desktop::{ElementInfo, Monitor, Point, Rect, WindowInfo};
use eileen_contracts::ids::{MonoTime, TurnId};
use eileen_contracts::tools::desktop::MouseButton;
use eileen_platform::ElementTree;
use eileen_platform::chord::Chord;

use crate::placement::common;
use crate::refind::fold;
use crate::send_like::is_ignored;
use crate::show::AppName;
use crate::tree::clean;

/// The longest label, in characters.
pub const MAX_LABEL_CHARS: usize = 64;

/// The side of the square around a point, in physical pixels.
pub const POINT_BOX_PX: u32 = 32;

/// The most elements [`alternatives`] gives.
pub const MAX_ALTERNATIVES: usize = 3;

/// How long the core has to say whether speech was meant for Eileen: the 600 ms it takes to decide
/// (section 2.8), and time for the message to come.
pub const ANSWER_MS: u32 = 1_000;

/// The longest that an action is shown before it happens, in milliseconds, whatever the settings
/// say: the core waits for the whole call only so long.
pub const MAX_WAIT_MS: u16 = 5_000;

/// How much of a name is read for the label.
const READ_CHARS: usize = 200;

/// The most turns that the core judges at once for one action.
const MAX_TURNS: usize = 4;

const NANOS_PER_MS: u64 = 1_000_000;

/// The input an intent announces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action<'a> {
    /// A click, with the mouse or through UI Automation.
    Click {
        /// The button.
        button: MouseButton,
        /// How many clicks.
        count: u8,
    },
    /// A value set through UI Automation.
    SetValue,
    /// Typed text.
    TypeText {
        /// How many characters.
        chars: usize,
    },
    /// A key chord.
    PressKeys {
        /// The chord.
        chord: &'a Chord,
    },
    /// A scroll.
    Scroll,
    /// A drag from the target to a point.
    Drag {
        /// Where it ends.
        to: Point,
    },
}

/// Where an action lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target<'a> {
    /// The window.
    pub window: &'a WindowInfo,
    /// The name of its app.
    pub app: &'a AppName,
    /// The element, when the action names one.
    pub element: Option<&'a ElementInfo>,
    /// The point, when the action names one.
    pub point: Option<Point>,
}

/// What the HUD shows before an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Intent {
    /// Where the action lands, in physical virtual-screen pixels.
    pub rect: Rect,
    /// What it is.
    pub label: String,
}

impl Intent {
    /// The event that shows it for this long. A held action's is sent again, for [`ANSWER_MS`].
    #[must_use]
    pub fn event(&self, for_ms: u32) -> BusEvent {
        BusEvent::DesktopIntent { rect: self.rect, label: self.label.clone(), until_ms: for_ms }
    }
}

/// The intent to show before `action`, or `None` when the user cannot see the window. `front` is
/// the window in front, when it is known. Input that needs its window in front brings it there
/// first and asks here after that, because only then does the user see where it lands.
#[must_use]
pub fn intent(
    action: Action<'_>,
    target: Target<'_>,
    front: Option<&WindowInfo>,
    monitors: &[Monitor],
) -> Option<Intent> {
    let over = front.filter(|front| {
        let is_shown = !front.is_minimized && !front.is_cloaked && !front.is_eileen;
        is_shown && front.z_order < target.window.z_order
    });
    let over = over.map(|front| front.frame_rect);
    if !is_visible(target.window, over, monitors) {
        return None;
    }
    let rect = rect(action, target);
    let is_behind = over.is_some_and(|over| common(over, rect).is_some());
    Some(Intent { rect, label: label(action, target, is_behind) })
}

/// Whether a part of the window is on a monitor and not behind the window in front, whose frame is
/// `over`.
fn is_visible(window: &WindowInfo, over: Option<Rect>, monitors: &[Monitor]) -> bool {
    let frame = window.frame_rect;
    let is_seen = |screen: Rect| {
        let part = common(frame, screen);
        part.is_some() && part != part.and_then(|part| common(part, over?))
    };
    let is_on_screen = match monitors {
        [] => is_seen(frame),
        monitors => monitors.iter().any(|monitor| is_seen(monitor.rect)),
    };
    is_on_screen && !window.is_minimized && !window.is_cloaked
}

fn rect(action: Action<'_>, target: Target<'_>) -> Rect {
    let frame = target.window.frame_rect;
    let in_window = |element: &ElementInfo| common(element.rect, frame);
    let start = match target.point {
        Some(point) => around(point),
        None => target.element.and_then(in_window).unwrap_or(frame),
    };
    if let Action::Drag { to } = action { span(start, around(to)) } else { start }
}

const fn around(point: Point) -> Rect {
    let half = POINT_BOX_PX.cast_signed() / 2;
    Rect {
        x: point.x.saturating_sub(half),
        y: point.y.saturating_sub(half),
        w: POINT_BOX_PX,
        h: POINT_BOX_PX,
    }
}

/// The smallest rectangle that holds both.
fn span(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    let length = |start: i32, a: i32, a_len: u32, b: i32, b_len: u32| {
        let end = (i64::from(a) + i64::from(a_len)).max(i64::from(b) + i64::from(b_len));
        u32::try_from(end - i64::from(start)).unwrap_or(u32::MAX)
    };
    Rect { x, y, w: length(x, a.x, a.w, b.x, b.w), h: length(y, a.y, a.h, b.y, b.h) }
}

/// The action and its target in words. `is_behind` says that another window lies over the target.
fn label(action: Action<'_>, target: Target<'_>, is_behind: bool) -> String {
    let is_secret = target.element.is_some_and(|element| element.is_password);
    let (verb, joint) = match action {
        Action::Click { button, count } => clicks(button, count),
        Action::SetValue => ("Set".to_owned(), ""),
        Action::TypeText { .. } if is_secret => ("Type".to_owned(), "into "),
        Action::TypeText { chars: 1 } => ("Type 1 character".to_owned(), "into "),
        Action::TypeText { chars } => (format!("Type {chars} characters"), "into "),
        Action::PressKeys { chord } => (format!("Press {}", keys(*chord)), "in "),
        Action::Scroll => ("Scroll".to_owned(), ""),
        Action::Drag { .. } => ("Drag".to_owned(), ""),
    };
    let app = target.app.as_str();
    let app = if app.is_empty() { "the window" } else { app };
    let Some(element) = target.element else {
        let joint = if joint == "into " { joint } else { "in " };
        return cut(&format!("{verb} {joint}{app}"), MAX_LABEL_CHARS);
    };
    let name = one_line(element.name.get()).replace('"', "'");
    if name.is_empty() {
        let kind = words(&element.control_type);
        return cut(&format!("{verb} {joint}the {kind} in {app}"), MAX_LABEL_CHARS);
    }
    let place = if is_behind { format!(" in {app}") } else { String::new() };
    let rest = format!("{verb} {joint}\"\"{place}").chars().count();
    let name = cut(&name, MAX_LABEL_CHARS.saturating_sub(rest));
    cut(&format!("{verb} {joint}\"{name}\"{place}"), MAX_LABEL_CHARS)
}

/// The words for a click, and the one that goes before an element's name.
fn clicks(button: MouseButton, count: u8) -> (String, &'static str) {
    let verb = match button {
        MouseButton::Left if count == 2 => return ("Double-click".to_owned(), ""),
        MouseButton::Left => "Click",
        MouseButton::Right => "Right-click",
        MouseButton::Middle => "Middle-click",
    };
    if count > 1 { (format!("{verb} {count} times"), "on ") } else { (verb.to_owned(), "") }
}

/// A chord as menus write it: `Ctrl+Enter`.
fn keys(chord: Chord) -> String {
    let mut is_start = true;
    let capital = |c: char| {
        let shown = if is_start { c.to_ascii_uppercase() } else { c };
        is_start = c == '+';
        shown
    };
    chord.to_string().chars().map(capital).collect()
}

/// A control type in words: `ListItem` is `list item`.
fn words(control_type: &str) -> String {
    let mut words = String::new();
    for c in control_type.chars().filter(char::is_ascii_alphabetic) {
        if c.is_ascii_uppercase() && !words.is_empty() {
            words.push(' ');
        }
        words.push(c.to_ascii_lowercase());
    }
    if words.is_empty() { "element".to_owned() } else { words }
}

/// What can be read of a text from the screen, on one line. One that shows nothing is empty.
fn one_line(text: &str) -> String {
    let text = clean(text.trim_start(), READ_CHARS);
    if text.chars().all(is_ignored) {
        return String::new();
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The first `most` characters of a text, the last one an ellipsis when it goes on.
fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let Some(kept) = most.checked_sub(1) else { return String::new() };
    let kept: String = text.chars().take(kept).collect();
    format!("{}\u{2026}", kept.trim_end())
}

/// What the action does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    /// It goes ahead.
    Proceed,
    /// It waits: ask again at this time, and when the core says something before.
    Wait(MonoTime),
    /// It does not happen, because the user said so. The input lock is free again.
    Cancelled,
    /// It does not happen: someone spoke, and the core did not say in time what was meant.
    Unanswered,
}

/// The wait between an intent and its action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntentWait {
    until: MonoTime,
    /// The turns that the core has not judged yet, and when it has to have judged them all.
    held: Vec<TurnId>,
    due: MonoTime,
    /// How the wait ended. That stays.
    end: Option<Gate>,
}

impl IntentWait {
    /// Starts the wait of `desktop.visible_intent_ms` at `now`.
    #[must_use]
    pub const fn start(now: MonoTime, wait_ms: u16) -> Self {
        let until = after(now, wait_ms as u64);
        Self { until, held: Vec::new(), due: until, end: None }
    }

    /// Holds the action, because someone began to speak: `turn` is what the core has to judge.
    /// Returns whether the action was still waiting.
    pub fn hold(&mut self, now: MonoTime, turn: TurnId) -> bool {
        if self.end.is_some() {
            return false;
        }
        if !self.held.contains(&turn) {
            self.held.push(turn);
            self.due = after(now.min(self.until), ANSWER_MS.into());
        }
        if self.held.len() > MAX_TURNS {
            self.end = Some(Gate::Unanswered);
        }
        true
    }

    /// Lets the action go on, because `turn` was not meant for Eileen. Any other turn that the
    /// core has not judged holds it still: a "no" is not lost because the television speaks next.
    pub fn release(&mut self, turn: TurnId) {
        self.held.retain(|held| *held != turn);
    }

    /// Cancels the action. Returns whether it was still waiting: once it has gone ahead, a stop
    /// word is for the job, not for the action.
    pub fn cancel(&mut self) -> bool {
        let is_waiting = self.end.is_none();
        self.end = self.end.or(Some(Gate::Cancelled));
        is_waiting
    }

    /// What the action would do at `now`. That ends nothing, so what the user says still counts.
    #[must_use]
    pub fn look(&self, now: MonoTime) -> Gate {
        let (until, end) = if self.held.is_empty() {
            (self.until, Gate::Proceed)
        } else {
            (self.due, Gate::Unanswered)
        };
        match self.end {
            Some(end) => end,
            None if now < until => Gate::Wait(until),
            None => end,
        }
    }

    /// What the action does at `now`. Any answer but [`Gate::Wait`] is final.
    pub fn poll(&mut self, now: MonoTime) -> Gate {
        let gate = self.look(now);
        if !matches!(gate, Gate::Wait(_)) {
            self.end = Some(gate);
        }
        gate
    }
}

const fn after(time: MonoTime, ms: u64) -> MonoTime {
    MonoTime(time.0.saturating_add(ms.saturating_mul(NANOS_PER_MS)))
}

/// The elements of the window that "the other one" can mean after an action on `cancelled`: of the
/// same type and in sight. First those of the same name, such as the "Delete" of another row, then
/// those beside it, then the rest, each from near to far.
#[must_use]
pub fn alternatives(tree: &ElementTree, cancelled: u32) -> Vec<u32> {
    let target = usize::try_from(cancelled).ok().and_then(|at| tree.nodes.get(at));
    let (Some(target), Some(window)) = (target, tree.nodes.first()) else { return Vec::new() };
    let name = fold(target.info.name.get());
    let mut others: Vec<_> = (0_u32..)
        .zip(&tree.nodes)
        .filter(|(index, node)| {
            *index != cancelled
                && node.info.control_type == target.info.control_type
                && common(node.info.rect, window.info.rect).is_some()
        })
        .map(|(index, node)| {
            let is_namesake = !name.is_empty() && fold(node.info.name.get()) == name;
            let is_beside = node.parent == target.parent;
            (!is_namesake, !is_beside, distance(node.info.rect, target.info.rect), index)
        })
        .collect();
    others.sort_unstable();
    others.into_iter().take(MAX_ALTERNATIVES).map(|(.., index)| index).collect()
}

/// How far apart the middles of two rectangles are, across and down together, in half pixels.
fn distance(a: Rect, b: Rect) -> u64 {
    let twice = |start: i32, length: u32| 2 * i64::from(start) + i64::from(length);
    let across = twice(a.x, a.w).abs_diff(twice(b.x, b.w));
    across.saturating_add(twice(a.y, a.h).abs_diff(twice(b.y, b.h)))
}

#[cfg(test)]
mod tests;
