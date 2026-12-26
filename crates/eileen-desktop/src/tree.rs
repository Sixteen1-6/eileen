//! What `desktop_tree` answers from one read of a window (BUILD.md section 3.3.9, "Result
//! budgets"): an outline that fits the tool's budget, a line for each element, with how to ask for
//! what it leaves out.
//!
//! ```text
//! snapshot_id 41
//! 0 Window "Mail"
//!  2 Button "New" click
//!  3 List "Inbox" scroll (214 more)
//!   4 ListItem "Unread, Ana, Lunch?" click
//! 214 more elements are not listed; "(n more)" counts them ...
//! ```
//!
//! - A line gives an element's index in the read, its type, its name and the tools it answers to:
//!   `click` for `desktop_click_element`, `set` for `desktop_set_value` and `scroll` for
//!   `desktop_scroll`. A look at a part of the window (`subtree` or `query`) also gives its
//!   automation id and, in screen pixels, its centre and size.
//! - An element with no name and nothing to do, and one that only repeats the name of the element
//!   it is in, has no line: what it holds takes its place. A query still finds it. An empty one
//!   that takes up a good part of the window has a line with its place, because that is where an
//!   app draws on its own (an editor, a preview, a game).
//! - When not everything fits, the top levels come first, and every ten elements side by side
//!   count as one level. So a list of thousands of rows leaves room for the rest of the window,
//!   and what is left out is counted where it is. The next `page` goes on in the same order.
//! - A list can have rows out of sight for which its app makes no elements. UI Automation has a
//!   pattern for such a list, `ItemContainer`, and the answer names those that say they are one.
//! - A name is text from the screen, so it cannot be trusted: it stands in quotes, with quotes and
//!   line breaks escaped, and cannot pass for another line.
//!
//! The answers of one snapshot agree with each other, because the read is kept
//! ([`crate::snapshots`]).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};
use std::ops::Range;

use eileen_contracts::desktop::{ElementInfo, Rect, sanitize};
use eileen_contracts::ids::Untrusted;
use eileen_contracts::tools::ResultBudget;
use eileen_contracts::tools::desktop::{DesktopTree, IndexedElement, SnapshotId, TreeOutput};
use eileen_platform::{ElementTree, TreeLimits};

use crate::refind::fold;

/// How much text an answer may hold. The tool's `ToolSpec` declares it.
pub const BUDGET: ResultBudget = match ResultBudget::new(6_000) {
    Some(budget) => budget,
    None => ResultBudget::MAX,
};

/// How many levels an answer lists when the call does not say.
pub const DEFAULT_MAX_DEPTH: u8 = 12;

/// How many elements an answer lists when the call does not say.
pub const DEFAULT_MAX_ELEMENTS: u16 = 250;

/// The most elements one read takes.
pub const MAX_READ: u32 = 2_000;

/// How deep a read goes. The number of elements is what a read costs, not their depth, and a web
/// page starts about ten levels down.
const READ_DEPTH: u16 = 64;

/// A read of all that there is to a window, for a wait: one that was cut short does not show that
/// something is gone.
pub(crate) const WHOLE_WINDOW: TreeLimits =
    TreeLimits { max_depth: READ_DEPTH, max_nodes: MAX_READ };

/// How many elements side by side count as one level.
const SIDE_BY_SIDE: usize = 10;

/// The part of the window, one in so many, that an empty element without a name has to take up to
/// have a line.
const DRAWN_PART: u64 = 20;

/// The longest name, in characters, when not everything fits.
const SHORT: usize = 120;

/// The longest name when everything fits, and of the element a call asks about.
const WHOLE: usize = 4_000;

/// How much text of one read is kept, in characters. No name takes more than half of the room that
/// is left, so that one endless text leaves some to those after it. When little is left, they keep
/// [`SHORT`] ones.
const MOST_TEXT: usize = 1_000_000;

/// The longest automation id, and the longest name of a type, an app or a screen.
pub(crate) const LONGEST_WORD: usize = 60;

