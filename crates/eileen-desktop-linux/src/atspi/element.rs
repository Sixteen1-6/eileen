//! What an object is beyond [`Atspi::accessible`]: its id, whether it hides its text, how it can be
//! pressed, how it stands, and which part of its name may be told.
//!
//! **What a field hides can stand in the name of another object.** GTK 4 makes many names of what an
//! object holds or is named after, a password field's text included, and as that is, not as the dots
//! that it displays (`gtk_at_context_get_text_accumulate` in `gtk/gtkatcontext.c`, 4.12 to 4.22). It
//! says neither what a name is made of nor of all that is in an object, and a field can be emptied,
//! hidden or gone before it is looked for. So a name of a GTK 4 app is told only where one of these
//! proves it, and none of them is that a field was looked for and not found:
//!
//! 1. the object displays it: a label, whose text is read and is the same;
//! 2. it is what the labels display, one after the other, that the app names the object after
//!    (`labelled-by`);
//! 3. it is made of the names that are told in it, one after the other;
//! 4. it is the name of what the object is right in, and told of that, as the name of the button in a
//!    `GtkMenuButton` is;
//! 5. it is its author's word: the object's role is one that GTK 4 never names from what is in it
//!    ([`AUTHORS`]), its app names it after nothing, and its name is the same once that is known.
//!
//! The other toolkits put the text of a field into the names of two roles alone ([`Toolkit`]): Qt and
//! GTK 3 into that of the combo box that it is in, and `LibreOffice`, which says that it is made with one
//! of them, into its own. There 1 and 2 count, and
//!
//! 6. the field that is right in the combo box displays it or, where there is none, an item in its list
//!    is called so;
//! 7. the text field displays it.
//!
//! In every one but 5 the name is text that is told or displayed elsewhere, spaces aside, so it says
//! nothing more, whatever was read first. What is told in place of any other is, the first that there
//! is: what the labels of 2 display; `Description`, which is made of descriptions and tooltips alone, but
//! not where something else in the object can have the focus, as it can be the tooltip of that; and for
//! one of [`HOLDERS`] the names that are told in it. A window's title is told by 1, 2 and 5 or not at all.
//! `docs/wp/WP10-linux/desktop-tree.md` has the toolkits' steps, what covers each, and the cost.
//!
//! A page's names are told as they are. Of a hidden field they have the dots, but Chromium takes the text
//! itself of a password field that it does not draw, and nothing on the bus tells such a name from that
//! of a check box with a label. That is a known limit.
//!
//! In every app, an object that hides its text and has no text field's role has no name, and neither
//! has anything that is in one that hides its text. A row of one mask character is told as a single
//! one: Chromium makes its names of the dots, whose number is the length.

use eileen_contracts::desktop::sanitize;
use eileen_contracts::ids::Untrusted;
use eileen_dbus_linux::DbusError;
use eileen_platform::TreeLimits;
use tokio::time::Instant;
use zbus::ObjectPath;

use super::proxies::{self, AccessibleProxy, ActionProxy, ApplicationProxy, Reference, ValueProxy};
use super::search::answer;
use super::walk::Walk;
use super::{
    Accessible, Atspi, Interfaces, MASKS, NAME_CHARS, OBJECT, ObjectRef, ROOT, Role, State,
    object_failure,
};
use crate::controls;
use crate::toplevel::{AT_ONCE, side_by_side};

