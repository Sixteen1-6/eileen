//! What an element is called, and what else a press on it reaches.
//!
//! Many a button has no name, and what it is called stands in it: the word beside an icon, or the
//! only text of a box that a page made into a button. A row of a list has no name either, but what
//! stands in that is what it shows, such as who wrote a mail and what about. A press on it does
//! not do what it reads there. So it goes by what can be done with the element, and by how much it
//! says.

use std::iter;

use eileen_contracts::desktop::{ElementInfo, Rect};

use super::look::{Element, Look, Place, SWITCHES};
use crate::refind::{ITEMS, PRESSED};
use crate::tree::is_pressable;

/// The most names in an element that say what a press on it does. One that holds more is a part of
/// its window.
const FEW: usize = 8;

/// The most characters of these.
const SHORT: usize = 80;

/// What an element is called.
#[derive(Debug, Default)]
pub(super) struct Label {
    /// The elements that say it: itself, or those in it when it has no name.
    pub(super) by: Vec<usize>,
    /// Whether they say what the element shows, and not what a press on it does.
    pub(super) is_content: bool,
}

/// Whether a press on an element does something, and does not only choose it.
pub(super) fn acts(info: &ElementInfo) -> bool {
    let acts = |pattern: &String| ["Invoke", "Toggle", "ExpandCollapse"].contains(&&**pattern);
    info.patterns.iter().any(acts)
}

/// Whether an element can be a part of a button, so that a press on it does what the button says.
fn is_part(own: &Element<'_>) -> bool {
    !PRESSED.contains(&own.kind) || own.kind == "Image"
}

impl Look<'_> {
    /// What the element at `at` is called.
    pub(super) fn label(&self, at: usize) -> Label {
        let Some(own) = self.get(at) else { return Label::default() };
        if !own.name.is_empty() {
            return Label { by: vec![at], is_content: false };
        }
        let mut by = self.names_in(at);
        let length: usize = self.say(&by).map(|name| name.chars().count()).sum();
        let is_told = by.len() <= FEW && length <= SHORT && acts(own.info);
        let is_content = !is_told && !PRESSED.contains(&own.kind);
        if is_content {
            by.truncate(FEW);
        }
        Label { by, is_content }
    }

    /// What else a press on the element at `at` can reach, each with those that say what it is
    /// called: the nearest one around it that can be pressed too, such as the button that an icon
    /// stands in, and what stands in its middle. `WebKit` passes a press on to that.
    pub(super) fn reached(&self, at: usize) -> Vec<(usize, Vec<usize>)> {
        let Some(own) = self.get(at).filter(|own| acts(own.info)) else { return Vec::new() };
        let is_pressed = |at: &usize| self.get(*at).is_some_and(|own| is_pressable(own.info));
        let holder = self.path(at).skip(1).find(is_pressed).map(|holder| {
            let label = self.label(holder);
            // A button does what it says, whatever stands beside it.
            let is_told = !label.is_content && (is_part(own) || label.by == [holder]);
            (holder, if is_told { label.by } else { Vec::new() })
        });
        let middle = self.in_the_middle(at, own).into_iter().map(|at| (at, vec![at]));
        holder.into_iter().chain(middle).collect()
    }

    /// The elements by whose names and ids a press on the one at `at` is judged, itself first.
    pub(super) fn judged(&self, at: usize) -> Vec<usize> {
        let label = self.label(at);
        let own = if label.is_content { Vec::new() } else { label.by };
        let all = iter::once((at, own)).chain(self.reached(at));
        all.flat_map(|(at, by)| iter::once(at).chain(by)).collect()
    }

    /// Whether the name of an element says all that a press on it does. Then nothing that comes to
    /// it later can say something else.
    pub(super) fn is_told_by_its_name(&self, at: usize) -> bool {
        let says_all = |own: &Element<'_>| !own.name.is_empty() && !is_part(own);
        self.get(at).is_some_and(|own| !acts(own.info) || says_all(own))
    }

    /// What these elements say.
    pub(super) fn say<'s>(&'s self, by: &'s [usize]) -> impl Iterator<Item = &'s str> {
        by.iter().filter_map(|at| self.get(*at)).map(|own| own.name)
    }

    /// The names in an element, without those in what has a name itself. A button in it says what
    /// that button does, unless it stands in the middle.
    fn names_in(&self, at: usize) -> Vec<usize> {
        let (mut found, mut next, end) = (Vec::new(), at + 1, self.span(at).end);
        let middle = self.get(at).map(|own| middle(own.info.rect));
        while let Some(part) = self.get(next).filter(|_| next < end) {
            let is_there = middle.is_some_and(|middle| holds(part.info.rect, middle));
            let is_another = SWITCHES.contains(&part.kind) && !is_there;
            let is_name = says(part) && !is_another;
            if is_name {
                found.push(next);
            }
            next = if is_name || is_another { self.span(next).end } else { next + 1 };
        }
        found
    }

    /// What has a name and stands in the middle of an element that a press does something to. In an
    /// item of a list that is what can be pressed there, and else also what cannot: a box that
    /// holds a whole page has nothing else to go by.
    fn in_the_middle(&self, at: usize, own: &Element<'_>) -> Vec<usize> {
        if PRESSED.contains(&own.kind) || !acts(own.info) {
            return Vec::new();
        }
        let (middle, is_item) = (middle(own.info.rect), ITEMS.contains(&own.kind));
        let is_there = |part: &Element<'_>| {
            says(part) && holds(part.info.rect, middle) && (!is_item || is_pressable(part.info))
        };
        let within = self.span(at).skip(1);
        within.filter(|part| self.get(*part).is_some_and(is_there)).collect()
    }
}

/// Whether an element has a name that says something of what holds it. What stands in a field is
/// what somebody has written.
const fn says(part: &Element<'_>) -> bool {
    !part.name.is_empty() && matches!(part.place, Place::Shown | Place::Button)
}

/// Where a click on an element lands.
fn middle(rect: Rect) -> (i64, i64) {
    let half = |from: i32, length: u32| i64::from(from) + i64::from(length / 2);
    (half(rect.x, rect.w), half(rect.y, rect.h))
}

fn holds(rect: Rect, (x, y): (i64, i64)) -> bool {
    let is_within = |at: i64, from: i32, length: u32| {
        (i64::from(from)..i64::from(from) + i64::from(length)).contains(&at)
    };
    is_within(x, rect.x, rect.w) && is_within(y, rect.y, rect.h)
}
