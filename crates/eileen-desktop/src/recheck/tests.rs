//! Tests of the second look at an element, on windows shaped like real apps.
//!
//! A window is written as its elements, one in a line: how deep it is, its runtime id, its type
//! and its name. An app that gives an element to something else keeps the id and changes the name.
//! A type with `*` can be pressed, as a button can, one with `+` can be chosen, and one with `>`
//! stands at the end of what holds it and not in the middle.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use eileen_contracts::desktop::{ElementInfo, Rect, Selector, WindowRef};
use eileen_contracts::ids::{MonoTime, Untrusted};
use eileen_contracts::jobs::{CallOrigin, ObservedSource};
use eileen_contracts::learn::SkillRef;
use eileen_contracts::tools::desktop::{ElementRef, SnapshotId};
use eileen_platform::{ElementHandle, ElementNode, ElementTree};

use super::look::Look;
use super::names::NAMES;
use super::{Chosen, DecidingWords, FEW, Misnamed, Named, Refused, Stale, look_again, named};
use crate::snapshots::{Moving, Read};

mod again;
mod around;
mod decisions;
mod heads;
mod ids;
mod labels;
mod properties;
mod rows;
mod windows;

/// How long the caller thought.
const WAITED: Duration = Duration::from_secs(10);

static WORDS: LazyLock<DecidingWords> = LazyLock::new(|| DecidingWords::builtin().unwrap());

fn tree(window: &str) -> ElementTree {
    let mut nodes: Vec<ElementNode> = Vec::new();
    let mut open: Vec<(usize, u32)> = Vec::new();
    for line in window.lines().filter(|line| !line.trim().is_empty()) {
        let depth = line.len() - line.trim_start().len();
        let mut words = line.trim_start().splitn(3, ' ');
        let id: i32 = words.next().unwrap().parse().unwrap();
        let (written, name) = (words.next().unwrap(), words.next().unwrap_or_default());
        let kind = written.trim_end_matches(['*', '+', '>']);
        let has = |mark: char| written.contains(mark);
        let patterns = [(has('*') || kind == "Button", "Invoke"), (has('+'), "SelectionItem")];
        let patterns = patterns.iter().filter(|(can, _)| *can).map(|(_, it)| (*it).to_owned());
        let (x, w) = if has('>') { (70, 20) } else { (10, 80) };
        open.retain(|(above, _)| *above < depth);
        let parent = open.last().map(|(_, index)| *index);
        open.push((depth, u32::try_from(nodes.len()).unwrap()));
        let info = ElementInfo {
            control_type: kind.to_owned(),
            name: Untrusted::new(name.to_owned()),
            automation_id: None,
            rect: Rect { x, y: 10, w, h: 20 },
            patterns: patterns.collect(),
            is_password: false,
            window: WindowRef { hwnd: 7, pid: 70 },
        };
        let handle = ElementHandle { hwnd: 7, runtime_id: vec![42, id] };
        nodes.push(ElementNode { handle, parent, info });
    }
    ElementTree { nodes, truncated: false }
}

fn lines<I>(of: impl Iterator<Item = I>, line: impl Fn(I) -> String) -> String {
    of.map(line).collect::<Vec<_>>().join("\n")
}

fn read(window: &str) -> Read {
    Read::new(Arc::new(tree(window)), ObservedSource::Tree, MonoTime(0))
}

fn at(tree: &ElementTree, id: i32) -> u32 {
    let at = tree.nodes.iter().position(|node| node.handle.runtime_id == [42, id]);
    u32::try_from(at.unwrap()).unwrap()
}

fn id(tree: &ElementTree, index: u32) -> i32 {
    tree.nodes[usize::try_from(index).unwrap()].handle.runtime_id[1]
}

fn chosen(then: &Read, index: u32) -> Chosen<'_> {
    Chosen::new(then, index, &WORDS, WAITED).unwrap()
}

/// What each of `witnesses` is in a later read, as the platform gives it.
fn again(witnesses: &[ElementHandle], now: &ElementTree) -> Vec<Option<ElementInfo>> {
    let node = |handle: &ElementHandle| now.nodes.iter().find(|node| node.handle == *handle);
    witnesses.iter().map(|handle| Some(node(handle)?.info.clone())).collect()
}

