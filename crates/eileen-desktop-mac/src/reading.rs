//! What is in a window, read from the top down until a limit stops it.
//!
//! An app answers for one element at a time, on its main thread. So the order decides what a read has
//! that stops early: the top levels come first, and every ten elements side by side count as one level,
//! as in what `desktop_tree` answers. A list of thousands of rows leaves room for the rest of its
//! window.
//!
//! Of a table or an outline of an app's own, the rows in sight are read and no others, as on Windows,
//! where such a list has no more. `AppKit` makes the views of a row for whoever asks what is in it, and
//! takes 2 to 10 ms for each. Since nobody says how many more there are, they do not count as cut off.
//! A page has all of its rows at hand.
//!
//! The parts of a scroll bar or a slider move it and say nothing, so they are left out. A menu that is
//! closed is not looked into. `AppKit` fills one for whoever asks what it holds, for which it runs code
//! of the app that may take long or wait for something else.
//!
//! What stands behind a sheet counts as greyed out. A click there does nothing until the user is done
//! with the sheet, and no element says so.
//!
//! `WebKit`, in Safari and in many another app, puts a page into its window only once somebody has asked
//! what the window holds. Until then a large part of it says that it holds nothing, so a read names those
//! parts for a second look.

use std::collections::{BTreeMap, HashSet};
use std::hash::Hash;

use eileen_platform::TreeLimits;

use crate::elements::Said;
use crate::ffi::Silence;
use crate::roles::{Holder, PAGE, SHEET, is_a_bar, opens_a_menu};

/// How many elements side by side count as one level.
const SIDE_BY_SIDE: usize = 10;

/// How long and wide a part of a window is at least that can be there for a page, in points.
const LARGE: f64 = 100.0;

/// How the identifier of the part that Safari has for its page begins. It goes on with
/// `IsPageLoaded=true&WebViewProcessID=7436`.
const BROWSER_VIEW: &str = "BrowserView?";

/// What was read of a window.
#[derive(Debug, PartialEq)]
pub(crate) struct Read<E> {
    /// The elements, each after the one that it is in. The first is the window.
    pub(crate) found: Vec<Found<E>>,
    /// Whether the window holds more.
    pub(crate) is_cut: bool,
    /// Large parts of the window that say they hold nothing, and may be there for a page.
    pub(crate) hollow: Vec<E>,
    /// Whether one of them is Safari's, where a page is sure to come.
    pub(crate) is_loading: bool,
}

/// An element of a window.
#[derive(Debug, PartialEq)]
pub(crate) struct Found<E> {
    pub(crate) element: E,
    /// Where the element comes that it is in.
    pub(crate) parent: Option<u32>,
    pub(crate) holder: Holder,
    pub(crate) said: Said<E>,
}

/// An element that nobody has asked yet.
struct Next<E> {
    element: E,
    parent: Option<u32>,
    holder: Holder,
    depth: u16,
    turn: usize,
    place: Place,
}

/// What kind of part of a window an element is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Window,
    /// A menu of an app's own, or what opens one.
    Menu,
    /// A page, whose menus are there while they are shown.
    Page,
}

impl Place {
    /// Where what an element with this role holds is.
    fn inside(self, role: &str) -> Self {
        match self {
            Self::Page => Self::Page,
            _ if role == PAGE => Self::Page,
            Self::Window if opens_a_menu(role) => Self::Menu,
            Self::Window | Self::Menu => self,
        }
    }
}

