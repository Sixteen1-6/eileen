//! How the answers read: a line for each window, and what is in front, focused and marked.
//!
//! Text from the screen stands in quotes, with quotes and line breaks escaped, so it cannot pass
//! for a line of the answer ([`crate::tree`]). So does a name that is more than one plain word.

use std::fmt::{self, Display, Write as _};

use eileen_contracts::core_io::Verification;
use eileen_contracts::desktop::{
    ElementInfo, Monitor, PresentationState, Rect, Selection, WindowInfo, WindowRef,
};
use eileen_contracts::tools::ResultBudget;
use eileen_contracts::tools::brain::Detail;
use eileen_contracts::tools::desktop::{
    LaunchCandidate, SelectionOutput, SnapshotId, VolumeGetOutput, WaitMatch, WindowState,
    WindowUnknown,
};
use eileen_platform::WindowPlacement;

use super::Failure;
use super::consent::Question;
use super::desk::Look;
use super::press::{After, Came};
use super::value::{Also, Holds};
use crate::selection::MAX_SELECTION_CHARS;
use crate::specs::BUDGET;
use crate::state::Field;
use crate::tree::{LONGEST_WORD, clean, quoted, quoted_whole, word};
use crate::wait::Doubt;

/// The longest title and element name in a line, in characters.
const SHORT: usize = 120;

/// A text on one line.
pub(super) fn joined(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The start of a text that is longer than this, with an ellipsis for the rest of it.
pub(super) fn shortened(text: String, longest: usize) -> String {
    if text.chars().nth(longest).is_none() {
        return text;
    }
    text.chars().take(longest - 1).chain(['\u{2026}']).collect()
}

/// A name that an app gives: on one line, without what cannot be read, and no longer than any text
/// of an answer.
pub(super) fn one_line(text: &str) -> String {
    shortened(joined(&clean(text, usize::MAX)), MAX_SELECTION_CHARS)
}

/// How much of the marked text an answer about the whole desktop shows.
const GLIMPSE: usize = 300;

/// The room of an answer, in tokens.
const ROOM: usize = BUDGET.tokens() as usize;

/// What of it is left to the windows, however many screens there are.
const FOR_WINDOWS: usize = 300;

/// The room for a line that counts what did not fit.
const REST: usize = 20;

/// A window in one line, with where it is when that is asked for.
struct Line<'a> {
    window: &'a WindowInfo,
    with_place: bool,
}

impl Display for Line<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let window = self.window;
        write!(f, "hwnd {} {}", window.hwnd, word(&window.process))?;
        if window.is_private {
            f.write_str(" (private)")?;
        } else {
            write!(f, " {}", quoted(window.title.get(), SHORT))?;
        }
        let states = [
            (window.is_foreground, ", in front"),
            (window.is_minimized, ", minimized"),
            (window.is_cloaked, ", hidden or on another desktop"),
        ];
        states.iter().filter(|(is, _)| *is).try_for_each(|(_, state)| f.write_str(state))?;
        if let Some(screen) = window.monitor_ordinal {
            write!(f, ", screen {screen}")?;
        }
        if self.with_place && !window.is_minimized {
            write!(f, ", at {}", Place(window.frame_rect))?;
        }
        Ok(())
    }
}

/// A rectangle by its top left corner and its size.
struct Place(Rect);

impl Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Rect { x, y, w, h } = self.0;
        write!(f, "{x},{y} {w}x{h}")
    }
}

/// Adds a line for each of `items` as far as the text stays within `room`, and counts the rest.
fn add<T>(text: &mut String, room: usize, items: &[T], line: impl Fn(&T) -> String, rest: &str) {
    let mut spent = ResultBudget::count(text) + REST;
    for (at, item) in items.iter().enumerate() {
        let line = line(item) + "\n";
        spent += ResultBudget::count(&line);
        if spent > room {
            let _infallible = writeln!(text, "{rest}: {}.", items.len() - at);
            break;
        }
        text.push_str(&line);
    }
}

