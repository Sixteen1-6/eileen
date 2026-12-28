//! Which windows are ones to the user, what they show, and which of them is in front.
//!
//! The window server says what is on the screen, in which order, and waits for no app. It does not
//! say what a window is called, that a popup belongs to another window, or that one is minimized. The
//! windows' own apps do, as far as they answer.

use std::collections::BTreeMap;

use eileen_contracts::desktop::{Rect, WindowInfo, sanitize};

use crate::browsers::Browser;
use crate::ffi::{Described, Frame, Marks, Said, SaidWindow};
use crate::names;
use crate::seen::Seen;

/// `kCGNormalWindowLevel`: an ordinary window.
const ORDINARY: i64 = 0;
/// `kCGFloatingWindowLevel`: a palette, or a small player that stays above the windows of other apps.
const FLOATING: i64 = 3;
/// `kCGModalPanelWindowLevel`: a dialog that its app waits for.
const DIALOG: i64 = 8;

/// The least width and height of a window that somebody uses, in points. Smaller ones are an app's
/// helpers, or the mark that macOS puts on a window whose picture another app takes.
const LEAST: f64 = 40.0;

/// The most characters of a title that are kept.
const TITLE: usize = 500;

/// The programs in which macOS asks for the user's finger or password, in windows of a level of
/// their own. `eileen-desktop`'s guard knows the same ones, and leaves the user alone while one asks.
const ASK_FOR_THE_PERSON: [&str; 3] = ["SecurityAgent", "coreautha", "loginwindow"];

/// The program that draws Stage Manager's strip at the side of the screen. The picture of each window that
/// is put aside there, and the icon of its app, are windows of this program's.
const STAGE_MANAGER: &str =
    "/System/Library/CoreServices/WindowManager.app/Contents/MacOS/WindowManager";

/// A process that has windows.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct App {
    /// What the user knows it by.
    pub(crate) name: String,
    pub(crate) is_eileens: bool,
    /// Whether its windows only show pictures of others, which are listed themselves.
    pub(crate) has_pictures: bool,
    /// How its windows show that they are not private, if it is a browser.
    pub(crate) browser: Option<Browser>,
    /// What it says of its windows, if it answered.
    pub(crate) says: Option<Said>,
    /// Its windows that were listed before and that it does not name, as they are on another desktop
    /// than the user or as it hangs. Without a title is one that did not answer either.
    pub(crate) unnamed: Vec<SaidWindow>,
}

impl App {
    /// The app that runs this program.
    pub(crate) fn new(program: &str) -> Self {
        Self {
            name: names::process(program).to_owned(),
            is_eileens: names::is_eileens(program),
            has_pictures: program == STAGE_MANAGER,
            ..Self::default()
        }
    }

    /// Whether anybody asks it about its windows. Eileen leaves her own alone, and those that ask for
    /// the person's finger or password answer to nobody.
    pub(crate) fn is_asked(&self) -> bool {
        !self.is_eileens && !self.has_pictures && !self.asks_for_the_person()
    }

    fn asks_for_the_person(&self) -> bool {
        ASK_FOR_THE_PERSON.contains(&self.name.as_str())
    }

    /// What is said of one of its windows, by the app or else by the window itself.
    pub(crate) fn said(&self, number: u32) -> Option<&SaidWindow> {
        let named = self.says.as_ref().and_then(|says| of(says, number));
        named.or_else(|| self.unnamed.iter().find(|said| said.number == number))
    }

    /// Whether one of its windows is a window to the user, by what the app says, or nothing when that
    /// does not tell.
    fn has(&self, window: &Described) -> Option<bool> {
        if self.has_pictures {
            return Some(false);
        }
        if self.unnamed.iter().any(|said| said.number == window.number) {
            return Some(true);
        }
        let says = self.tells()?;
        Some(of(says, window.number).is_some_and(|said| !self.is_part(window, said, says)))
    }

    /// What it says of its windows. An app that has none by its own account does not tell.
    fn tells(&self) -> Option<&Said> {
        self.says.as_ref().filter(|says| !says.windows.is_empty())
    }

    /// Whether a window is only a part of another one, such as the list under an address bar. It has no
    /// button to close it and no kind, and mostly neither a title nor the user's typing. What a browser
    /// asks about a page can have both, and unlike a small player it has the level of the other windows.
    fn is_part(&self, window: &Described, said: &SaidWindow, says: &Said) -> bool {
        let is_quiet = said.title.is_empty() && says.focused != Some(window.number);
        let is_question = self.browser.is_some() && window.level == ORDINARY;
        said.kind == "AXUnknown" && !said.closes && (is_quiet || is_question)
    }
}

