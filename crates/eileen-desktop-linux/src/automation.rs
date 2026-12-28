//! `eileen-platform`'s `Automation` for [`LinuxDesktop`]: what is inside a window, from AT-SPI2, and
//! what of it is still there. It presses and changes nothing.
//!
//! **No element has a place.** A Wayland desktop tells no program where a window is, GTK 4 answers
//! 0,0 for its own, and a place within the window would be read as one on the screen, where the
//! pointer would go. So every `rect` is empty, which the desktop server takes for "not known".
//!
//! Each error means what the module doc of `src/grounding.rs` says. A window or an element that is
//! gone and one whose app does not answer are never told as each other.

use std::collections::HashMap;
use std::collections::hash_map::Entry;

use eileen_contracts::core_io::Verification;
use eileen_contracts::desktop::{ElementInfo, Selector, WindowRef};
use eileen_contracts::ids::Untrusted;
use eileen_dbus_linux::DbusError;
use eileen_platform::{
    Automation, Deadline, ElementCandidate, ElementHandle, ElementNode, ElementState, ElementTree,
    PlatformError, TreeLimits,
};
use tokio::time::Instant;

use crate::LinuxDesktop;
use crate::atspi::{Accessible, Atspi, Interfaces, ObjectRef, Role, State, is_shown};
use crate::controls::ITEM_CONTAINER;
use crate::grounding::element_info;
use crate::handle::{handle_of, object_of};
use crate::toplevel::{AT_ONCE, side_by_side, still_there};

/// What errors of a window's read name.
const TREE: &str = "what is in a window";
/// What errors of the reads of single elements name.
const ELEMENTS: &str = "reading an element again";

impl Automation for LinuxDesktop {
    /// What is in the window `hwnd`, which is the first node, as [`Atspi::walk`] reads it.
    ///
    /// - It is read only while its app lists it: one that has closed is `NotFound`, and one whose app
    ///   does not say is `DeadlineExceeded`. GNOME Shell's stage and the title bars that
    ///   `mutter-x11-frames` draws have no `hwnd`. Which others are left alone is for the desktop
    ///   server to say.
    /// - The read ends at four fifths of the time there is, so that what it found is still told.
    /// - `truncated` is set when a limit or the time ended the read, when a part of the app did not
    ///   answer, when a part is another connection's, as a page of `WebKitGTK`'s is, and when a name was
    ///   cut at 1,000 characters.
    /// - Something out of sight that was not read is told as `ItemContainer`, on the window or on the
    ///   list that can have it.
    fn tree(
        &self,
        hwnd: i64,
        limits: TreeLimits,
        deadline: Deadline,
    ) -> Result<ElementTree, PlatformError> {
        let (asked, ends) = (Instant::now(), self.ends(deadline));
        let place = self.window(TREE, hwnd, ends)?;
        let last = asked + ends.duration_since(asked) * 4 / 5;
        self.ask(TREE, ends, move |atspi| async move {
            still_there(&atspi, &place).await?;
            let limits = TreeLimits { max_nodes: limits.max_nodes.max(1), ..limits };
            let walk = atspi.walk(&place.object, limits, last).await?;
            let node = |node: crate::atspi::WalkNode| {
                let is_window = node.parent.is_none();
                let also = (is_window && walk.out_of_sight).then_some(ITEM_CONTAINER);
                ElementNode {
                    handle: handle_of(hwnd, &node.element.accessible.object),
                    parent: node.parent,
                    info: element_info(node.element, place.window, also),
                }
            };
            let nodes = walk.nodes.into_iter().map(node).collect();
            Ok(ElementTree { nodes, truncated: walk.truncated })
        })
    }

    /// Not built yet.
    fn invoke(
        &self,
        _element: &ElementHandle,
        _deadline: Deadline,
    ) -> Result<Verification, PlatformError> {
        Err(PlatformError::Unavailable { what: "pressing a control" })
    }

    /// The desktop server has no tool that sets a field, on any system.
    fn set_value(
        &self,
        _element: &ElementHandle,
        _value: &str,
        _deadline: Deadline,
    ) -> Result<Verification, PlatformError> {
        Err(PlatformError::Unavailable { what: "setting a field" })
    }

    /// The desktop server finds elements in the tree itself, on every system.
    fn find(
        &self,
        _hwnd: i64,
        _selector: &Selector,
        _deadline: Deadline,
    ) -> Result<Vec<ElementCandidate>, PlatformError> {
        Err(PlatformError::Unavailable { what: "searching a window for a control" })
    }

    /// Each element as its app gives it now, as [`Self::tree`] would tell it.
    ///
    /// - `None` is one that its app no longer has or shows. A window that is gone is `NotFound`, and
    ///   an app that leaves any question unanswered makes the call `DeadlineExceeded`.
    /// - A handle that names no element of its window's app is `Invalid`.
    /// - An element on a GTK 4 page that is no longer the one shown reads as before, since GTK 4 says
    ///   of every object that it is showing. Only a whole read shows that.
    fn refresh(
        &self,
        elements: &[ElementHandle],
        deadline: Deadline,
    ) -> Result<Vec<Option<ElementInfo>>, PlatformError> {
        self.each(elements, deadline, async |atspi, element, window, ends| {
            let element = atspi.element_alone(element, ends).await?;
            Ok(element_info(element, window, None))
        })
    }