/// Reads a window and what is in it. `ask` has an element say what it is, with what it holds if it is
/// told so, and has nothing for one that is gone.
///
/// The answer has no elements when the window itself is gone. One that says nothing ends the read,
/// because what comes after it would wait for the same app.
pub(crate) fn read<E: Clone + Eq + Hash>(
    window: E,
    limits: TreeLimits,
    mut ask: impl FnMut(&E, Holder, bool) -> Result<Option<Said<E>>, Silence>,
) -> Result<Read<E>, Silence> {
    let most = usize::try_from(limits.max_nodes).unwrap_or(usize::MAX);
    let mut read = Read { found: Vec::new(), is_cut: false, hollow: Vec::new(), is_loading: false };
    let mut seen = HashSet::from([window.clone()]);
    let first = Next {
        element: window,
        parent: None,
        holder: Holder::Other,
        depth: 0,
        turn: 0,
        place: Place::Window,
    };
    let mut waiting = BTreeMap::from([((0, 0), first)]);
    let mut asked = 0;
    while let Some((_, next)) = waiting.pop_first() {
        let Some(left) = most.checked_sub(asked + 1) else {
            read.is_cut = true;
            break;
        };
        asked += 1;
        // What is in a menu is asked for once the menu shows that it is open.
        let mut answer = ask(&next.element, next.holder, next.place != Place::Menu);
        if next.place == Place::Menu && matches!(&answer, Ok(Some(said)) if said.is_open_menu()) {
            answer = ask(&next.element, next.holder, true);
        }
        let mut said = match answer {
            Ok(Some(said)) => said,
            Ok(None) => {
                read.is_cut = true;
                continue;
            }
            Err(silence) if read.found.is_empty() => return Err(silence),
            Err(_) => {
                read.is_cut = true;
                break;
            }
        };
        let Next { element, parent, holder, depth, turn, place } = next;
        if said.kind(holder).is_left_out() {
            continue;
        }
        let (all, in_sight) = (std::mem::take(&mut said.holds), said.rows.take());
        let place = place.inside(&said.role);
        let holds = in_sight.filter(|_| place != Place::Page).unwrap_or(all);
        if holds.is_empty() && may_show_a_page(&said, place) {
            read.hollow.push(element.clone());
            read.is_loading |= said.identifier.starts_with(BROWSER_VIEW);
        }
        let holds = if is_a_bar(&said.role) { Vec::new() } else { holds };
        let inside = Holder::new(&said.role, place == Place::Page);
        let at = u32::try_from(read.found.len()).ok();
        read.found.push(Found { element, parent, holder, said });
        if depth >= limits.max_depth {
            read.is_cut |= !holds.is_empty();
            continue;
        }
        for (nth, element) in holds.into_iter().enumerate() {
            if seen.insert(element.clone()) {
                let turn = turn + 1 + nth / SIDE_BY_SIDE;
                let depth = depth + 1;
                let next = Next { element, parent: at, holder: inside, depth, turn, place };
                waiting.insert((turn, seen.len()), next);
            }
        }
        // The last ones would never have their turn.
        while waiting.len() > left {
            waiting.pop_last();
            read.is_cut = true;
        }
    }
    cover(&mut read.found);
    Ok(read)
}

/// Whether an element is a page, or what `WebKit` has in a window for one: a large group.
fn may_show_a_page<E>(said: &Said<E>, place: Place) -> bool {
    let is_large = said.frame.w >= LARGE && said.frame.h >= LARGE;
    is_large && (said.role == PAGE || (said.role == "AXGroup" && place == Place::Window))
}