/// Adds the windows that are not Eileen's own.
fn add_windows(text: &mut String, windows: &[WindowInfo], with_place: bool) {
    let shown: Vec<_> = windows.iter().filter(|window| !window.is_eileen).collect();
    if shown.is_empty() {
        text.push_str("No other app has a window open.\n");
        return;
    }
    text.push_str("Windows, front to back:\n");
    let line = |window: &&WindowInfo| format!(" {}", Line { window, with_place });
    add(text, ROOM, &shown, line, "Windows behind these");
}

/// What could not be read, on a line of its own.
fn add_unknown(text: &mut String, unknown: &[&str]) {
    if !unknown.is_empty() {
        let _infallible = writeln!(text, "Not known right now: {}.", unknown.join(", "));
    }
}

/// The windows, with how many minimized ones the caller did not ask for.
pub(super) fn windows(windows: &[WindowInfo], minimized: usize, are_screens_known: bool) -> String {
    let mut text = String::new();
    if !are_screens_known {
        add_unknown(&mut text, &[Field::Monitors.name()]);
    }
    if minimized > 0 {
        let _infallible = writeln!(text, "Minimized windows, not listed: {minimized}.");
    }
    if minimized == 0 || !windows.is_empty() {
        add_windows(&mut text, windows, true);
    }
    text
}

/// Which of the conditions of a wait holds, and what it found. What the first look shows can be old.
pub(super) fn happened(
    condition: u8,
    found: &WaitMatch,
    at_first: bool,
    can_be_hidden: bool,
) -> String {
    let what = match found {
        WaitMatch::Window(window) => Line { window, with_place: true }.to_string(),
        WaitMatch::WindowClosed { hwnd } if at_first => format!("no window has the hwnd {hwnd}"),
        WaitMatch::WindowClosed { hwnd } => format!("hwnd {hwnd} is closed"),
        WaitMatch::Element(_) => "the element is there".to_owned(),
        WaitMatch::ElementGone { was_there: true, .. } => {
            "the element was there and is gone".to_owned()
        }
        WaitMatch::ElementGone { was_there: false, .. } => {
            "the element is not there, and was not there during the wait".to_owned()
        }
    };
    let holds = if at_first { "held at the first look already" } else { "holds" };
    let is_gone = matches!(found, WaitMatch::ElementGone { .. });
    let but = if is_gone && can_be_hidden { ", unless it is in a row out of sight" } else { "" };
    format!("conditions[{condition}] {holds}: {what}{but}\n")
}

/// That the time of a wait is up, with what nobody could tell by then: `failed` names the looks
/// that brought nothing at last, and why.
pub(super) fn nothing_happened(
    timeout_ms: u32,
    doubts: &[(u8, Doubt)],
    failed: &[(&str, &Failure)],
) -> String {
    let is_unread = |(_, doubt): &(u8, Doubt)| *doubt == Doubt::Unread;
    let is_known = failed.is_empty() && !doubts.iter().any(is_unread);
    let what = if is_known { "none of it happened" } else { "no look showed any of it" };
    let mut lines = vec![format!("{timeout_ms} ms passed, and {what}.")];
    lines.extend(doubts.iter().map(|(at, doubt)| match doubt {
        Doubt::Unread => {
            format!("conditions[{at}] may hold all the same: the window holds more than was read.")
        }
        Doubt::NoWindow(hwnd) => {
            format!("conditions[{at}] cannot hold any more: no window has the hwnd {hwnd}.")
        }
    }));
    lines.extend(
        failed.iter().map(|(look, why)| format!("The last {look} failed: {}.", why.told())),
    );
    lines.join("\n") + "\n"
}

/// Why an outline of a browser's window has no page.
pub(super) const NO_PAGE: &str = "Nothing on this browser's page was read: it is blank, or the \
                                  browser has not said yet what is there. Read the window again in \
                                  a few seconds.\n";

/// Under which number the last read of a wait is kept.
pub(super) fn kept(hwnd: i64, id: SnapshotId) -> String {
    format!("snapshot_id {id} is the last read of hwnd {hwnd}.\n")
}

