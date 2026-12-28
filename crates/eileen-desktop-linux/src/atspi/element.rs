//! What an object is beyond [`Atspi::accessible`]: its id, whether it hides its text, how it can be
//! pressed, how it stands, and which part of its name may be told.
//!
//! **What a field hides can stand in the name of another object.** GTK 4 makes the name of a button,
//! a cell, a row or a plain widget from all that is in it, a password field's text included, and as
//! that is, not as the dots that it displays (`gtk_at_context_get_text_accumulate` and `naming` in
//! `gtk/gtkatcontext.c`, 4.14.5 and 4.22.2). That takes in what its lists of children leave out
//! without saying so: a widget of the role `presentation`, with all that is in it. Chromium makes its
//! names of the dots, whose number is the length. So:
//!
//! - an object that hides its text and has no text field's role has no name, and neither has anything
//!   that is in one that hides its text;
//! - in a GTK 4 app, an object of [`NAMED_BY_CONTENTS`] keeps its name only while all that is in it was
//!   read, nothing there hides its text, and the names there make up all of its own;
//! - a control of [`SMALL`] in which there are no words keeps its name too, since that is mostly its
//!   tooltip's or its author's: a button with an icon. One that opens, as a `GtkExpander`, does not;
//! - a button that is right in another one goes by that one, whose name GTK 4 gives it
//!   (`gtk_at_context_is_nested_button`): the one in a `GtkMenuButton`, beside its popover;
//! - an object of any role that a GTK 4 app names after others (`labelled-by`), which are not all
//!   labels, keeps its name only if what is in it makes that up. libadwaita names the button of an
//!   `AdwSplitButton` after the whole of it, an open popover included;
//! - a row of one mask character is told as a single one, in every name.
//!
//! One case is not seen, and no app is known to have it: a control of [`SMALL`] without words that has
//! the field in it, in a presentational widget.

use eileen_contracts::desktop::sanitize;
use eileen_contracts::ids::Untrusted;
use eileen_dbus_linux::DbusError;
use eileen_platform::TreeLimits;
use tokio::time::Instant;
use zbus::ObjectPath;

use super::proxies::{self, AccessibleProxy, ActionProxy, ApplicationProxy, ValueProxy};
use super::search::answer;
use super::walk::Walk;
use super::{
    Accessible, Atspi, Interfaces, MASKS, NAME_CHARS, OBJECT, ObjectRef, ROOT, Role, State,
    object_failure,
};
use crate::controls;
use crate::toplevel::side_by_side;

/// The roles whose names GTK 4 makes from what they hold, as its two versions above map them to
/// AT-SPI's (`gtk/a11y/gtkatspiutils.c`): filler, which is what a plain widget and a column header
/// have; label, heading, link and comment; the button, the check box, the switch and the radio button;
/// a table's cell and row, a row's header, a list's option and a tree's item; a menu's items; the tab
/// and the tooltip.
const NAMED_BY_CONTENTS: [u32; 20] =
    [20, 29, 83, 88, 97, 43, 7, 130, 44, 56, 90, 47, 58, 36, 91, 35, 8, 45, 37, 64];
/// Those of them that are one control or one text, and hold no others: button, link, check box, switch,
/// radio button, a menu's items, tab, label and heading.
const SMALL: [u32; 11] = [43, 88, 7, 130, 44, 35, 8, 45, 37, 29, 83];
/// How much of an object that is read by itself is looked through for a field that hides its text.
const CONTENTS: TreeLimits = TreeLimits { max_depth: 16, max_nodes: 64 };
/// How far above an object that is read by itself a field that hides its text is looked for. No
/// toolkit has a part of a field further down than three.
const ABOVE: usize = 4;
/// `ATSPI_RELATION_LABELLED_BY`: the relation of an object to those that it is named after.
const LABELLED_BY: u32 = 2;
/// The most objects that a name is after for it to be told.
const LABELS: usize = 4;
/// The most of an object's actions that are asked for their names. The ones that press come first in
/// every toolkit, and GTK 4 gives a text field all that its menu can do.
const ACTIONS: i32 = 8;

