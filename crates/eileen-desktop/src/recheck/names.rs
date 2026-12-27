//! The names that an element can have been chosen by, and whether they still stand around it.

use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::ops::Range;

use super::Chosen;
use super::change::{Change, change};
use super::look::{Element, FIELDS, Look, Place, SWITCHES, TEXT};
use crate::refind::{ITEMS, PRESSED};
use crate::tree::is_pressable;

/// How many names on each side of an element are near it, buttons aside.
pub(super) const NAMES: usize = 16;

/// How many are when it stands in a row.
const IN_ROW: usize = 64;

/// How many buttons are.
const BUTTONS: usize = 4;

/// How much a name may change that no refusal has shown to change, that one has, and that two
/// have.
pub(super) type MayChange = [Change; 3];

/// What a row is called, and what tells it from the others.
pub(super) const ROW: MayChange = [Change::None, Change::Clock, Change::Clock];

/// What is near an element that decides, or near one that only a time or a percentage tells from
/// the others.
pub(super) const STRICT: MayChange = [Change::None, Change::Clock, Change::Numbers];

/// What else the window of an element that decides shows.
const FAR: MayChange = [Change::Clock, Change::Percent, Change::Words];

/// What heads the own part of any other element.
pub(super) const ABOVE: MayChange = [Change::Percent, Change::Percent, Change::Words];

/// What else is around it.
pub(super) const LOOSE: MayChange = [Change::Percent, Change::Numbers, Change::Words];

/// The names around an element that have to be there.
#[derive(Debug, Default)]
pub(super) struct Names {
    /// All of them, and how much each may change.
    pub(super) most: BTreeMap<usize, Change>,
    /// Those that stand before it in its own part of the window, and those that stand after it.
    sides: [Side; 2],
    /// Those that head a part of the window that holds it, by how many holders up that is.
    heads: BTreeMap<usize, Vec<usize>>,
    /// All others, in reading order.
    rest: Vec<usize>,
}

/// The names on one side of an element, nearest first.
#[derive(Debug, Default)]
struct Side {
    names: Vec<usize>,
    /// The buttons, where it does not count what they say.
    buttons: Vec<usize>,
}

