//! What is in a window, for `eileen-platform`'s `Automation`.

use std::cell::OnceCell;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::core_io::Verification;
use eileen_contracts::desktop::{ElementInfo, Selector, WindowRef};
use eileen_platform::{
    Automation, Deadline, ElementCandidate, ElementHandle, ElementNode, ElementTree, PlatformError,
    TreeLimits,
};
use eileen_stdx::clock::system;

use crate::control::{GONE, Target};
use crate::cursor::{Cursor, Place};
use crate::documents::has_documents;
use crate::elements::Said;
use crate::ffi::{
    Element, Silence, bundle_id, edits_documents, folder, front_process, seconds_since_press,
};
use crate::filling::{App, Held, Order, Room, Search, Written, fill};
use crate::grounding::not_yet;
use crate::kept::{Kept, Known, called};
use crate::pages::{Blank, Paged, whole};
use crate::patience::Patience;
use crate::pressing::{Pressed, Shows, State, Way, press, way};
use crate::reading::{Found, Read, read};
use crate::roles::{PAGE, SHEET};
use crate::within::{
    Busy, CHANGED, COVERED, Deed, Inside, MISSING, TAKEN, Turn, USED, comes, has_to_wait,
    is_covered, is_used, way_up,
};

const READING: &str = "reading that window";

/// How long after a press an element may take to show it.
const SETTLED: Duration = Duration::from_millis(250);

/// Why a text is left to the user.
const DOCUMENT: &str =
    "it can be a document, whose app would neither save the text nor ask about it";

/// What is in this Mac's windows: their buttons, fields, lists and texts, by what each app says of its
/// own, what a click on them does, and putting a text into a field.
///
/// It takes the permission for Accessibility. An app that hangs has no elements, but an error. A change
/// needs neither the pointer, nor the keyboard, nor the window in front, and one whose app asks the user
/// something first is not waited for. What stands behind such a question cannot be changed until it is
/// answered. In each app one change is made after the other. A text waits for a pause while the user
/// types in its app, and the cursor goes back to where they have it there.
///
/// The [`Verification`] of a press is of the kind `is_on` with a flag for what can be on or off, `gone`
/// for an element that is not there any more, `begun` for one whose app is not done with it, with the
/// flag too, and else `answered`.
///
/// That of a text is `holds` with what the field holds now, `kept` when that is what it held before and
/// not what was put there, `gone`, `begun`, and `answered` when nobody can read it. When something else
/// has changed, `observed` is an object with what the field holds under `now` and a list under `also`:
/// `replaced` for a text of the user's that is gone, `here` when the cursor is in the field now, and
/// `moved` when it is neither there nor where the user had it.
///
/// What the crate does not do yet has the answer `Unavailable`.
#[derive(Debug)]
pub struct MacAutomation {
    kept: Mutex<Kept<Element>>,
    blank: Blank<Element>,
    written: Mutex<Written<Element>>,
    busy: Busy,
}

impl MacAutomation {
    /// The windows of the user that this process runs for.
    #[must_use]
    pub fn system() -> Self {
        let (kept, written) = (Mutex::new(Kept::new()), Mutex::new(Written::new()));
        Self { kept, blank: Blank::new(), written, busy: Busy::new() }
    }

    fn kept(&self) -> MutexGuard<'_, Kept<Element>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An element as it was read last.
    fn known(&self, handle: &ElementHandle) -> Option<Known<Element>> {
        self.kept().get(*handle.runtime_id.first()?)
    }

