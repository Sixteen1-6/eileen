//! Whether the element that a call names by its index is still the one that its caller saw
//! (BUILD.md section 2.6).
//!
//! An index belongs to one read of a window ([`crate::snapshots`]). After that read the caller
//! thinks, the user may be asked, and another job may have the screen. The window goes on without
//! them: a list gets a new first row, a form shows the next request, the user opens another chat.
//! The element itself does not show it, because many apps keep theirs and only give them new
//! words. So the server looks again after the last wait, and one rule decides: everything that the
//! caller can have chosen the element by still stands there, in the same order. A name that has
//! gone counts, and a new one does not. These are what it can have been chosen by ([`Chosen`]):
//!
//! - its own type, name and automation id, to the letter, and those of all that hold it;
//! - what stands in it when it has no name and says by that what a press on it does. Here what is
//!   new counts too, when it can be pressed itself or sends, deletes or decides;
//! - the parts of the window's title;
//! - the names nearest to it in its own part of the window. That is its row where others read
//!   alike, such as the `Open` of each file, and otherwise the nearest part that says something. A
//!   button beside it may change what it says, as `Mute` does, but has to be there;
//! - what heads each larger part that holds it: the first text there, the links and pictures
//!   before that, and the nearest text above what holds the element;
//! - for an item of a list, the one before it or after it, because the next folder has a
//!   `notes.txt` too;
//! - for one that sends, deletes or decides ([`DecidingWords`]), all that the window shows, because
//!   a toolbar's `Delete` does not say what it deletes. That is what stands before it and after
//!   it, on buttons, in fields, in the status bar and in short lists. Where it is in a row, only
//!   the texts outside the row count that are in no list and no other row.
//!
//! Names also change by themselves. A clock goes on while the caller thinks, and a percentage
//! moves, so these may, though not in what tells a row from the next one, or beside what decides.
//! All else stops a caller, but not for ever. What has changed at a refusal ([`Refused::moving`])
//! may do so again, because the caller has seen it and chose the same: mostly a number after one
//! refusal, and a word after two. Beside what decides, in what a row is called and in what says
//! what a press does, no word ever may. What the caller has typed itself ([`Read::typed`]) does not
//! count, and the hint at that field may go.
//!
//! [`Chosen::find`] judges a second read of the window. The element itself may have new names
//! beside it. Where the app built it anew, or gave it to another item, the only other one takes
//! its place that has the same names beside it and nothing new between them. Neither read may be
//! cut short for that. Otherwise the call is refused, and [`look_again`] shows the part of the
//! window where the element was, so that the next call needs no read of its own. A second read of
//! a whole window is slow in some apps. Mostly nothing has changed, and [`Chosen::witnesses`] and
//! [`Chosen::is_unchanged`] tell that from a few of its elements.
//!
//! Nothing here sees what no element shows, such as which row is marked behind a toolbar's
//! `Delete`, nor that the very same elements now stand in another order.

mod change;
mod label;
mod look;
mod names;
mod words;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::mem;
use std::time::Duration;

use eileen_contracts::desktop::{ElementInfo, Selector};
use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::CallOrigin;
use eileen_contracts::tools::desktop::{DesktopTree, ElementRef, SnapshotId};
use eileen_platform::{ElementHandle, ElementTree};

use self::change::{Change, change, is_same_title};
use self::look::{BRANCH, Element, FIELDS, Look};
use self::names::{ABOVE, LOOSE, MayChange, Names, ROW, STRICT};
pub use self::words::DecidingWords;
use crate::refind::{CELL, DOCUMENT, WINDOW, node};
use crate::snapshots::{Moving, Read};
use crate::tree::{Answer, TreeError, answer, is_pressable};

/// The most elements that are read again one by one.
const FEW: usize = 64;

/// How many elements [`look_again`] lists.
const AGAIN: u16 = 60;

/// The items that show what a list is of, and not the app itself.
const LISTED: [&str; 3] = ["ListItem", CELL, BRANCH];

/// What the refusals of a call have shown to change before the first.
static STILL: Moving = Moving::NONE;

