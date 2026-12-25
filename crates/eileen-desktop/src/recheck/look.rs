//! One read of a window as the second look needs it: in reading order, where what an element
//! holds is a range, and searchable by handle and by name.

use std::collections::BTreeMap;
use std::iter;
use std::ops::Range;

use eileen_contracts::desktop::ElementInfo;
use eileen_platform::{ElementHandle, ElementTree};

use crate::refind::{CELL, DOCUMENT, ITEMS, lasts, node};
use crate::tree::{Placed, in_reading_order};

/// The parts of a window that say how it is shown, and not what.
const FRAME: [&str; 3] = ["ScrollBar", "TitleBar", "ToolTip"];

/// The control types that hold what somebody types.
pub(super) const FIELDS: [&str; 2] = ["ComboBox", "Edit"];

/// The control types that change what they say when they are pressed.
pub(super) const SWITCHES: [&str; 2] = ["Button", "SplitButton"];

/// The control types of what an item is called by. A picture says of what kind it is.
const TITLES: [&str; 3] = [CELL, "Hyperlink", TEXT];

/// The control types of a heading.
const HEADINGS: [&str; 2] = ["HeaderItem", TEXT];

/// The control types of what heads a part of a window, its first heading and what stands before
/// that.
const HEADS: [&str; 4] = ["HeaderItem", "Hyperlink", "Image", TEXT];

pub(super) const TEXT: &str = "Text";

/// The most names that head a part of a window.
const HEADED_BY: usize = 4;

/// The items that say something of what a window is about when there are few of them. Those of a
/// tree or a tab strip lead to something else.
const SAYING: [&str; 3] = ["ListItem", CELL, "MenuItem"];

/// How many items a list has at most that says something. A longer one is there to be looked
/// through, and what is in it comes and goes.
const SHORT: usize = 10;

/// The control type of the bar in which a window says what is marked.
const STATUS: &str = "StatusBar";

/// The control type of an item in a tree.
pub(super) const BRANCH: &str = "TreeItem";

/// How many items before one in a tree say where it is. Many apps list a tree without its levels.
const PATH: usize = 3;

/// One read of a window. An element is named by where it comes in reading order.
#[derive(Debug)]
pub(super) struct Look<'t> {
    pub(super) elements: Vec<Element<'t>>,
    /// The elements that read like the one that was chosen, itself among them.
    pub(super) alike: Vec<usize>,
    /// Whether the window held more.
    pub(super) is_cut: bool,
    /// All with a name that no item holds.
    heads: Vec<usize>,
    items: Vec<usize>,
    /// How many items each element holds itself.
    held: BTreeMap<usize, usize>,
    /// The last text that each element holds itself.
    texts: BTreeMap<usize, usize>,
    /// `None` for a handle that several elements have.
    by_handle: BTreeMap<(i64, &'t [i32]), Option<usize>>,
    /// The elements of each type with each name.
    by_name: BTreeMap<(&'t str, &'t str), Vec<usize>>,
}

/// What part of its window an element is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// What the window shows.
    Shown,
    /// What a button says.
    Button,
    /// What stands in a field.
    Field,
    /// What the window says of itself, and of what is marked in it.
    Status,
    /// How the window is shown.
    Frame,
}

#[derive(Debug)]
pub(super) struct Element<'t> {
    pub(super) index: u32,
    pub(super) info: &'t ElementInfo,
    pub(super) handle: Option<&'t ElementHandle>,
    pub(super) kind: &'t str,
    pub(super) name: &'t str,
    /// Its automation id, when that outlasts the element.
    pub(super) id: &'t str,
    pub(super) depth: usize,
    /// The item of a list that it is, or is in.
    pub(super) item: Option<usize>,
    pub(super) place: Place,
    /// The nearest text before it that the same element holds.
    pub(super) above: Option<usize>,
    holder: Option<usize>,
    /// Where the first element comes that it does not hold.
    end: usize,
    in_page: bool,
}

impl Element<'_> {
    /// Whether it has a name that the window shows.
    fn says(&self) -> bool {
        self.place == Place::Shown && !self.name.is_empty()
    }
}

impl<'t> Look<'t> {
    pub(super) fn new(tree: &'t ElementTree) -> Self {
        let mut look = Self {
            elements: Vec::with_capacity(tree.nodes.len()),
            alike: Vec::new(),
            is_cut: tree.truncated,
            heads: Vec::new(),
            items: Vec::new(),
            held: BTreeMap::new(),
            texts: BTreeMap::new(),
            by_handle: BTreeMap::new(),
            by_name: BTreeMap::new(),
        };
        for placed in in_reading_order(tree) {
            look.add(&placed, node(tree, placed.index).map(|node| &node.handle));
        }
        for at in (0..look.elements.len()).rev() {
            let Some((holder, end)) = look.get(at).and_then(|own| Some((own.holder?, own.end)))
            else {
                continue;
            };
            if let Some(holder) = look.elements.get_mut(holder) {
                holder.end = holder.end.max(end);
            }
        }
        look
    }