    /// How each element stands now, with the errors of [`Self::refresh`].
    ///
    /// - `value` is the text of one that has `Text` and the number of one that has a `Value`. It is
    ///   `None` for a field that hides its text or does not say whether it does, and for what is in one.
    /// - `is_disabled` goes by `SENSITIVE`, as a press does, but a field that can only be read is not
    ///   disabled, which Chromium tells by `READ_ONLY` alone.
    fn states(
        &self,
        elements: &[ElementHandle],
        longest: u32,
        deadline: Deadline,
    ) -> Result<Vec<Option<ElementState>>, PlatformError> {
        let longest = usize::try_from(longest).unwrap_or(usize::MAX);
        self.each(elements, deadline, async move |atspi, element, _, _| {
            let value = value(atspi, &element, longest).await?;
            let is = |state| element.states.contains(state);
            let usable = [State::SENSITIVE, State::ENABLED, State::READ_ONLY];
            Ok(ElementState {
                value,
                is_disabled: !usable.into_iter().any(is),
                is_on: is_on(&element),
                is_open: [State::EXPANDABLE, State::EXPANDED]
                    .into_iter()
                    .any(is)
                    .then(|| is(State::EXPANDED)),
            })
        })
    }
}

impl LinuxDesktop {
    /// What `question` finds of each of `elements`, [`AT_ONCE`] at a time and in their order, and
    /// `None` for one that is gone.
    fn each<T: Send + 'static>(
        &self,
        elements: &[ElementHandle],
        deadline: Deadline,
        question: impl AsyncFn(&Atspi, Accessible, WindowRef, Instant) -> Result<T, DbusError>
        + Send
        + 'static,
    ) -> Result<Vec<Option<T>>, PlatformError> {
        let ends = self.ends(deadline);
        let mut places = HashMap::new();
        let mut objects = Vec::with_capacity(elements.len());
        for element in elements {
            let object = object_of(element)?;
            let place = match places.entry(element.hwnd) {
                Entry::Occupied(place) => place.into_mut(),
                Entry::Vacant(new) => new.insert(self.window(ELEMENTS, element.hwnd, ends)?),
            };
            let place = Some(place).filter(|place| place.app.bus == object.bus);
            let detail = || "it is in another app than its window".to_owned();
            let place = place.ok_or_else(|| PlatformError::Invalid {
                what: "element handle",
                detail: detail(),
            })?;
            objects.push((object, place.window, place.object.clone()));
        }
        self.ask(ELEMENTS, ends, move |atspi| async move {
            for place in places.values() {
                still_there(&atspi, place).await?;
            }
            let (atspi, question) = (&atspi, &question);
            let ask = async |(object, window, top): &(ObjectRef, WindowRef, ObjectRef)| {
                let element = match atspi.accessible(object).await {
                    Ok(element) => element,
                    Err(DbusError::NotFound { .. }) => return Ok(None),
                    Err(error) => return Err(error),
                };
                // A window is there whatever its states, as in a tree.
                let is_gone = element.states.contains(State::DEFUNCT)
                    || object != top && !is_shown(element.states);
                if is_gone {
                    return Ok(None);
                }
                question(atspi, element, *window, ends).await.map(Some)
            };
            let mut found = Vec::with_capacity(objects.len());
            for some in objects.chunks(AT_ONCE) {
                for answer in side_by_side(some.iter().map(&ask)).await {
                    found.push(answer?);
                }
            }
            Ok(found)
        })
    }
}

/// What `element` holds, its first `longest` characters, unless it hides that.
async fn value(
    atspi: &Atspi,
    element: &Accessible,
    longest: usize,
) -> Result<Option<Untrusted<String>>, DbusError> {
    let holds = |interface| element.interfaces.contains(interface);
    if !holds(Interfaces::TEXT) && !holds(Interfaces::VALUE)
        || element.role == Role::PASSWORD_TEXT
        || atspi.is_in_hidden(&element.object).await?
    {
        return Ok(None);
    }
    if holds(Interfaces::TEXT) {
        return match atspi.text(&element.object, longest).await {
            Ok(text) => Ok(Some(text)),
            Err(error @ DbusError::DeadlineExceeded { .. }) => Err(error),
            Err(_) => Ok(None),
        };
    }
    let value = atspi.value(&element.object).await?;
    Ok(value.map(|value| Untrusted::new(value.to_string())))
}

/// Whether `element` is ticked, on or chosen: `None` for one that is half so, or can be neither.
fn is_on(element: &Accessible) -> Option<bool> {
    const TICKED: [Role; 6] = [
        Role::CHECK_BOX,
        Role::CHECK_MENU_ITEM,
        Role::RADIO_BUTTON,
        Role::RADIO_MENU_ITEM,
        Role::TOGGLE_BUTTON,
        Role::SWITCH,
    ];
    let is = |state| element.states.contains(state);
    if is(State::INDETERMINATE) {
        return None;
    }
    if is(State::CHECKABLE) || TICKED.contains(&element.role) {
        return Some(is(State::CHECKED) || is(State::PRESSED));
    }
    is(State::SELECTABLE).then(|| is(State::SELECTED))
}