/// What a call names its element by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named<'a> {
    /// Its index in a read that the caller saw.
    Seen(ElementRef),
    /// What a recorded step knows of it ([`crate::refind`]).
    Recorded(&'a Selector),
}

/// Why a call does not name its element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Misnamed {
    /// It gives both.
    #[error("give the element or a selector, not both")]
    Both,
    /// It gives a selector, and is no recorded step.
    #[error("only a recorded step has a selector: give the element by its index in a read")]
    NotRecorded,
}

/// What a call names its element by, if by anything. A selector says what an element is called,
/// and not what stood beside it. So only a replay may give one, whose steps check what they did.
///
/// # Errors
///
/// [`Misnamed`].
pub const fn named<'a>(
    caller: &CallOrigin,
    element: Option<ElementRef>,
    selector: Option<&'a Selector>,
) -> Result<Option<Named<'a>>, Misnamed> {
    match (element, selector, caller) {
        (Some(_), Some(_), _) => Err(Misnamed::Both),
        (Some(element), None, _) => Ok(Some(Named::Seen(element))),
        (None, None, _) => Ok(None),
        (None, Some(selector), CallOrigin::Replay { .. }) => Ok(Some(Named::Recorded(selector))),
        (None, Some(_), _) => Err(Misnamed::NotRecorded),
    }
}

/// Why an element is not acted on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Stale {
    /// The read that the call names has no element with this index.
    #[error("that read has no element {0}")]
    NoElement(u32),
    /// The window is gone, or its handle names another one.
    #[error("that window has closed: list the windows again")]
    Closed,
    /// The window has another title, so it shows another document, page or chat.
    #[error("the window shows something else now")]
    OtherContent,
    /// The element is there, but it or what stands around it reads differently.
    #[error("that element, or what stands around it, reads differently now")]
    Changed,
    /// The element is not there any more.
    #[error("that element is gone")]
    Gone,
    /// The element is not there any more, and nothing shows that one like it stands for the same.
    #[error("that element is gone, and one that reads like it may stand for something else")]
    Alike,
}

/// A refusal, with where to look instead.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{why}")]
pub struct Refused {
    /// Why.
    pub why: Stale,
    /// The index, in the second read, of the nearest element that held it and is still there.
    /// `None` for the whole window.
    pub around: Option<u32>,
    /// What has changed, for [`Read::moving`] of the second read.
    pub moving: Moving,
}

impl Refused {
    const fn whole(why: Stale) -> Self {
        Self { why, around: None, moving: Moving::NONE }
    }
}

/// An element that a caller chose in a read, with all that it can have been chosen by.
#[derive(Debug)]
pub struct Chosen<'a> {
    then: Look<'a>,
    /// Where it comes in reading order.
    at: usize,
    /// How many seconds ago that read was made.
    waited: u64,
    /// What its refusals have shown to change.
    moving: &'a Moving,
    /// The fields that the caller has written into since.
    typed: &'a [ElementHandle],
    /// Whether it sends, deletes or decides.
    decides: bool,
    /// The item of a list that it is, or is in.
    row: Option<usize>,
    /// How many holders up from it its own part of the window is.
    level: usize,
    /// How many holders up the part is whose names stand beside it.
    reach: usize,
    /// Whether it counts what the buttons beside it say.
    reads_buttons: bool,
    /// How much a name beside it may change. Not at all when it decides, or when these names tell
    /// it from the others by no more than a time or a percentage.
    beside: MayChange,
    /// Whether the names around it tell it from the others. Where they do not, only the same
    /// elements will do.
    is_alone: bool,
    /// The names that tell its row from the others.
    told_by: BTreeSet<usize>,
    /// The names around it that have to be there.
    names: Names,
    /// The items next to the one that it is, or is in.
    list: Option<List>,
    /// Those that say what a press on it does.
    judged: Vec<usize>,
    words: &'a DecidingWords,
    /// All the elements that count.
    counted: BTreeSet<usize>,
}