/// Whether the few reads that come first show that nothing has changed.
fn is_unchanged(then: &Read, element: i32, now: &str) -> bool {
    let chosen = chosen(then, at(&then.tree, element));
    let few = chosen.witnesses().unwrap();
    chosen.is_unchanged(&again(&few, &tree(now)))
}

/// The id of the element that the one with this id is taken for in a later read, or why it is not
/// and the id of the one to look at instead.
fn check(then: &Read, element: i32, now: &str) -> Result<i32, (Stale, Option<i32>)> {
    let later = tree(now);
    let chosen = chosen(then, at(&then.tree, element));
    let found = match chosen.find(&later) {
        Ok(index) => Ok(id(&later, index)),
        Err(Refused { why, around, .. }) => Err((why, around.map(|around| id(&later, around)))),
    };
    if let Some(few) = chosen.witnesses()
        && chosen.is_unchanged(&again(&few, &later))
    {
        assert_eq!(found, Ok(element), "a few reads say what the whole one does: {now}");
    }
    if found == Ok(element) {
        assert_eq!(slowly(&chosen, &later), found, "with every name in its place: {now}");
    }
    found
}

/// What the whole read says when it is not enough that every name that counts is still there. That
/// is not asked where one of them has another place, or where a page counts in its own title.
fn slowly(chosen: &Chosen<'_>, now: &ElementTree) -> Result<i32, (Stale, Option<i32>)> {
    let mut look = Look::new(now);
    look.alike = chosen.alike_in(&look);
    let same = chosen.same(chosen.at, &look);
    let places = chosen.counted.iter().map(|at| chosen.same(*at, &look));
    let has_moved = places.collect::<Option<Vec<_>>>().is_some_and(|places| !places.is_sorted());
    let name = |look: &Look<'_>, at: usize| look.get(at).map(|own| own.name.to_owned());
    let counts_on = same.is_some_and(|same| name(&look, same) != name(&chosen.then, chosen.at));
    let found = if has_moved || counts_on { same } else { chosen.one_of(&look, same) };
    let found = found.and_then(|at| look.get(at)).map(|found| id(now, found.index));
    found.ok_or((Stale::Changed, None))
}

/// The read that a refused caller gets.
fn refused(then: &Read, element: i32, now: &str) -> Read {
    let mut read = read(now);
    let refused = chosen(then, at(&then.tree, element)).find(&read.tree).unwrap_err();
    read.moving = refused.moving;
    read
}

const CHANGED: Result<i32, Stale> = Err(Stale::Changed);

/// The same as [`check`], without where to look.
fn why(then: &str, element: i32, now: &str) -> Result<i32, Stale> {
    check(&read(then), element, now).map_err(|(why, _)| why)
}

/// Asserts that an element is not acted on after any of these changes, each a list of texts and
/// what they become.
fn refuses(then: &str, element: i32, changes: &[&[(&str, &str)]]) {
    assert_eq!(why(then, element, then), Ok(element), "{then}");
    for change in changes {
        let now = change.iter().fold(then.to_owned(), |now, (was, is)| {
            assert!(now.contains(was), "{was} in {now}");
            now.replace(was, is)
        });
        assert!(why(then, element, &now).is_err(), "{element} in {now}");
    }
}

/// How often a caller is refused that chooses the same element again in each of these reads.
fn refusals(element: i32, reads: &[String]) -> usize {
    let mut then = read(&reads[0]);
    for (nth, now) in reads[1..].iter().enumerate() {
        if check(&then, element, now) == Ok(element) {
            return nth;
        }
        then = refused(&then, element, now);
    }
    reads.len() - 1
}

/// A list whose rows are elements of their own.
const FILES: &str = "
1 Window Files
 2 List Documents
  3 ListItem
   4 Text Report.docx
   5 Button Delete
  6 ListItem
   7 Text Budget.xlsx
   8 Button Delete
  10 ListItem
   11 Text Notes.txt
   12 Button Delete
 9 StatusBar 3 items";