/// How a window stands after a change, or already did, with a note on what its app did not allow.
pub(super) fn placed(hwnd: i64, now: &WindowPlacement, was_so: bool, note: &str) -> String {
    let already = if was_so { " already" } else { "" };
    let frame = Place(now.frame);
    let how = match now.state {
        WindowState::Normal => format!("at {frame}{already}"),
        WindowState::Minimized => format!("minimized{already}"),
        WindowState::Maximized => format!("maximized{already}, at {frame}"),
    };
    format!("hwnd {hwnd} is {how}.{note}\n")
}

/// That a window which should fill the screen does not.
pub(super) const SMALLER: &str = " Its app keeps it smaller than the screen.";

/// That a window has another frame than this one.
pub(super) fn missed(asked: Rect) -> String {
    format!(
        " Asked for was {}: its app keeps a size or a place of its own, or the user could not take \
         hold of the window there.",
        Place(asked)
    )
}

/// That a window is in front, or was already.
pub(super) fn in_front(hwnd: i64, was_so: bool) -> String {
    let already = if was_so { " already" } else { "" };
    format!("hwnd {hwnd} is in front{already}.\n")
}

/// That a window came forward for the user to look at, and what Eileen says with it.
pub(super) fn shown(hwnd: i64, line: &str) -> String {
    format!("hwnd {hwnd} is in front, and the user is told: {}\n", quoted(line, SHORT))
}

/// A name as the caller gave it.
pub(super) fn said(name: &str) -> String {
    quoted(name, SHORT)
}

/// An app by the name that it is shown under.
fn app(app: &LaunchCandidate) -> String {
    quoted(app.name.get(), SHORT)
}

/// Which app a launch would open.
pub(super) fn would_open(one: &LaunchCandidate) -> String {
    format!("That would open {}. Nothing was opened yet.\n", app(one))
}

/// Which apps a name can mean, when that is no single one. Those that have one name are told by
/// their identifiers too, unless that is where they are.
pub(super) fn could_be(said: &str, likely: &[LaunchCandidate]) -> String {
    let is_twin =
        |one: &LaunchCandidate| likely.iter().filter(|it| it.name == one.name).count() > 1;
    let named = likely.iter().map(|one| {
        let id = one.id.get();
        let tells = is_twin(one) && !id.contains(['/', '\\']);
        app(one) + &if tells { format!(" ({})", word(id)) } else { String::new() }
    });
    let named = named.collect::<Vec<_>>().join(", ");
    format!(
        "No single app here is called {}, so nothing was opened. It may be one of these: {named}. \
         Ask the user which one they mean.\n",
        self::said(said)
    )
}

/// That an app was opened, or came forward when it was open already, and how its window stands.
pub(super) fn opened(one: &LaunchCandidate, window: &WindowInfo, is_new: bool) -> String {
    let what = if is_new { "is open now" } else { "was open already" };
    let how = if window.is_foreground {
        "in front"
    } else if window.is_minimized {
        "minimized"
    } else {
        "but not in front"
    };
    format!("{} {what}. Its window is hwnd {}, {how}.\n", app(one), window.hwnd)
}

/// That an app was started, and why its window is not known.
pub(super) fn started(
    one: &LaunchCandidate,
    (reason, failed): (WindowUnknown, Option<&Failure>),
    waited_ms: u32,
) -> String {
    // Those two ask for another try, which is what must not come of this.
    let failed = failed.filter(|why| !matches!(why, Failure::Slow | Failure::NoAnswer));
    let failed = failed.map(Failure::told);
    let app = app(one);
    match reason {
        WindowUnknown::NotInTime => {
            let failed = failed.map(|why| format!(" The last look for it failed: {why}."));
            format!(
                "{app} was started and showed no window within {waited_ms} ms.{} One can still \
                 come, so wait for it and do not start the app again.\n",
                failed.unwrap_or_default()
            )
        }
        WindowUnknown::NotReadable => {
            let why = failed.unwrap_or_else(|| "nothing answered in time".to_owned());
            format!(
                "{app} was started. Which window is its own is not known: {why}. Do not start the \
                 app again.\n"
            )
        }
        WindowUnknown::Ended => format!(
            "{app} was started, and no process of it was found after that. It may have handed over \
             to another app, so look at the windows, and do not start it again.\n"
        ),
    }
}

