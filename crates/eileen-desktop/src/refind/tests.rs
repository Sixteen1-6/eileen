//! Tests of selector identity and re-finding on small trees shaped like real apps.

use eileen_contracts::desktop::{ElementInfo, Rect, Selector, SelectorStep, WindowRef};
use eileen_contracts::ids::Untrusted;
use eileen_platform::{ElementHandle, ElementNode, ElementTree};
use proptest::prelude::*;

use super::{
    HandOff, MAX_ANCESTORS, MAX_TEXT, Resolution, TreeWindow, Unrecorded, fold, lasting_class,
    lasts, resolve, selector_for,
};

mod windows;

const NOTEPAD: TreeWindow<'static> = TreeWindow { process: "Notepad.exe", class: "Notepad" };
const NOT_FOUND: Resolution = Resolution::HandOff(HandOff::NotFound);

/// A node: its parent, control type, name and automation id.
type Spec<'a> = (Option<u32>, &'a str, &'a str, Option<&'a str>);

fn tree(specs: &[Spec<'_>]) -> ElementTree {
    let nodes = (0_i32..)
        .zip(specs)
        .map(|(id, (parent, control_type, name, automation_id))| ElementNode {
            handle: ElementHandle { hwnd: 1, runtime_id: vec![id] },
            parent: *parent,
            info: ElementInfo {
                control_type: (*control_type).to_owned(),
                name: Untrusted::new((*name).to_owned()),
                automation_id: automation_id.map(|id| Untrusted::new(id.to_owned())),
                rect: Rect::default(),
                patterns: Vec::new(),
                is_password: false,
                window: WindowRef { hwnd: 1, pid: 2 },
            },
        })
        .collect();
    ElementTree { nodes, truncated: false }
}

fn record(tree: &ElementTree, index: u32) -> Selector {
    selector_for(tree, index, NOTEPAD).unwrap()
}

fn find(tree: &ElementTree, selector: &Selector) -> Resolution {
    resolve(tree, NOTEPAD, selector)
}

/// An export dialog: a window, a pane with three buttons, and an edit field.
fn dialog(export: &str, export_id: Option<&str>) -> ElementTree {
    tree(&[
        (None, "Window", "Export", None),
        (Some(0), "Pane", "", Some("buttons")),
        (Some(1), "Button", export, export_id),
        (Some(1), "Button", "Cancel", Some("cancel")),
        (Some(1), "Button", "Help", Some("help")),
        (Some(0), "Edit", "File name", Some("name")),
    ])
}

fn recorded(index: u32) -> Selector {
    record(&dialog("Export", Some("export")), index)
}

/// What a step recorded on the button `was` finds when the dialog's button is `now`.
fn renamed(was: &str, now: &str) -> Resolution {
    find(&dialog(now, None), &record(&dialog(was, None), 2))
}

fn text(field: Option<&Untrusted<String>>) -> Option<&str> {
    field.map(|text| text.get().as_str())
}

#[test]
fn records_a_step_by_identity_and_finds_it_exactly() {
    let selector = recorded(2);
    assert_eq!(selector.process, "Notepad.exe", "the process");
    assert_eq!(selector.window_class.as_deref(), Some("Notepad"), "the class");
    assert_eq!(selector.control_type.as_deref(), Some("Button"), "the control type");
    assert_eq!(text(selector.name.as_ref()), Some("Export"), "the name");
    let roles: Vec<_> = selector.ancestors.iter().map(|step| step.control_type.clone()).collect();
    assert_eq!(roles, [Some("Pane".to_owned()), Some("Window".to_owned())], "nearest first");
    assert_eq!(text(selector.ancestors[0].name.as_ref()), Some(""), "recorded empty");
    let none = record(&dialog("Export", None), 2);
    assert_eq!(text(none.automation_id.as_ref()), Some(""), "no id is recorded as empty");
    let fresh = dialog("Export", Some("export"));
    for index in 0..6 {
        assert_eq!(find(&fresh, &record(&fresh, index)), Resolution::Exact(index), "{index}");
    }
    assert_eq!(selector_for(&fresh, 6, NOTEPAD), Err(Unrecorded::NoElement), "no such index");
}

/// A step that was unsure when it was recorded would be sure once its look-alikes are gone, and
/// the one left may not be the recorded one.
#[test]
fn an_element_that_looks_like_another_is_not_recorded() {
    let bar = |one: Spec<'_>, other: Spec<'_>| {
        let tree =
            tree(&[(None, "Window", "Mail", None), (Some(0), "ToolBar", "", None), one, other]);
        selector_for(&tree, 2, NOTEPAD)
    };
    let alike = Err(Unrecorded::Alike(vec![2, 3]));
    let ok = (Some(1), "Button", "OK", None);
    assert_eq!(bar(ok, ok), alike, "two of one name");
    assert_eq!(bar(ok, (Some(1), "Button", "OK\u{2026}", None)), alike, "written another way");
    assert_eq!(bar(ok, (Some(1), "Button", "OK", Some("ok"))), alike, "only one has an id");
    let ids = |one, other| bar((Some(1), "Button", "OK", one), (Some(1), "Button", "OK", other));
    assert_eq!(ids(Some("70000"), Some("70004")), alike, "ids that do not last");
    let told_apart = ids(Some("save"), Some("discard")).unwrap();
    assert_eq!(text(told_apart.automation_id.as_ref()), Some("save"), "told by their ids");
    assert!(bar(ok, (Some(0), "Button", "OK", None)).is_ok(), "one stands outside the bar");
    let mut cut = dialog("Export", Some("export"));
    cut.truncated = true;
    let truncated = selector_for(&cut, 2, NOTEPAD);
    assert_eq!(truncated, Err(Unrecorded::Truncated), "a look-alike may be unread");
}

/// A list of rows, each with its own delete button.
fn rows(rows: &[(&str, &str)]) -> ElementTree {
    let mut specs: Vec<Spec<'_>> =
        vec![(None, "Window", "Mail", None), (Some(0), "List", "Messages", None)];
    for (at, (name, from)) in (0_u32..).zip(rows) {
        let row = 2 + at * 3;
        specs.push((Some(1), "ListItem", name, None));
        specs.push((Some(row), "Text", from, None));
        specs.push((Some(row), "Button", "Delete", None));
    }
    tree(&specs)
}

#[test]
fn a_row_without_a_name_is_known_by_what_it_says() {
    let (anna, ben) = (("", "Anna: lunch"), ("", "Ben: contract"));
    let selector = record(&rows(&[anna, ben]), 7);
    assert_eq!(text(selector.ancestors[0].name.as_ref()), Some("Ben: contract"), "its text");
    assert_eq!(find(&rows(&[("", "Cem: hi"), anna, ben]), &selector), Resolution::Exact(10), "new");
    assert_eq!(find(&rows(&[anna]), &selector), NOT_FOUND, "Ben's is gone, and Anna's stays");
    let other = find(&rows(&[anna, ("", "ben: Contract")]), &selector);
    assert_eq!(other, NOT_FOUND, "what people write is not respelled by an update");
    let types = |rows_shown: &[&str]| {
        rows(&rows_shown.iter().map(|shown| ("Studio.Clip", *shown)).collect::<Vec<_>>())
    };
    let selector = record(&types(&["beach", "city"]), 7);
    let name = text(selector.ancestors[0].name.as_ref());
    assert_eq!(name, Some("Studio.Clip city"), "WPF names a row by its type");
    assert_eq!(find(&types(&["city"]), &selector), Resolution::Exact(4), "the same clip");
    assert_eq!(find(&types(&["beach"]), &selector), NOT_FOUND, "another clip");
    let named = [("beach.mov", "beach.mov"), ("Anna", "2 min ago"), ("a.txt", "")];
    for (row, name) in [(2, "beach.mov"), (5, "Anna"), (8, "a.txt")] {
        let selector = record(&rows(&named), row);
        assert_eq!(text(selector.name.as_ref()), Some(name), "a name of its own is enough");
    }
    let link = tree(&[
        (None, "Window", "Mail", None),
        (Some(0), "ListItem", "", None),
        (Some(1), "Hyperlink", "Settings", None),
        (Some(2), "Text", "Settings", None),
        (Some(1), "Hyperlink", "Help", None),
        (Some(1), "Image", "New", None),
        (Some(0), "Button", "Studio.Clip", None),
        (Some(6), "Text", "Play", None),
    ]);
    let known_as = |index| text(record(&link, index).name.as_ref()).unwrap().to_owned();
    assert_eq!(known_as(1), "Settings Settings Help New", "all that is shown in it");
    assert_eq!(known_as(6), "Studio.Clip Play", "WPF names a button that way too");
    let long = |end: &str| "a".repeat(MAX_TEXT - 1) + end;
    let selector = record(&rows(&[("", &long("b"))]), 2);
    assert_eq!(
        find(&rows(&[("", &long("b"))]), &selector),
        Resolution::Exact(2),
        "as much as is kept"
    );
    assert_eq!(find(&rows(&[("", &long("c"))]), &selector), NOT_FOUND, "all of it counts");
    let more = selector_for(&rows(&[("", &long("bc"))]), 2, NOTEPAD);
    assert_eq!(more, Err(Unrecorded::ByPlace), "the part that differs may be cut off");
}

/// Once the list has changed, the same place is another row's or another icon's.
#[test]
fn what_only_its_place_tells_from_the_next_is_not_recorded() {
    let bare = tree(&[
        (None, "Window", "Mail", None),
        (Some(0), "List", "Messages", None),
        (Some(1), "ListItem", " ", Some("ListViewItem-0")),
        (Some(2), "Button", "Delete", None),
        (Some(0), "Button", "", None),
        (Some(0), "Hyperlink", "", None),
        (Some(0), "Pane", "", None),
        (Some(0), "Edit", "", None),
        (Some(0), "Button", "", Some("share")),
        (Some(0), "Button", "", None),
        (Some(9), "Text", "Reply", None),
    ]);
    for index in [2, 3, 4, 5, 6] {
        let refused = selector_for(&bare, index, NOTEPAD);
        assert_eq!(refused, Err(Unrecorded::ByPlace), "{index}");
    }
    for (index, name) in [(7, ""), (8, ""), (9, "Reply")] {
        let selector = record(&bare, index);
        assert_eq!(text(selector.name.as_ref()), Some(name), "a field, an id or a text: {index}");
        assert_eq!(find(&bare, &selector), Resolution::Exact(index), "found: {index}");
    }
    for kind in ["Button", "CheckBox", "Hyperlink", "Image", "RadioButton", "SplitButton"] {
        let one = tree(&[
            (None, "Window", "Mail", None),
            (Some(0), kind, "", None),
            (Some(0), "Edit", "", None),
        ]);
        assert_eq!(selector_for(&one, 1, NOTEPAD), Err(Unrecorded::ByPlace), "a {kind}");
    }
}

#[test]
fn a_table_cell_without_a_text_only_lays_out_and_a_row_does_not() {
    let table = |people: &[&str]| {
        let mut specs: Vec<Spec<'_>> =
            vec![(None, "Window", "Mail", None), (Some(0), "Table", "", None)];
        for (at, person) in (0_u32..).zip(people) {
            let row = 2 + at * 5;
            specs.push((Some(1), "DataItem", "", None));
            specs.push((Some(row), "DataItem", "", None));
            specs.push((Some(row + 1), "Text", person, None));
            specs.push((Some(row), "DataItem", "", None));
            specs.push((Some(row + 3), "Button", "Delete", None));
        }
        tree(&specs)
    };
    let selector = record(&table(&["Anna", "Ben"]), 11);
    let names: Vec<_> = selector.ancestors.iter().map(|step| text(step.name.as_ref())).collect();
    assert_eq!(names, [Some("Ben"), Some(""), Some("Mail")], "the row, the table, the window");
    assert_eq!(find(&table(&["Ben"]), &selector), Resolution::Exact(6), "Ben's");
    assert_eq!(find(&table(&["Anna"]), &selector), NOT_FOUND, "Anna's");
    let empty = selector_for(&table(&["", ""]), 11, NOTEPAD);
    assert_eq!(empty, Err(Unrecorded::ByPlace), "a row without a text");
    let cell = selector_for(&table(&["Anna"]), 5, NOTEPAD);
    assert_eq!(cell, Err(Unrecorded::ByPlace), "the cell itself");
    let nested = tree(&[
        (None, "Window", "Mail", None),
        (Some(0), "ListItem", "Order 1", None),
        (Some(1), "Table", "", None),
        (Some(2), "DataItem", "", None),
        (Some(3), "Button", "Delete", None),
    ]);
    let row = selector_for(&nested, 4, NOTEPAD);
    assert_eq!(row, Err(Unrecorded::ByPlace), "a table's row is one in an item too");
}

#[test]
fn a_wpf_cell_is_known_by_what_it_shows_and_not_by_its_column() {
    let grid = tree(&[
        (None, "Window", "Orders", None),
        (Some(0), "DataGrid", "", None),
        (Some(1), "DataItem", "Studio.Order", None),
        (Some(2), "Custom", "Anna", None),
        (Some(3), "Text", "Anna", None),
        (Some(2), "Custom", "Item: Studio.Order, Column Display Index: 1", None),
        (Some(5), "CheckBox", "Paid", None),
    ]);
    assert!(selector_for(&grid, 3, NOTEPAD).is_ok(), "it shows its name");
    let numbered = selector_for(&grid, 5, NOTEPAD);
    assert_eq!(numbered, Err(Unrecorded::ByPlace), "the next column's once this one is gone");
    let inside = record(&grid, 6);
    assert_eq!(inside.ancestors.len(), 3, "the row, the grid, the window: {:?}", inside.ancestors);
}

/// Windows Forms names the rows, cells and row headers of its grid by where they stand.
#[test]
fn nothing_in_a_windows_forms_grid_is_recorded() {
    let grid = |kind: &str| {
        tree(&[
            (None, "Window", "Mail", None),
            (Some(0), kind, "Orders", Some("grid")),
            (Some(1), "Header", "Row 2", None),
            (Some(1), "DataItem", "Row 2", None),
            (Some(3), "Button", "Delete Row 2", None),
        ])
    };
    let class = "WindowsForms10.Window.8.app.0.141b42a_r3_ad1";
    let forms = TreeWindow { process: "Orders.exe", class };
    for kind in ["DataGrid", "Table"] {
        for (index, refused) in [(1, false), (2, true), (3, true), (4, true)] {
            let recorded = selector_for(&grid(kind), index, forms);
            assert_eq!(recorded == Err(Unrecorded::ByPlace), refused, "{kind} {index}");
        }
        assert!(
            selector_for(&grid(kind), 4, NOTEPAD).is_ok(),
            "another toolkit's names are its own"
        );
    }
    assert!(selector_for(&grid("List"), 4, forms).is_ok(), "nor is a list a grid");
}

/// A control app as two starts show it: another document, new generated names, and one more
/// container around the toolbar.
#[test]
fn the_same_step_recorded_in_two_runs_is_one_selector_and_finds_the_other_exactly() {
    let first = tree(&[
        (None, "Window", "notes.txt - Studio 2026", Some("132548")),
        (Some(0), "Pane", "", Some("66122")),
        (Some(1), "ToolBar", "Main", None),
        (Some(2), "Button", "Render", Some("197432")),
        (Some(0), "List", "Clips", Some("clips")),
        (Some(4), "ListItem", "beach.mov", Some("ListViewItem-0")),
    ]);
    let second = tree(&[
        (None, "Window", "*(3) plan - draft.txt - Studio 2027", Some("263010")),
        (Some(0), "Pane", "", Some("91840")),
        (Some(1), "Group", "", Some("3f2504e0-4f89-11d3-9a0c-0305e82c3301")),
        (Some(2), "ToolBar", "Main", None),
        (Some(3), "Button", "Render", Some("328770")),
        (Some(0), "List", "Clips", Some("clips")),
        (Some(5), "ListItem", "city.mov", Some("ListViewItem-0")),
        (Some(5), "ListItem", "beach.mov", Some("ListViewItem-1")),
    ]);
    let class = |guid: &str| format!("HwndWrapper[Studio.exe;;{guid}]");
    let (old, new) = (
        class("6f9619ff-8b86-d011-b42d-00cf4fc964ff"),
        class("0c9c0b8a-3c1e-4d6b-9d0e-5a1f2b3c4d5e"),
    );
    let old = TreeWindow { process: "Studio.exe", class: &old };
    let new = TreeWindow { process: "Studio.exe", class: &new };
    for (then, now) in [(3, 4), (5, 7)] {
        let selector = selector_for(&first, then, old).unwrap();
        assert_eq!(resolve(&second, new, &selector), Resolution::Exact(now), "{then}");
        let window = selector.ancestors.last().and_then(|step| step.name.as_ref());
        assert_eq!(text(window), Some("Studio"), "neither the document nor the version");
        assert_eq!(selector_for(&second, now, new), Ok(selector), "one selector");
    }
}

#[test]
fn a_window_class_keeps_only_what_the_next_start_keeps() {
    let same = [
        (
            "WindowsForms10.Window.8.app.0.141b42a_r3_ad1",
            "WindowsForms10.Window.8.app.0.2bf8_r9_ad1",
        ),
        ("Afx:00400000:b:00010003:00000006:00020349", "Afx:00007FF6A1230000:8"),
        ("Afx:ToolBar:400000:8:10003:10", "Afx:ToolBar:7ff61a230000:8:10005:10"),
        ("ATL:00007FF6A1234560", "ATL:00007FF7C4B3E5D0"),
        ("JUCE_19b4a5c3d2e", "JUCE_19b4b0ff101"),
        ("GlassWndClass-GlassWindowClass-2", "GlassWndClass-GlassWindowClass-11"),
        ("Qt5152QWindowIcon", "Qt683QWindowIcon"),
        ("Qt683QWindowIcon{6f9619ff-8b86-d011-b42d-00cf4fc964ff}", "Qt683QWindowIcon"),
        (
            "Avalonia-6f9619ff-8b86-d011-b42d-00cf4fc964ff",
            "Avalonia-0c9c0b8a-3c1e-4d6b-9d0e-5a1f2b3c4d5e",
        ),
    ];
    for (was, now) in same {
        assert_eq!(lasting_class(was), lasting_class(now), "{was} and {now}");
        assert_eq!(lasting_class(&lasting_class(was)), lasting_class(was), "{was} is stable");
    }
    let other = [
        (
            "WindowsForms10.Window.8.app.0.141b42a_r3_ad1",
            "WindowsForms10.EDIT.app.0.141b42a_r3_ad1",
        ),
        ("Afx:ToolBar:400000:8:10003:10", "Afx:400000:8:10003:10"),
        ("ATL:SysListView32", "ATL:RichEdit20W"),
        ("Qt683QWindowIcon", "Qt683QWindowToolSaveBits"),
        ("Chrome_WidgetWin_0", "Chrome_WidgetWin_1"),
        ("Notepad", "#32770"),
    ];
    for (was, now) in other {
        assert_ne!(lasting_class(was), lasting_class(now), "{was} and {now}");
    }
}

#[test]
fn an_automation_id_that_a_list_a_page_or_windows_made_up_is_no_identity() {
    for (kind, id) in [
        ("Button", ""),
        ("Button", " "),
        ("Button", "197432"),
        ("Button", "65536"),
        ("Pane", "row-3f2504e0-4f89-11d3-9a0c-0305e82c3301"),
        ("ListItem", "ListViewItem-3"),
        ("DataItem", "0"),
        ("TreeItem", "Node 7"),
        ("HeaderItem", "HeaderItem 2"),
        ("TabItem", "tab1"),
        ("MenuItem", "Item 1"),
    ] {
        assert!(!lasts(id, kind, false), "{kind} {id}");
    }
    for (kind, id) in [
        ("Button", "1"),
        ("Edit", "1148"),
        ("Button", "65535"),
        ("Edit", "textBox2"),
        ("ListItem", "SettingsItem"),
        ("Pane", "3f2504e0-4f89-11d3-9a0c-0305e82c330"),
        ("Pane", "3f2504e04f8911d39a0c0305e82c33013f2504e0"),
    ] {
        assert!(lasts(id, kind, false), "{kind} {id}");
    }
    for id in [":os", ":r1a:", "radix-:r5:", "_r_a_", "_R_2lb_", "ember123", "gwt-uid-12", "x"] {
        assert!(!lasts(id, "Button", true), "{id} in a page");
    }
    for id in ["compose", "main-content", "searchbox_input", "RootWebArea", "MainContent.btnSave"] {
        assert!(lasts(id, "Button", true), "{id} in a page");
    }
}

#[test]
fn a_page_whose_scripts_count_its_ids_up_is_the_same_page_on_its_next_load() {
    let mail = |title: &str, group: &str, send: &str| {
        tree(&[
            (None, "Window", title, None),
            (Some(0), "Document", title, Some("RootWebArea")),
            (Some(1), "Group", "", Some(group)),
            (Some(2), "Button", "Send", Some(send)),
            (Some(2), "Edit", "Message", None),
        ])
    };
    let first = mail("Re: lunch - Mail", ":a1", ":os");
    let selector = record(&first, 3);
    assert_eq!(text(selector.automation_id.as_ref()), Some(""), "not recorded");
    assert_eq!(selector.ancestors.len(), 2, "the group only lays out: {:?}", selector.ancestors);
    let next = mail("Inbox (3) - Mail", ":b7", ":kq");
    assert_eq!(find(&next, &selector), Resolution::Exact(3), "the next load");
    let page = record(&first, 1);
    assert_eq!(text(page.name.as_ref()), Some("Mail"), "the page itself, without its subject");
    assert_eq!(find(&next, &page), Resolution::Exact(1), "found");
    let shop = record(&mail("Cart - Shop.com", "cart", "pay"), 1);
    assert_eq!(text(shop.name.as_ref()), Some("Shop.com"), "a site's name is not a file's");
}

#[test]
fn a_selector_that_asks_for_a_made_up_id_matches_that_id_only() {
    let named = record(&dialog("Export", Some("button2")), 2);
    assert_eq!(text(named.automation_id.as_ref()), Some("button2"), "no page, so its author's");
    let numbered = dialog("Export", Some("197432"));
    let ask = |id: &str| {
        let automation_id = Some(Untrusted::new(id.to_owned()));
        find(&numbered, &Selector { automation_id, ..recorded(2) })
    };
    assert_eq!(ask("197432"), Resolution::Exact(2), "the id it has");
    assert_eq!(ask(""), Resolution::Exact(2), "as recorded");
    assert_eq!(ask("263010"), NOT_FOUND, "not another one");
}

#[test]
fn heals_a_label_written_another_way() {
    for (was, now) in [
        ("Export", "Export\u{2026}"),
        ("Export...", "export"),
        ("Save", "&Save"),
        ("Save", "Sa\u{AD}ve"),
        ("Sign in", "Sign-in"),
        ("Sign in", "Sign\u{2010}in"),
        ("Sign in", "Sign\u{2011}in"),
        ("Sign in", "sign_in"),
        ("E-mail", "Email"),
        ("File name", "File name:"),
        ("Yes, delete", "Yes delete"),
        ("Don\u{2019}t save", "Don't Save"),
        ("Explorer (Ctrl+Shift+E)", "Explorer"),
        ("Bold", "Bold (Ctrl+B)"),
        ("Bold (Ctrl+B)", "BOLD (Ctrl+B)"),
        ("Track 1", "Track  1"),
        ("Track 1", "Track1"),
        ("3D view", "3 D view"),
    ] {
        assert_eq!(renamed(was, now), Resolution::Healed(2), "{was} and {now}");
    }
    let path = |menu: &str| {
        tree(&[
            (None, "Window", "Mail", None),
            (Some(0), "ToolBar", menu, None),
            (Some(1), "Button", "Archive", None),
        ])
    };
    let selector = record(&path("Main tools"), 2);
    let relabelled = find(&path("Main Tools:"), &selector);
    assert_eq!(relabelled, Resolution::Healed(2), "what holds it is written another way");
    assert_eq!(find(&path("\u{2026}"), &record(&path(""), 2)), NOT_FOUND, "a name of only a mark");
}

#[test]
fn never_heals_to_another_word_number_or_sign() {
    for (was, now) in [
        ("Install", "Uninstall"),
        ("Unmute", "Mute"),
        ("Subscribe", "Subscribed"),
        ("Enable all notifications", "Disable all notifications"),
        ("Turn on automatic updates", "Turn off automatic updates"),
        ("Save", "Save As"),
        ("Send", "Sent"),
        ("Delete message", "Delete messages"),
        ("Track 1", "Track 2"),
        ("Page 1 1", "Page 11"),
        ("Grid 1.5", "Grid 15"),
        ("Grid 1,5", "Grid 1 5"),
        ("Ratio 1:2", "Ratio 1 2"),
        ("Channels 1, 2", "Channels 12"),
        ("Channels 1&2", "Channels 12"),
        ("Due 1. 12. 2026", "Due 11. 2. 2026"),
        ("Volume +", "Volume -"),
        ("Offset -3", "Offset 3"),
        ("Offset -.5", "Offset -5"),
        ("Run -all", "Run all"),
        ("Grade A-", "Grade A"),
        ("C++", "C#"),
        ("Sort (Up)", "Sort (Down)"),
        ("Sort (Up)", "Sort"),
        ("Move (Alt+Up)", "Move (Alt+Down)"),
        ("Paste (Ctrl+V)", "Paste (Ctrl+Shift+V)"),
        ("Photo (1)", "Photo (2)"),
        ("Export", "Publish"),
        ("Export", ""),
        ("\u{2026}", ""),
        ("(Ctrl+B)", ""),
    ] {
        assert_eq!(renamed(was, now), NOT_FOUND, "{was} and {now}");
    }
}

#[test]
fn never_heals_into_another_row_section_or_kind() {
    let selector = record(&rows(&[("Anna: lunch", "")]), 4);
    assert_eq!(find(&rows(&[("Ben: contract", "")]), &selector), NOT_FOUND, "Ben's mail stays");
    let delete = record(&rows(&[("foo_bar.py", "")]), 4);
    assert_eq!(find(&rows(&[("foo-bar.py", "")]), &delete), NOT_FOUND, "another file's");
    let one = |kind| {
        move |name| {
            tree(&[
                (None, "Window", "Mail", None),
                (Some(0), kind, name, None),
                (Some(0), "Edit", "", None),
            ])
        }
    };
    let written = ["ListItem", "DataItem", "TreeItem", "TabItem", "Text", "Hyperlink", "Image"];
    for kind in written.into_iter().chain(["Window", "Document"]) {
        let file = one(kind);
        let found = find(&file("foo-bar.py"), &record(&file("foo_bar.py"), 1));
        assert_eq!(found, NOT_FOUND, "a {kind} with a name somebody wrote");
    }
    let section = |id: &str| {
        tree(&[
            (None, "Window", "Mail", None),
            (Some(0), "Group", "", Some(id)),
            (Some(1), "CheckBox", "Delete", None),
        ])
    };
    let found = find(&section("account"), &record(&section("drafts"), 2));
    assert_eq!(found, NOT_FOUND, "sections told apart by their ids alone");
    let mut retyped = dialog("Export", Some("export"));
    retyped.nodes[5].info.control_type = "ComboBox".to_owned();
    assert_eq!(find(&retyped, &recorded(5)), NOT_FOUND, "another type");
    let mut moved = dialog("Export", Some("export"));
    moved.nodes[5].parent = Some(1);
    assert_eq!(find(&moved, &recorded(5)), NOT_FOUND, "in a known pane");
    moved.nodes[1].info.automation_id = None;
    moved.nodes[1].info.name = Untrusted::new("Advanced".to_owned());
    assert_eq!(find(&moved, &recorded(5)), NOT_FOUND, "in a named pane");
}

#[test]
fn never_heals_to_an_id_that_says_otherwise() {
    let delete = |id| dialog("Delete", id);
    let selector = record(&delete(Some("deleteDraft")), 2);
    let healed = Resolution::Healed(2);
    assert_eq!(find(&delete(Some("deleteAccount")), &selector), NOT_FOUND, "another id");
    assert_eq!(find(&delete(None), &selector), NOT_FOUND, "the other one may have lost its id");
    assert_eq!(find(&delete(Some("70000")), &selector), NOT_FOUND, "or been given a made-up one");
    assert_eq!(find(&delete(Some("deleteDraft")), &record(&delete(None), 2)), healed, "a new id");
    let publish = dialog("Publish", Some("deleteDraft"));
    assert_eq!(find(&publish, &selector), NOT_FOUND, "an id never heals alone");
    let mut pair = delete(Some("first"));
    pair.nodes[3].info.name = Untrusted::new("Delete\u{2026}".to_owned());
    let several = Resolution::HandOff(HandOff::Several(vec![2, 3]));
    assert_eq!(find(&pair, &record(&delete(None), 2)), several, "nothing says which");
    pair.nodes[3].info.name = Untrusted::new("Delete".to_owned());
    pair.nodes[2].info.automation_id = Some(Untrusted::new("deleteDraft".to_owned()));
    pair.nodes[3].info.automation_id = Some(Untrusted::new("deleteDraft".to_owned()));
    assert_eq!(find(&pair, &selector), several, "nor between two exact ones");
}

#[test]
fn a_container_that_only_lays_out_is_passed_over_and_can_be_asked_for() {
    let flat = tree(&[(None, "Window", "Export", None), (Some(0), "CheckBox", "Audio", None)]);
    let nested = tree(&[
        (None, "Window", "Export", None),
        (Some(0), "Pane", " ", None),
        (Some(1), "Group", "", Some("131072")),
        (Some(2), "Custom", "", None),
        (Some(3), "CheckBox", "Audio", None),
    ]);
    let (from_flat, from_nested) = (record(&flat, 1), record(&nested, 4));
    assert_eq!(from_flat, from_nested, "recorded alike");
    assert_eq!(find(&nested, &from_flat), Resolution::Exact(4), "wrapped");
    assert_eq!(find(&flat, &from_nested), Resolution::Exact(1), "unwrapped");
    let pane =
        SelectorStep { control_type: Some("Pane".to_owned()), name: None, automation_id: None };
    let in_a_pane = Selector { ancestors: vec![pane], ..from_flat };
    assert_eq!(find(&nested, &in_a_pane), Resolution::Exact(4), "in a pane");
    assert_eq!(find(&flat, &in_a_pane), NOT_FOUND, "in no pane");
}

#[test]
fn a_step_without_a_name_or_a_type_never_heals() {
    let icons = |icon: &str, bar: &str| {
        tree(&[
            (None, "Window", "Mail", None),
            (Some(0), "ToolBar", bar, None),
            (Some(1), "Button", icon, Some("first")),
            (Some(1), "Button", "Archive", None),
        ])
    };
    let selector = record(&icons("", "Main"), 2);
    assert_eq!(find(&icons("Delete", "Main"), &selector), NOT_FOUND, "not Delete");
    assert_eq!(find(&icons("", "main"), &selector), NOT_FOUND, "nor in another bar");
    let any_type = Selector { control_type: None, ..recorded(2) };
    assert_eq!(find(&dialog("Export", Some("export")), &any_type), Resolution::Exact(2), "exact");
    assert_eq!(find(&dialog("Export\u{2026}", None), &any_type), NOT_FOUND, "no control type");
}

#[test]
fn a_tree_cut_short_proves_no_match_unique() {
    let mut cut = dialog("Export", Some("export"));
    cut.truncated = true;
    let truncated = Resolution::HandOff(HandOff::Truncated);
    assert_eq!(find(&cut, &recorded(2)), truncated, "a look-alike may be unread");
}

#[test]
fn a_selector_from_another_window_never_matches() {
    let fresh = dialog("Export", Some("export"));
    let other = Resolution::HandOff(HandOff::OtherWindow);
    for (process, class, found) in [
        ("Resolve.exe", "Notepad", other.clone()),
        ("Notepad.exe", "#32770", other),
        ("NOTEPAD.EXE", "Notepad", Resolution::Exact(2)),
        ("notepad", "Notepad", Resolution::Exact(2)),
    ] {
        let window = TreeWindow { process, class };
        assert_eq!(resolve(&fresh, window, &recorded(2)), found, "{process} {class}");
    }
}

#[test]
fn a_deep_element_is_recorded_by_its_nearest_ancestors() {
    let depth = u32::try_from(MAX_ANCESTORS).unwrap() + 1;
    let names: Vec<String> = (0..=depth).map(|level| format!("Level {level}")).collect();
    let specs: Vec<Spec<'_>> = (0_u32..)
        .zip(&names)
        .map(|(level, name)| (level.checked_sub(1), "Window", name.as_str(), None))
        .collect();
    let deep = tree(&specs);
    let selector = record(&deep, depth);
    assert_eq!(selector.ancestors.len(), MAX_ANCESTORS, "no more than the limit");
    assert_eq!(find(&deep, &selector), Resolution::Exact(depth), "found");
}

#[test]
fn a_parent_chain_that_loops_ends() {
    let looped = tree(&[(Some(1), "ToolBar", "a", None), (Some(0), "Edit", "b", None)]);
    let selector = record(&looped, 1);
    assert_eq!(selector.ancestors.len(), 1, "a parent comes first: {:?}", selector.ancestors);
    assert_eq!(find(&looped, &selector), Resolution::Exact(1), "found");
}

fn any_tree() -> impl Strategy<Value = ElementTree> {
    let kinds = ["Window", "Pane", "Button", "ListItem", "DataItem", "Text", "Edit", "List"];
    let names = ["", "OK", "ok...", "Save", "Save As", "a - Save", "1, 2", "12", "Row.Type"];
    let ids = ["ok", "Item 3", "name", "70000"];
    let (kinds, names) =
        (prop::sample::select(kinds.to_vec()), prop::sample::select(names.to_vec()));
    let ids = prop::option::of(prop::sample::select(ids.to_vec()));
    prop::collection::vec((any::<u32>(), kinds, names, ids), 1..24).prop_map(|nodes| {
        let specs: Vec<Spec<'_>> = (0_u32..)
            .zip(&nodes)
            .map(|(index, (parent, kind, name, id))| {
                let parent = (index > 0).then(|| parent % index);
                (parent, *kind, *name, *id)
            })
            .collect();
        tree(&specs)
    })
}

/// `tree` once the element at `gone` and all it holds are no longer there.
fn without(tree: &ElementTree, gone: u32) -> ElementTree {
    let mut kept: Vec<Option<u32>> = Vec::new();
    let mut nodes = Vec::new();
    for (index, node) in (0_u32..).zip(&tree.nodes) {
        let parent = node.parent.map(|parent| kept[usize::try_from(parent).unwrap()]);
        if index == gone || parent == Some(None) {
            kept.push(None);
        } else {
            kept.push(Some(u32::try_from(nodes.len()).unwrap()));
            nodes.push(ElementNode { parent: parent.flatten(), ..node.clone() });
        }
    }
    ElementTree { nodes, truncated: false }
}

proptest! {
    #[test]
    fn a_recorded_element_is_found_and_once_it_is_gone_nothing_is_taken_for_it(
        tree in any_tree(),
        pick in any::<u32>(),
        parents in prop::collection::vec(any::<Option<u32>>(), 0..24),
    ) {
        let index = pick % u32::try_from(tree.nodes.len()).unwrap();
        let selector = match selector_for(&tree, index, NOTEPAD) {
            Ok(selector) => selector,
            Err(Unrecorded::Alike(alike)) => {
                prop_assert!(alike.len() > 1 && alike.contains(&index), "{alike:?}");
                return Ok(());
            }
            Err(refused) => {
                prop_assert_eq!(refused, Unrecorded::ByPlace);
                return Ok(());
            }
        };
        prop_assert_eq!(find(&tree, &selector), Resolution::Exact(index));
        let gone = find(&without(&tree, index), &selector);
        prop_assert_eq!(gone, NOT_FOUND, "nothing takes its place");
        let mut broken = tree;
        for (node, parent) in broken.nodes.iter_mut().zip(parents) {
            node.parent = parent;
        }
        if let Resolution::Exact(found) | Resolution::Healed(found) = find(&broken, &selector) {
            let info = &broken.nodes[usize::try_from(found).unwrap()].info;
            prop_assert_eq!(Some(&info.control_type), selector.control_type.as_ref());
        }
    }

    #[test]
    fn any_text_is_found_again(
        name in any::<String>(),
        id in "\\PC*",
        class in prop::sample::select(vec!["#32770", "Afx:1:2", "Qt5", "ATL:", "JUCE_a", ""]),
    ) {
        prop_assert_eq!(lasting_class(&lasting_class(&name)), lasting_class(&name));
        let window = TreeWindow { process: &id, class };
        let any = tree(&[
            (None, "Window", &name, Some(&id)),
            (Some(0), "Document", &name, None),
            (Some(1), "ListItem", &name, Some(&id)),
            (Some(2), "Button", "Yes", Some(&id)),
            (Some(0), "Edit", &name, Some(&id)),
        ]);
        for index in [0, 1, 4] {
            let selector = selector_for(&any, index, window).unwrap();
            prop_assert_eq!(resolve(&any, window, &selector), Resolution::Exact(index));
        }
        for index in [2, 3] {
            match selector_for(&any, index, window) {
                Ok(found) => {
                    prop_assert_eq!(resolve(&any, window, &found), Resolution::Exact(index));
                }
                Err(refused) => {
                    prop_assert_eq!(refused, Unrecorded::ByPlace);
                    prop_assert!(name.trim().is_empty(), "{name:?}");
                }
            }
        }
        let lower = fold(&name).to_lowercase();
        prop_assert_eq!(fold(&name), lower);
    }
}