    fn add(&mut self, placed: &Placed<'t>, handle: Option<&'t ElementHandle>) {
        let (at, info) = (self.elements.len(), placed.info);
        let (kind, name) = (info.control_type.as_str(), info.name.get().trim());
        let holder = placed.parent.and_then(|holder| self.get(holder));
        // The head of a column is no item: it says what each cell below it is.
        let is_cell = kind == CELL && holder.is_some_and(|row| row.kind == CELL);
        let item = if ITEMS.contains(&kind) && kind != "HeaderItem" && !is_cell {
            Some(at)
        } else {
            holder.and_then(|holder| holder.item)
        };
        let in_page = holder.is_some_and(|holder| holder.in_page || holder.kind == DOCUMENT);
        let place = match holder.map(|holder| (holder.place, holder.kind)) {
            _ if FRAME.contains(&kind) => Place::Frame,
            Some((_, holder)) if FIELDS.contains(&holder) => Place::Field,
            Some((Place::Shown, _)) if kind == STATUS => Place::Status,
            Some((Place::Shown, holder)) if SWITCHES.contains(&holder) => Place::Button,
            Some((place, _)) => place,
            None => Place::Shown,
        };
        let own_id = info.automation_id.as_ref().map_or("", |id| id.get().as_str());
        let element = Element {
            index: placed.index,
            info,
            handle,
            kind,
            name,
            id: if lasts(own_id, kind, in_page) { own_id } else { "" },
            depth: holder.map_or(0, |holder| holder.depth + 1),
            item,
            place,
            above: placed.parent.and_then(|holder| self.texts.get(&holder).copied()),
            holder: placed.parent,
            end: at + 1,
            in_page,
        };
        if element.says() && item.is_none() && !FIELDS.contains(&kind) {
            self.heads.push(at);
        }
        if let Some(holder) = element.holder.filter(|_| element.says() && kind == TEXT) {
            self.texts.insert(holder, at);
        }
        if item == Some(at) {
            self.items.push(at);
            if let Some(holder) = element.holder {
                *self.held.entry(holder).or_default() += 1;
            }
        }
        if let Some(handle) = handle {
            let same = self.by_handle.entry((handle.hwnd, &handle.runtime_id));
            same.and_modify(|same| *same = None).or_insert(Some(at));
        }
        self.by_name.entry((kind, name)).or_default().push(at);
        self.elements.push(element);
    }