/// What came of asking a window to close.
pub(super) fn closed(hwnd: i64, is_closed: bool) -> String {
    let what = if is_closed {
        "is closed"
    } else {
        "is still open: its app may be asking the user something, so look at the windows"
    };
    format!("hwnd {hwnd} {what}.\n")
}

/// Why the user has to say yes first.
pub(super) fn reasons(question: &Question) -> String {
    let mut reasons: Vec<_> = question.reasons.iter().map(|reason| reason.why()).collect();
    reasons.dedup();
    reasons.join(", and ")
}

/// What was pressed, and what came of it as far as anybody knows.
pub(super) fn pressed(
    own: (&str, &str),
    hwnd: i64,
    checked: &Verification,
    after: Option<After>,
) -> String {
    let now = stands(own.0, checked);
    let what = control(own);
    format!("Pressed {what} in hwnd {hwnd}.{now}{}\n", front_since(after))
}

/// What a text was put into, what that holds since, and what else has changed.
pub(super) fn set(
    own: (&str, &str),
    hwnd: i64,
    (text, holds, also): (&str, &Holds, &[Also]),
    after: Option<After>,
) -> String {
    let now = match holds {
        Holds::It if text.is_empty() => "It is empty now".to_owned(),
        Holds::It => "It holds that now".to_owned(),
        Holds::Another(Some(now)) if now.is_empty() => "It is empty now".to_owned(),
        Holds::Another(Some(now)) => format!("It holds {} now", quoted(now, SHORT)),
        Holds::Another(None) => "It holds something longer now".to_owned(),
        Holds::WhatItHeld => "It did not take that, and holds what it held before".to_owned(),
        Holds::Gone => "It is gone now".to_owned(),
        Holds::Begun => "Its app is not done with that yet".to_owned(),
        Holds::Unknown => "Nothing says what it holds now".to_owned(),
    };
    let also = also.iter().map(|also| match also {
        Also::Replaced => " What it held before is gone.",
        Also::Here => " The cursor is in it now.",
        Also::Moved => " The user's cursor is not where it was.",
    });
    let also = also.collect::<String>();
    format!("Set {} in hwnd {hwnd}. {now}.{also}{}\n", control(own), front_since(after))
}

/// An element by its type and its name.
fn control((kind, name): (&str, &str)) -> String {
    format!("{} {}", word(kind), quoted(name, SHORT))
}

/// What is in front after something was done in a window, and whether that window is still there.
fn front_since(after: Option<After>) -> String {
    let Some(After { came, is_closed, is_asked }) = after else {
        return " What is in front now is not known.".to_owned();
    };
    let window = |now: Option<WindowRef>| {
        now.map_or_else(|| "no window".to_owned(), |now| format!("hwnd {}", now.hwnd))
    };
    let came = match came {
        Came::Nothing => String::new(),
        Came::Other(now) => format!(" In front now: {}.", window(now)),
        Came::InTheWay { now, is_back } => {
            let back = match is_back {
                Some(true) => "The user's window is back there",
                Some(false) => "The user's window did not come back",
                None => "Whether the user's window is back is not known",
            };
            format!(" That put {} in front. {back}.", window(now))
        }
    };
    let closed = if is_closed { " That window is closed now." } else { "" };
    let asked = " The system asks the user for their finger or password now.";
    let asked = if is_asked { asked } else { "" };
    format!("{closed}{came}{asked}")
}