/// The roles of objects whose own names GTK 4 never makes from what is in them (`naming` in
/// `gtk/gtkatcontext.c`), as AT-SPI's numbers for them (`gtk/a11y/gtkatspiutils.c`, 4.14.5 and
/// 4.22.2): alert, combo box, dialog, frame, image, list and its item, menu and menu bar, tab list,
/// panel, progress bar, scroll bar, separator, slider, spin button, status bar, table, terminal, text,
/// tool bar, tree, tree table, entry, form, document, list box, grouping and level bar. A number that
/// it gives any other role is not here, nor are the two that it gives a widget of any role: scroll pane
/// and password text.
const AUTHORS: [u32; 29] = [
    2, 11, 16, 23, 27, 31, 32, 33, 34, 38, 39, 42, 48, 50, 51, 52, 54, 55, 60, 61, 63, 65, 66, 79,
    87, 94, 98, 99, 103,
];
/// The roles of what has controls of its own in it and goes by what is in it: a tab, a table's cell and
/// its row.
const HOLDERS: [u32; 3] = [37, 56, 90];
/// The roles of a text field.
const FIELDS: [Role; 3] = [Role::PASSWORD_TEXT, Role::TEXT, Role::ENTRY];
/// The most parts of a combo box that are looked at. A toolkit gives it one or two: its list, and the
/// field in it.
const PARTS: u32 = 8;
/// The most items of such a list that are asked for their names.
const ITEMS: u32 = 256;
/// How much of an object that is read by itself is looked through for what its name is made of.
const CONTENTS: TreeLimits = TreeLimits { max_depth: 16, max_nodes: 64 };
/// How far above an object that is read by itself a field that hides its text is looked for. No
/// toolkit has a part of a field further down than three.
const ABOVE: usize = 4;
/// `ATSPI_RELATION_LABELLED_BY`: the relation of an object to those that it is named after.
const LABELLED_BY: u32 = 2;
/// The most labels that a name is after for it to be told.
const LABELS: usize = 4;
/// The most of an object's actions that are asked for their names. The ones that press come first in
/// every toolkit, and GTK 4 gives a text field all that its menu can do.
const ACTIONS: i32 = 8;

/// What an app is made with, by what can stand in its names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Toolkit {
    /// What is in any object, or what that is named after.
    Gtk4,
    /// The text of a combo box (`QAccessibleComboBox::text` in `complexwidgets.cpp`, 5.15.2 to 6.10.1),
    /// and that of a field of `LibreOffice` where Qt draws it, as under [`Self::Other`].
    Qt,
    /// What a page's author wrote and what is in an object: Chromium, Firefox and `WebKitGTK`. Of a
    /// hidden field that is the dots, and in Chromium the text itself of a password field that is not
    /// drawn (`AXNodeObject::GetValueForControl`, 140).
    Web,
    /// The text of a combo box, as in GTK 3 (`gtkcomboboxaccessible.c`, 3.24.49), and that of a field,
    /// as in `LibreOffice`, whose own fields go by it where no label names them
    /// (`Window::getDefaultAccessibleName` in `vcl/source/window/accessibility.cxx`). Both say `gtk`,
    /// and nothing is known of one with another name.
    Other,
    /// All of that: the app does not say what it is made with.
    Unsaid,
}

impl Toolkit {
    /// Whether the name of an object of `role` is told only with a proof of what it is.
    fn asks_a_proof(self, role: Role) -> bool {
        match self {
            Self::Gtk4 | Self::Unsaid => true,
            Self::Web => false,
            Self::Qt | Self::Other => is_of_its_text(role),
        }
    }
}

/// One object as it may be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// What it is. Its name is without what a field hides.
    pub accessible: Accessible,
    /// The id that its app gives it for automation, as [`Atspi::accessible_id`] reads it.
    pub id: Option<Untrusted<String>>,
    /// Whether it hides its text, as [`Atspi::is_password`] says.
    pub is_password: bool,
    /// What is told in place of its name, which nothing proves that was read of this object alone.
    /// `None` where its name can be told.
    pub unproven: Option<Untrusted<String>>,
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

    fn hide_name(&mut self) {
        self.accessible.name = nothing();
        self.unproven = None;
    }
}