/// The rows in the three shapes that apps give them.
fn shapes() -> [String; 3] {
    let groups = FILES.replace("ListItem", "Group");
    let flat = groups.lines().filter(|line| !line.contains("Group")).collect::<Vec<_>>();
    [FILES.to_owned(), groups.clone(), flat.join("\n").replace("   ", "  ")]
}

#[test]
fn an_element_that_reads_as_it_did_is_acted_on() {
    for files in shapes() {
        let then = read(&files);
        for node in &then.tree.nodes {
            let element = node.handle.runtime_id[1];
            assert!(is_unchanged(&then, element, &files), "{element} in {files}");
            assert_eq!(check(&then, element, &files), Ok(element), "{element} in {files}");
        }
    }
    let files = read(FILES);
    let past = Chosen::new(&files, 12, &WORDS, WAITED).unwrap_err();
    assert_eq!((past.why, past.around), (Stale::NoElement(12), None));
    let renamed = FILES.replace("Report.docx", "Old report.docx");
    assert_eq!(check(&files, 5, &renamed), Err((Stale::Changed, Some(2))));
    let other_type = FILES.replace("5 Button", "5 CheckBox");
    assert_eq!(check(&files, 5, &other_type), Err((Stale::Changed, Some(2))));
    let other_list = FILES.replace("List Documents", "List Bin");
    assert_eq!(check(&files, 5, &other_list), Err((Stale::Changed, None)));
    let mut closed = tree(FILES);
    closed.nodes[0].info.window.pid = 71;
    for closed in [closed, ElementTree::default()] {
        let refused = chosen(&files, 5).find(&closed).unwrap_err();
        assert_eq!((refused.why, refused.around), (Stale::Closed, None));
    }
}

#[test]
fn the_elements_of_a_row_that_another_item_got_are_not_taken_for_it() {
    for files in shapes() {
        // The first file is gone, and each row has the elements of the one before it.
        let first_gone = files
            .replace("Report.docx", "Budget.xlsx")
            .replace("7 Text Budget.xlsx", "7 Text Notes.txt")
            .replace("11 Text Notes.txt", "11 Text Aims.txt");
        assert_eq!(why(&files, 5, &first_gone), CHANGED, "{files}");
        // The name of the first is not there yet.
        assert_eq!(why(&files, 5, &files.replace("Text Report.docx", "Text")), CHANGED, "{files}");
    }
    // A new file is the first, and each row has the elements of the one after it.
    let new_first = |files: &str| {
        files
            .replace("Notes.txt", "Budget.xlsx")
            .replace("7 Text Budget.xlsx", "7 Text Report.docx")
            .replace("4 Text Report.docx", "4 Text Aims.txt")
    };
    let [list, groups, flat] = shapes();
    for files in [list, groups] {
        assert_eq!(why(&files, 5, &new_first(&files)), Ok(8), "its new elements: {files}");
    }
    assert_eq!(why(&flat, 5, &new_first(&flat)), CHANGED, "without rows only the same will do");
}

#[test]
fn a_change_in_another_row_does_not_count() {
    let without_first = |files: &str| {
        let is_first =
            |line: &&str| ["3", "4", "5"].contains(&line.trim().split(' ').next().unwrap());
        files.lines().filter(|line| !is_first(line)).collect::<Vec<_>>().join("\n")
    };
    for files in shapes() {
        assert_eq!(why(&files, 8, &without_first(&files)), Ok(8), "{files}");
        let more = files.replace(
            " 9 StatusBar 3 items",
            "  20 Text Aims.txt\n  21 Button Delete\n 9 StatusBar 4 items",
        );
        assert_eq!(why(&files, 5, &more), Ok(5), "{files}");
        // Neither does what the window says of all of them.
        let bare = files.replace(" 2 List Documents\n", "");
        assert_eq!(why(&bare, 12, &bare.replace("3 items", "4 items")), Ok(12), "{bare}");
        assert_eq!(why(&files, 12, &files.replace("Report.docx", "Aims.txt")), Ok(12), "{files}");
    }
}

const REQUEST: &str = "
1 Window Approvals
 2 Pane Requests
  3 Text Vacation from Monday
  4 Text Ana
  5 Text 2 days
  6 Text 0:41
  7 Button Details
  8 Button Next
 9 List Done
  10 ListItem Laptop for Cleo
  11 ListItem Desk for Dan";