/// The items next to one in its list, each by the element that says what it is.
#[derive(Debug)]
struct List {
    /// How many holders up from the item the list is.
    level: usize,
    before: Vec<usize>,
    after: Option<usize>,
}

impl<'a> Chosen<'a> {
    /// The element at `index` of a read that was made `waited` ago.
    ///
    /// # Errors
    ///
    /// [`Refused`] when the read has no such element.
    pub fn new(
        then: &'a Read,
        index: u32,
        words: &'a DecidingWords,
        waited: Duration,
    ) -> Result<Self, Refused> {
        let look = Look::new(&then.tree);
        let at = look.elements.iter().position(|element| element.index == index);
        let at = at.ok_or_else(|| Refused::whole(Stale::NoElement(index)))?;
        let judged = look.judged(at);
        let decides = words.decide(&look, at, &judged);
        let is_field = look.get(at).is_some_and(|own| FIELDS.contains(&own.kind));
        let mut chosen = Self {
            then: look,
            at,
            waited: waited.as_secs(),
            moving: &then.moving,
            typed: &then.typed,
            decides,
            row: None,
            level: 0,
            reach: 0,
            // A person or a chat can be a button.
            reads_buttons: decides || is_field,
            beside: if decides { STRICT } else { LOOSE },
            is_alone: true,
            told_by: BTreeSet::new(),
            names: Names::default(),
            list: None,
            counted: BTreeSet::from([0, at]),
            judged,
            words,
        };
        if at > 0 {
            chosen.look_around();
        }
        Ok(chosen)
    }

    /// Finds what the element can have been chosen by.
    fn look_around(&mut self) {
        self.then.alike = self.alike_in(&self.then);
        self.row = self.row();
        self.list = self.list();
        self.level = self.own_level();
        self.reach = self.level;
        if self.is_in_row() {
            self.tell_apart();
        }
        self.names = self.names_around();
        let has_words = |holder: &usize| {
            let holder = self.then.get(*holder);
            holder.is_some_and(|own| !own.name.is_empty() || own.info.automation_id.is_some())
        };
        let next = self.list.iter().flat_map(|list| list.before.iter().chain(&list.after));
        let around = self.names.most.keys().chain(next).copied();
        let around: Vec<usize> = self.then.path(self.at).filter(has_words).chain(around).collect();
        self.counted.extend(around);
    }

    /// Finds what tells the row of the element from the others. That is what it says, however
    /// often it has changed.
    fn tell_apart(&mut self) {
        let moving = mem::replace(&mut self.moving, &STILL);
        let reads_buttons = self.reads_buttons;
        self.names = self.names_around();
        if self.is_one_of_several() {
            self.beside = STRICT;
            self.names = self.names_around();
        }
        if self.is_one_of_several() {
            self.reads_buttons = true;
            self.names = self.names_around();
        }
        if self.is_one_of_several() {
            self.is_alone = false;
            self.reads_buttons = reads_buttons;
            self.reach = self.list_level().unwrap_or(self.level);
        } else {
            // Where they all stand in one holder, nothing says which name is whose.
            self.is_alone = self.list_level() != Some(self.level);
            self.told_by = self.telling();
        }
        self.moving = moving;
    }

    /// What the element is called: its name, or what stands in it when it has none.
    #[must_use]
    pub fn label(&self) -> String {
        self.then.say(&self.then.label(self.at).by).collect::<Vec<_>>().join(" ")
    }

    /// Whether that is what the element shows, as the sender and the subject are of a mail in a
    /// list, and not what a press on it does.
    #[must_use]
    pub fn is_content(&self) -> bool {
        self.then.label(self.at).is_content
    }

    /// What else a press on the element can reach, with what each is called: the nearest one
    /// around it that can be pressed too, and what stands in its middle.
    #[must_use]
    pub fn reached(&self) -> Vec<ElementInfo> {
        let called = |(at, by): (usize, Vec<usize>)| {
            let name = Untrusted::new(self.then.say(&by).collect::<Vec<_>>().join(" "));
            self.then.get(at).map(|own| ElementInfo { name, ..own.info.clone() })
        };
        self.then.reached(self.at).into_iter().filter_map(called).collect()
    }