/// One object as it may be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// What it is. Its name is without what a field hides.
    pub accessible: Accessible,
    /// The id that its app gives it for automation, as [`Atspi::accessible_id`] reads it.
    pub id: Option<Untrusted<String>>,
    /// Whether it hides its text, as [`Atspi::is_password`] says.
    pub is_password: bool,
    /// Whether a GTK 4 app names it after another object that is not a plain label, or does not say.
    pub is_named_after: bool,
    /// The patterns by which it can be pressed, by UI Automation's names, from the names of its
    /// actions. An object that is not on the screen or cannot be used has none.
    pub presses: Vec<&'static str>,
}

impl Element {
    /// Whether some of its name or its id was cut off.
    pub(super) fn is_cut(&self) -> bool {
        let is_full = |text: &Untrusted<String>| text.get().chars().count() >= NAME_CHARS;
        is_full(&self.accessible.name) || self.id.as_ref().is_some_and(is_full)
    }
}

impl Atspi {
    /// `accessible` with the rest of what is told of it. Where its app does not answer one of the
    /// questions, that is the error, so that nothing is told for unknown. Whether its name is made
    /// from what is in it is not looked at here. `is_gtk_4` is what [`Self::is_gtk_4`] says of its app.
    pub(super) async fn element(
        &self,
        accessible: Accessible,
        is_gtk_4: bool,
    ) -> Result<Element, DbusError> {
        let (id, is_password, presses, is_named_after) = tokio::join!(
            self.accessible_id(&accessible.object),
            self.is_password(&accessible),
            self.presses(&accessible),
            async { Ok(is_gtk_4 && self.is_named_after(&accessible).await?) },
        );
        let (id, presses, is_named_after) = (id?, presses?, is_named_after?);
        let mut element = Element { accessible, id, is_password, is_named_after, presses };
        let name = &mut element.accessible.name;
        let is_field =
            [Role::PASSWORD_TEXT, Role::TEXT, Role::ENTRY].contains(&element.accessible.role);
        *name = if is_password && !is_field { nothing() } else { without_masks(name) };
        Ok(element)
    }

    /// `accessible`, read by itself, as [`Self::walk`] tells it. What it is in is looked at first, and
    /// what is in it where its name can be made from that, until `until`.
    pub(crate) async fn element_alone(
        &self,
        accessible: Accessible,
        until: Instant,
    ) -> Result<Element, DbusError> {
        let is_gtk_4 =
            !accessible.name.get().is_empty() && self.is_gtk_4(&accessible.object, until).await;
        let mut element = self.element(accessible, is_gtk_4).await?;
        let Accessible { object, name, role, .. } = &element.accessible;
        let is_made = is_gtk_4
            && (element.is_named_after
                || *role == Role::TOGGLE_BUTTON
                || NAMED_BY_CONTENTS.contains(&role.0));
        let is_kept = name.get().is_empty()
            || !self.is_in_hidden(object).await?
                && (!is_made || self.keeps_name(&element, until).await?);
        if !is_kept {
            element.accessible.name = nothing();
        }
        Ok(element)
    }

    /// Whether `element` of a GTK 4 app has its name in a walk of what is in it, or of what is in the
    /// button that it is right in.
    async fn keeps_name(&self, element: &Element, until: Instant) -> Result<bool, DbusError> {
        let Accessible { object, name, role, .. } = &element.accessible;
        let mut top = element.clone();
        if [Role::BUTTON, Role::TOGGLE_BUTTON].contains(role) {
            let over = async {
                let Some(over) = self.over(object).await? else { return Ok(None) };
                self.element(self.accessible(&over).await?, true).await.map(Some)
            };
            match over.await {
                Ok(Some(over)) if names_buttons(&over) => top = over,
                Ok(_) if *role == Role::TOGGLE_BUTTON && !element.is_named_after => {
                    return Ok(true);
                }
                Ok(_) => {}
                Err(error @ DbusError::DeadlineExceeded { .. }) => return Err(error),
                Err(_) => return Ok(false),
            }
        }
        let walk = self.walk_from(top, CONTENTS, true, until).await;
        let mut read = walk.nodes.iter().map(|node| &node.element.accessible);
        Ok(read.any(|read| read.object == *object && read.name == *name))
    }

