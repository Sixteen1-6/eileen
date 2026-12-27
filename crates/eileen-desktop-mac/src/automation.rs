//! What is in a window, for `eileen-platform`'s `Automation`.

use std::cell::{OnceCell, RefCell};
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
use crate::documents::has_documents;
use crate::elements::Said;
use crate::ffi::{Cursor, Element, Silence, edits_documents, folder};
use crate::filling::{Filled, Held, Room, Written, fill};
use crate::grounding::not_yet;
use crate::kept::{Kept, Known, called};
use crate::pages::{Blank, Paged, whole};
use crate::patience::Patience;
use crate::pressing::{Pressed, Shows, State, Way, press, way};
use crate::reading::{Found, Read, read};
use crate::roles::PAGE;
use crate::within::{CHANGED, COVERED, Deed, Inside, MISSING, has_to_wait, is_covered, way_up};

const READING: &str = "reading that window";

/// How long after a press an element may take to show it.
const SETTLED: Duration = Duration::from_millis(250);

/// Why a text is left to the user.
const DOCUMENT: &str =
    "it can be a document, whose app would neither save the text nor ask about it";

/// How long a field may take to have the cursor, and then to hold what was put there. Chromium does both
/// by and by.
const FILLED: Duration = Duration::from_millis(500);

/// What is in this Mac's windows: their buttons, fields, lists and texts, by what each app says of its
/// own, what a click on them does, and putting a text into a field.
///
/// It takes the permission for Accessibility. An app that hangs has no elements, but an error. A change
/// needs neither the pointer, nor the keyboard, nor the window in front, and one whose app asks the user
/// something first is not waited for. What stands behind such a question cannot be changed until it is
/// answered. The cursor goes back to where the user has it in that app.
///
/// The [`Verification`] of a press is of the kind `is_on` with a flag for what can be on or off, `gone`
/// for an element that is not there any more, `begun` for one whose app is not done with it, with the
/// flag too, and else `answered`. That of a text is `holds` with what the field holds now, `kept` when
/// that is what it held before and not what was put there, `gone`, `begun`, and `answered` when nobody
/// can read it. What the crate does not do yet has the answer `Unavailable`.
#[derive(Debug)]
pub struct MacAutomation {
    kept: Mutex<Kept<Element>>,
    blank: Blank<Element>,
    written: Mutex<Written<Element>>,
}

impl MacAutomation {
    /// The windows of the user that this process runs for.
    #[must_use]
    pub fn system() -> Self {
        let (kept, written) = (Mutex::new(Kept::new()), Mutex::new(Written::new()));
        Self { kept, blank: Blank::new(), written }
    }

    fn kept(&self) -> MutexGuard<'_, Kept<Element>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn written(&self) -> MutexGuard<'_, Written<Element>> {
        self.written.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An element as it was read last.
    fn known(&self, handle: &ElementHandle) -> Option<Known<Element>> {
        self.kept().get(*handle.runtime_id.first()?)
    }

    /// The element that something is to be done with, once it is still in its window, nothing is in front
    /// of it, and it is still what its caller was told.
    fn reach(
        &self,
        handle: &ElementHandle,
        deed: Deed,
        patience: &Patience<'_>,
    ) -> Result<Reached, PlatformError> {
        let hwnd = handle.hwnd;
        let undone = |silence| deed.undone(silence);
        let Known { element, holder, called: before, .. } = self.known(handle).ok_or(MISSING)?;
        let target =
            Target::find((deed.call(), deed.needs()), hwnd, patience).map_err(|error| {
                let is_late = matches!(error, PlatformError::DeadlineExceeded { .. });
                if is_late { deed.undone(Silence::Late) } else { error }
            })?;
        let window = Element::from(target.window.clone());
        let up = way_up(&element, |it| *it == window, |it| it.around(patience));
        let up = up.map_err(undone)?.ok_or(MISSING)?;
        let is_covered = is_covered(&window, &up, |it| it.sheets(patience)).map_err(undone)?;
        let windows = Element::windows(target.pid, patience).map_err(undone)?;
        if is_covered || has_to_wait(&window, &windows) {
            return Err(deed.refused(COVERED));
        }
        // Asked last, because its app can have given it to something else since its caller saw it.
        let said = element.said(holder, false, patience).map_err(undone)?.ok_or(MISSING)?;
        let pid = target.pid;
        let info = said.info(holder, WindowRef { hwnd, pid });
        if called(&info) != before {
            return Err(deed.refused(CHANGED));
        }
        Ok(Reached { element, said, patterns: info.patterns, pid, window, up })
    }
}

/// An element that something can be done with, as its app says right before that.
struct Reached {
    element: Element,
    said: Said<Element>,
    /// What can be done with it.
    patterns: Vec<String>,
    /// The process of its app.
    pid: u32,
    window: Element,
    /// The element and all that it is in, up to the window.
    up: Vec<Element>,
}

impl Reached {
    fn is_in_a_page(&self, patience: &Patience<'_>) -> Result<bool, Silence> {
        for around in &self.up {
            if around.is_a(PAGE, patience)? {
                return Ok(true);
            }
        }
        Ok(false)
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

/// A field that a text goes into, as far as its caller has time for it.
struct Field<'a> {
    reached: &'a Reached,
    /// The fields of its window that were read, when it is in a page.
    page: Option<Vec<Element>>,
    patience: &'a Patience<'a>,
    /// Where the user had the cursor: in the fields of the page, and what the app named.
    was: OnceCell<(Vec<Cursor>, Option<Cursor>)>,
    /// From the first look on that did not show the cursor, and then the text.
    settles: RefCell<Option<Patience<'a>>>,
}

impl Filled for Field<'_> {
    fn held(&self) -> Result<Option<Held>, Silence> {
        self.reached.element.held(self.patience)
    }