impl Atspi {
    /// `accessible` with the rest of what is told of it. Where its app does not answer one of the
    /// questions, that is the error, so that nothing is told for unknown. By the `toolkit` of its app
    /// the name may still have to be proven by [`hide_names`].
    pub(super) async fn element(
        &self,
        accessible: Accessible,
        toolkit: Toolkit,
    ) -> Result<Element, DbusError> {
        let (id, is_password, presses, unproven) = tokio::join!(
            self.accessible_id(&accessible.object),
            self.is_password(&accessible),
            self.presses(&accessible),
            self.unproven(&accessible, toolkit),
        );
        let (id, presses, mut unproven) = (id?, presses?, unproven?);
        if unproven.as_ref().is_some_and(|labels| labels.get().is_empty()) {
            unproven = Some(self.described(&accessible).await?);
        }
        let mut element = Element { accessible, id, is_password, unproven, presses };
        let name = &mut element.accessible.name;
        *name = without_masks(name);
        if is_password && !FIELDS.contains(&element.accessible.role) {
            element.hide_name();
        }
        Ok(element)
    }

    /// `accessible`, read by itself, as [`Self::walk`] tells it. What it is in is looked at first, and
    /// what is in it, or in what goes by the same name, where that can prove its name, until `until`.
    pub(crate) async fn element_alone(
        &self,
        accessible: Accessible,
        until: Instant,
    ) -> Result<Element, DbusError> {
        // What has no name needs no proof of it.
        let toolkit = if accessible.name.get().is_empty() {
            Toolkit::Web
        } else {
            self.toolkit(&accessible.object, until).await
        };
        let mut element = self.element(accessible, toolkit).await?;
        let Accessible { object, name, .. } = &element.accessible;
        if name.get().is_empty() {
            return Ok(element);
        }
        if self.is_in_hidden(object).await? {
            element.hide_name();
        } else if element.unproven.is_some() {
            let over = async {
                let Some(over) = self.over(object).await? else { return Ok(None) };
                self.element(self.accessible(&over).await?, toolkit).await.map(Some)
            };
            let over = answered(over.await)?.flatten();
            let top = over.filter(|over| over.accessible.name == *name);
            let top = top.unwrap_or_else(|| element.clone());
            let walk = self.walk_from(top, CONTENTS, toolkit, until).await;
            let mut read = walk.nodes.into_iter().map(|node| node.element.accessible);
            let told = read.find(|read| read.object == *object).map(|read| read.name);
            element.hide_name();
            element.accessible.name = told.unwrap_or_else(nothing);
        }
        Ok(element)
    }

    /// Takes the names out of `windows`, those of the app at `root`, that nothing proves by itself:
    /// they are titles. An app that does not answer is the error.
    pub(crate) async fn hide_titles(
        &self,
        root: &ObjectRef,
        windows: &mut [Accessible],
        until: Instant,
    ) -> Result<(), DbusError> {
        if windows.iter().all(|window| window.name.get().is_empty()) {
            return Ok(());
        }
        let toolkit = self.toolkit(root, until).await;
        for some in windows.chunks_mut(AT_ONCE) {
            let unproven = some.iter().map(|window| self.unproven(window, toolkit));
            let unproven = side_by_side(unproven).await;
            for (window, unproven) in some.iter_mut().zip(unproven) {
                if unproven?.is_some() {
                    window.name = nothing();
                }
            }
        }
        Ok(())
    }