/// Whether macOS asks for the user's finger or password in one of these windows, which are on the
/// screen. `program` says what a process runs.
pub(crate) fn asks_for_the_person(
    on_screen: &[Described],
    program: impl Fn(u32) -> Option<String>,
) -> bool {
    let nobody = Seen::new();
    let mut shown = on_screen.iter().filter(|window| shows(window, &nobody));
    shown.any(|window| program(window.pid).is_some_and(|it| App::new(&it).asks_for_the_person()))
}

/// The processes to ask for `windows`: those with a window to the user, on the screen or not. `seen` is
/// the list from before.
pub(crate) fn owners(everywhere: &[Described], seen: &Seen) -> impl Iterator<Item = (u32, bool)> {
    let mut owners: BTreeMap<u32, bool> = BTreeMap::new();
    for window in everywhere.iter().filter(|window| shows(window, seen) && is_one(window)) {
        *owners.entry(window.pid).or_default() |= window.is_on_screen;
    }
    owners.into_iter()
}

/// Where a window is that is not on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// On another desktop of the user's.
    Elsewhere,
    /// In the Dock.
    Minimized,
    /// Hidden with its app.
    Hidden,
}

/// The numbers of the windows that are not on the screen and of which nobody says anything, neither their
/// apps nor the list from before. Each is in one of these [`places`], or no window to the user: an app
/// keeps some for later, and macOS has its own.
pub(crate) fn unnamed<'a>(
    everywhere: &'a [Described],
    on_screen: &'a [Described],
    apps: &'a BTreeMap<u32, App>,
    seen: &'a Seen,
) -> impl Iterator<Item = u32> + 'a {
    let is_unnamed = |window: &&Described| {
        let app = apps.get(&window.pid);
        is_one(window) && app.is_none_or(|app| app.said(window.number).is_none())
    };
    away(everywhere, on_screen, seen).filter(is_unnamed).map(|window| window.number)
}

/// Where the [`unnamed`] windows are that the user can get back, by the marks that the window server
/// keeps of them.
pub(crate) fn places(marks: &[Marks]) -> BTreeMap<u32, Place> {
    marks.iter().filter_map(|marks| Some((marks.number, place(marks)?))).collect()
}

/// Where a window of its own is, or nothing for any other. One on another desktop shows there, whether
/// the user is there or not. yabai tells windows by the same marks.
///
/// One that its app has put away does not show, nor does a tab behind another one, though the window
/// server still has both on that desktop for as long as the app keeps them. A sheet and a popover are
/// parts of another window. What macOS itself adds is neither an ordinary window nor a dialog, such as
/// the bar over an app in full-screen mode.
const fn place(marks: &Marks) -> Option<Place> {
    /// Of the attributes.
    const SHOWS: u64 = 1 << 1;
    /// Of the tags, which `CGSInternal` calls document, floating and modal.
    const ORDINARY: u64 = 1;
    const DIALOG: u64 = 1 << 1 | 1 << 31;
    /// Of the tags too.
    const HIDDEN: u64 = 1 << 39;
    const MINIMIZED: u64 = 1 << 60;
    let is_one = marks.tags & ORDINARY != 0 || marks.tags & DIALOG == DIALOG;
    if !is_one || marks.parent != 0 {
        None
    } else if marks.attributes & SHOWS != 0 {
        Some(Place::Elsewhere)
    } else if marks.tags & MINIMIZED != 0 {
        Some(Place::Minimized)
    } else if marks.tags & HIDDEN != 0 {
        Some(Place::Hidden)
    } else {
        None
    }
}

/// The windows with something to see that are not on the screen.
fn away<'a>(
    everywhere: &'a [Described],
    on_screen: &'a [Described],
    seen: &'a Seen,
) -> impl Iterator<Item = &'a Described> {
    let is_off = |window: &&Described| on_screen.iter().all(|one| one.number != window.number);
    everywhere.iter().filter(is_off).filter(|window| shows(window, seen))
}