    pub(super) fn get(&self, at: usize) -> Option<&Element<'t>> {
        self.elements.get(at)
    }

    /// The only element with this handle. Some apps give several elements the same, or none.
    pub(super) fn find(&self, handle: &ElementHandle) -> Option<usize> {
        *self.by_handle.get(&(handle.hwnd, handle.runtime_id.as_slice()))?
    }

    /// An element, and what holds it, nearest first.
    pub(super) fn path(&self, at: usize) -> impl Iterator<Item = usize> {
        iter::successors(self.get(at).map(|_| at), |at| self.get(*at)?.holder)
    }

    /// An element, and all that it holds.
    pub(super) fn span(&self, at: usize) -> Range<usize> {
        at..self.get(at).map_or(at, |own| own.end)
    }

    /// What an element holds itself.
    pub(super) fn children(&self, holder: usize) -> impl Iterator<Item = usize> {
        let span = self.span(holder);
        iter::successors(Some(span.start + 1), |child| Some(self.span(*child).end))
            .take_while(move |child| *child < span.end)
    }

    /// The first element from `start` on that reads like the chosen one.
    pub(super) fn next_alike(&self, start: usize) -> Option<usize> {
        self.alike.get(self.alike.partition_point(|at| *at < start)).copied()
    }

    /// Whether another element that reads like the one at `at` is, or is in, `holder`.
    pub(super) fn holds_another(&self, holder: usize, at: usize) -> bool {
        let span = self.span(holder);
        let first = self.next_alike(span.start).filter(|first| *first != at);
        let other = first.or_else(|| self.next_alike(at + 1));
        other.is_some_and(|other| span.contains(&other))
    }

    /// What stands in a part of the window between the elements before and after one that read
    /// alike.
    pub(super) fn gap(&self, at: usize, part: &Range<usize>) -> Range<usize> {
        let before = self.alike.partition_point(|other| *other < at).checked_sub(1);
        let before = before.and_then(|before| self.alike.get(before));
        let start = before.map_or(0, |before| self.span(*before).end);
        part.start.max(start)..part.end.min(self.next_alike(at + 1).unwrap_or(part.end))
    }

    /// What heads the part of the window that holds an element: the first text that is not in it,
    /// and the pictures and links before that, or whatever has a name `with_all`.
    pub(super) fn heads(&self, part: &Range<usize>, at: usize, with_all: bool) -> Vec<usize> {
        let own = self.span(at);
        let kind = |at: usize| self.get(at).map_or("", |own| own.kind);
        let first = self.heads.partition_point(|at| *at < part.start);
        let heads = self.heads.get(first..).unwrap_or_default().iter().copied();
        let heads = heads
            .take_while(|at| part.contains(at))
            .filter(|head| !own.contains(head) && !self.span(*head).contains(&at))
            .filter(|at| with_all || HEADS.contains(&kind(*at)))
            .take(HEADED_BY);
        let mut found = Vec::new();
        for head in heads {
            found.push(head);
            if HEADINGS.contains(&kind(head)) {
                break;
            }
        }
        found
    }

    /// How many headings can stand in a part of the window, which are the texts in no item.
    pub(super) fn count_headings(&self, part: &Range<usize>) -> usize {
        let first = self.heads.partition_point(|at| *at < part.start);
        let heads = self.heads.get(first..).unwrap_or_default().iter();
        let is_heading =
            |at: &&usize| self.get(**at).is_some_and(|head| HEADINGS.contains(&head.kind));
        heads.take_while(|at| part.contains(at)).filter(is_heading).count()
    }

    /// Whether an item is of a list that says something, and so are all items that hold it, up to
    /// the one that is `own`.
    pub(super) fn is_said(&self, item: usize, own: Option<usize>) -> bool {
        let says = |item: usize| {
            let item = self.get(item).filter(|item| SAYING.contains(&item.kind));
            let held = item.and_then(|item| self.held.get(&item.holder?));
            held.is_some_and(|held| *held <= SHORT)
        };
        let outer = |item: &usize| self.get(self.get(*item)?.holder?)?.item;
        iter::successors(Some(item), outer).take_while(|item| Some(*item) != own).all(says)
    }

    /// The elements of a type with a name.
    pub(super) fn called<'a>(&'a self, kind: &'a str, name: &'a str) -> &'a [usize] {
        self.by_name.get(&(kind, name)).map_or(&[], Vec::as_slice)
    }

    /// The items of the same type nearest to one, in a list that holds it: those before it,
    /// nearest first, and the one after it. Each is named by the first text in it that is not in
    /// the item itself as well, as `PDF` can be.
    pub(super) fn neighbours(&self, item: usize, list: usize) -> (Vec<usize>, Option<usize>) {
        let (own, list) = (self.span(item), self.span(list));
        let kind = self.get(item).map_or("", |item| item.kind);
        let is_other = |at: &&usize| {
            !own.contains(at)
                && !self.span(**at).contains(&item)
                && self.get(**at).is_some_and(|other| other.kind == kind)
        };
        let (before, after) = self.items.split_at(self.items.partition_point(|at| *at < item));
        let far = if kind == BRANCH { PATH } else { 1 };
        let before = before.iter().rev().take_while(|at| **at >= list.start).filter(is_other);
        let after = after.iter().take_while(|at| **at < list.end).find(is_other);
        let own: Vec<&str> =
            self.titles(item).filter_map(|at| self.get(at)).map(|own| own.name).collect();
        let title = |other: &usize| {
            let is_new = |at: &usize| self.get(*at).is_some_and(|text| !own.contains(&text.name));
            self.titles(*other).find(is_new).unwrap_or_else(|| self.title(*other))
        };
        (before.take(far).map(title).collect(), after.map(title))
    }

    /// The element that says what an item is: the first text in it, or itself.
    pub(super) fn title(&self, item: usize) -> usize {
        self.titles(item).next().unwrap_or(item)
    }

    /// The texts in an item, those in its fields among them.
    fn titles(&self, item: usize) -> impl Iterator<Item = usize> {
        self.span(item).skip(1).filter(move |at| {
            self.get(*at).is_some_and(|text| {
                [Place::Shown, Place::Field].contains(&text.place)
                    && !text.name.is_empty()
                    && text.item == Some(item)
                    && TITLES.contains(&text.kind)
            })
        })
    }
}
