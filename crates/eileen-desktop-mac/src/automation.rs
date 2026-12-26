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
use crate::kept::Kept;
use crate::patience::Patience;
use crate::pressing::{
    BUSY, COVERED, Inside, MISSING, Pressed, Shows, State, Way, has_to_wait, is_covered, press,
    unpressed, way, way_up,
};
use crate::reading::{Found, read};
use crate::roles::Holder;

const READING: &str = "reading that window";

/// How long after a press an element may take to show it.
const SETTLED: Duration = Duration::from_millis(250);

/// How long a page has to come into its window.
const FILLS: Duration = Duration::from_millis(500);

/// How long one of Safari's has, which is sure to come. In a Safari that had just started one was
/// there after 2.2 s.
const LOADS: Duration = Duration::from_millis(2_500);

/// What is in this Mac's windows: their buttons, fields, lists and texts, by what each app says of its
/// own, and what a click on them does.
///
/// It takes the permission for Accessibility. An app that hangs has no elements, but an error. A press
/// needs neither the pointer nor the window in front, and one whose app asks the user something first
/// is not waited for. What stands behind such a question cannot be pressed until it is answered.
///
/// The [`Verification`] of a press is of the kind `is_on` with a flag for what can be on or off, `gone`
/// for an element that is not there any more, `begun` for one whose app is not done with it, and else
/// `answered`. What the crate does not do yet has the answer `Unavailable`.
#[derive(Debug)]
pub struct MacAutomation {
    kept: Mutex<Kept<Element>>,
}

impl MacAutomation {
    /// The windows of the user that this process runs for.
    #[must_use]
    pub fn system() -> Self {
        Self { kept: Mutex::new(Kept::new()) }
    }

    fn kept(&self) -> MutexGuard<'_, Kept<Element>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until one of these parts of a window holds something, and says whether one does. Nobody
    /// waits for the same part twice: it may have nothing to show.
    fn fills(&self, mut hollow: Vec<Element>, patience: &Patience<'_>) -> bool {
        let mut kept = self.kept();
        hollow.retain(|part| kept.is_new(part));
        drop(kept);
        while !hollow.is_empty() {
            if hollow.iter().any(|part| matches!(part.holds_something(patience), Ok(true))) {
                return true;
            }
            if !patience.rest() {
                break;
            }
        }
        false
    }

    /// An element that was read before, and what it was in.
    fn known(&self, handle: &ElementHandle) -> Option<(Element, Holder)> {
        self.kept().get(*handle.runtime_id.first()?)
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
        let ask = |element: &Element, holder, inside| element.said(holder, inside, &patience);
        let look = || target.answered(read(target.window.clone().into(), limits, ask));
        let mut read = look()?;
        let (while_it_fills, while_it_loads) = (patience.part(FILLS), patience.part(LOADS));
        loop {
            let wait = if read.is_loading { &while_it_loads } else { &while_it_fills };
            if !self.fills(std::mem::take(&mut read.hollow), wait) {
                break;
            }
            read = look()?;
        }
        if read.found.is_empty() {
            return Err(GONE);
        }
        let mut kept = self.kept();
        let node = |Found { element, parent, holder, said }| ElementNode {
            handle: ElementHandle { hwnd, runtime_id: vec![kept.number(&element, holder)] },
            parent,
            info: said.info(holder, window),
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
            let Some((element, holder)) = self.known(handle) else { return Ok(None) };
            let Some(said) = element.said(holder, false, &patience)? else { return Ok(None) };
            let is_there = inside.has(&element, |element| element.around(&patience))?;
            Ok(is_there.then(|| said.info(holder, window)))
        };
        target.answered(elements.iter().map(now).collect())
    }

    fn invoke(
        &self,
        element: &ElementHandle,
        deadline: Deadline,
    ) -> Result<Verification, PlatformError> {
        let hwnd = element.hwnd;
        let (element, holder) = self.known(element).ok_or(MISSING)?;
        let patience = Patience::until(system(), deadline.budget()).briefly();
        let found = Target::find(("invoke", "pressing what is in that window"), hwnd, &patience);
        let target = found.map_err(|error| {
            let is_late = matches!(error, PlatformError::DeadlineExceeded { .. });
            if is_late { BUSY } else { error }
        })?;
        let said = element.said(holder, false, &patience).map_err(unpressed)?.ok_or(MISSING)?;
        let window = Element::from(target.window.clone());
        let up = way_up(&element, |it| *it == window, |it| it.around(&patience));
        let up = up.map_err(unpressed)?.ok_or(MISSING)?;
        let is_covered = is_covered(&window, &up, |it| it.sheets(&patience)).map_err(unpressed)?;
        let windows = Element::windows(target.pid, &patience).map_err(unpressed)?;
        if is_covered || has_to_wait(&window, &windows) {
            return Err(COVERED);
        }
        let patterns = said.info(holder, WindowRef { hwnd, pid: target.pid }).patterns;
        let (way, shows) = way(&said, &patterns)?;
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