/// How many of the elements that hold one are listed to show its place.
const PLACE: usize = 8;

/// Why a call has no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TreeError {
    /// `subtree` or `page` without the snapshot it is a part of.
    #[error("subtree and page go on from an earlier answer: give its snapshot_id too")]
    WithoutSnapshot,
    /// `subtree` is not in the snapshot.
    #[error("snapshot {id} has no element {index}")]
    UnknownElement {
        /// The snapshot.
        id: SnapshotId,
        /// The index asked for.
        index: u32,
    },
    /// The answer has fewer pages.
    #[error("there is no page {asked}: the last one is {last}")]
    PastLastPage {
        /// The page asked for.
        asked: usize,
        /// The last there is.
        last: usize,
    },
}

/// What to answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The outline, which the model reads.
    pub text: String,
    /// The same elements for a recipe.
    pub output: TreeOutput,
}

/// How much of the window to read for a call without a `snapshot_id`: more than an answer lists,
/// so that the answer can say what it leaves out.
///
/// # Errors
///
/// [`TreeError::WithoutSnapshot`] when the call asks for a part of a read it does not name.
pub fn read_limits(call: &DesktopTree) -> Result<TreeLimits, TreeError> {
    if call.subtree.is_some() || call.page.is_some_and(|page| page > 1) {
        return Err(TreeError::WithoutSnapshot);
    }
    let asked = call.max_elements.map_or(0, u32::from).min(MAX_READ);
    let max_nodes = TreeLimits::default().max_nodes.max(asked);
    Ok(TreeLimits { max_depth: READ_DEPTH, max_nodes })
}

/// The answer to `call` from the read it is about, with a `note` on that at the end.
///
/// # Errors
///
/// [`TreeError::UnknownElement`] and [`TreeError::PastLastPage`] for a part that is not there.
pub fn answer(
    id: SnapshotId,
    tree: &ElementTree,
    call: &DesktopTree,
    note: &str,
) -> Result<Answer, TreeError> {
    let outline = Outline { note, ..Outline::new(id, tree, call)? };
    let page = outline.page(call.page.map_or(1, usize::from))?;
    let text = page.to_string();
    let element = |(at, parent): (&usize, &Option<usize>)| {
        let Placed { index, info, .. } = outline.elements.get(*at)?;
        let parent = parent.and_then(|parent| outline.elements.get(parent));
        Some(IndexedElement {
            index: *index,
            parent: parent.map(|parent| parent.index),
            info: (*info).clone(),
            value: None,
        })
    };
    let output = TreeOutput {
        snapshot_id: id,
        elements: page.listed.iter().filter_map(element).collect(),
        left_out: u32::try_from(page.left_out).unwrap_or(u32::MAX),
        truncated: page.left_out > 0 || tree.truncated,
    };
    Ok(Answer { text, output })
}

/// An element of a window's read and the first of what it holds, `most` elements in all, for an
/// answer of another tool. There is no call to repeat, so it names a whole one for the rest.
///
/// # Errors
///
/// [`TreeError::UnknownElement`] when the read has no such element.
pub(crate) fn excerpt(
    (hwnd, id): (i64, SnapshotId),
    tree: &ElementTree,
    element: u32,
    most: u16,
) -> Result<String, TreeError> {
    let call = DesktopTree {
        hwnd,
        query: None,
        max_depth: None,
        max_elements: Some(most),
        snapshot_id: Some(id),
        subtree: Some(element),
        page: None,
    };
    let outline = Outline::new(id, tree, &call)?;
    let page = outline.page(1)?;
    let rest = match page.left_out {
        0 => String::new(),
        left_out => format!(
            "{left_out} more elements in it are not listed. Call desktop_tree with hwnd {hwnd}, \
             snapshot_id {id} and subtree {element} for them.\n"
        ),
    };
    Ok(Lines(&page).to_string() + &rest)
}