    fn has_cursor(&self) -> Result<Option<bool>, Silence> {
        let Reached { element, pid, window, .. } = self.reached;
        if element.has_cursor(self.patience)? {
            return Ok(Some(true));
        }
        // `AppKit` has a field say so only in the window that the app has the typing in. A page always
        // does, and the one with the cursor would get the text there.
        if self.page.is_none() {
            let [typed_in, _] = Element::typed_in(*pid, self.patience)?;
            return Ok((typed_in.as_ref() == Some(window)).then_some(false));
        }
        Ok(Some(false))
    }

    /// A page has a cursor of its own. While its app is behind others that can name nobody who has it,
    /// or whoever had it before, so each field is asked, and only its own word counts.
    fn take_cursor(&self) -> Result<bool, Silence> {
        let Reached { element, pid, .. } = self.reached;
        let mut fields = Vec::new();
        for field in self.page.iter().flatten() {
            if field.has_cursor(self.patience)? {
                fields.push(Cursor::at(field.clone(), self.patience)?);
            }
        }
        let [_, named] = Element::typed_in(*pid, self.patience)?;
        let named = named.map(|named| Cursor::at(named, self.patience)).transpose()?;
        let named = named.filter(|named| named.is_told || self.page.is_none());
        self.was.get_or_init(|| (fields, named));
        element.take_cursor(self.patience)
    }

    fn give_back(&self) -> bool {
        self.settles.take();
        let Some((fields, named)) = self.was.get() else { return true };
        let element = &self.reached.element;
        let nobody_had_it = self.page.is_some() && fields.is_empty();
        if nobody_had_it && element.has_cursor(self.patience) == Ok(true) {
            // The page hears that the text is done once it has left. It says so of itself only while the
            // typing goes to this page.
            element.lose_cursor(self.patience);
        }
        let mut is_back = true;
        // What the app named comes last, because the typing goes there.
        for was in fields.iter().chain(named) {
            is_back &= was.go_back(self.patience, || self.rest());
        }
        is_back
    }

    fn put(&self, held: &Held) -> Result<i32, Silence> {
        self.settles.take();
        self.reached.element.hold(held, self.patience)
    }

    fn rest(&self) -> bool {
        let mut settles = self.settles.borrow_mut();
        settles.get_or_insert_with(|| Patience::until(system(), FILLED)).rest()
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
        let Reached { element, said, patterns, .. } = reached;
        let (way, shows) = way(&said, &patterns)?;
        let settles = OnceCell::new();
        press(&Aimed { element: &element, shows, patience: &patience, settles }, way)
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
        let is_in_a_page = reached.is_in_a_page(&patience);
        let is_in_a_page = is_in_a_page.map_err(|silence| Deed::Fill.undone(silence))?;
        let edits = || has_documents(folder(reached.pid).as_deref(), edits_documents);
        if room == Room::Lines && !is_in_a_page && edits() {
            return Err(Deed::Fill.refused(DOCUMENT));
        }
        let page = is_in_a_page.then(|| self.kept().fields(element.hwnd));
        let (was, settles) = (OnceCell::new(), RefCell::new(None));
        let field = Field { reached: &reached, page, patience: &patience, was, settles };
        let is_known = |text: &str| self.written().has(&reached.element, text);
        let checked = fill(&field, room, value, is_known)?;
        if room == Room::Lines {
            let holds = checked.observed.get().as_str().unwrap_or(value);
            self.written().note(&reached.element, holds);
        }
        Ok(checked)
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
