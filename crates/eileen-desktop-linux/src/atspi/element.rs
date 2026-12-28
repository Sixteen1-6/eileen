//! What an object is beyond [`Atspi::accessible`]: its id, whether it hides its text, how it can be
//! pressed, how it stands, and which part of its name may be told.
//!
//! **What a field hides can stand in the name of another object.** GTK 4 makes the name of a button,
//! a cell, a row or a plain widget from all that is in it, a password field's text included, and as
//! that is, not as the dots that it displays (`gtk_at_context_get_text_accumulate` and `naming` in
//! `gtk/gtkatcontext.c`, 4.14.5 and 4.22.2). Chromium does the same with the dots, whose number is
//! the length. So:
//!
//! - an object that hides its text and has no text field's role has no name, and neither has anything
//!   that is in one that hides its text;
//! - in a GTK app, an object of [`NAMED_BY_CONTENTS`] has none while something in it hides its text,
//!   or not all that is in it was read, since that could;
//! - a row of one mask character is told as a single one, in every name.
//!
//! What this does not see is an object that a GTK app names after another one that is not in it and
//! holds such a field.

use eileen_contracts::desktop::sanitize;
use eileen_contracts::ids::Untrusted;
use eileen_dbus_linux::DbusError;
use eileen_platform::TreeLimits;
use tokio::time::Instant;
use zbus::ObjectPath;

use super::proxies::{self, AccessibleProxy, ActionProxy, ApplicationProxy, ValueProxy};
use super::search::answer;
use super::walk::Walk;
use super::{Accessible, Atspi, MASKS, NAME_CHARS, OBJECT, ObjectRef, ROOT, Role, object_failure};
use crate::controls;
use crate::toplevel::side_by_side;

/// The roles whose names GTK 4 makes from what they hold, as its two versions above map them to
/// AT-SPI's (`gtk/a11y/gtkatspiutils.c`): filler, which is what a plain widget and a column header
/// have; label, heading, link and comment; the button, the check box, the switch and the radio button;
/// a table's cell and row, a row's header, a list's option and a tree's item; a menu's items; the tab
/// and the tooltip.
const NAMED_BY_CONTENTS: [u32; 20] =
    [20, 29, 83, 88, 97, 43, 7, 130, 44, 56, 90, 47, 58, 36, 91, 35, 8, 45, 37, 64];
/// How much of an object that is read by itself is looked through for a field that hides its text.
const CONTENTS: TreeLimits = TreeLimits { max_depth: 16, max_nodes: 64 };
/// How far above an object that is read by itself a field that hides its text is looked for. No
/// toolkit has a part of a field further down than three.
const ABOVE: usize = 4;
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
    /// from what is in it is not looked at here.
    pub(super) async fn element(&self, accessible: Accessible) -> Result<Element, DbusError> {
        let (id, is_password, presses) = tokio::join!(
            self.accessible_id(&accessible.object),
            self.is_password(&accessible),
            self.presses(&accessible),
        );
        let mut element = Element { id: id?, is_password, presses: presses?, accessible };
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
        let by_contents = accessible.child_count > 0
            && NAMED_BY_CONTENTS.contains(&accessible.role.0)
            && self.is_gtk(&accessible.object, until).await;
        let limits = if by_contents { CONTENTS } else { TreeLimits { max_depth: 0, max_nodes: 1 } };
        let mut element = self.element(accessible).await?;
        let name = &element.accessible.name;
        if !name.get().is_empty() && self.is_in_hidden(&element.accessible.object).await? {
            element.accessible.name = nothing();
        }
        let Walk { nodes, .. } = self.walk_from(element, limits, until).await;
        let first = nodes.into_iter().next().map(|node| node.element);
        first.ok_or(DbusError::NotFound { what: OBJECT })
    }

    /// Whether `object` is in a field that hides its text, [`ABOVE`] levels up at most. An app that
    /// does not say what an object is in is taken to have it in one.
    async fn is_in_hidden(&self, object: &ObjectRef) -> Result<bool, DbusError> {
        let mut object = object.clone();
        for _ in 0..ABOVE {
            let over = async {
                let proxy: AccessibleProxy<'_> = proxies::of(&self.conn, &object).await?;
                proxy.parent().await
            };
            let Some((bus, path)) = said(over.await)? else { return Ok(true) };
            // Nothing is over an app's root but the registry, or nothing at all.
            let Some(over) = ObjectRef::new(&bus, &path).filter(|_| object.path.as_str() != ROOT)
            else {
                return Ok(false);
            };
            if self.is_password(&self.accessible(&over).await?).await {
                return Ok(true);
            }
            object = over;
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

    /// Whether the app of `object` is one of GTK's, or does not say what it is of. GTK 3 calls itself
    /// `gtk` and makes no name so, but its version is not asked for.
    async fn is_gtk(&self, object: &ObjectRef, until: Instant) -> bool {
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
        named.is_none_or(|name: String| name.eq_ignore_ascii_case("gtk"))
    }

    /// Takes the names out of `walk` that may tell what a field hides, as the module's doc says.
    /// `unread` are the objects of which something was not read.
    pub(super) async fn hide_names(
        &self,
        walk: &mut Walk,
        unread: impl Fn(&ObjectRef) -> bool,
        until: Instant,
    ) {
        // Every object comes after the one it is in.
        let parents: Vec<_> = (walk.nodes.iter())
            .map(|node| node.parent.and_then(|parent| usize::try_from(parent).ok()))
            .collect();
        let hides: Vec<_> = walk.nodes.iter().map(|node| node.element.is_password).collect();
        let is_one = |of: &[bool], at: Option<usize>| at.and_then(|at| of.get(at)) == Some(&true);
        let mut is_within = Vec::with_capacity(hides.len());
        for (node, &parent) in walk.nodes.iter_mut().zip(&parents) {
            is_within.push(is_one(&hides, parent) || is_one(&is_within, parent));
            if is_within.last() == Some(&true) {
                node.element.accessible.name = nothing();
            }
        }
        let mut may_hide: Vec<_> =
            walk.nodes.iter().map(|node| unread(&node.element.accessible.object)).collect();
        for (at, parent) in parents.iter().enumerate().rev() {
            let holds = is_one(&hides, Some(at)) || is_one(&may_hide, Some(at));
            if let Some(over) = parent.and_then(|parent| may_hide.get_mut(parent)) {
                *over |= holds;
            }
        }
        let made: Vec<_> = (walk.nodes.iter_mut().zip(may_hide))
            .map(|(node, may_hide)| (&mut node.element.accessible, may_hide))
            .filter(|(object, may_hide)| {
                *may_hide
                    && NAMED_BY_CONTENTS.contains(&object.role.0)
                    && !object.name.get().is_empty()
            })
            .map(|(object, _)| object)
            .collect();
        if let Some(first) = made.first()
            && self.is_gtk(&first.object, until).await
        {
            for object in made {
                object.name = nothing();
            }
        }
    }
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