/// An element of the read, in reading order: each one is followed by what it holds.
pub(crate) struct Placed<'a> {
    pub(crate) index: u32,
    pub(crate) info: &'a ElementInfo,
    /// Where the element it is in comes.
    pub(crate) parent: Option<usize>,
    is_empty: bool,
}

/// The elements of a read in reading order. A read may list them level by level, and it promises
/// each one after the one it is in. One that is not stands on its own.
pub(crate) fn in_reading_order(tree: &ElementTree) -> Vec<Placed<'_>> {
    let mut held: BTreeMap<Option<u32>, Vec<(u32, &ElementInfo)>> = BTreeMap::new();
    for (index, node) in (0_u32..).zip(&tree.nodes) {
        let parent = node.parent.filter(|parent| *parent < index);
        held.entry(parent).or_default().push((index, &node.info));
    }
    let mut elements: Vec<Placed<'_>> = Vec::with_capacity(tree.nodes.len());
    let roots = held.remove(&None).unwrap_or_default();
    let mut next: Vec<_> =
        roots.into_iter().rev().map(|(index, info)| (index, info, None)).collect();
    while let Some((index, info, parent)) = next.pop() {
        let holds = held.remove(&Some(index)).unwrap_or_default();
        let at = elements.len();
        elements.push(Placed { index, info, parent, is_empty: holds.is_empty() });
        next.extend(holds.into_iter().rev().map(|(index, info)| (index, info, Some(at))));
    }
    elements
}

/// The lines a read could be given in. Elements are named by where they come in reading order.
struct Outline<'a> {
    id: SnapshotId,
    elements: Vec<Placed<'a>>,
    /// Whether the window holds more than was read.
    is_cut: bool,
    /// What else there is to say about the read.
    note: &'a str,
    top: Option<usize>,
    query: Option<Query>,
    /// How many elements the call is about, with a line or not.
    within: usize,
    /// The lists among them that can have rows out of sight.
    lists: Vec<u32>,
    lines: BTreeMap<usize, Line>,
    /// The elements the call asks for.
    asked: Vec<usize>,
    /// Those that are not too deep, the first to list first.
    order: Vec<usize>,
    /// The most a page lists, though never less than one.
    most: usize,
}

/// Where an element's line stands.
struct Line {
    name: String,
    /// The element it is under.
    under: Option<usize>,
    /// How many elements it is under.
    level: usize,
    /// Its level, with each ten elements before it counted as one more. It is always higher than
    /// that of the element it is under.
    turn: usize,
}

/// A part of the order, with the elements that show its place.
struct Page<'a> {
    outline: &'a Outline<'a>,
    number: usize,
    part: Range<usize>,
    /// The longest name it gives whole.
    longest: usize,
    /// The elements listed, each with the nearest one above it that is listed too.
    listed: BTreeMap<usize, Option<usize>>,
    /// How many are left out right under an element, or further down.
    more: BTreeMap<usize, usize>,
    /// How many elements the call asks for that neither this page nor one before it lists.
    left_out: usize,
}

impl<'a> Outline<'a> {
    fn new(id: SnapshotId, tree: &'a ElementTree, call: &DesktopTree) -> Result<Self, TreeError> {
        let elements = in_reading_order(tree);
        let found = |index: u32| {
            let at = elements.iter().position(|element| element.index == index);
            at.ok_or(TreeError::UnknownElement { id, index })
        };
        let top = call.subtree.map(found).transpose()?;
        let mut outline = Self {
            id,
            elements,
            is_cut: tree.truncated,
            note: "",
            top,
            query: call.query.as_deref().and_then(Query::new),
            within: 0,
            lists: Vec::new(),
            lines: BTreeMap::new(),
            asked: Vec::new(),
            order: Vec::new(),
            most: usize::from(call.max_elements.unwrap_or(DEFAULT_MAX_ELEMENTS)),
        };
        outline.place();
        let levels = usize::from(call.max_depth.unwrap_or(DEFAULT_MAX_DEPTH));
        let asked = |at: &usize| outline.query.is_none() || outline.matches(*at);
        outline.asked = outline.lines.keys().copied().filter(asked).collect();
        let line = |at: &usize| outline.lines.get(at);
        let shallow = |at: &usize| line(at).is_some_and(|line| line.level <= levels);
        let mut order: Vec<usize> = outline.asked.iter().copied().filter(shallow).collect();
        // The sort is stable, so elements with the same turn stay in reading order.
        order.sort_by_key(|at| line(at).map(|line| line.turn));
        outline.order = order;
        Ok(outline)
    }

