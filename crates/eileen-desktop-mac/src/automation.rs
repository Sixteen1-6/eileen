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
use crate::ffi::{Element, Silence};
use crate::grounding::not_yet;
use crate::kept::{Kept, Known, called};
use crate::pages::{Blank, Paged, whole};
use crate::patience::Patience;
use crate::pressing::{
    BUSY, CHANGED, COVERED, Inside, MISSING, Pressed, Shows, State, Way, has_to_wait, is_covered,
    press, unpressed, way, way_up,
};
use crate::reading::{Found, Read, read};

const READING: &str = "reading that window";

/// How long after a press an element may take to show it.
const SETTLED: Duration = Duration::from_millis(250);

/// What is in this Mac's windows: their buttons, fields, lists and texts, by what each app says of its
/// own, and what a click on them does.
///
/// It takes the permission for Accessibility. An app that hangs has no elements, but an error. A press
/// needs neither the pointer nor the window in front, and one whose app asks the user something first
/// is not waited for. What stands behind such a question cannot be pressed until it is answered.
///
/// The [`Verification`] of a press is of the kind `is_on` with a flag for what can be on or off, `gone`
/// for an element that is not there any more, `begun` for one whose app is not done with it, with the
/// flag too, and else `answered`. What the crate does not do yet has the answer `Unavailable`.
#[derive(Debug)]
pub struct MacAutomation {
    kept: Mutex<Kept<Element>>,
    blank: Blank<Element>,
}

impl MacAutomation {
    /// The windows of the user that this process runs for.
    #[must_use]
    pub fn system() -> Self {
        Self { kept: Mutex::new(Kept::new()), blank: Blank::new() }
    }

    fn kept(&self) -> MutexGuard<'_, Kept<Element>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// An element as it was read last.
    fn known(&self, handle: &ElementHandle) -> Option<Known<Element>> {
        self.kept().get(*handle.runtime_id.first()?)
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
            let number = kept.number(&element, holder, called(&info));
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
            self.kept().number(&element, holder, called(&info));
            Ok(Some(info))
        };
        target.answered(elements.iter().map(now).collect())
    }

    fn invoke(
        &self,
        element: &ElementHandle,
        deadline: Deadline,
    ) -> Result<Verification, PlatformError> {
        let hwnd = element.hwnd;
        let Known { element, holder, called: before, .. } = self.known(element).ok_or(MISSING)?;
        let patience = Patience::until(system(), deadline.budget()).briefly();
        let found = Target::find(("invoke", "pressing what is in that window"), hwnd, &patience);
        let target = found.map_err(|error| {
            let is_late = matches!(error, PlatformError::DeadlineExceeded { .. });
            if is_late { BUSY } else { error }
        })?;
        let window = Element::from(target.window.clone());
        let up = way_up(&element, |it| *it == window, |it| it.around(&patience));
        let up = up.map_err(unpressed)?.ok_or(MISSING)?;
        let is_covered = is_covered(&window, &up, |it| it.sheets(&patience)).map_err(unpressed)?;
        let windows = Element::windows(target.pid, &patience).map_err(unpressed)?;
        if is_covered || has_to_wait(&window, &windows) {
            return Err(COVERED);
        }
        // Asked last, because its app can have given it to something else since its caller saw it.
        let said = element.said(holder, false, &patience).map_err(unpressed)?.ok_or(MISSING)?;
        let info = said.info(holder, WindowRef { hwnd, pid: target.pid });
        if called(&info) != before {
            return Err(CHANGED);
        }
        let (way, shows) = way(&said, &info.patterns)?;
        let settles = OnceCell::new();
        press(&Aimed { element: &element, shows, patience: &patience, settles }, way)
    }

    fn set_value(
        &self,
        _: &ElementHandle,
        _: &str,
        _: Deadline,
    ) -> Result<Verification, PlatformError> {
        not_yet("filling in a field")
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