#[test]
fn a_button_goes_with_the_names_beside_it() {
    let request = read(REQUEST);
    for (was, now) in [
        ("Ana", "Ben"),
        ("Vacation", "Sick leave"),
        ("2 days", "9 days"),
        ("  4 Text Ana\n", ""),
        ("  8 Button Next\n", ""),
        ("  4 Text Ana\n  5 Text 2 days", "  4 Text 2 days\n  5 Text Ana"),
        ("  4 Text Ana\n  5 Text 2 days", "  25 Text 2 days\n  24 Text Ana"),
        ("  4 Text Ana\n  5 Text 2 days", "  24 Text Ana\n  20 Text New\n  5 Text 2 days"),
        ("0:41", "17:30"),
        ("Pane Requests", "Pane Done"),
    ] {
        let other = REQUEST.replace(was, now);
        assert_eq!(check(&request, 7, &other).unwrap_err().0, Stale::Changed, "{was} to {now}");
    }
    assert_eq!(check(&request, 7, &REQUEST.replace("Ana", "Ben")), Err((Stale::Changed, Some(2))));
    for (was, now) in [
        ("0:41", "0:51"),
        ("  4 Text", "  20 Text New\n  4 Text"),
        ("Button Next", "Button Undo"),
        ("Laptop for Cleo", "Phone for Cleo"),
        ("  4 Text Ana", "  24 Text Ana"),
        ("  4 Text Ana\n  5 Text 2 days", "  5 Text 2 days\n  4 Text Ana"),
    ] {
        assert_eq!(check(&request, 7, &REQUEST.replace(was, now)), Ok(7), "{was} to {now}");
    }
    // Of the buttons beside it only the nearest have to be there, whatever they say.
    let tools = lines(3..9, |id| format!("  {id} Button Tool {id}"));
    let tools =
        format!("1 Window Draw\n 2 ToolBar\n{tools}\n  9 SplitButton Pen\n  10 Button Undo");
    for (was, now, expected) in [
        ("  5 Button Tool 5\n", "", Ok(10)),
        ("  6 Button Tool 6\n", "", CHANGED),
        ("  9 SplitButton Pen\n", "", CHANGED),
        ("SplitButton Pen", "SplitButton Brush", Ok(10)),
        ("Button Tool 8", "Button Other tool", Ok(10)),
    ] {
        assert_eq!(why(&tools, 10, &tools.replace(was, now)), expected, "{was} to {now}");
    }
    // Text that is not near counts only as the heading of a part that holds it.
    let far = i32::try_from(NAMES).unwrap();
    let says = lines(0..far, |line| format!("  {} Text Line {line}", 20 + line));
    let long = |first: &str, second: &str| {
        format!("1 Window Chat\n 2 Pane\n  3 Text {first}\n  4 Text {second}\n{says}\n  5 Edit Say")
    };
    let then = long("Ana", "Lunch?");
    assert_eq!(why(&then, 5, &long("Ana", "Dinner?")), Ok(5));
    assert_eq!(why(&then, 5, &long("Ben", "Lunch?")), CHANGED);
    let unnamed = |window: String| window.replace("  3 Text", "  6 Text\n  3 Text");
    assert_eq!(why(&unnamed(then.clone()), 5, &unnamed(long("Ben", "Lunch?"))), CHANGED);
    assert_eq!(why(&then, 5, &then.replace("Line 0", "Other")), CHANGED);
}