    /// Gives a line to each element that is worth one.
    fn place(&mut self) {
        let mut beside: BTreeMap<Option<usize>, usize> = BTreeMap::new();
        let window = self.elements.first().map_or(0, |window| area(window.info));
        // For each element so far: whether the call is about it, and the line at or above it.
        let mut read: Vec<(bool, Option<usize>)> = Vec::with_capacity(self.elements.len());
        for (at, Placed { index, info, parent, is_empty }) in self.elements.iter().enumerate() {
            let parent = parent.and_then(|parent| read.get(parent)).copied();
            let is_top = self.top.map_or_else(|| parent.is_none(), |top| top == at);
            let (is_within, under) = parent.unwrap_or((false, None));
            let is_within = is_within || is_top;
            self.within += usize::from(is_within);
            let hides_rows = is_within && can_hide_rows(info);
            self.lists.extend(hides_rows.then_some(*index));
            let name = if is_within { name(info) } else { String::new() };
            let over = under.and_then(|under| self.lines.get(&under));
            let says_more = !name.is_empty() && over.is_none_or(|over| over.name != name);
            let is_drawn = *is_empty && window > 0 && area(info) > window / DRAWN_PART;
            let holds_line = is_within
                && (is_top
                    || says_more
                    || is_drawn
                    || info.is_password
                    || hides_rows
                    || !tools(info).is_empty()
                    || self.query.as_ref().is_some_and(|query| query.finds(info)));
            if holds_line {
                let before = beside.entry(under).or_default();
                let line = Line {
                    name,
                    under,
                    level: over.map_or(0, |over| over.level + 1),
                    turn: over.map_or(0, |over| over.turn) + 1 + *before / SIDE_BY_SIDE,
                };
                *before += 1;
                self.lines.insert(at, line);
            }
            read.push((is_within, if holds_line { Some(at) } else { under }));
        }
    }

    fn info(&self, at: usize) -> Option<&'a ElementInfo> {
        self.elements.get(at).map(|element| element.info)
    }

    fn matches(&self, at: usize) -> bool {
        self.query.as_ref().zip(self.info(at)).is_some_and(|(query, info)| query.finds(info))
    }

    /// The elements `at` is under, the nearest first.
    fn above(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        let under = |at: &usize| self.lines.get(at).and_then(|line| line.under);
        std::iter::successors(under(&at), under)
    }

    /// The page `asked`. When everything fits on one with whole names, that is the only one.
    fn page(&self, asked: usize) -> Result<Page<'_>, TreeError> {
        let mut page = Page::new(self, 1, 0..self.order.len(), WHOLE);
        if self.order.len() > self.most || !page.fits() {
            page = self.fill(1, 0);
        }
        while page.number < asked {
            if page.part.end >= self.order.len() {
                return Err(TreeError::PastLastPage { asked, last: page.number });
            }
            page = self.fill(page.number + 1, page.part.end);
        }
        Ok(page)
    }

    /// The longest page that starts at `start` and fits. One element always does, whatever its
    /// name is and those of the elements it is under.
    fn fill(&self, number: usize, start: usize) -> Page<'_> {
        let mut most = (start + self.most).min(self.order.len());
        let mut best = Page::new(self, number, start..start + 1, SHORT);
        while best.part.end < most {
            let middle = most - (most - best.part.end) / 2;
            let page = Page::new(self, number, start..middle, SHORT);
            if page.fits() {
                best = page;
            } else {
                most = middle - 1;
            }
        }
        best
    }
}