impl Chosen<'_> {
    /// The names that have to be there.
    pub(super) fn names_around(&self) -> Names {
        let then = &self.then;
        let sides = self.sides(then, self.at, true);
        let levels = self.level..then.path(self.at).count();
        let heads: BTreeMap<usize, Vec<usize>> =
            levels.map(|level| (level, self.heads(then, self.at, level))).collect();
        let rest = if self.decides { self.rest(then, self.at) } else { Vec::new() };
        let mut most = BTreeMap::new();
        let mut put = |at: usize, may: MayChange| {
            let change = self.most(at, if self.told_by.contains(&at) { ROW } else { may });
            most.entry(at).and_modify(|most| *most = change.min(*most)).or_insert(change);
        };
        for side in &sides {
            for (nth, at) in side.names.iter().enumerate() {
                let is_near = nth < self.near()
                    && then.get(*at).is_some_and(|name| name.place != Place::Status);
                put(*at, if is_near { self.beside } else { FAR });
            }
            for at in &side.buttons {
                put(*at, [Change::Words; 3]);
            }
        }
        let above = if self.is_in_row() { ROW } else { ABOVE };
        for (level, heads) in &heads {
            for at in heads {
                put(*at, if *level == self.level { above } else { LOOSE });
            }
        }
        // Where nothing stands before it, its part is called by what comes next.
        if heads.get(&self.level).is_some_and(Vec::is_empty)
            && let Some(at) = sides[1].names.first()
        {
            put(*at, above);
        }
        for at in &rest {
            put(*at, FAR);
        }
        Names { most, sides, heads, rest }
    }

    /// The names that tell the row of the element from the others: for each of these the first one
    /// that differs, by more than a percentage where there is such a one.
    pub(super) fn telling(&self) -> BTreeSet<usize> {
        let row = |at: usize| -> Vec<usize> {
            let [before, after] = self.sides(&self.then, at, true);
            before.names.into_iter().rev().chain(after.names).collect()
        };
        let own = row(self.at);
        let tells = |other: usize| {
            let other = row(other);
            let is_same = |own: usize, other: usize, most: Change| {
                let both = self.then.get(own).zip(self.then.get(other));
                both.is_some_and(|(own, other)| change(own.name, other.name, self.waited) <= most)
            };
            [Change::Percent, Change::None].into_iter().find_map(|most| {
                let mut both = own.iter().zip(&other);
                let same = both.position(|(own, other)| !is_same(*own, *other, most));
                own.get(same.unwrap_or(other.len())).copied()
            })
        };
        let others = self.then.alike.iter().copied().filter(|other| *other != self.at);
        others.filter_map(tells).collect()
    }

    /// Whether the names around the element also stand around the one at `at` of a read, in its
    /// own part of the window and at the head of the larger ones. That is the element itself, or
    /// one `like_it`, where nothing new may stand between the names and none may differ by more.
    pub(super) fn has_the_names(&self, now: &Look<'_>, at: usize, like_it: Option<Change>) -> bool {
        let is_own = like_it.is_none();
        let cap = like_it.unwrap_or(Change::Words);
        let stand = |was: &[usize], is: &[usize]| self.stand(now, was, is, is_own, cap);
        let sides = self.sides(now, at, like_it.is_some());
        let mut sides = self.names.sides.iter().zip(&sides);
        let mut heads = self.names.heads.iter();
        sides.all(|(was, is)| stand(&was.names, &is.names) && stand(&was.buttons, &is.buttons))
            && heads.all(|(level, was)| self.is_headed(now, at, *level, was, like_it))
    }

    /// Whether what headed a part of the window that is so many holders up still does. For the
    /// element itself that goes by the heading's own element, and for one like it by its place.
    fn is_headed(
        &self,
        now: &Look<'_>,
        at: usize,
        level: usize,
        was: &[usize],
        like_it: Option<Change>,
    ) -> bool {
        let cap = like_it.unwrap_or(Change::Words);
        // What stands on its other side can be of the next one like it.
        let before = now.path(at).nth(level).unwrap_or(at)..at;
        let is = self.heads(now, at, level);
        was.iter().enumerate().all(|(nth, was)| {
            let same = self.same(*was, now).filter(|_| like_it.is_none());
            let same = same.filter(|same| before.contains(same));
            let is = same.or_else(|| is.get(nth).copied());
            is.is_some_and(|is| self.says(now, *was, is, cap))
                || (self.is_hint(*was) && is.is_none_or(|is| !self.is_new(now, is)))
        })
    }

    /// Whether the window still shows all else that it did.
    pub(super) fn has_the_rest(&self, now: &Look<'_>, at: usize) -> bool {
        self.stand(now, &self.names.rest, &self.rest(now, at), true, Change::Words)
    }

    /// Whether names that stood one after the other still do.
    ///
    /// Where they are the element's own, one goes by its element, and before that there may be new
    /// ones. For any other a new element has to say it in its place, with nothing new next to it.
    fn stand(
        &self,
        now: &Look<'_>,
        was: &[usize],
        is: &[usize],
        is_own: bool,
        cap: Change,
    ) -> bool {
        let mut is = is.iter().copied().peekable();
        let mut is_after_new = false;
        let stand = was.iter().all(|was| {
            if let Some(same) = self.same(*was, now).filter(|_| is_own) {
                let next = if mem::take(&mut is_after_new) { 1 } else { usize::MAX };
                return is.by_ref().take(next).any(|is| is == same)
                    && self.says(now, *was, same, cap);
            }
            let new = is.peek().copied().filter(|is| !is_own || self.is_new(now, *is));
            if self.is_alone && new.is_some_and(|new| self.says(now, *was, new, cap)) {
                is_after_new = true;
                return is.next().is_some();
            }
            let may_have_gone = || self.is_hint(*was) || self.is_still_said(now, *was);
            self.comes_and_goes(now, *was) || (is_own && new.is_none() && may_have_gone())
        });
        stand && !(is_after_new && is.next().is_some())
    }

    /// Whether the element at `is_at` of another read says what the one at `was_at` did.
    fn says(&self, now: &Look<'_>, was_at: usize, is_at: usize, cap: Change) -> bool {
        let Some((was, is)) = self.then.get(was_at).zip(now.get(is_at)) else { return false };
        let most = self.names.most.get(&was_at).copied().unwrap_or(Change::None);
        self.has_name(was_at, was, is.name, most.min(cap))
    }

    /// Whether the caller's read has no such element.
    fn is_new(&self, now: &Look<'_>, at: usize) -> bool {
        now.get(at).and_then(|own| self.then.find(own.handle?)).is_none()
    }

    /// Whether another name that said the same is still there. A form shows `Required` at each
    /// field, and one that went with the first is no loss.
    fn is_still_said(&self, now: &Look<'_>, was_at: usize) -> bool {
        let Some(was) = self.then.get(was_at).filter(|_| self.beside != STRICT) else {
            return false;
        };
        self.names.most.keys().any(|other| {
            self.then.get(*other).is_some_and(|twin| twin.name == was.name)
                && self.same(*other, now).is_some()
        })
    }

    /// Whether a name is that of a text right beside a field that the caller has written into. It
    /// goes when something stands there.
    fn is_hint(&self, at: usize) -> bool {
        let holder = |at: usize| self.then.path(at).nth(1);
        let is_beside = |field: usize| {
            (self.then.span(field).end == at || self.then.span(at).end == field)
                && holder(field) == holder(at)
        };
        self.then.get(at).is_some_and(|name| name.kind == TEXT)
            && self.typed.iter().filter_map(|field| self.then.find(field)).any(is_beside)
    }

    /// Whether two refusals have shown that names come and go in the part of the window that one
    /// was in.
    fn comes_and_goes(&self, now: &Look<'_>, at: usize) -> bool {
        self.left(now, at).is_some_and(|(_, was)| self.times(was) > 1)
    }

    /// The part of the window where a name was that has gone, in the second read and in the first.
    pub(super) fn left(&self, now: &Look<'_>, at: usize) -> Option<(usize, usize)> {
        let holders = self.then.path(at).skip(1);
        let mut left = holders.filter_map(|holder| Some((self.same(holder, now)?, holder)));
        left.next().filter(|(_, holder)| !self.then.span(*holder).contains(&self.at))
    }

    /// How much a name may change, by how often it has. No word may in what says what a press on
    /// the element does.
    pub(super) fn most(&self, at: usize, [never, once, twice]: MayChange) -> Change {
        let most = match self.times(at) {
            0 => never,
            1 => once,
            _ => twice,
        };
        if self.judged.contains(&at) { most.min(Change::Numbers) } else { most }
    }

    /// How many names on each side of it are near.
    const fn near(&self) -> usize {
        if self.is_in_row() { IN_ROW } else { NAMES }
    }

    /// The part of a window whose names stand beside an element: all of it, or what stands between
    /// the elements before and after it that read alike.
    fn part(&self, look: &Look<'_>, at: usize) -> Range<usize> {
        let part = look.path(at).nth(self.reach).map_or(0..0, |part| look.span(part));
        if self.is_whole() { part } else { look.gap(at, &part) }
    }

    /// The names beside an element of a read, or `only` those that count.
    fn sides(&self, look: &Look<'_>, at: usize, only: bool) -> [Side; 2] {
        let part = self.part(look, at);
        let is_button =
            |name: &usize| look.get(*name).is_some_and(|name| SWITCHES.contains(&name.kind));
        let side = |names: &mut dyn Iterator<Item = usize>| {
            let names = names.filter(|name| self.is_beside(look, at, *name, only));
            let (mut buttons, mut names): (Vec<usize>, Vec<usize>) =
                names.partition(|name| !self.reads_buttons && is_button(name));
            if only && !self.decides {
                buttons.truncate(BUTTONS);
                names.truncate(self.near());
            }
            Side { names, buttons }
        };
        [side(&mut (part.start..at).rev()), side(&mut (at + 1..part.end))]
    }

    /// Whether what the element at `name_at` is called can count for the one at `at` of the same
    /// read, whose part of the window it is in. A status bar says what is marked, which is what a
    /// button that is in no row can be about.
    fn is_beside(&self, look: &Look<'_>, at: usize, name_at: usize, only: bool) -> bool {
        let Some((own, name)) = look.get(at).zip(look.get(name_at)) else { return false };
        // What is in a row or a button is what it says. What is in a field or a list is not.
        let is_pressed = is_pressable(own.info) && !FIELDS.contains(&own.kind);
        let is_label = is_pressed || ITEMS.contains(&own.kind) || PRESSED.contains(&own.kind);
        let is_in_it = look.span(at).contains(&name_at);
        let is_shown = match name.place {
            Place::Shown => true,
            Place::Button => self.reads_buttons || (is_in_it && SWITCHES.contains(&own.kind)),
            Place::Field => self.decides || self.is_in_row(),
            Place::Status => self.decides && !self.is_in_row(),
            Place::Frame => false,
        };
        // What is in a list says what one that decides is about, if the list is of its own part.
        let is_said = |item: usize| {
            let part = look.path(at).nth(self.level).map(|part| look.span(part));
            part.is_some_and(|part| part.contains(&item)) && (!only || look.is_said(item, own.item))
        };
        let is_of_it = name.item == own.item || (self.decides && name.item.is_none_or(is_said));
        is_shown
            && is_of_it
            && !name.name.is_empty()
            && (is_label || !is_in_it)
            && !look.span(name_at).contains(&at)
            && !self.is_typed(look, name_at)
    }

    /// Whether a name is that of a field that the caller has written into, or in one.
    fn is_typed(&self, look: &Look<'_>, at: usize) -> bool {
        let is_typed = |at: usize| {
            look.get(at).and_then(|own| own.handle).is_some_and(|own| self.typed.contains(own))
        };
        !self.typed.is_empty() && look.path(at).any(is_typed)
    }

    /// What else a read shows, in reading order: what is in no item, no button and no field, and
    /// not of another element that reads alike.
    fn rest(&self, look: &Look<'_>, at: usize) -> Vec<usize> {
        let part = look.path(at).nth(self.reach);
        let list = part.filter(|part| look.holds_another(*part, at)).map(|part| look.span(part));
        let own = list.unwrap_or_else(|| self.part(look, at));
        let is_name = |name: &Element<'_>| {
            name.place == Place::Shown
                && !name.name.is_empty()
                && name.item.is_none()
                && !SWITCHES.contains(&name.kind)
        };
        let is_else = |name: &usize| {
            look.get(*name).is_some_and(is_name)
                && !own.contains(name)
                && !look.span(*name).contains(&at)
                && !is_of_another(look, at, *name)
        };
        (0..look.elements.len()).filter(is_else).collect()
    }

    /// What heads the part of a window that is so many holders up from an element: what its row is
    /// called, or else what the part says first, and first after another one like it. A larger part
    /// is also headed by the nearest text before what holds the element, and so is its own part
    /// when that holds others like it.
    fn heads(&self, look: &Look<'_>, at: usize, level: usize) -> Vec<usize> {
        let inner = look.path(at).nth(level.saturating_sub(1));
        let Some((inner, part)) = inner.zip(look.path(at).nth(level)) else { return Vec::new() };
        let is_own = level == self.level;
        if is_own && self.row.is_some() {
            return vec![look.title(part)];
        }
        let is_field = look.get(at).is_some_and(|own| FIELDS.contains(&own.kind));
        let says = |part: &Range<usize>| look.heads(part, at, is_field);
        let span = look.span(part);
        let own = look.gap(at, &span).start..at;
        let first = look.next_alike(span.start).map_or(at, |first| first.min(at));
        let before = span.start..first;
        let mut heads = says(&own);
        // What stands before the first of several can be of that one alone, unless this is a row
        // itself or says more before that one than before this.
        let is_row = look.next_alike(0).is_some_and(|first| first < span.start)
            || look.next_alike(span.end).is_some();
        let says_more = || look.count_headings(&before) > look.count_headings(&own);
        if is_row || says_more() {
            heads.extend(says(&before));
        }
        if !is_own || look.holds_another(part, at) {
            heads.extend(look.get(inner).and_then(|inner| inner.above));
        }
        heads.retain(|head| !is_of_another(look, at, *head));
        heads
    }
}

/// Whether a name is of another element that reads like the one at `at`, because it stands in its
/// row.
fn is_of_another(look: &Look<'_>, at: usize, name: usize) -> bool {
    let row = look.path(name).take_while(|holder| !look.span(*holder).contains(&at)).last();
    row.is_some_and(|row| look.holds_another(row, at))
}