#[test]
fn what_stands_in_its_part_counts_before_the_rest_of_the_window() {
    let window = "
1 Window Mail
 2 ToolBar Actions
  3 Button New
 4 Pane
  5 Text Lunch?
  6 Text Ana
  7 Pane
   8 Text Reply to Ana
   9 Edit Message
 10 Pane
  11 Text Agenda
  12 Text Dentist";
    for (was, now, message, new) in [
        ("Reply to Ana", "Reply to Ben", CHANGED, CHANGED),
        ("Lunch?", "Dinner?", CHANGED, CHANGED),
        ("Text Ana", "Text Ben", CHANGED, CHANGED),
        ("Agenda", "Plan", Ok(9), CHANGED),
        ("Dentist", "Hairdresser", Ok(9), CHANGED),
    ] {
        let other = window.replace(was, now);
        assert_eq!(why(window, 9, &other), message, "the message, {now}");
        assert_eq!(why(window, 3, &other), new, "the button, {now}");
    }
    // Neither does what only frames the window, nor what somebody types.
    let framed = "
1 Window Notes
 2 TitleBar
  3 Button Maximize
 4 Text Aims
 5 Edit Title
  6 Text Untitled
 7 Button Close
 8 ScrollBar
  9 Button Page down
 10 StatusBar
  11 Text Line 1
 12 ComboBox Font
  13 Text Arial
 14 Text
 15 Button Help";
    for (was, now) in [
        ("  3 Button Maximize\n", ""),
        ("Untitled", "Aims for May"),
        ("  9 Button Page down\n", ""),
        ("Line 1", "Column"),
        ("Arial", "Courier"),
        (" 14 Text\n", ""),
    ] {
        assert_eq!(why(framed, 7, &framed.replace(was, now)), Ok(7), "{was}");
        let delete = framed.replace("Close", "Delete");
        let is_said = ["Line 1", "Untitled", "Arial"].contains(&was);
        let expected = if is_said { CHANGED } else { Ok(7) };
        assert_eq!(why(&delete, 7, &delete.replace(was, now)), expected, "Delete, {was}");
    }
    assert_eq!(why(framed, 7, &framed.replace("Aims", "Notes")), CHANGED);
    // What the frame or an item says is no other place for a name that has gone.
    for (kind, inner) in [("StatusBar", "Text"), ("ListItem", "Text"), ("Pane", "Button")] {
        let window =
            format!("1 Window Mail\n 2 Text Ana\n 3 Button Reply\n 4 {kind}\n  5 {inner} Ana");
        assert_eq!(why(&window, 3, &window.replace(" 2 Text Ana\n", "")), CHANGED, "{kind}");
    }
}

const MAIL: &str = "
1 Window Inbox - Mail
 2 ToolBar Actions
  3 Button Delete
  4 Button Flag
 5 List Messages
  6 ListItem Lunch?
  7 ListItem Contract
 8 Pane
  9 Text Ana
  10 Text 10:41
  11 Text 2 pictures
  12 Text Shall we go at noon?";

#[test]
fn what_sends_or_deletes_goes_with_all_that_the_window_shows() {
    let far = lines(0..2 * i32::try_from(NAMES).unwrap(), |line| {
        format!("  {} Text Line {line}", 100 + line)
    });
    let mail = MAIL.replace("  10 Text", &format!("{far}\n  10 Text"));
    let other = mail.replace("noon", "one");
    assert_eq!(why(&mail, 3, &other), CHANGED);
    assert_eq!(why(&mail, 4, &other), Ok(4), "a flag says nothing to nobody");
    assert_eq!(why(&mail, 3, &mail.replace("10:41", "10:42")), Ok(3), "a clock far away");
    assert_eq!(why(&mail, 3, &mail.replace("2 pictures", "3 pictures")), CHANGED);
    // The bar has a text of its own by now, and the rest of the window counts all the same.
    let [mail, other] = [&mail, &other]
        .map(|mail| mail.replace("  4 Button Flag", "  4 Button Flag\n  13 Text Message"));
    assert_eq!(why(&mail, 3, &other), CHANGED);
    assert_eq!(why(&mail, 4, &other), Ok(4));
    assert_eq!(why(&mail, 3, &mail.replace("10:41", "10:42")), Ok(3));
    // What is beside it counts to the letter, its buttons too.
    let pay = "
1 Window Shop
 2 Pane
  3 Text Two seats
  4 Text 10:00
  5 Text 50 EUR
  6 Text 50 EUR
  7 Button Ana
  8 Button Pay
  9 Text Terms";
    for (was, now) in [
        ("10:00", "10:10"),
        ("  6 Text 50 EUR", "  6 Text 70 EUR"),
        ("Button Ana", "Button Ben"),
        ("  6 Text 50 EUR\n", ""),
    ] {
        assert_eq!(why(pay, 8, &pay.replace(was, now)), CHANGED, "{was} to {now}");
        let other = [("Button Ana", Ok(9)), ("  6 Text 50 EUR\n", Ok(9)), ("10:00", Ok(9))];
        let expected = other.iter().find(|(name, _)| *name == was).map_or(CHANGED, |(_, is)| *is);
        assert_eq!(why(pay, 9, &pay.replace(was, now)), expected, "the terms, {was} to {now}");
    }
}