impl<'a> Page<'a> {
    fn new(outline: &'a Outline<'a>, number: usize, part: Range<usize>, longest: usize) -> Self {
        let listed_before = outline.order.get(..part.start).unwrap_or_default();
        let asked = outline.order.get(part.clone()).unwrap_or_default();
        let mut on_page: BTreeSet<usize> = asked.iter().copied().collect();
        for at in asked {
            for over in outline.above(*at).take(PLACE) {
                if !on_page.insert(over) {
                    break;
                }
            }
        }
        let mut so_far = on_page.clone();
        so_far.extend(listed_before);
        let mut left_out = 0;
        let mut more: BTreeMap<usize, usize> = BTreeMap::new();
        for at in outline.asked.iter().filter(|at| !so_far.contains(at)) {
            left_out += 1;
            if let Some(over) = outline.above(*at).find(|over| so_far.contains(over)) {
                *more.entry(over).or_default() += 1;
            }
        }
        let above = |at: usize| outline.above(at).find(|over| on_page.contains(over));
        let listed = on_page.iter().map(|at| (*at, above(*at))).collect();
        Self { outline, number, part, longest, listed, more, left_out }
    }

    fn fits(&self) -> bool {
        ResultBudget::count(&self.to_string()) <= usize::from(BUDGET.tokens())
    }

    /// Writes an element's type, name, tools and, in a closer look, its automation id and place.
    fn describe(&self, f: &mut fmt::Formatter<'_>, at: usize) -> fmt::Result {
        let Outline { lines, top, query, .. } = self.outline;
        let (Some(info), Some(line)) = (self.outline.info(at), lines.get(&at)) else {
            return Ok(());
        };
        write!(f, " {}", word(&info.control_type))?;
        if !line.name.is_empty() {
            let longest = if *top == Some(at) { WHOLE } else { self.longest };
            write!(f, " {}", Quoted { text: &line.name, longest })?;
        }
        let is_close = top.is_some() || query.is_some();
        let id = info.automation_id.as_ref().filter(|_| is_close || line.name.is_empty());
        let id = id.map(|id| clean(id.get(), usize::MAX)).unwrap_or_default();
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "_-.:".contains(c);
        if id.chars().all(is_plain) && id.len() <= LONGEST_WORD {
            write!(f, "{}{id}", if id.is_empty() { "" } else { " #" })?;
        } else {
            write!(f, " #{}", Quoted { text: &id, longest: LONGEST_WORD })?;
        }
        for tool in tools(info) {
            write!(f, " {tool}")?;
        }
        if info.is_password {
            f.write_str(" password")?;
        }
        // Without a name and a tool, its place is all there is to an element.
        let is_bare = line.name.is_empty() && tools(info).is_empty() && !info.is_password;
        if is_close || is_bare {
            let Rect { x, y, w, h } = info.rect;
            let centre = |edge: i32, length: u32| i64::from(edge) + i64::from(length / 2);
            write!(f, " @{},{} {w}x{h}", centre(x, w), centre(y, h))?;
        }
        Ok(())
    }