    /// `None` where the name of `element` needs no proof in an app of `toolkit`, or has one without what
    /// is around it: 1, 2 or 5 to 7 of the module's doc. Else what is told in its place: the text of
    /// the labels that the app names it after, or nothing. Only an app that does not answer is an
    /// error.
    async fn unproven(
        &self,
        element: &Accessible,
        toolkit: Toolkit,
    ) -> Result<Option<Untrusted<String>>, DbusError> {
        if !toolkit.asks_a_proof(element.role) {
            return Ok(None);
        }
        let name = back_to_front(&element.name);
        let is_name = |text: &Untrusted<String>| back_to_front(text) == name;
        if name.is_empty() || self.displayed(element).await?.as_ref().is_some_and(is_name) {
            return Ok(None);
        }
        let after = self.named_after(&element.object).await?;
        let labels = match &after {
            Some(after) => self.displayed_by(after, &element.object, toolkit).await?,
            None => None,
        };
        // An app that does not say what it is made with can be of GTK 4 or not: what is no field of it
        // needs both proofs.
        let is_gtk = matches!(toolkit, Toolkit::Gtk4 | Toolkit::Unsaid);
        let is_proven = labels.as_ref().is_some_and(is_name)
            || if toolkit != Toolkit::Gtk4 && FIELDS.contains(&element.role) {
                self.is_displayed_in(&element.object, &name).await?
            } else {
                (!is_gtk || after.is_none() && self.is_authors_word(element).await?)
                    && (toolkit == Toolkit::Gtk4
                        || element.role != Role::COMBO_BOX
                        || self.is_in_its_parts(element, &name).await?)
            };
        Ok((!is_proven).then(|| labels.unwrap_or_else(nothing)))
    }

    /// Whether the field `object` displays `name`, as [`back_to_front`] gives it.
    async fn is_displayed_in(&self, object: &ObjectRef, name: &str) -> Result<bool, DbusError> {
        let text = answered(self.text(object, NAME_CHARS).await)?;
        Ok(text.is_some_and(|text| back_to_front(&text) == name))
    }

    /// What `labels`, which the app of `object` names it after, display one after the other, and `None`
    /// where one of them is no label of that app, or gone. One that serves no text, as Qt's, displays
    /// its name, where that is told without a proof.
    async fn displayed_by(
        &self,
        labels: &[Reference],
        object: &ObjectRef,
        toolkit: Toolkit,
    ) -> Result<Option<Untrusted<String>>, DbusError> {
        if labels.len() > LABELS {
            return Ok(None);
        }
        let mut texts = Vec::with_capacity(labels.len());
        for (bus, path) in labels {
            let label = ObjectRef::new(bus, path).filter(|label| label.bus == object.bus);
            let Some(label) = label else { return Ok(None) };
            let Some(label) = answered(self.accessible(&label).await)? else { return Ok(None) };
            let is_silent = !label.interfaces.contains(Interfaces::TEXT);
            texts.push(match self.displayed(&label).await? {
                None if is_silent && !toolkit.asks_a_proof(label.role) => label.name,
                None => return Ok(None),
                Some(text) => text,
            });
        }
        Ok(Some(joined(&texts)))
    }