#[test]
fn numbers_count_until_the_caller_has_seen_them_change() {
    let mixer = |one: &str, two: &str| {
        format!(
            "1 Window Studio\n 10 Group\n  11 Text Track 1\n  12 Text {one} dB\n  13 Button Mute\n \
             20 Group\n  21 Text Track 2\n  22 Text {two} dB\n  23 Button Mute"
        )
    };
    let then = read(&mixer("-12.3", "-9"));
    let louder = mixer("-11", "-8.2");
    assert_eq!(check(&then, 13, &louder), Err((Stale::Changed, None)));
    let then = refused(&then, 13, &louder);
    assert_eq!(check(&then, 13, &mixer("-7", "-6")), Ok(13));
    let other = mixer("-11", "-8.2").replace("Track 1", "Track 3");
    assert_eq!(check(&then, 13, &other), Err((Stale::Changed, None)), "its name is no meter");
    // What changes goes on being known, but the name of a row still counts.
    let then = refused(&then, 13, &other);
    let changing: Vec<i32> =
        then.moving.changed.iter().map(|handle| handle.runtime_id[1]).collect();
    assert_eq!(changing, [12, 11]);
    assert_eq!(check(&then, 13, &other.replace("-11", "-10")), Ok(13));
    let other = other.replace("Track 3", "Track 4");
    assert_eq!(check(&then, 13, &other), Err((Stale::Changed, None)));
    let gone = refused(&then, 13, &other.replace("  12 Text -11 dB\n", ""));
    assert_eq!(gone.moving.changed.len(), 1);

    // Its part of the window is called something else each time.
    let ticket = |number: &str| CHAT.replace("Ana, online", number);
    let then = refused(&read(&ticket("Ticket 4711")), 17, &ticket("Ticket 4712"));
    assert_eq!(then.moving.changed.len(), 1);
    let next = ticket("Ticket 4713");
    assert_eq!(check(&then, 17, &next), Err((Stale::Changed, Some(8))));
    let then = refused(&then, 17, &next);
    assert_eq!((then.moving.changed.len(), then.moving.restless.len()), (1, 1));
    assert_eq!(check(&then, 17, &ticket("Ticket 4714")), Ok(17), "this one does nothing else");

    // Beside what sends, no more than a clock does.
    let test = |left: &str, points: &str, readers: &str| {
        let far = lines(0..70, |line| format!("  {} Text Line {line}", 100 + line));
        format!(
            "1 Window Test\n 2 Pane\n  3 Text Question\n  4 Text {left}\n  5 Text {points}\n  \
             6 Button Submit\n{far}\n  7 Text {readers}"
        )
    };
    let then = read(&test("29:41", "4 points", "12 readers"));
    let later = test("29:31", "5 points", "13 readers");
    let then = refused(&then, 6, &later);
    assert_eq!(then.moving.changed.len(), 3);
    assert_eq!(check(&then, 6, &test("29:21", "5 points", "13 readers")), Ok(6));
    let next = test("29:21", "6 points", "14 readers");
    for (left, points, readers) in [
        ("29:21", "6 points", "13 readers"),
        ("20:00", "5 points", "13 readers"),
        ("29:21", "5 points", "14 readers"),
    ] {
        assert!(check(&then, 6, &test(left, points, readers)).is_err(), "{left}, {points}");
    }
    // The second time shows that this goes on, and words beside it never may.
    let then = refused(&then, 6, &next);
    assert_eq!(then.moving.restless.len(), 3);
    assert_eq!(check(&then, 6, &test("20:00", "7 points", "many readers")), Ok(6));
    assert!(check(&then, 6, &test("20:00", "no points", "14 readers")).is_err());
}