    /// Says what is left out and how to ask for it. A repeated call keeps its other arguments, so
    /// the pages are parts of the same answer.
    fn explain(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Outline { id, elements, top, query, order, asked, within, .. } = self.outline;
        if asked.is_empty() {
            let place = if top.is_some() { "in this part" } else { "read" };
            writeln!(f, "None of the {within} elements {place} matches.")?;
        }
        if self.left_out > 0 {
            let has_next = self.part.end < order.len();
            let next = self.number + 1;
            let (what, how) = match (query.is_some(), has_next) {
                (false, true) => (
                    "are not listed; \"(n more)\" counts them after the one they are under",
                    format!(
                        "page {next} for the next ones, or an index as subtree for those under it"
                    ),
                ),
                (false, false) => (
                    "are not listed; \"(n more)\" counts them after the one they are under",
                    "an index as subtree for those under it".to_owned(),
                ),
                (true, true) => ("match", format!("page {next} for the next ones")),
                (true, false) => ("match, further down", "a larger max_depth".to_owned()),
            };
            let left_out = self.left_out;
            writeln!(f, "{left_out} more elements {what}.")?;
            writeln!(f, "Repeat the call with snapshot_id {id} and {how}.")?;
        }
        if self.outline.is_cut {
            let read = elements.len();
            write!(f, "Only {read} elements were read, and the window holds more.")?;
            // With fewer, something else than their number ended the read.
            let fewest = TreeLimits::default().max_nodes;
            if u32::try_from(read).is_ok_and(|read| (fewest..MAX_READ).contains(&read)) {
                write!(f, " A call without snapshot_id and with max_elements over {read} (at ")?;
                write!(f, "most {MAX_READ}) reads more.")?;
            }
            f.write_char('\n')?;
        }
        self.name_lists(f)?;
        f.write_str(self.outline.note)
    }

    /// Names the lists that can have rows nobody has read, the first few of them.
    fn name_lists(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lists = &self.outline.lists;
        if lists.is_empty() {
            return Ok(());
        }
        f.write_str("Rows out of sight were not read. These can have some:")?;
        for list in lists.iter().take(PLACE) {
            write!(f, " {list}")?;
        }
        f.write_str(if lists.len() > PLACE { " ...\n" } else { "\n" })
    }
}

impl fmt::Display for Page<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", Lines(self))?;
        self.explain(f)
    }
}

/// The number of the read, and the lines of a page.
struct Lines<'a>(&'a Page<'a>);

impl fmt::Display for Lines<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(page) = self;
        writeln!(f, "snapshot_id {}", page.outline.id)?;
        let mut indents: BTreeMap<usize, usize> = BTreeMap::new();
        for (at, above) in &page.listed {
            let above = above.and_then(|above| indents.get(&above));
            let indent = above.map_or(0, |above| above + 1);
            indents.insert(*at, indent);
            let index = page.outline.elements.get(*at).map_or(0, |element| element.index);
            write!(f, "{:indent$}{index}", "")?;
            page.describe(f, *at)?;
            if let Some(more) = page.more.get(at).filter(|_| page.outline.query.is_none()) {
                write!(f, " ({more} more)")?;
            }
            f.write_char('\n')?;
        }
        Ok(())
    }
}

/// An element's name as it is worth showing.
fn name(info: &ElementInfo) -> String {
    clean(info.name.get(), usize::MAX)
}

/// Cuts the names and the ids of a read that is to be kept, because an app can give them any length.
/// An ellipsis stands for the rest. What is cut off cannot be found any more, so the read then counts
/// as one that a limit cut short.
pub(crate) fn cut(tree: &mut ElementTree) {
    let mut room = MOST_TEXT;
    let mut is_cut = false;
    let mut cut = |text: &mut Untrusted<String>| {
        let longest = SHORT.max(room / 2);
        if text.get().chars().nth(longest).is_some() {
            let kept = text.get().chars().take(longest).chain(['\u{2026}']);
            *text = Untrusted::new(kept.collect());
            is_cut = true;
        }
        room = room.saturating_sub(text.get().chars().count());
    };
    for node in &mut tree.nodes {
        cut(&mut node.info.name);
        node.info.automation_id.iter_mut().for_each(&mut cut);
    }
    tree.truncated |= is_cut;
}

/// The first `longest` characters of a text from the screen, without what cannot be read: control
/// and formatting characters, and the private-use characters apps draw icons with.
pub(crate) fn clean(text: &str, longest: usize) -> String {
    let is_icon = |c: &char| matches!(u32::from(*c), 0xE000..=0xF8FF | 0xF_0000..=0x10_FFFF);
    let text = sanitize(text, longest);
    let shown: String = text.get().chars().filter(|c| !is_icon(c)).collect();
    shown.trim().to_owned()
}

