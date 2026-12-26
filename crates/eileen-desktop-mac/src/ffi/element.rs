//! An element of a window, and what it says of itself.

use std::hash::{Hash, Hasher};
use std::ptr;

use super::accessibility::{Silence, answers, ask, is_element, put};
use super::cf::{Owned, Ref, Value, string};
use super::window::{Window, frame};
use crate::elements::Said;
use crate::patience::Patience;
use crate::roles::{Can, Holder};

// HIServices/AXUIElement.h.
#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCopyActionNames(element: Ref, names: *mut Ref) -> i32;
    fn AXUIElementIsAttributeSettable(element: Ref, name: Ref, is: *mut u8) -> i32;
}

// CoreFoundation/CFBase.h.
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFEqual(one: Ref, other: Ref) -> u8;
    fn CFHash(object: Ref) -> usize;
}

/// What every element is asked, in the order in which [`Element::said`] takes the answers.
const NAMES: [&str; 13] = [
    "AXRole",
    "AXSubrole",
    "AXTitle",
    "AXDescription",
    "AXHelp",
    "AXPlaceholderValue",
    "AXIdentifier",
    "AXDOMIdentifier",
    "AXEnabled",
    "AXSelected",
    "AXPosition",
    "AXSize",
    "AXTitleUIElement",
];

/// What it is asked after that about what it holds.
const INSIDE: [&str; 3] = ["AXChildren", "AXHeader", "AXVisibleRows"];

/// An element of an app's window. Two that stand for the same one are equal, whoever gave them.
#[derive(Debug, Clone)]
pub(crate) struct Element(Owned);

impl PartialEq for Element {
    fn eq(&self, other: &Self) -> bool {
        // SAFETY: two objects.
        unsafe { CFEqual(self.0.value().as_ptr(), other.0.value().as_ptr()) != 0 }
    }
}

impl Eq for Element {}

impl Hash for Element {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // SAFETY: an object.
        state.write_usize(unsafe { CFHash(self.0.value().as_ptr()) });
    }
}

impl From<Window> for Element {
    fn from(Window(window): Window) -> Self {
        Self(window)
    }
}

impl Element {
    /// What it says of itself, or nothing when it is gone. `inside` has it say what it holds as well.
    ///
    /// Most of it takes one question. What is in a field is not asked for, because that can be a whole
    /// document, or a password that its app forgot to hide.
    pub(crate) fn said(
        &self,
        holder: Holder,
        inside: bool,
        patience: &Patience<'_>,
    ) -> Result<Option<Said<Self>>, Silence> {
        let inside = inside.then_some(INSIDE).into_iter().flatten();
        let names: Vec<&str> = NAMES.into_iter().chain(inside).collect();
        let Some(answer) = ask(self.0.value(), &names, patience)? else { return Ok(None) };
        let mut answers = answer.value().items();
        let mut next = || answers.next();
        let text = |value: Option<Value<'_>>| value.and_then(Value::text).unwrap_or_default();
        let element = |value: Value<'_>| {
            let element = Some(value).filter(|value| is_element(*value));
            element.and_then(Value::keep).map(Self)
        };
        let mut said = Said {
            role: text(next()),
            subrole: text(next()),
            title: text(next()),
            description: text(next()),
            help: text(next()),
            hint: text(next()),
            identifier: text(next()),
            page_identifier: text(next()),
            is_grey: next().and_then(Value::flag) == Some(false),
            is_selected: next().and_then(Value::flag) == Some(true),
            frame: next().zip(next()).and_then(|(at, size)| frame(at, size)).unwrap_or_default(),
            ..Said::default()
        };
        let label = next().and_then(element);
        said.holds = next().into_iter().flat_map(Value::items).filter_map(element).collect();
        let header = next().and_then(element);
        let rows = next().and_then(Value::list);
        said.rows = rows.map(|rows| header.into_iter().chain(rows.filter_map(element)).collect());
        // An app can have no answer to any of the others, but every element has a role.
        if said.role.is_empty() {
            return Ok(None);
        }
        let asks = said.kind(holder).asks();
        if asks.shows {
            said.shows = self.shows(patience)?;
        }
        let is_unnamed = said.title.is_empty() && said.description.is_empty();
        if let Some(label) = label.filter(|_| is_unnamed) {
            said.label = label.shows(patience)?;
        }
        said.can = self.can(asks.can, patience)?;
        Ok(Some(said))
    }

    /// The text that it shows.
    fn shows(&self, patience: &Patience<'_>) -> Result<String, Silence> {
        let Some(answer) = ask(self.0.value(), &["AXValue", "AXTitle"], patience)? else {
            return Ok(String::new());
        };
        let [value, title] = answers(&answer);
        let text = |value: Option<Value<'_>>| {
            value.and_then(Value::text).filter(|text| !text.trim().is_empty())
        };
        Ok(text(value).or_else(|| text(title)).unwrap_or_default())
    }

    /// Which of these others can do with it.
    fn can(&self, asks: Can, patience: &Patience<'_>) -> Result<Can, Silence> {
        let press = asks.press && self.is_pressed(patience)?;
        let select = asks.select && self.takes("AXSelected", patience)?;
        let set = asks.set && self.takes("AXValue", patience)?;
        Ok(Can { press, select, set })
    }

    /// Whether it does something when it is clicked.
    fn is_pressed(&self, patience: &Patience<'_>) -> Result<bool, Silence> {
        let mut names = ptr::null();
        let is_answered = put(self.0.value(), patience, |element| {
            // SAFETY: an element, and room for the answer, which is the caller's.
            unsafe { AXUIElementCopyActionNames(element, &raw mut names) }
        })?;
        let names = Owned::new(names).filter(|_| is_answered);
        let is_press = |name: Value<'_>| {
            name.text().is_some_and(|name| matches!(name.as_str(), "AXPress" | "AXPick"))
        };
        Ok(names.is_some_and(|names| names.value().items().any(is_press)))
    }

    /// Whether it lets others set what it has under this name.
    fn takes(&self, name: &str, patience: &Patience<'_>) -> Result<bool, Silence> {
        let Some(name) = string(name) else { return Ok(false) };
        let mut takes = 0;
        let is_answered = put(self.0.value(), patience, |element| {
            // SAFETY: an element, a text that lives until this is over, and room for a flag.
            unsafe {
                AXUIElementIsAttributeSettable(element, name.value().as_ptr(), &raw mut takes)
            }
        })?;
        Ok(is_answered && takes != 0)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::Element;
    use crate::ffi::cf::string;

    #[test]
    fn two_that_stand_for_the_same_element_are_one() {
        let element = |name: &str| Element(string(name).unwrap());
        let known = HashSet::from([element("ok"), element("cancel")]);
        assert!(known.contains(&element("ok")) && !known.contains(&element("other")));
        assert_eq!(element("ok"), element("ok"));
        assert_ne!(element("ok"), element("cancel"));
    }
}