#[test]
fn an_element_that_was_built_anew_is_known_by_what_it_was_chosen_by() {
    let [list, groups, flat] = shapes();
    let anew = |files: &str| files.replace("5 Button", "25 Button").replace("3 Group", "23 Group");
    for files in [&list, &groups] {
        assert_eq!(why(files, 5, &anew(files)), Ok(25), "{files}");
        let gone = files.replace("5 Button Delete", "25 Button Restore");
        assert_eq!(why(files, 5, &gone), Err(Stale::Alike), "{files}");
        let cut = |tree: &mut ElementTree| tree.truncated = true;
        let (mut then, mut now) = (read(files), tree(&anew(files)));
        cut(&mut now);
        assert_eq!(chosen(&then, at(&then.tree, 5)).find(&now).unwrap_err().why, Stale::Alike);
        now.truncated = false;
        cut(Arc::make_mut(&mut then.tree));
        assert_eq!(chosen(&then, at(&then.tree, 5)).find(&now).unwrap_err().why, Stale::Alike);
        let same = chosen(&then, at(&then.tree, 5)).find(&then.tree).unwrap();
        assert_eq!(id(&then.tree, same), 5);
    }
    assert_eq!(why(&flat, 5, &anew(&flat)), Err(Stale::Alike));
    let elsewhere = anew(&groups).replace("Group", "Pane");
    assert_eq!(why(&groups, 5, &elsewhere), Err(Stale::Gone), "something else holds it");
    let question = "1 Window Files\n 2 Button Yes";
    let deeper = "1 Window Files\n 3 Window Files\n  4 Button Yes";
    assert_eq!(why(question, 2, deeper), Err(Stale::Gone));
    // The same one goes before another that reads like it, and none of two others does.
    let row =
        |id: i32, name: i32| format!(" {id} Group\n  {name} Text Ana\n  {} Button Open", id + 2);
    let people = |rows: &[String]| format!("1 Window People\n{}", rows.join("\n"));
    let then = people(&[row(10, 11)]);
    assert_eq!(why(&then, 12, &people(&[row(20, 21), row(10, 31)])), Ok(12));
    assert_eq!(why(&then, 12, &people(&[row(20, 21), row(30, 31)])), Err(Stale::Alike));
    assert_eq!(why(&then, 12, &people(&[row(20, 21)])), Ok(22));
    let gone = REQUEST.replace("  7 Button Details\n", "");
    assert_eq!(why(REQUEST, 7, &gone), Err(Stale::Gone));
    let anew = REQUEST.replace("7 Button", "27 Button");
    assert_eq!(why(REQUEST, 7, &anew), Ok(27));
    assert_eq!(why(REQUEST, 7, &anew.replace("0:41", "0:42")), Ok(27), "and a clock went on");
    assert_eq!(why(REQUEST, 7, &anew.replace("6 Text 0:41", "26 Text 0:42")), Ok(27));
    assert_eq!(why(REQUEST, 7, &anew.replace("Ana", "Ben")), Err(Stale::Alike));
    let two = anew.replace("  8 Button", "  28 Button Details\n  8 Button");
    assert_eq!(why(REQUEST, 7, &two), Err(Stale::Alike));
}

const CHAT: &str = "
1 Window Chats
 2 MenuBar Menu
 3 List Chats
  4 ListItem Ana
  5 ListItem Ben
  6 ListItem Cleo
  7 ListItem Dan
 8 Pane
  9 Text Ana, online
  10 Text Lunch?
  11 Text Where?
  12 Text The usual place
  13 Button Emoji
  14 Button Picture
  15 Button File
  16 Button Poll
  17 Edit Type a message
  18 Button Send";