fn area(info: &ElementInfo) -> u64 {
    u64::from(info.rect.w) * u64::from(info.rect.h)
}

/// Whether an element is a list that can have rows out of sight, which nobody can read.
pub(crate) fn can_hide_rows(info: &ElementInfo) -> bool {
    info.patterns.iter().any(|pattern| pattern == "ItemContainer")
}

/// Whether an element can be pressed, as its line in an outline says.
pub(crate) fn is_pressable(info: &ElementInfo) -> bool {
    tools(info).contains(&"click")
}

/// Whether a text or a number can be put into an element, as its line says.
pub(crate) fn is_settable(info: &ElementInfo) -> bool {
    tools(info).contains(&"set")
}

/// The tools an element answers to, by the patterns it supports.
fn tools(info: &ElementInfo) -> Vec<&'static str> {
    const TOOLS: [(&str, &[&str]); 3] = [
        ("click", &["Invoke", "Toggle", "SelectionItem", "ExpandCollapse"]),
        ("set", &["Value", "RangeValue"]),
        ("scroll", &["Scroll"]),
    ];
    let answers = |patterns: &[&str]| {
        info.patterns.iter().any(|pattern| patterns.contains(&pattern.as_str()))
    };
    TOOLS.iter().filter(|(_, patterns)| answers(patterns)).map(|(tool, _)| *tool).collect()
}

/// Text to find, whichever way it is written: in capitals or not, with an ellipsis or three
/// points, and with characters in between that nobody sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Query {
    plain: String,
    folded: String,
}

impl Query {
    /// `None` when there is nothing to find.
    pub(crate) fn new(text: &str) -> Option<Self> {
        let plain = text.trim().to_lowercase();
        (!plain.is_empty()).then(|| Self { folded: fold(&plain), plain })
    }

    /// Whether an element's name, automation id or type holds the text.
    pub(crate) fn finds(&self, info: &ElementInfo) -> bool {
        let id = info.automation_id.as_ref().map_or("", |id| id.get());
        [info.name.get(), id, &info.control_type].iter().any(|text| self.is_in(text))
    }

    /// Folding drops a sign between two letters but not at the end of a text (`btn_`), and it can
    /// leave nothing, so the text counts as it is written too.
    pub(crate) fn is_in(&self, text: &str) -> bool {
        text.to_lowercase().contains(&self.plain)
            || (!self.folded.is_empty() && fold(text).contains(&self.folded))
    }
}

/// Text from the screen in quotes on one line, cut after `longest` characters.
pub(crate) fn quoted(text: &str, longest: usize) -> String {
    quoted_whole(&clean(text, usize::MAX), longest)
}

/// The same for a text that went through [`sanitize`], with the spaces at its ends and all else that
/// it has.
pub(crate) fn quoted_whole(text: &str, longest: usize) -> String {
    Quoted { text, longest }.to_string()
}

/// A name that an app or a system gives, in quotes unless it is one plain word.
pub(crate) fn word(text: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    if (1..=LONGEST_WORD).contains(&text.len()) && text.chars().all(is_plain) {
        text.to_owned()
    } else {
        quoted(text, LONGEST_WORD)
    }
}

/// A clean text in quotes on one line, cut after `longest` characters. A character takes at
/// most one token of the budget, whatever it is.
struct Quoted<'a> {
    text: &'a str,
    longest: usize,
}

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_char('"')?;
        let mut chars = self.text.chars();
        for c in chars.by_ref().take(self.longest) {
            match c {
                '\n' => f.write_str("\\n")?,
                '\t' => f.write_str("\\t")?,
                '"' | '\\' => write!(f, "\\{c}")?,
                c => f.write_char(c)?,
            }
        }
        f.write_str(if chars.next().is_some() { "\u{2026}\"" } else { "\"" })
    }
}

#[cfg(test)]
mod tests;
