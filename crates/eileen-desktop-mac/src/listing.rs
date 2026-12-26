//! Which windows are ones to the user, what they show, and which of them is in front.
//!
//! The window server says what is on the screen, in which order, and waits for no app. It does not
//! say what a window is called, that a popup belongs to another window, or that one is minimized. The
//! windows' own apps do, as far as they answer.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use eileen_contracts::desktop::{Rect, WindowInfo, sanitize};

use crate::browsers::Browser;
use crate::ffi::{Described, Frame, Said, SaidWindow};
use crate::names;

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

/// A process that has windows.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct App {
    /// What the user knows it by.
    pub(crate) name: String,
    pub(crate) is_eileens: bool,
    /// How its windows show that they are not private, if it is a browser.
    pub(crate) browser: Option<Browser>,
    /// What it says of its windows, if anybody knows.
    pub(crate) says: Option<Said>,
    /// Whether it does not answer, so that this is what it said the last time.
    pub(crate) is_silent: bool,
}

impl App {
    /// The app that runs this program.
    pub(crate) fn new(program: &str) -> Self {
        let name = names::process(program).to_owned();
        Self { name, is_eileens: names::is_eileens(program), ..Self::default() }
    }

    /// Whether anybody asks it about its windows. Eileen leaves her own alone, and those that ask for
    /// the person's finger or password answer to nobody.
    pub(crate) fn is_asked(&self) -> bool {
        !self.is_eileens && !self.asks_for_the_person()
    }

    fn asks_for_the_person(&self) -> bool {
        ASK_FOR_THE_PERSON.contains(&self.name.as_str())
    }

    /// Whether one of its windows on the screen is a window to the user, by what the app says. An app
    /// that says nothing, or that has no window by its own account, does not tell, and neither does a
    /// silent one of a window that it has not named yet.
    fn has(&self, window: &Described) -> bool {
        let known = self.says.as_ref().filter(|says| !says.windows.is_empty());
        known.is_none_or(|says| {
            let said = of(says, window.number);
            said.map_or(self.is_silent, |said| !self.is_part(window, said, says))
        })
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

/// What each app last said of its windows, which counts for as long as it says nothing more: an app that
/// hangs changes nothing. Otherwise a window of it that is minimized would not be listed, and to whoever
/// waits for that it would have closed.
#[derive(Debug, Default)]
pub(crate) struct Memory(Mutex<BTreeMap<u32, Said>>);

impl Memory {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }

    /// Has each app that says nothing say what it said the last time, and keeps what the others say
    /// for as long as they have a window.
    pub(crate) fn complete(&self, apps: &mut BTreeMap<u32, App>, everywhere: &[Described]) {
        let mut last = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        last.retain(|pid, _| everywhere.iter().any(|window| window.pid == *pid));
        for (pid, app) in apps {
            if let Some(says) = &app.says {
                last.insert(*pid, says.clone());
            } else {
                app.is_silent = true;
                app.says = last.get(pid).cloned();
            }
        }
    }
}

/// The processes to ask for `windows`: those with a window to the user, on the screen or not.
pub(crate) fn owners(everywhere: &[Described]) -> impl Iterator<Item = (u32, bool)> {
    let mut owners: BTreeMap<u32, bool> = BTreeMap::new();
    for window in everywhere.iter().filter(|window| shows(window) && is_one(window)) {
        *owners.entry(window.pid).or_default() |= window.is_on_screen;
    }
    owners.into_iter()
}

/// The windows that are ones to the user, front to back, then those that are minimized or hidden.
/// `front` is the process in front.
///
/// `everywhere` was read before the apps were asked and `on_screen` after, because an app that puts a
/// window away does not answer until it has. One that closed meanwhile counts as hidden until the next
/// look. One that is there and not listed would count as closed for good to whoever waits for that.
pub(crate) fn windows(
    everywhere: &[Described],
    on_screen: &[Described],
    front: Option<u32>,
    apps: &BTreeMap<u32, App>,
) -> Vec<WindowInfo> {
    let nobody = App::default();
    let mut windows: Vec<(WindowInfo, i64)> = Vec::new();
    for window in on_screen.iter().filter(|window| shows(window)) {
        let app = apps.get(&window.pid).unwrap_or(&nobody);
        if app.asks_for_the_person() || is_one(window) && app.has(window) {
            let said = app.says.as_ref().and_then(|says| of(says, window.number));
            windows.push((info(window, app, said), window.level));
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
    let is_off = |window: &&Described| on_screen.iter().all(|one| one.number != window.number);
    let away = everywhere.iter().filter(is_off).filter_map(|window| {
        let app = apps.get(&window.pid)?;
        let says = app.says.as_ref()?;
        let said = of(says, window.number);
        let said = said.filter(|said| shows(window) && !app.is_part(window, said, says))?;
        let hidden = info(window, app, Some(said));
        let is_minimized = said.is_minimized;
        Some(WindowInfo { is_minimized, is_cloaked: !is_minimized, ..hidden })
    });
    let listed = windows.into_iter().map(|(window, _)| window).chain(away);
    listed.zip(0..).map(|(window, z_order)| WindowInfo { z_order, ..window }).collect()
}

fn of(says: &Said, number: u32) -> Option<&SaidWindow> {
    says.windows.iter().find(|said| said.number == number)
}

fn info(window: &Described, app: &App, said: Option<&SaidWindow>) -> WindowInfo {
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

/// Whether there is something to see of it.
fn shows(window: &Described) -> bool {
    window.alpha > 0.0 && window.frame.w >= LEAST && window.frame.h >= LEAST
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