#[test]
fn a_refusal_shows_what_is_there_now() {
    let now = FILES.replace("Report.docx", "Aims.txt");
    let (then, now) = (read(FILES), tree(&now));
    let Refused { why, around, .. } = chosen(&then, at(&then.tree, 5)).find(&now).unwrap_err();
    let answer = look_again(SnapshotId(42), &now, &why, around).unwrap();
    assert!(answer.text.starts_with(
        "that element, or what stands around it, reads differently now. This is there now:\n\
         snapshot_id 42\n1 List \"Documents\""
    ));
    assert!(answer.text.contains("Aims.txt") && !answer.text.contains("3 items"));
    assert_eq!((answer.output.snapshot_id, answer.output.elements[0].index), (SnapshotId(42), 1));
    let whole = look_again(SnapshotId(42), &now, &Stale::OtherContent, None).unwrap();
    assert!(whole.text.contains("3 items"));
    let long = format!("1 Window Files\n{}", lines(2..100, |id| format!(" {id} Text Line {id}")));
    let long = look_again(SnapshotId(42), &tree(&long), &Stale::Closed, None).unwrap();
    assert_eq!(long.output.elements.len(), 60);

    // It is the nearest part, unless something that holds it is another one now.
    let nested = "
1 Window Shop
 2 Pane Orders
  3 List Open
   4 ListItem Ana
    5 Text Two seats
    6 Button Ship";
    let other = nested.replace("Ana", "Ben");
    assert_eq!(check(&read(nested), 6, &other), Err((Stale::Changed, Some(3))));
    let done = other.replace("Orders", "Done");
    assert_eq!(check(&read(nested), 6, &done), Err((Stale::Changed, None)));
    let another = other.replace("List Open", "List Sent");
    assert_eq!(check(&read(nested), 6, &another), Err((Stale::Changed, Some(2))));
}

#[test]
fn a_few_elements_are_read_again_and_not_a_whole_long_list() {
    let rows = lines(1..100, |row| {
        format!("  {row}0 ListItem\n   {row}1 Text File {row}\n   {row}2 Button Open")
    });
    let long = format!("1 Window Files\n 2 List Documents\n{rows}\n 9 StatusBar 99 items");
    let then = read(&long);
    let few = chosen(&then, at(&then.tree, 502)).witnesses().unwrap();
    let ids: Vec<i32> = few.iter().map(|handle| handle.runtime_id[1]).collect();
    assert_eq!(ids, [1, 2, 491, 501, 502, 511], "it, its row and the next, and what holds them");
    for (was, now) in [
        ("502 Button Open", "502 Button Print"),
        ("502 Button Open", "502 CheckBox Open"),
        ("501 Text File 50", "501 Text File 7"),
        ("List Documents", "List Bin"),
        ("Window Files", "Window Photos"),
    ] {
        assert!(!is_unchanged(&then, 502, &long.replace(was, now)), "{now}");
    }
    let chosen_one = chosen(&then, at(&then.tree, 502));
    assert!(
        !chosen_one.is_unchanged(&[]) && !chosen_one.is_unchanged(&again(&few[1..], &then.tree))
    );
    // One that deletes has to do with every text, and with many the window is read whole.
    let texts = |count: usize| lines(0..count, |text| format!(" {} Text Line {text}", 100 + text));
    let page = |count: usize| read(&format!("1 Window Page\n 2 Button Delete\n{}", texts(count)));
    assert_eq!(chosen(&page(FEW - 2), 1).witnesses().map(|few| few.len()), Some(FEW));
    assert_eq!(chosen(&page(FEW - 1), 1).witnesses(), None);
}

#[test]
fn only_a_recorded_step_has_a_selector() {
    let element = ElementRef { snapshot_id: SnapshotId(1), index: 4 };
    let selector = Selector {
        process: "Files.exe".to_owned(),
        window_class: None,
        automation_id: None,
        control_type: None,
        name: None,
        ancestors: Vec::new(),
    };
    let replay = CallOrigin::Replay {
        job: "job_01K80000000000000000000001".parse().unwrap(),
        skill: SkillRef { id: "export-stills".parse().unwrap(), version: 1 },
    };
    for caller in [&CallOrigin::Session, &replay] {
        assert_eq!(named(caller, None, None), Ok(None));
        assert_eq!(named(caller, Some(element), None), Ok(Some(Named::Seen(element))));
        assert_eq!(named(caller, Some(element), Some(&selector)), Err(Misnamed::Both));
    }
    assert_eq!(named(&CallOrigin::Session, None, Some(&selector)), Err(Misnamed::NotRecorded));
    assert_eq!(named(&replay, None, Some(&selector)), Ok(Some(Named::Recorded(&selector))));
}