    /// The element that something is to be done with, once nothing else is done in its app, it is still in
    /// its window, nothing is in front of it, and it is still what its caller was told.
    fn reach(
        &self,
        handle: &ElementHandle,
        deed: Deed,
        patience: &Patience<'_>,
    ) -> Result<Reached<'_>, PlatformError> {
        let hwnd = handle.hwnd;
        let undone = |silence| deed.undone(silence);
        let Known { element, holder, called: before, .. } = self.known(handle).ok_or(MISSING)?;
        let target =
            Target::find((deed.call(), deed.needs()), hwnd, patience).map_err(|error| {
                let is_late = matches!(error, PlatformError::DeadlineExceeded { .. });
                if is_late { deed.undone(Silence::Late) } else { error }
            })?;
        let pid = target.pid;
        // What is looked at from here on has to be so when the change is made.
        let waits = patience.half();
        let turn = self.busy.turn(pid, || waits.rest()).ok_or_else(|| deed.refused(TAKEN))?;
        let pauses = || !Asked(pid).is_used();
        if deed == Deed::Fill && !comes(pauses, || waits.rest()) {
            return Err(deed.refused(USED));
        }
        let window = Element::from(target.window);
        let up = way_up(&element, |it| *it == window, |it| it.around(patience));
        let up = up.map_err(undone)?.ok_or(MISSING)?;
        let is_covered = is_covered(&window, &up, |it| it.sheets(patience)).map_err(undone)?;
        let windows = Element::windows(pid, patience).map_err(undone)?;
        if is_covered || has_to_wait(&window, &windows) {
            return Err(deed.refused(COVERED));
        }
        // Asked last, because its app can have given it to something else since its caller saw it.
        let said = element.said(holder, false, patience).map_err(undone)?.ok_or(MISSING)?;
        let info = said.info(holder, WindowRef { hwnd, pid });
        if called(&info) != before {
            return Err(deed.refused(CHANGED));
        }
        Ok(Reached { element, said, patterns: info.patterns, pid, window, up, _turn: turn })
    }
}

/// An element that something can be done with, as its app says right before that.
struct Reached<'a> {
    element: Element,
    said: Said<Element>,
    /// What can be done with it.
    patterns: Vec<String>,
    /// The process of its app.
    pid: u32,
    window: Element,
    /// The element and all that it is in, up to the window.
    up: Vec<Element>,
    /// For as long as this lives, nothing else is done in the app.
    _turn: Turn<'a>,
}

impl Reached<'_> {
    /// Those that it is in with this role, the innermost first.
    fn around(&self, role: &str, patience: &Patience<'_>) -> Result<Vec<Element>, Silence> {
        let mut found = Vec::new();
        for around in &self.up {
            if around.is_a(role, patience)? {
                found.push(around.clone());
            }
        }
        Ok(found)
    }

    /// Where a text for it goes. `fields` are those of its window.
    fn place(
        &self,
        fields: Vec<Element>,
        patience: &Patience<'_>,
    ) -> Result<Place<Element>, Silence> {
        let field = self.element.clone();
        let mut windows = self.around(SHEET, patience)?;
        windows.push(self.window.clone());
        // Each frame that a page shows is one too.
        let pages = self.around(PAGE, patience)?;
        let replaces = !pages.is_empty() && field.replaces(patience)?;
        Ok(Place { field, windows, pages, fields, replaces })
    }
}

/// A window that is read, as far as its caller has time for it.
struct Open<'a> {
    window: Element,
    limits: TreeLimits,
    patience: &'a Patience<'a>,
}

impl Paged<Element> for Open<'_> {
    fn look(&self) -> Result<Read<Element>, Silence> {
        let ask = |element: &Element, holder, inside| element.said(holder, inside, self.patience);
        read(self.window.clone(), self.limits, ask)
    }

    fn holds(&self, part: &Element, patience: &Patience<'_>) -> Result<Option<bool>, Silence> {
        part.holds_something(patience)
    }

    fn rest(&self, patience: &Patience<'_>) -> bool {
        patience.rest()
    }
}

/// An element that is pressed, as far as its caller has time for it.
struct Aimed<'a> {
    element: &'a Element,
    shows: Shows,
    patience: &'a Patience<'a>,
    /// From the first look after the press on.
    settles: OnceCell<Patience<'a>>,
}

impl Pressed for Aimed<'_> {
    fn go(&self, way: Way) -> Result<i32, Silence> {
        match way {
            Way::Click => self.element.click(self.patience),
            Way::Choose => self.element.choose(self.patience),
        }
    }

    fn state(&self) -> Result<Option<State>, Silence> {
        self.element.state(self.shows, self.patience)
    }

    fn rest(&self) -> bool {
        self.settles.get_or_init(|| Patience::until(system(), SETTLED)).rest()
    }
}

/// An app that a text goes into, by its process.
struct Asked(u32);

impl App for Asked {
    type One = Element;

    fn held(&self, one: &Element, patience: &Patience<'_>) -> Result<Option<Held>, Silence> {
        one.held(patience)
    }

    fn cursor(&self, one: &Element, patience: &Patience<'_>) -> Result<Option<Cursor>, Silence> {
        one.cursor(patience)
    }

    fn is_edited(&self, one: &Element, patience: &Patience<'_>) -> Result<bool, Silence> {
        one.is_edited(patience)
    }