/// Greys out what stands behind a sheet.
fn cover<E>(found: &mut [Found<E>]) {
    let is_sheet = |it: &Found<E>| it.said.role == SHEET;
    let mut sheets: BTreeMap<u32, usize> = BTreeMap::new();
    for holder in found.iter().filter(|it| is_sheet(it)).filter_map(|sheet| sheet.parent) {
        *sheets.entry(holder).or_default() += 1;
    }
    let mut covered = HashSet::new();
    for (at, it) in (0_u32..).zip(found) {
        let Some(holder) = it.parent else { continue };
        // Of two sheets on one window nobody says which is in front.
        let beside = sheets.get(&holder).map_or(0, |sheets| sheets - usize::from(is_sheet(it)));
        if beside > 0 || covered.contains(&holder) {
            covered.insert(at);
            it.said.is_grey = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use eileen_platform::TreeLimits;

    use super::{Read, read};
    use crate::elements::Said;
    use crate::ffi::Silence;

    /// A window of an app that a test makes up, by the names of its elements.
    #[derive(Default)]
    struct Made {
        elements: BTreeMap<&'static str, Said<&'static str>>,
        /// Those that were asked, each with whether it was also asked what it holds.
        asked: RefCell<Vec<(&'static str, bool)>>,
    }

    impl Made {
        fn with(mut self, name: &'static str, role: &str, holds: &[&'static str]) -> Self {
            let said = Said { role: role.to_owned(), holds: holds.to_vec(), ..Said::default() };
            self.elements.insert(name, said);
            self
        }

        fn change(
            mut self,
            name: &'static str,
            change: impl FnOnce(&mut Said<&'static str>),
        ) -> Self {
            change(self.elements.get_mut(name).unwrap());
            self
        }

        /// Its answer. What it was not asked for it cannot say.
        fn answer(&self, name: &'static str, inside: bool) -> Option<Said<&'static str>> {
            self.asked.borrow_mut().push((name, inside));
            let said = self.elements.get(name)?.clone();
            Some(if inside { said } else { Said { holds: Vec::new(), rows: None, ..said } })
        }

        fn read(&self, max_depth: u16, max_nodes: u32) -> Read<&'static str> {
            read("window", TreeLimits { max_depth, max_nodes }, |name, _, inside| {
                Ok(self.answer(name, inside))
            })
            .unwrap()
        }
    }

    /// The names of what was read, each with that of what holds it.
    fn names(read: &Read<&'static str>) -> Vec<(&'static str, &'static str)> {
        let holder = |parent: Option<u32>| {
            parent.map_or("", |parent| read.found[usize::try_from(parent).unwrap()].element)
        };
        read.found.iter().map(|found| (found.element, holder(found.parent))).collect()
    }

    fn window() -> Made {
        Made::default()
            .with("window", "AXWindow", &["bar", "body"])
            .with("bar", "AXToolbar", &["new"])
            .with("new", "AXButton", &[])
            .with("body", "AXGroup", &["text", "ok"])
            .with("text", "AXStaticText", &[])
            .with("ok", "AXButton", &[])
    }

    #[test]
    fn each_element_comes_after_the_one_that_it_is_in() {
        let read = window().read(64, 500);
        assert!(!read.is_cut);
        let expected = [
            ("window", ""),
            ("bar", "window"),
            ("body", "window"),
            ("new", "bar"),
            ("text", "body"),
            ("ok", "body"),
        ];
        assert_eq!(names(&read), expected);
    }

    #[test]
    fn a_limit_says_that_there_is_more() {
        let made = window();
        assert!(!made.read(2, 6).is_cut, "that is all that there is");
        for (max_depth, max_nodes, read) in [(1, 500, 3), (0, 500, 1), (64, 5, 5), (64, 1, 1)] {
            let cut = made.read(max_depth, max_nodes);
            assert_eq!((cut.found.len(), cut.is_cut), (read, true), "{max_depth}, {max_nodes}");
        }
        let nothing = made.read(64, 0);
        assert_eq!((nothing.found.len(), nothing.is_cut), (0, true));
    }

    /// The buttons of a window come before the hundredth row of a list in it, wherever they stand.
    #[test]
    fn a_long_list_leaves_room_for_the_rest() {
        let rows: Vec<&'static str> =
            (0..400).map(|row| &*Box::leak(format!("row {row}").into_boxed_str())).collect();
        let mut made = Made::default()
            .with("window", "AXWindow", &["left", "right"])
            .with("left", "AXScrollArea", &["list"])
            .with("list", "AXList", &rows)
            .with("right", "AXGroup", &["inner"])
            .with("inner", "AXGroup", &["deep"])
            .with("deep", "AXGroup", &["ok"])
            .with("ok", "AXButton", &[]);
        for row in &rows {
            made = made.with(row, "AXStaticText", &[]);
        }
        let read = made.read(64, 50);
        assert_eq!((read.found.len(), read.is_cut), (50, true));
        let names: Vec<&str> = read.found.iter().map(|found| found.element).collect();
        assert!(names.contains(&"ok") && names.contains(&"row 0") && names.contains(&"row 42"));
        let listed = names.iter().filter(|name| name.starts_with("row"));
        let expected: Vec<String> = (0..43).map(|row| format!("row {row}")).collect();
        assert_eq!(listed.collect::<Vec<_>>(), expected.iter().collect::<Vec<_>>());
    }

    /// Some apps name what an element is in as a part of it, or have an element in two others.
    #[test]
    fn an_element_is_read_once() {
        let made = window().with("ok", "AXButton", &["body", "ok", "window"]).with(
            "new",
            "AXButton",
            &["text"],
        );
        let read = made.read(64, 500);
        assert_eq!((read.found.len(), read.is_cut), (6, false));
    }

    #[test]
    fn an_element_that_goes_meanwhile_is_missing_and_a_window_that_does_leaves_nothing() {
        let made = window().with("body", "AXGroup", &["text", "gone", "ok"]);
        let read = made.read(64, 500);
        assert_eq!((read.found.len(), read.is_cut), (6, true), "nobody knows what it held");
        assert_eq!(Made::default().read(64, 500).found, []);
    }

    /// Whoever hangs keeps nobody waiting for the next element.
    #[test]
    fn a_silence_ends_the_read() {
        let made = window();
        let limits = TreeLimits { max_depth: 64, max_nodes: 500 };
        let until = |last: &'static str, silence: Silence| {
            made.asked.borrow_mut().clear();
            read("window", limits, |name, _, inside| {
                if *name == last { Err(silence) } else { Ok(made.answer(name, inside)) }
            })
        };
        assert_eq!(until("window", Silence::Late), Err(Silence::Late));
        let read = until("new", Silence::Unasked).unwrap();
        assert_eq!((read.found.len(), read.is_cut), (3, true));
        assert_eq!(made.asked.borrow().len(), 3);
    }

    #[test]
    fn a_window_s_own_buttons_and_a_table_s_columns_are_left_out() {
        let made = window()
            .with("window", "AXWindow", &["close", "bar", "body"])
            .with("close", "AXButton", &["part"])
            .change("close", |close| close.subrole = "AXCloseButton".to_owned())
            .with("body", "AXTable", &["row", "column"])
            .with("row", "AXRow", &["text"])
            .with("column", "AXColumn", &["text"]);
        let read = made.read(64, 500);
        let expected = [
            ("window", ""),
            ("bar", "window"),
            ("body", "window"),
            ("new", "bar"),
            ("row", "body"),
            ("text", "row"),
        ];
        assert_eq!((names(&read), read.is_cut), (expected.to_vec(), false));
    }

    #[test]
    fn of_a_table_the_rows_in_sight_are_read_and_of_a_page_all_of_them() {
        let made = Made::default()
            .with("window", "AXWindow", &["table", "page"])
            .with("table", "AXTable", &["row 1", "row 2", "column", "header"])
            .change("table", |table| table.rows = Some(vec!["header", "row 2"]))
            .with("page", "AXWebArea", &["grid"])
            .with("grid", "AXTable", &["line 1", "line 2"])
            .change("grid", |grid| grid.rows = Some(vec!["line 2"]));
        let rows = ["row 1", "row 2", "column", "header", "line 1", "line 2"];
        let made = rows.into_iter().fold(made, |made, row| made.with(row, "AXRow", &[]));
        let expected = [
            ("window", ""),
            ("table", "window"),
            ("page", "window"),
            ("header", "table"),
            ("row 2", "table"),
            ("grid", "page"),
            ("line 1", "grid"),
            ("line 2", "grid"),
        ];
        let read = made.read(64, 500);
        assert_eq!((names(&read), read.is_cut), (expected.to_vec(), false));
        // One that is scrolled out of sight has none.
        let made = made.change("table", |table| table.rows = Some(Vec::new()));
        assert_eq!(made.read(64, 500).found.len(), 6);
    }

    #[test]
    fn what_stands_behind_a_sheet_is_greyed_out() {
        let grey = |made: Made| {
            let found = made.read(64, 500).found.into_iter();
            found.filter(|it| it.said.is_grey).map(|it| it.element).collect::<Vec<_>>()
        };
        let asks = |window_holds: &[&'static str], sheet_holds: &[&'static str]| {
            window()
                .with("window", "AXWindow", window_holds)
                .with("sheet", "AXSheet", sheet_holds)
                .with("yes", "AXButton", &[])
                .with("another", "AXSheet", &["no"])
                .with("no", "AXButton", &[])
        };
        assert_eq!(grey(asks(&["bar", "body"], &[])), Vec::<&str>::new());
        let window = ["bar", "sheet", "body"];
        assert_eq!(grey(asks(&window, &["yes"])), ["bar", "body", "new", "text", "ok"]);
        let on_it = grey(asks(&window, &["yes", "another"]));
        assert_eq!(on_it, ["bar", "body", "new", "yes", "text", "ok"]);
        let beside_it = grey(asks(&["sheet", "another", "body"], &["yes"]));
        assert_eq!(beside_it, ["sheet", "another", "body", "yes", "no", "text", "ok"]);
    }

    /// Each part would be a button without a name, and each dot a text.
    #[test]
    fn a_scroll_bar_and_the_arrows_of_a_number_have_no_parts_and_a_list_has_no_dots() {
        let made = window()
            .with("body", "AXScrollArea", &["text", "scroll bar", "number", "dot"])
            .with("scroll bar", "AXScrollBar", &["page down"])
            .with("page down", "AXButton", &[])
            .with("number", "AXIncrementor", &["arrow"])
            .with("arrow", "AXIncrementorArrow", &[])
            .with("dot", "AXListMarker", &[]);
        let read = made.read(64, 8);
        assert_eq!((read.found.len(), read.is_cut), (7, false));
        assert!(read.found.iter().all(|it| it.element != "dot"));
        let parts = ["page down", "arrow"];
        assert!(made.asked.borrow().iter().all(|(asked, _)| !parts.contains(asked)));
    }

    #[test]
    fn a_large_part_without_anything_in_it_may_be_there_for_a_page() {
        let sized = |w: f64, h: f64| {
            let parts = ["part", "blank", "page", "picture", "small", "body"];
            let made = window()
                .with("window", "AXWindow", &parts)
                .with("part", "AXGroup", &[])
                .with("blank", "AXWebArea", &[])
                .with("page", "AXWebArea", &["in it"])
                .with("in it", "AXGroup", &[])
                .with("picture", "AXImage", &[])
                .with("small", "AXGroup", &[]);
            let made = parts.into_iter().chain(["in it"]).fold(made, |made, name| {
                made.change(name, |it| (it.frame.w, it.frame.h) = (700.0, 500.0))
            });
            made.change("small", |it| (it.frame.w, it.frame.h) = (w, h)).read(64, 500).hollow
        };
        assert_eq!(sized(700.0, 30.0), ["part", "blank"]);
        assert_eq!(sized(30.0, 500.0), ["part", "blank"]);
        assert_eq!(sized(100.0, 100.0), ["part", "blank", "small"]);
    }

    #[test]
    fn a_page_of_safari_s_is_sure_to_come() {
        for (identifier, holds, is_loading) in [
            ("BrowserView?IsPageLoaded=false&WebViewProcessID=7436", &[][..], true),
            ("BrowserView?IsPageLoaded=true&WebViewProcessID=7436", &["page"], false),
            ("Sidebar", &[], false),
        ] {
            let made = window()
                .with("window", "AXWindow", &["part"])
                .with("part", "AXGroup", holds)
                .with("page", "AXScrollArea", &[])
                .change("part", |it| {
                    it.identifier = identifier.to_owned();
                    (it.frame.w, it.frame.h) = (700.0, 500.0);
                });
            assert_eq!(made.read(64, 500).is_loading, is_loading, "{identifier}");
        }
    }

    #[test]
    fn a_menu_is_looked_into_only_while_it_is_open() {
        let made = Made::default()
            .with("window", "AXWindow", &["color", "page"])
            .with("color", "AXPopUpButton", &["menu"])
            .with("menu", "AXMenu", &["red", "more"])
            .with("red", "AXMenuItem", &[])
            .with("more", "AXMenuItem", &["submenu"])
            .with("submenu", "AXMenu", &["pink"])
            .with("pink", "AXMenuItem", &[])
            .with("page", "AXWebArea", &["choice"])
            .with("choice", "AXPopUpButton", &["options"])
            .with("options", "AXMenu", &["one"])
            .with("one", "AXMenuItem", &[]);
        let open = |menu: &mut Said<&'static str>| (menu.frame.w, menu.frame.h) = (80.0, 60.0);
        let asked = |made: &Made, name| {
            made.asked.take().into_iter().filter(|(asked, _)| *asked == name).collect::<Vec<_>>()
        };
        // What is in a page's menu is a part of the page, whether it shows or not.
        assert_eq!(made.read(64, 500).found.len(), 7);
        assert_eq!(asked(&made, "menu"), [("menu", false)]);
        let made = made.change("menu", open);
        assert_eq!(made.read(64, 500).found.len(), 9, "what is behind an item is closed");
        assert_eq!(asked(&made, "menu"), [("menu", false), ("menu", true)]);
        let made = made.change("more", |more| more.is_selected = true);
        assert_eq!(made.read(64, 500).found.len(), 10);
        assert_eq!(made.change("submenu", open).read(64, 500).found.len(), 11);
    }
}