    /// Whether `object` is in a field that hides its text, [`ABOVE`] levels up at most. An app that
    /// does not say what an object is in, or no longer has that, is taken to have it in one. Only one
    /// that does not answer is an error.
    pub(crate) async fn is_in_hidden(&self, object: &ObjectRef) -> Result<bool, DbusError> {
        let found = async {
            let mut object = object.clone();
            for _ in 0..ABOVE {
                let Some(over) = self.over(&object).await? else { return Ok(false) };
                if self.is_password(&self.accessible(&over).await?).await {
                    return Ok(true);
                }
                object = over;
            }
            Ok(false)
        };
        match found.await {
            Err(error) if !matches!(error, DbusError::DeadlineExceeded { .. }) => Ok(true),
            found => found,
        }
    }

    /// What `object` is in: `None` for an app's root, over which there is the registry or nothing. It
    /// is an error where the app does not say.
    async fn over(&self, object: &ObjectRef) -> Result<Option<ObjectRef>, DbusError> {
        let over = async {
            let proxy: AccessibleProxy<'_> = proxies::of(&self.conn, object).await?;
            proxy.parent().await
        };
        let (bus, path) = over.await.map_err(|error| object_failure(OBJECT, &error))?;
        Ok(ObjectRef::new(&bus, &path).filter(|_| object.path.as_str() != ROOT))
    }

    /// Whether the app of `element`, one of GTK 4, names it after others that are not all labels, whose
    /// names are the text that they display. One that does not say is taken to. Only one that does not
    /// answer is an error.
    async fn is_named_after(&self, element: &Accessible) -> Result<bool, DbusError> {
        if element.name.get().is_empty() {
            return Ok(false);
        }
        let relations = async {
            let proxy: AccessibleProxy<'_> = proxies::of(&self.conn, &element.object).await?;
            proxy.get_relation_set().await
        };
        let Some(relations) = said(relations.await)? else { return Ok(true) };
        let after = relations.iter().filter(|(kind, _)| *kind == LABELLED_BY);
        for (at, (bus, path)) in after.flat_map(|(_, objects)| objects).enumerate() {
            let is_own = |label: &ObjectRef| at < LABELS && label.bus == element.object.bus;
            let Some(label) = ObjectRef::new(bus, path).filter(is_own) else { return Ok(true) };
            match self.accessible(&label).await {
                Ok(label) if is_text(&label) && !self.is_password(&label).await => {}
                Err(error @ DbusError::DeadlineExceeded { .. }) => return Err(error),
                _ => return Ok(true),
            }
        }
        Ok(false)
    }