    fn typed_in(&self, patience: &Patience<'_>) -> Result<[Option<Element>; 2], Silence> {
        Element::typed_in(self.0, patience)
    }

    fn found(
        &self,
        page: &Element,
        what: Search,
        patience: &Patience<'_>,
    ) -> Result<Vec<Element>, Silence> {
        page.found(what, patience)
    }

    fn does(
        &self,
        one: &Element,
        order: Order<'_>,
        patience: &Patience<'_>,
    ) -> Result<i32, Silence> {
        one.does(order, patience)
    }

    fn is_used(&self) -> bool {
        is_used(self.0, &front_process(), seconds_since_press())
    }

    fn rest(&self, patience: &Patience<'_>) -> bool {
        patience.rest()
    }
}

impl Automation for MacAutomation {
    fn tree(
        &self,
        hwnd: i64,
        limits: TreeLimits,
        deadline: Deadline,
    ) -> Result<ElementTree, PlatformError> {
        let patience = Patience::until(system(), deadline.budget()).briefly();
        let target = Target::find(("tree", READING), hwnd, &patience)?;
        let window = WindowRef { hwnd, pid: target.pid };
        let open = Open { window: target.window.clone().into(), limits, patience: &patience };
        let read = target.answered(whole(&open, &self.blank, &patience))?;
        if read.found.is_empty() {
            return Err(GONE);
        }
        let mut kept = self.kept();
        let node = |Found { element, parent, holder, said }| {
            let info = said.info(holder, window);
            let number = kept.number(&element, holder, &info);
            ElementNode { handle: ElementHandle { hwnd, runtime_id: vec![number] }, parent, info }
        };
        let nodes = read.found.into_iter().map(node).collect();
        drop(kept);
        Ok(ElementTree { nodes, truncated: read.is_cut })
    }

    fn refresh(
        &self,
        elements: &[ElementHandle],
        deadline: Deadline,
    ) -> Result<Vec<Option<ElementInfo>>, PlatformError> {
        let Some(hwnd) = elements.first().map(|element| element.hwnd) else {
            return Ok(Vec::new());
        };
        let patience = Patience::until(system(), deadline.budget()).briefly();
        let target = Target::find(("refresh", READING), hwnd, &patience)?;
        let window = WindowRef { hwnd, pid: target.pid };
        let mut inside = Inside::new(target.window.clone().into());
        let now = |handle: &ElementHandle| {
            let Some(Known { element, holder, .. }) = self.known(handle) else { return Ok(None) };
            let Some(said) = element.said(holder, false, &patience)? else { return Ok(None) };
            if !inside.has(&element, |element| element.around(&patience))? {
                return Ok(None);
            }
            let info = said.info(holder, window);
            self.kept().number(&element, holder, &info);
            Ok(Some(info))
        };
        target.answered(elements.iter().map(now).collect())
    }

    fn invoke(
        &self,
        element: &ElementHandle,
        deadline: Deadline,
    ) -> Result<Verification, PlatformError> {
        let patience = Patience::until(system(), deadline.budget()).briefly();
        let reached = self.reach(element, Deed::Press, &patience)?;
        let (way, shows) = way(&reached.said, &reached.patterns)?;
        let settles = OnceCell::new();
        press(&Aimed { element: &reached.element, shows, patience: &patience, settles }, way)
    }

    fn set_value(
        &self,
        element: &ElementHandle,
        value: &str,
        deadline: Deadline,
    ) -> Result<Verification, PlatformError> {
        let patience = Patience::until(system(), deadline.budget()).briefly();
        let reached = self.reach(element, Deed::Fill, &patience)?;
        let room = Room::of(&reached.said, &reached.patterns)?;
        let fields = self.kept().fields(element.hwnd);
        let place = reached.place(fields, &patience);
        let place = place.map_err(|silence| Deed::Fill.undone(silence))?;
        let edits = || {
            let (id, folder) = (bundle_id(reached.pid), folder(reached.pid));
            has_documents(id.as_deref(), folder.as_deref(), edits_documents)
        };
        if room == Room::Lines && !place.is_in_a_page() && edits() {
            return Err(Deed::Fill.refused(DOCUMENT));
        }
        fill(&Asked(reached.pid), &place, (room, value), &self.written, &patience)
    }

    fn find(
        &self,
        _: i64,
        _: &Selector,
        _: Deadline,
    ) -> Result<Vec<ElementCandidate>, PlatformError> {
        not_yet("finding an element by its selector")
    }
}