    /// Whether `name`, that of the combo box `element`, is what the field right in it displays or, where
    /// it has no field, what an item in its list is called.
    async fn is_in_its_parts(&self, element: &Accessible, name: &str) -> Result<bool, DbusError> {
        let mut lists = Vec::new();
        for part in answered(self.children(element, PARTS).await)?.unwrap_or_default() {
            let Some(part) = answered(self.accessible(&part).await)? else { return Ok(false) };
            if FIELDS.contains(&part.role) || part.interfaces.contains(Interfaces::EDITABLE_TEXT) {
                return self.is_displayed_in(&part.object, name).await;
            }
            lists.push(part);
        }
        for list in lists {
            let items = answered(self.children(&list, ITEMS).await)?.unwrap_or_default();
            for some in items.chunks(AT_ONCE) {
                for item in side_by_side(some.iter().map(|item| self.name(item))).await {
                    if item?.is_some_and(|item| back_to_front(&item) == name) {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    /// The text that `element` displays, where it is one that shows its text and takes none, as every
    /// label of GTK 4: `None` for any other, a text field first of all.
    async fn displayed(
        &self,
        element: &Accessible,
    ) -> Result<Option<Untrusted<String>>, DbusError> {
        let Accessible { object, role, interfaces, .. } = element;
        if !interfaces.contains(Interfaces::TEXT)
            || interfaces.contains(Interfaces::EDITABLE_TEXT)
            || FIELDS.contains(role)
        {
            return Ok(None);
        }
        answered(self.shown_text(object, NAME_CHARS).await)
    }

    /// What the app says that it names `object` after, and `None` where it says that it is nothing.
    /// GTK 4 says so of what is gone too, without naming it. One that does not say names nothing either.
    async fn named_after(&self, object: &ObjectRef) -> Result<Option<Vec<Reference>>, DbusError> {
        let relations = async {
            let proxy: AccessibleProxy<'_> = proxies::of(&self.conn, object).await?;
            proxy.get_relation_set().await
        };
        let Some(relations) = said(relations.await)? else { return Ok(Some(Vec::new())) };
        let after = relations.into_iter().filter(|(kind, _)| *kind == LABELLED_BY);
        let after: Vec<_> = after.map(|(_, objects)| objects).collect();
        Ok((!after.is_empty()).then(|| after.concat()))
    }

    /// Whether the name of `element`, which its app says that it names after nothing, is what its
    /// author says, or its tooltip, by its role. A toggle button's is, but GTK 4 gives the one that is
    /// right in a menu button or a drop-down the name of that.
    async fn is_authors_word(&self, element: &Accessible) -> Result<bool, DbusError> {
        let mut role = element.role;
        if role == Role::TOGGLE_BUTTON {
            let over = async {
                let Some(over) = self.over(&element.object).await? else { return Ok(None) };
                let is_after = self.named_after(&over).await?.is_some();
                let over = self.accessible(&over).await?;
                Ok((!is_after).then_some(over.role))
            };
            let Some(over) = answered(over.await)?.flatten() else { return Ok(false) };
            role = over;
        }
        Ok(AUTHORS.contains(&role.0)
            && self.name(&element.object).await?.as_ref() == Some(&element.name))
    }

    /// What `object` is called now, and `None` where its app does not say.
    async fn name(&self, object: &ObjectRef) -> Result<Option<Untrusted<String>>, DbusError> {
        let name = async {
            let proxy: AccessibleProxy<'_> = proxies::of(&self.conn, object).await?;
            proxy.name().await
        };
        Ok(said(name.await)?.map(|name| sanitize(&name, NAME_CHARS)))
    }

    /// What the app of `element` says of it beside its name, as it may be told.
    async fn described(&self, element: &Accessible) -> Result<Untrusted<String>, DbusError> {
        let description = async {
            let proxy: AccessibleProxy<'_> = proxies::of(&self.conn, &element.object).await?;
            proxy.description().await
        };
        let description = said(description.await)?.unwrap_or_default();
        Ok(without_masks(&sanitize(&description, NAME_CHARS)))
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

    /// What the app of `object` says that it is made with, in time. GTK 4 calls itself `GTK`
    /// (`gtk/a11y/gtkatspiroot.c`) and GTK 3 `gtk` (`gtk/a11y/gtkaccessibility.c`).
    pub(super) async fn toolkit(&self, object: &ObjectRef, until: Instant) -> Toolkit {
        let root = ObjectPath::from_static_str_unchecked(ROOT);
        let Some(root) = ObjectRef::new(object.bus.as_str(), &root) else { return Toolkit::Unsaid };
        let named = async {
            let app: ApplicationProxy<'_> = proxies::of(&self.conn, &root).await?;
            app.toolkit_name().await
        };
        let named: Option<String> = answer(Some(until), named).await;
        match named.as_deref() {
            None => Toolkit::Unsaid,
            Some("gtk") => Toolkit::Other,
            Some(name) if name.eq_ignore_ascii_case("gtk") => Toolkit::Gtk4,
            Some("Qt") => Toolkit::Qt,
            Some("Chromium" | "Gecko" | "WebKitGTK") => Toolkit::Web,
            Some(_) => Toolkit::Other,
        }
    }
}

/// Whether some toolkit gives an object of `role` the text in it for a name.
fn is_of_its_text(role: Role) -> bool {
    role == Role::COMBO_BOX || FIELDS.contains(&role)
}

/// Takes the names out of `walk` that may tell what a field hides, as the module's doc says: 3 and 4 of
/// it are proven here.
pub(super) fn hide_names(walk: &mut Walk) {
    // Every object comes after the one it is in.
    let parents: Vec<_> = (walk.nodes.iter())
        .map(|node| node.parent.and_then(|parent| usize::try_from(parent).ok()))
        .collect();
    let mut elements: Vec<_> = walk.nodes.iter_mut().map(|node| &mut node.element).collect();
    let mut hides: Vec<_> = elements.iter().map(|element| element.is_password).collect();
    for (at, element) in elements.iter_mut().enumerate() {
        let parent = parents.get(at).copied().flatten();
        if parent.and_then(|parent| hides.get(parent)) == Some(&true) {
            element.hide_name();
            if let Some(hides) = hides.get_mut(at) {
                *hides = true;
            }
        }
    }
    let own: Vec<_> =
        elements.iter().map(|element| back_to_front(&element.accessible.name)).collect();
    // The names told in each object, the last first, since the last object comes first here. With them,
    // whether something else in it can have the focus: what goes by the same name is the same thing.
    let mut within = vec![(Vec::new(), false); elements.len()];
    for ((at, element), own_name) in elements.iter_mut().enumerate().zip(&own).rev() {
        let (mut names, holds) = within.get_mut(at).map(std::mem::take).unwrap_or_default();
        if *own_name == names.iter().map(back_to_front).collect::<String>() {
            element.unproven = None;
        } else if let Some(instead) = &mut element.unproven {
            if holds {
                *instead = nothing();
            }
            if instead.get().is_empty() && HOLDERS.contains(&element.accessible.role.0) {
                let names: Vec<_> = names.iter().rev().cloned().collect();
                *instead = joined(&names);
            }
        }
        if element.unproven.is_none() && !own_name.is_empty() {
            names = vec![element.accessible.name.clone()];
        }
        let parent = parents.get(at).copied().flatten();
        let is_other = element.accessible.states.contains(State::FOCUSABLE)
            && (own_name.is_empty() || parent.and_then(|parent| own.get(parent)) != Some(own_name));
        if let Some(over) = parent.and_then(|parent| within.get_mut(parent)) {
            over.0.append(&mut names);
            over.1 |= holds || is_other;
        }
    }
    let mut told: Vec<Untrusted<String>> = Vec::with_capacity(elements.len());
    for ((element, parent), own_name) in elements.into_iter().zip(parents).zip(&own) {
        if let Some(instead) = element.unproven.take() {
            let over = parent.filter(|parent| own.get(*parent) == Some(own_name));
            let over = over.and_then(|parent| told.get(parent)).cloned();
            element.accessible.name = over.unwrap_or(instead);
        }
        told.push(element.accessible.name.clone());
    }
}

/// The characters of `text` from the last to the first, without the spaces, which GTK 4 puts between
/// the names that it joins.
fn back_to_front(text: &Untrusted<String>) -> String {
    text.get().chars().rev().filter(|shown| !shown.is_whitespace()).collect()
}

/// What the object said, or `None` for an error it answered with: it has nothing of the kind to tell.
/// One that did not answer is the error.
fn said<T>(answer: zbus::Result<T>) -> Result<Option<T>, DbusError> {
    answered(answer.map_err(|error| object_failure(OBJECT, &error)))
}

/// [`said`] of what this module's own questions bring.
fn answered<T>(answer: Result<T, DbusError>) -> Result<Option<T>, DbusError> {
    match answer {
        Ok(said) => Ok(Some(said)),
        Err(error @ DbusError::DeadlineExceeded { .. }) => Err(error),
        Err(_) => Ok(None),
    }
}

/// `names`, one after the other, as they may be told.
fn joined(names: &[Untrusted<String>]) -> Untrusted<String> {
    let names: Vec<_> = names.iter().map(|name| name.get().as_str()).collect();
    without_masks(&sanitize(&names.join(" "), NAME_CHARS))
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