/// The windows that are ones to the user, front to back, then those that are minimized or hidden.
/// `front` is the process in front, `seen` the list from before, and `places` says where the [`unnamed`]
/// ones are.
///
/// `everywhere` was read before the apps were asked and `on_screen` after, because an app that puts a
/// window away does not answer until it has. One that closed meanwhile counts as hidden until the next
/// look. One that is there and not listed would count as closed for good to whoever waits for that.
pub(crate) fn windows(
    everywhere: &[Described],
    on_screen: &[Described],
    front: Option<u32>,
    apps: &BTreeMap<u32, App>,
    seen: &Seen,
    places: &BTreeMap<u32, Place>,
) -> Vec<WindowInfo> {
    let nobody = App::default();
    let mut windows: Vec<(WindowInfo, i64)> = Vec::new();
    for window in on_screen.iter().filter(|window| shows(window, seen)) {
        let app = apps.get(&window.pid).unwrap_or(&nobody);
        if app.asks_for_the_person() || is_one(window) && app.has(window) != Some(false) {
            windows.push((info(window, app), window.level));
        }
    }
    let is_front = |window: &WindowInfo| Some(window.pid) == front;
    let listed = |number: Option<u32>| {
        let number = i64::from(number?);
        windows.iter().position(|(window, _)| window.hwnd == number)
    };
    // What the user types goes to the document, though its palettes are above it. What they type into a
    // part of a window goes to that window.
    let says = front.and_then(|pid| apps.get(&pid)?.says.as_ref());
    let foreground = says
        .and_then(|says| listed(says.focused).or_else(|| listed(says.main)))
        .or_else(|| windows.iter().position(|(one, level)| is_front(one) && *level != FLOATING))
        .or_else(|| windows.iter().position(|(window, _)| is_front(window)));
    if let Some((window, _)) = foreground.and_then(|nth| windows.get_mut(nth)) {
        window.is_foreground = true;
    }
    let away = away(everywhere, on_screen, seen).filter_map(|window| {
        let app = apps.get(&window.pid)?;
        let place = places.get(&window.number);
        // An app names those that the user has put away, also from another desktop. So one that it leaves
        // out is none, unless it says nothing at all.
        let is_kept = |place: &Place| *place == Place::Elsewhere || app.tells().is_none();
        if app.has(window) != Some(true) && !place.is_some_and(is_kept) {
            return None;
        }
        let said = app.said(window.number).map(|said| said.is_minimized);
        let is_minimized = said.unwrap_or(matches!(place, Some(Place::Minimized)));
        Some(WindowInfo { is_minimized, is_cloaked: !is_minimized, ..info(window, app) })
    });
    let listed = windows.into_iter().map(|(window, _)| window).chain(away);
    listed.zip(0..).map(|(window, z_order)| WindowInfo { z_order, ..window }).collect()
}

/// The window of an app that the user works in: its main one, or else the one that has their typing, or
/// the first that it names. A picture that it shows while it starts is none, for that has no button to
/// close it and no kind.
pub(crate) fn main_window(says: &Said) -> Option<u32> {
    let named = [says.main, says.focused].into_iter().flatten().filter_map(|one| of(says, one));
    let mut windows = named.chain(&says.windows);
    windows.find(|said| said.kind != "AXUnknown" || said.closes).map(|said| said.number)
}

fn of(says: &Said, number: u32) -> Option<&SaidWindow> {
    says.windows.iter().find(|said| said.number == number)
}

fn info(window: &Described, app: &App) -> WindowInfo {
    let said = app.said(window.number);
    let name = if app.name.is_empty() { &window.owner } else { &app.name };
    let is_private = app.browser.as_ref().is_some_and(|browser| {
        // A browser that did not answer said nothing about its windows.
        said.is_none_or(|said| browser.may_be_private(said))
    });
    let title = said.filter(|_| !is_private).map_or("", |said| said.title.as_str());
    WindowInfo {
        hwnd: window.number.into(),
        pid: window.pid,
        process: name.clone(),
        exe_version: None,
        title: sanitize(title, TITLE),
        class: String::new(),
        monitor_ordinal: None,
        frame_rect: rect(window.frame),
        z_order: 0,
        is_minimized: false,
        is_cloaked: false,
        is_foreground: false,
        is_eileen: app.is_eileens,
        is_private,
        url_host: None,
    }
}

/// Whether there is something to see of it. One that was listed before counts at any size, because on
/// its way to the Dock a window shrinks to 36 points while its app answers nobody.
fn shows(window: &Described, seen: &Seen) -> bool {
    let is_large = window.frame.w >= LEAST && window.frame.h >= LEAST;
    window.alpha > 0.0 && (is_large || seen.has_window(window.number))
}

/// Whether it is on a level where apps have their windows.
const fn is_one(window: &Described) -> bool {
    matches!(window.level, ORDINARY | FLOATING | DIALOG)
}

/// The place in whole points. Its edges are rounded and not its size, so that two windows side by side
/// stay so.
pub(crate) fn rect(Frame { x, y, w, h }: Frame) -> Rect {
    let (left, top, right, bottom) = (whole(x), whole(y), whole(x + w), whole(y + h));
    Rect { x: left, y: top, w: left.abs_diff(right), h: top.abs_diff(bottom) }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a cast from a float stops at the ends of the type"
)]
const fn whole(length: f64) -> i32 {
    length.round() as i32
}

#[cfg(test)]
mod tests;