    /// What the row says that the element is in, such as the file that a `Delete` stands beside.
    #[must_use]
    pub fn row_says(&self) -> Option<&'a str> {
        let title = self.row.filter(|row| *row != self.at).map(|row| self.then.title(row));
        let told = title.filter(|title| *title != self.at);
        let told = told.or_else(|| self.told_by.first().copied());
        told.and_then(|at| self.then.get(at)).map(|own| own.name).filter(|name| !name.is_empty())
    }

    /// The element among [`Self::witnesses`] as they are now.
    #[must_use]
    pub fn own<'n>(&self, now: &'n [Option<ElementInfo>]) -> Option<&'n ElementInfo> {
        now.get(self.counted.iter().position(|at| *at == self.at)?)?.as_ref()
    }

    /// The elements to read again to see whether anything has changed that counts. `None` when
    /// these are many, when some have no handle of their own, and when something new could count, so
    /// that the window has to be read.
    #[must_use]
    pub fn witnesses(&self) -> Option<Vec<ElementHandle>> {
        if self.counted.len() > FEW || !self.then.is_told_by_its_name(self.at) {
            return None;
        }
        self.counted.iter().map(|at| self.handle(*at).cloned()).collect()
    }

    /// Whether each of [`Self::witnesses`] still reads as it did. `now` is what each of them is
    /// now, in the same order, with `None` for one that is gone. When it is not so,
    /// [`Self::find`] decides.
    #[must_use]
    pub fn is_unchanged(&self, now: &[Option<ElementInfo>]) -> bool {
        let is_unchanged = |(at, now): (&usize, &Option<ElementInfo>)| {
            now.as_ref().is_some_and(|now| self.reads_as_it_did(*at, now))
        };
        self.counted.len() == now.len() && self.counted.iter().zip(now).all(is_unchanged)
    }

    /// The index of the element in `now`, a second read of the window.
    ///
    /// # Errors
    ///
    /// [`Refused`] when something is gone that it can have been chosen by, and when nothing tells
    /// which of several it is.
    pub fn find(&self, now: &ElementTree) -> Result<u32, Refused> {
        let mut now = Look::new(now);
        now.alike = self.alike_in(&now);
        let now = &now;
        let window = self.then.get(0).zip(now.get(0));
        let Some((was, is)) = window.filter(|(was, is)| was.info.window == is.info.window) else {
            return Err(Refused::whole(Stale::Closed));
        };
        if !self.has_name(0, was, is.name, Change::None) {
            return Err(Refused::whole(Stale::OtherContent));
        }
        let same = self.same(self.at, now);
        let found = same
            .filter(|_| self.counted.iter().all(|at| self.is_unchanged_in(now, *at)))
            .or_else(|| self.one_of(now, same))
            .filter(|found| self.does_the_same(now, *found));
        found.and_then(|at| now.get(at)).map(|found| found.index).ok_or_else(|| Refused {
            why: match (same, now.alike.is_empty()) {
                (Some(_), _) => Stale::Changed,
                (None, true) => Stale::Gone,
                (None, false) => Stale::Alike,
            },
            around: self.around(now),
            moving: self.moving_by(now),
        })
    }

    /// Whether a press on the one at `at` of a second read does the same. What said what it does
    /// still says so, but for the numbers in it, and nothing has come to it that can be pressed
    /// itself, or that sends, deletes or decides.
    fn does_the_same(&self, now: &Look<'_>, at: usize) -> bool {
        let judged = now.judged(at);
        let was = || self.judged.iter().filter_map(|at| self.then.get(*at));
        let is = || judged.iter().filter_map(|at| now.get(*at));
        let says = |was: &Element<'_>, is: &Element<'_>| {
            change(was.name, is.name, self.waited) <= Change::Numbers
        };
        let is_said = |was: &Element<'_>| is().any(|is| says(was, is));
        let is_known = |is: &Element<'_>| {
            let counts = is_pressable(is.info) || self.words.element_reads(is.info);
            !counts || was().any(|was| was.id == is.id && says(was, is))
        };
        self.then.is_told_by_its_name(self.at) || (was().all(is_said) && is().all(is_known))
    }

    /// The one among the elements of a second read that read alike which has all that this one was
    /// chosen by: the `same` one, or the only one that has just the same beside it.
    fn one_of(&self, now: &Look<'_>, same: Option<usize>) -> Option<usize> {
        let fits = |at: usize, like_it: Option<Change>| {
            self.has_the_names(now, at, like_it) && self.is_next_to_the_same(now, at)
        };
        let same = same.filter(|same| now.alike.contains(same) && fits(*same, None));
        let can_tell = self.is_alone && !self.then.is_cut && !now.is_cut;
        let fits = |at: &usize| can_tell && fits(*at, Some(Change::Percent));
        let mut others = now.alike.iter().copied().filter(fits);
        let found = same.or_else(|| others.next().filter(|_| others.next().is_none()));
        found.filter(|at| self.has_the_rest(now, *at))
    }

    /// The handle of an element that no other has in the caller's read.
    fn handle(&self, at: usize) -> Option<&ElementHandle> {
        self.then.get(at)?.handle.filter(|handle| self.then.find(handle) == Some(at))
    }

    /// The same element in another read.
    fn same(&self, at: usize, now: &Look<'_>) -> Option<usize> {
        now.find(self.handle(at)?)
    }

    /// The elements of a read that have the words of the chosen one, and are held as it is. It can
    /// have others itself by now, if the caller has written into it.
    fn alike_in(&self, now: &Look<'_>) -> Vec<usize> {
        let Some(own) = self.then.get(self.at) else { return Vec::new() };
        let called = now.called(own.kind, own.name).iter().copied();
        let called: BTreeSet<usize> = called.chain(self.same(self.at, now)).collect();
        called.into_iter().filter(|at| self.is_alike(now, *at)).collect()
    }

    /// Whether it is a field that the caller has written into since. Some apps call one by what
    /// stands in it.
    fn is_written(&self) -> bool {
        self.handle(self.at).is_some_and(|own| self.typed.contains(own))
    }

    fn is_alike(&self, now: &Look<'_>, at: usize) -> bool {
        let is_same = |(was_at, is_at): (usize, usize)| {
            let Some((was, is)) = self.then.get(was_at).zip(now.get(is_at)) else { return false };
            let has_same_id = if was.handle == is.handle {
                was.info.automation_id == is.info.automation_id
            } else {
                was.id == is.id
            };
            was.kind == is.kind
                && has_same_id
                && was.info.is_password == is.info.is_password
                && self.is_called(was_at, was, is.name)
        };
        let depths = self.then.get(self.at).zip(now.get(at)).map(|(was, is)| (was.depth, is.depth));
        depths.is_some_and(|(was, is)| was == is)
            && self.then.path(self.at).zip(now.path(at)).all(is_same)
    }

    /// Whether the names around the element are also around another that reads like it.
    fn is_one_of_several(&self) -> bool {
        let is_the_same = |other: usize| {
            other != self.at
                && self.is_alike(&self.then, other)
                && self.has_the_names(&self.then, other, Some(Change::Words))
        };
        self.then.alike.iter().any(|other| is_the_same(*other))
    }

    /// Whether an element that counts is still there and reads as it did.
    fn is_unchanged_in(&self, now: &Look<'_>, at: usize) -> bool {
        let same = self.same(at, now).and_then(|same| now.get(same));
        same.is_some_and(|same| self.reads_as_it_did(at, same.info))
    }

    fn reads_as_it_did(&self, at: usize, now: &ElementInfo) -> bool {
        self.then.get(at).is_some_and(|was| {
            was.info.window == now.window
                && was.info.control_type == now.control_type
                && was.info.automation_id == now.automation_id
                && was.info.is_password == now.is_password
                && self.is_called(at, was, now.name.get().trim())
        })
    }

    /// Whether an element that counts still has its name, as far as that may not change.
    fn is_called(&self, at: usize, was: &Element<'_>, name: &str) -> bool {
        let most = match self.names.most.get(&at) {
            _ if at == self.at && self.is_written() => Change::Words,
            _ if at == self.at => Change::None,
            Some(most) => *most,
            None if was.item == Some(at) => self.most(at, ROW),
            None => self.most(at, if self.beside == STRICT { STRICT } else { ABOVE }),
        };
        self.has_name(at, was, name, most)
    }

    /// Whether a name has changed no more than that. A window's or a document's is a title, which
    /// may say more.
    fn has_name(&self, at: usize, was: &Element<'_>, name: &str, most: Change) -> bool {
        if at == 0 || [DOCUMENT, WINDOW].contains(&was.kind) {
            let most = if self.decides { Change::Clock } else { Change::Percent };
            is_same_title(was.name, name, self.waited, most)
        } else {
            change(was.name, name, self.waited) <= most
        }
    }

    /// The item of a list that the element is, or is in. One of a menu or a tab strip is no row.
    fn row(&self) -> Option<usize> {
        let is_row = |at: &usize| {
            let own = self.then.get(*at);
            own.is_some_and(|own| {
                own.item == Some(*at) && (*at != self.at || LISTED.contains(&own.kind))
            })
        };
        self.then.path(self.at).find(is_row)
    }

    /// Whether its part of the window is one of several, like an item of a list.
    const fn is_in_row(&self) -> bool {
        self.row.is_some() || self.then.alike.len() > 1
    }

    /// Whether its part of the window is all of it, because it decides and stands in no row.
    const fn is_whole(&self) -> bool {
        self.decides && !self.is_in_row()
    }

    /// How many holders up the nearest part is that holds another one that reads alike.
    fn list_level(&self) -> Option<usize> {
        self.then.path(self.at).position(|holder| self.then.holds_another(holder, self.at))
    }

    /// How many holders up its own part of the window is. For a row that is the item, or the
    /// largest part without another one that reads alike. Where all of these stand in one holder,
    /// it is that one, of which only what stands between them counts. For one that decides it is
    /// the whole window, and for any other the nearest part that shows a text.
    fn own_level(&self) -> usize {
        let then = &self.then;
        let mut path = then.path(self.at);
        let level = match self.row {
            Some(row) => path.position(|holder| holder == row),
            None if self.is_in_row() => self.list_level().map(|list| list.saturating_sub(1).max(1)),
            None if self.is_whole() => None,
            None => path.position(|part| !then.heads(&then.span(part), self.at, false).is_empty()),
        };
        level.unwrap_or_else(|| then.path(self.at).count().saturating_sub(1))
    }

    /// The items next to the one that the element is, or is in.
    fn list(&self) -> Option<List> {
        let item = self.row?;
        self.then.get(item).filter(|item| LISTED.contains(&item.kind))?;
        self.then.path(item).enumerate().skip(1).find_map(|(level, list)| {
            let (before, after) = self.then.neighbours(item, list);
            (!before.is_empty() || after.is_some()).then_some(List { level, before, after })
        })
    }

    /// Whether the item that the element is, or is in, stands next to the same one as before, or
    /// between the same two where its place is all that tells it from another.
    fn is_next_to_the_same(&self, now: &Look<'_>, at: usize) -> bool {
        let Some(was) = &self.list else { return true };
        let item = now.path(at).nth(self.level);
        let list = item.and_then(|item| Some((item, now.path(item).nth(was.level)?)));
        let Some((item, list)) = list else { return false };
        let (before, after) = now.neighbours(item, list);
        let is_same = |was: Option<&usize>, is: Option<&usize>| match (was, is) {
            (None, None) => !self.is_alone,
            (Some(was), Some(is)) => {
                let most = self.most(*was, LOOSE);
                let both = self.then.get(*was).zip(now.get(*is));
                both.is_some_and(|(was, is)| change(was.name, is.name, self.waited) <= most)
            }
            _ => false,
        };
        if now.get(item).is_some_and(|item| item.kind == BRANCH) {
            let mut both = was.before.iter().zip(&before);
            return was.before.len() == before.len()
                && both.all(|(was, is)| is_same(Some(was), Some(is)));
        }
        let is_after = is_same(was.before.first(), before.first());
        let is_before = is_same(was.after.as_ref(), after.as_ref());
        if self.is_alone { is_after || is_before } else { is_after && is_before }
    }

    /// The element's own part of the window, or the list that this is a row of. Where that is gone
    /// or is called something else, the nearest that holds it and is not.
    fn around(&self, now: &Look<'_>) -> Option<u32> {
        let still = |part: &usize| {
            let same = now.get(self.same(*part, now)?)?;
            self.is_called(*part, self.then.get(*part)?, same.name).then_some(same.index)
        };
        let row = self.level + usize::from(self.row.is_some());
        let level = self.list_level().unwrap_or(row);
        let parts = self.then.path(self.at).skip(level).filter(|part| *part > 0);
        parts.collect::<Vec<_>>().iter().rev().map_while(still).last()
    }

    /// How often the refusals have shown an element to change, twice at most.
    fn times(&self, at: usize) -> usize {
        let handle = self.then.get(at).and_then(|own| own.handle);
        handle.map_or(0, |handle| {
            let is_in = |handles: &[ElementHandle]| handles.contains(handle);
            if is_in(&self.moving.restless) { 2 } else { usize::from(is_in(&self.moving.changed)) }
        })
    }

    /// What the refusals have shown to change, with what has now. A name that has gone goes with
    /// the part that it was in, and with the new one in its place.
    fn moving_by(&self, now: &Look<'_>) -> Moving {
        let is_there = |handle: &&ElementHandle| now.find(handle).is_some();
        let still = |all: &[ElementHandle]| all.iter().filter(is_there).cloned().collect();
        let mut moving =
            Moving { changed: still(&self.moving.changed), restless: still(&self.moving.restless) };
        // Each by where it is now, with the one whose changes it goes on with.
        let mut changed = BTreeMap::new();
        for at in &self.counted {
            let name = |is: usize| now.get(is).map(|is| is.name);
            match self.same(*at, now) {
                Some(is) if name(is) == self.then.get(*at).map(|was| was.name) => {}
                Some(is) => changed.extend([(is, *at)]),
                None => {
                    changed.extend(self.left(now, *at).into_iter().chain(self.in_place(now, *at)));
                }
            }
        }
        for (is, was) in changed {
            let Some(handle) = now.get(is).and_then(|is| is.handle) else { continue };
            let known =
                if self.times(was) == 0 { &mut moving.changed } else { &mut moving.restless };
            if !known.contains(handle) {
                known.push(handle.clone());
            }
        }
        moving
    }

    /// The new element that stands where one was that has gone.
    fn in_place(&self, now: &Look<'_>, at: usize) -> Option<(usize, usize)> {
        let holder = self.then.path(at).nth(1)?;
        let nth = self.then.children(holder).position(|child| child == at)?;
        let is = now.children(self.same(holder, now)?).nth(nth)?;
        let is_new = self.then.find(now.get(is)?.handle?).is_none();
        is_new.then_some((is, at))
    }
}

/// The answer to a refused call: the reason, then an outline of the part of the second read, kept
/// as `id`, where the element was.
///
/// # Errors
///
/// [`TreeError::UnknownElement`] when `around` is not in `now`.
pub fn look_again(
    id: SnapshotId,
    now: &ElementTree,
    why: &dyn Display,
    around: Option<u32>,
) -> Result<Answer, TreeError> {
    let call = DesktopTree {
        hwnd: node(now, 0).map_or(0, |root| root.info.window.hwnd),
        query: None,
        max_depth: None,
        max_elements: Some(AGAIN),
        snapshot_id: None,
        subtree: around,
        page: None,
    };
    let Answer { text, output } = answer(id, now, &call, "")?;
    Ok(Answer { text: format!("{why}. This is there now:\n{text}"), output })
}

#[cfg(test)]
mod tests;