    /// The patterns by which `element` can be pressed, of the first [`ACTIONS`] actions it has.
    ///
    /// Each is asked for its name by its place, as the press will give it. An action that has no name
    /// to tell, as GTK 4 says of a widget that cannot be used, is none; one that does not answer is
    /// the error.
    async fn presses(&self, element: &Accessible) -> Result<Vec<&'static str>, DbusError> {
        if !controls::may_be_pressed(element) {
            return Ok(Vec::new());
        }
        let of = async || {
            let action: ActionProxy<'_> = proxies::of(&self.conn, &element.object).await?;
            let count = action.n_actions().await?.clamp(0, ACTIONS);
            let names = side_by_side((0..count).map(|index| action.get_name(index))).await;
            Ok::<_, zbus::Error>(names)
        };
        let mut presses = Vec::new();
        for name in said(of().await)?.unwrap_or_default() {
            let press = said(name)?.and_then(|name| controls::press(&name));
            presses.extend(press.filter(|press| !presses.contains(press)));
        }
        Ok(presses)
    }

    /// The id that `object`'s app gives it for automation, sanitized and kept to 1,000 characters.
    /// It is `None` when it is empty, and when the app has none to tell: one from before
    /// `AccessibleId` answers with an error. Only one that does not answer is an error here.
    pub async fn accessible_id(
        &self,
        object: &ObjectRef,
    ) -> Result<Option<Untrusted<String>>, DbusError> {
        let id = async {
            let proxy: AccessibleProxy<'_> = proxies::of(&self.conn, object).await?;
            proxy.accessible_id().await
        };
        let id = said(id.await)?.map(|id| sanitize(&id, NAME_CHARS));
        Ok(id.filter(|id| !id.get().is_empty()))
    }

    /// Where `object` stands, for one that has a `Value`, as a slider.
    pub(crate) async fn value(&self, object: &ObjectRef) -> Result<Option<f64>, DbusError> {
        let value = async {
            let proxy: ValueProxy<'_> = proxies::of(&self.conn, object).await?;
            proxy.current_value().await
        };
        said(value.await)
    }

    /// Whether the app of `object` is one of GTK 4, or does not say what it is of. GTK 4 calls itself
    /// `GTK` (`gtk/a11y/gtkatspiroot.c`). GTK 3 is `gtk`, and makes its names from labels alone
    /// (`gtk/a11y/gtkaccessibility.c` and `gtk*accessible.c`, 3.24.49).
    pub(super) async fn is_gtk_4(&self, object: &ObjectRef, until: Instant) -> bool {
        let Some(root) =
            ObjectRef::new(object.bus.as_str(), &ObjectPath::from_static_str_unchecked(ROOT))
        else {
            return true;
        };
        let named = async {
            let app: ApplicationProxy<'_> = proxies::of(&self.conn, &root).await?;
            app.toolkit_name().await
        };
        let named = answer(Some(until), named).await;
        named.is_none_or(|name: String| name != "gtk" && name.eq_ignore_ascii_case("gtk"))
    }
}

/// Takes the names out of `walk` that may tell what a field hides, as the module's doc says. `unread`
/// are the objects of which something was not read.
pub(super) fn hide_names(walk: &mut Walk, is_gtk_4: bool, unread: impl Fn(&ObjectRef) -> bool) {
    // Every object comes after the one it is in.
    let parents: Vec<_> = (walk.nodes.iter())
        .map(|node| node.parent.and_then(|parent| usize::try_from(parent).ok()))
        .collect();
    let mut elements: Vec<_> = walk.nodes.iter_mut().map(|node| &mut node.element).collect();
    let is_one = |of: &[bool], at: Option<usize>| at.and_then(|at| of.get(at)) == Some(&true);
    let hides: Vec<_> = elements.iter().map(|element| element.is_password).collect();
    let mut is_within = Vec::with_capacity(hides.len());
    for (element, &parent) in elements.iter_mut().zip(&parents) {
        is_within.push(is_one(&hides, parent) || is_one(&is_within, parent));
        if is_within.last() == Some(&true) {
            element.accessible.name = nothing();
        }
    }
    if !is_gtk_4 {
        return;
    }
    let is_button: Vec<_> = elements.iter().map(|element| names_buttons(element)).collect();
    // The buttons right in another one, which have that one's name.
    let is_nested: Vec<_> = (elements.iter().zip(&parents))
        .map(|(element, &parent)| {
            let role = element.accessible.role;
            (role == Role::BUTTON || role == Role::TOGGLE_BUTTON) && is_one(&is_button, parent)
        })
        .collect();
    // Of each object, whether something in it hides its text or is not known, and the names in it, one
    // after the other. Those are kept back to front, since the last object comes first here.
    let mut is_unsure: Vec<_> = (elements.iter())
        .map(|element| element.is_password || unread(&element.accessible.object))
        .collect();
    let mut names = vec![String::new(); elements.len()];
    for (at, element) in elements.iter_mut().enumerate().rev() {
        let within = names.get_mut(at).map(std::mem::take).unwrap_or_default();
        let own: String = back_to_front(&element.accessible.name).collect();
        let mut is_unknown = is_one(&is_unsure, Some(at));
        if !own.is_empty() && !is_sure(element, is_unknown, &own, &within) {
            element.accessible.name = nothing();
            is_unknown = true;
        }
        let is_told = !element.accessible.name.get().is_empty() && !is_one(&is_nested, Some(at));
        if let Some(unsure) = is_unsure.get_mut(at) {
            *unsure = is_unknown;
        }
        let Some(parent) = parents.get(at).copied().flatten() else { continue };
        if let (Some(unsure), Some(names)) = (is_unsure.get_mut(parent), names.get_mut(parent)) {
            *unsure |= is_unknown;
            names.push_str(if is_told { &own } else { &within });
        }
    }
    for ((element, parent), is_nested) in elements.into_iter().zip(parents).zip(is_nested) {
        if is_nested && is_one(&is_unsure, parent) {
            element.accessible.name = nothing();
        }
    }
}