/// How a control stands once it was pressed, as far as the platform says ([`super::press`]).
fn stands(control: &str, checked: &Verification) -> String {
    let is_switch = matches!(control, "Button" | "CheckBox");
    let is_on = checked.observed.get().as_bool();
    let now = is_on.map_or("", |is_on| match (is_on, is_switch) {
        (true, true) => " It is on now.",
        (false, true) => " It is off now.",
        (true, false) => " It is chosen now.",
        (false, false) => " It is not chosen now.",
    });
    match checked.kind.as_str() {
        "is_on" if is_on.is_none() => " It is partly on now.".to_owned(),
        "is_on" => now.to_owned(),
        "begun" => format!(" Its app is not done with that yet.{now}"),
        "gone" => " It is gone now.".to_owned(),
        _ => String::new(),
    }
}

/// How loud the computer is, after a change or as it was before.
pub(super) fn volume(now: VolumeGetOutput, was_so: bool) -> String {
    let already = if was_so { " already" } else { "" };
    let muted = if now.muted { ", and it is muted" } else { "" };
    format!("The volume is at {} percent{already}{muted}.\n", now.percent)
}

/// What a look found, with its number.
pub(super) fn state(seq: u64, look: &Look, detail: Detail) -> String {
    let Look { state, is_partial, refusal } = look;
    let front = state.windows.iter().find(|window| window.is_foreground);
    let front = front.map_or_else(
        || "No window is in front.".to_owned(),
        |window| format!("In front: {}", Line { window, with_place: false }),
    );
    let mut lines = vec![format!("seq {seq}"), front];
    lines.extend(state.focused_element.as_ref().map(focused));
    let marked = state.selection.as_ref();
    lines.extend(marked.map(|it| format!("Marked text{}", marks_of(it, *is_partial, GLIMPSE))));
    lines.extend(presenting(state.presentation).map(str::to_owned));
    if state.mic_in_use_elsewhere {
        lines.push("Another app is using the microphone.".to_owned());
    }
    let mut text = lines.join("\n") + "\n";
    // Nobody waits for the caret, and most systems report it only while somebody types.
    let is_missed = |name: &&str| *name != Field::Caret.name();
    let unknown: Vec<_> = state.degraded.iter().map(String::as_str).filter(is_missed).collect();
    add_unknown(&mut text, &unknown);
    if let Some(refusal) = refusal {
        let _infallible = writeln!(text, "The system says why: {refusal}.");
    }
    add(&mut text, ROOM - FOR_WINDOWS, &state.monitors, screen, "Screens not listed");
    add_windows(&mut text, &state.windows, detail == Detail::Full);
    text
}

fn focused(element: &ElementInfo) -> String {
    let secret = if element.is_password { ", a password field" } else { "" };
    let kind = word(&element.control_type);
    format!("Focus: {kind} {}{secret}", quoted(element.name.get(), SHORT))
}

/// The marked text, and in which window it is, so that a caller can act on that one.
pub(super) fn selection(front: Option<&WindowInfo>, found: &SelectionOutput) -> String {
    let window = front.map(|it| format!(" in hwnd {} {}", it.hwnd, word(&it.process)));
    let marks = found.selection.as_ref();
    let marks = marks.map(|it| marks_of(it, found.partial, MAX_SELECTION_CHARS));
    format!("Marked text{}{}\n", window.unwrap_or_default(), marks.unwrap_or_default())
}

/// The first `longest` characters of the marked text, and whether there may be more than it holds.
fn marks_of(selection: &Selection, is_partial: bool, longest: usize) -> String {
    let part = if is_partial { ", in part" } else { "" };
    format!("{part}: {}", quoted_whole(selection.text.get(), longest))
}

fn screen(monitor: &Monitor) -> String {
    let name = quoted(&monitor.friendly_name, LONGEST_WORD);
    format!("Screen {}: {name}, at {}", monitor.ordinal, Place(monitor.rect))
}

const fn presenting(state: PresentationState) -> Option<&'static str> {
    Some(match state {
        PresentationState::Normal => return None,
        PresentationState::Busy => "The system says that the user is busy.",
        PresentationState::FullScreen => "An app fills the whole screen.",
        PresentationState::Presentation => "The user is presenting.",
        PresentationState::Recording => "The screen is being recorded.",
        PresentationState::QuietHours => "The user has turned notifications off.",
    })
}
