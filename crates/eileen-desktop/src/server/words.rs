//! How the answers read: a line for each window, and what is in front, focused and marked.
//!
//! Text from the screen stands in quotes, with quotes and line breaks escaped, so it cannot pass
//! for a line of the answer ([`crate::tree`]). So does a name that is more than one plain word.

use std::fmt::{self, Display, Write as _};

use eileen_contracts::desktop::{
    ElementInfo, Monitor, PresentationState, Rect, Selection, WindowInfo,
};
use eileen_contracts::tools::ResultBudget;
use eileen_contracts::tools::brain::Detail;
use eileen_contracts::tools::desktop::SelectionOutput;

use super::desk::Look;
use crate::selection::MAX_SELECTION_CHARS;
use crate::specs::BUDGET;
use crate::state::Field;
use crate::tree::{LONGEST_WORD, quoted, quoted_whole, word};

/// The longest title and element name in a line, in characters.
const SHORT: usize = 120;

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