/// Whether `element` of a GTK 4 app can keep its name, which is `own`, when the names in it are
/// `within`. `is_unknown` is whether something in it hides its text or was not read.
fn is_sure(element: &Element, is_unknown: bool, own: &str, within: &str) -> bool {
    let Accessible { role, states, interfaces, .. } = &element.accessible;
    let is_own = !element.is_named_after;
    let is_small = is_own && SMALL.contains(&role.0);
    // A label serves the text that it displays, and its name is that.
    let is_label = is_small && interfaces.contains(Interfaces::TEXT) && !element.is_password;
    let is_wordless = within.is_empty() && is_small && !states.contains(State::EXPANDABLE);
    is_own && !NAMED_BY_CONTENTS.contains(&role.0)
        || is_label
        || !is_unknown && (own == within || is_wordless)
}

/// Whether the buttons right in `element` of a GTK 4 app can have its name, and that can be more than
/// its author's word for it.
fn names_buttons(element: &Element) -> bool {
    element.accessible.role == Role::BUTTON || element.is_named_after
}

/// Whether `element` is a label that serves the text that it displays.
fn is_text(element: &Accessible) -> bool {
    element.role == Role::LABEL && element.interfaces.contains(Interfaces::TEXT)
}

/// The characters of `name` from the last to the first, without the spaces, which GTK 4 puts between
/// the names that it joins.
fn back_to_front(name: &Untrusted<String>) -> impl Iterator<Item = char> {
    name.get().chars().rev().filter(|shown| !shown.is_whitespace())
}

/// What the object said, or `None` for an error it answered with: it has nothing of the kind to tell.
/// One that did not answer is the error.
fn said<T>(answer: zbus::Result<T>) -> Result<Option<T>, DbusError> {
    match answer.map_err(|error| object_failure(OBJECT, &error)) {
        Ok(said) => Ok(Some(said)),
        Err(error @ DbusError::DeadlineExceeded { .. }) => Err(error),
        Err(_) => Ok(None),
    }
}

const fn nothing() -> Untrusted<String> {
    Untrusted::new(String::new())
}

/// `name` with each row of one mask character as a single one, since their number is a length.
fn without_masks(name: &Untrusted<String>) -> Untrusted<String> {
    let mut last = None;
    let shown = name.get().chars().filter(|&shown| {
        let is_again = last == Some(shown) && MASKS.contains(&shown);
        last = Some(shown);
        !is_again
    });
    Untrusted::new(shown.collect())
}

#[cfg(test)]
mod tests {
    use super::{Untrusted, without_masks};

    #[test]
    fn a_row_of_masks_does_not_tell_its_length() {
        for (name, told) in [
            ("Password \u{2022}\u{2022}\u{2022}\u{2022}", "Password \u{2022}"),
            ("*******", "*"),
            ("\u{25CF}\u{25CF} \u{25CF}\u{25CF}\u{25CF}", "\u{25CF} \u{25CF}"),
            ("Book 2 -- 100", "Book 2 -- 100"),
        ] {
            assert_eq!(without_masks(&Untrusted::new(name.to_owned())).get(), told);
        }
    }
}
