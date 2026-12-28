//! Which names of a GTK 4 app are told: those that something proves to be displayed or their author's
//! word, whatever a field in it holds, and whenever it held that. Each step by which GTK 4 makes a
//! name of another object's text (`docs/wp/WP10-linux/desktop-tree.md`) has a row here.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use eileen_contracts::desktop::ElementInfo;
use eileen_desktop_linux::{LinuxDesktopSettings, handle_of};
use eileen_platform::{Automation, Deadline, Grounding, PlatformError};

use super::tree::{LIMITS, USABLE, app, look, made_with, node, password};
use super::{ACTIVE, DIALOG, FRAME, TEXT, World, root, window};
use crate::fake::{
    App, FOCUSABLE, FOCUSED, NO_REPLY, NOT_SUPPORTED, Node, ROOT, SENSITIVE, SHOWING, VISIBLE,
    words,
};

/// What a password field holds, or held.
const SECRET: &str = "1234";

const COLUMN_HEADER: u32 = 20;
const IMAGE: u32 = 27;
const LABEL: u32 = 29;
const LIST: u32 = 31;
const LIST_ITEM: u32 = 32;
const MENU_ITEM: u32 = 35;
const PAGE_TAB: u32 = 37;
const PANEL: u32 = 39;
const PASSWORD_TEXT: u32 = 40;
const BUTTON: u32 = 43;
const SLIDER: u32 = 51;
const SPIN_BUTTON: u32 = 52;
const TABLE_CELL: u32 = 56;
const TOGGLE_BUTTON: u32 = 62;
const COMBO_BOX: u32 = 11;
const ENTRY: u32 = 79;
const HEADING: u32 = 83;
const TABLE_ROW: u32 = 90;

/// An object of a GTK 4 app: its path, what it is like, its role, its name, what is in it, and what is
/// told for its name.
type Row = (&'static str, &'static str, u32, &'static str, &'static [&'static str], &'static str);

/// What each object says beside its [`Row`].
fn says(path: &str, app: &App) -> Node {
    let after = |paths: &[&str]| Node { labelled_by: app.references(paths), ..Node::default() };
    let displays = |text: &str| Node { text: Some(text.to_owned()), ..Node::default() };
    let described = |description| Node { description: Some(description), ..Node::default() };
    match path {
        // GTK 4's label displays nothing and serves that, and its popover has the field.
        "/empty" | "/empty_box" => displays(""),
        "/mail" => displays("Mail"),
        "/two_lines" => displays("Two\nlines"),
        "/title" => displays("Sign in"),
        "/of_empty" => after(&["/empty"]),
        "/of_mail" | "/of_less" | "/word" | "/filed" | "/amount_name" => after(&["/mail"]),
        "/of_both" => after(&["/mail", "/title"]),
        "/of_field" => after(&["/seen"]),
        "/of_entry" => after(&["/entry"]),
        "/entry" => displays(SECRET),
        "/hidden_entry" => Node { shown: Some("\u{25CF}".repeat(4)), ..displays(SECRET) },
        "/of_box" => after(&["/seen_box"]),
        "/of_slider" => after(&["/slider"]),
        "/of_row" => after(&["/entry_row"]),
        "/seen" | "/entry_row" => {
            Node { interfaces: vec!["org.a11y.atspi.EditableText".to_owned()], ..displays(SECRET) }
        }
        "/of_gone" => Node { label_gone: true, ..Node::default() },
        "/close" => described("Close the window"),
        "/said" => described("Open a file"),
        "/more_toggle" => described("More"),
        "/view" | "/view_toggle" => described("View options"),
        // GTK 4 puts what is in an object before its own tooltip, an open menu's items included.
        "/opened" | "/opened_toggle" => described("Cut"),
        _ => Node::default(),
    }
}

const ROWS: [Row; 76] = [
    ("/empty", "a label without text, over a field", LABEL, SECRET, &["/empty_popover"], ""),
    ("/empty_popover", "its popover", PANEL, "", &["/empty_field"], ""),
    ("/empty_field", "the field", PASSWORD_TEXT, "", &[], ""),
    ("/empty_box", "one whose field is in what nobody lists", HEADING, SECRET, &[], ""),
    ("/of_empty", "a field named after the first of them", TEXT, SECRET, &[], ""),
    ("/icon", "an icon button, whose field is gone by now", BUTTON, SECRET, &["/picture"], ""),
    ("/picture", "its icon", IMAGE, "", &[], ""),
    ("/bare", "one that lists nothing", BUTTON, SECRET, &[], ""),
    ("/emptied", "one whose field is empty by now", BUTTON, SECRET, &["/cleared"], ""),
    ("/cleared", "the field, whose role is `text`", TEXT, "", &[], ""),
    ("/menu", "a menu button, whose popover had the field", BUTTON, SECRET, &["/toggle"], ""),
    ("/toggle", "the button in it, which goes by it", TOGGLE_BUTTON, SECRET, &[], ""),
    ("/more", "one that somebody gave a word", BUTTON, "More", &["/more_toggle"], ""),
    ("/more_toggle", "the button in it, which is told as that is", TOGGLE_BUTTON, "More", &[], ""),
    (
        "/drop",
        "a drop-down with its author's word",
        COMBO_BOX,
        "Colour",
        &["/drop_toggle"],
        "Colour",
    ),
    ("/drop_toggle", "the button in it", TOGGLE_BUTTON, "Colour", &["/red"], "Colour"),
    ("/red", "what is chosen", LABEL, "Red", &[], "Red"),
    ("/find", "a toggle button by itself", TOGGLE_BUTTON, "Search", &[], "Search"),
    ("/word", "one named after a label", TOGGLE_BUTTON, "Mail", &[], "Mail"),
    (
        "/view",
        "a menu button with a description",
        BUTTON,
        SECRET,
        &["/view_toggle"],
        "View options",
    ),
    ("/view_toggle", "the button in it, with the same", TOGGLE_BUTTON, SECRET, &[], "View options"),
    (
        "/opened",
        "one whose menu is open, described by what is in that",
        BUTTON,
        SECRET,
        &["/opened_toggle", "/opened_menu"],
        "",
    ),
    ("/opened_toggle", "the button in it, with the same", TOGGLE_BUTTON, SECRET, &[], ""),
    ("/opened_menu", "the menu", PANEL, "", &["/cut"], ""),
    ("/cut", "that item, which cannot be used now", MENU_ITEM, "", &[], ""),
    ("/close", "a button with a description", BUTTON, SECRET, &["/cross"], "Close the window"),
    ("/cross", "its icon", IMAGE, "", &[], ""),
    ("/said", "one whose name is that", BUTTON, "Open a file", &[], "Open a file"),
    ("/mail", "a label", LABEL, "Mail", &[], "Mail"),
    ("/two_lines", "one of two lines", LABEL, "Two lines", &[], "Two lines"),
    ("/title", "a heading", HEADING, "Sign in", &[], "Sign in"),
    ("/of_mail", "a password field named after a label", PASSWORD_TEXT, "Mail", &[], "Mail"),
    ("/of_both", "a field named after two", TEXT, "Mail Sign in", &[], "Mail Sign in"),
    ("/of_less", "one whose label displays less than that", TEXT, "Mail 1234", &[], ""),
    ("/entry_row", "a list's row that is a field, as libadwaita's", LIST_ITEM, "", &[], ""),
    ("/of_row", "a field named after that", TEXT, SECRET, &[], ""),
    ("/of_field", "one named after a field", TEXT, SECRET, &[], ""),
    ("/seen", "that field, which displays its text", TEXT, "", &[], ""),
    ("/of_entry", "one named after a field that lets nobody type", TEXT, SECRET, &[], ""),
    ("/entry", "that field, by its role", ENTRY, "", &[], ""),
    ("/hidden_entry", "one that hides its text, with its author's word", ENTRY, "Pin", &[], "Pin"),
    ("/of_gone", "one named after what is gone by now", TEXT, SECRET, &[], ""),
    ("/worded", "a field with its author's word", TEXT, "Address", &[], "Address"),
    ("/pin", "a field whose role tells nothing of its name", PASSWORD_TEXT, SECRET, &[], ""),
    ("/row", "a list's row", LIST_ITEM, "Row", &[], "Row"),
    ("/head", "a column's header", COLUMN_HEADER, SECRET, &[], ""),
    ("/send", "a button with words", BUTTON, "Send  now", &["/send_box"], "Send  now"),
    ("/send_box", "a box", PANEL, "", &["/send_word", "/now_word"], ""),
    ("/send_word", "the first word", LABEL, "Send", &[], "Send"),
    ("/now_word", "the second", LABEL, "now", &[], "now"),
    ("/outer", "what holds one that is not told", BUTTON, SECRET, &["/inner"], ""),
    ("/inner", "that one", BUTTON, SECRET, &["/deep"], ""),
    ("/deep", "a word in it", LABEL, "Pin", &[], "Pin"),
    ("/seen_box", "a box with a field in it", PANEL, "", &["/seen_deep"], ""),
    ("/seen_deep", "the field", PASSWORD_TEXT, "", &[], ""),
    ("/of_box", "a field named after that", TEXT, SECRET, &[], ""),
    ("/slider", "a slider at 50", SLIDER, "", &[], ""),
    ("/of_slider", "a field named after where that stands", TEXT, "50", &[], ""),
    ("/filed", "a menu button named after a label", BUTTON, "Mail", &["/filed_toggle"], "Mail"),
    ("/filed_toggle", "the button in it, which goes by it", TOGGLE_BUTTON, "Mail", &[], "Mail"),
    (
        "/amount",
        "a cell with a field that has a label",
        TABLE_CELL,
        "Mail",
        &["/amount_name"],
        "Mail",
    ),
    ("/amount_name", "the field, whose text the cell does not have", TEXT, "Mail", &[], "Mail"),
    ("/spun", "a cell with a number in it", TABLE_CELL, "Red 5", &["/spun_word", "/spin"], "Red"),
    ("/spun_word", "a word beside it", LABEL, "Red", &[], "Red"),
    ("/spin", "the number, which stands in its value", SPIN_BUTTON, "", &[], ""),
    ("/tip", "a button that is off the screen", BUTTON, SECRET, &[], ""),
    ("/tab", "a tab with a button", PAGE_TAB, "First Close", &["/tab_box"], "First of two"),
    ("/tab_box", "a box", PANEL, "", &["/first", "/of_two", "/shut"], ""),
    ("/first", "what the tab is called", LABEL, "First", &[], "First"),
    ("/of_two", "the rest of it", LABEL, "of two", &[], "of two"),
    ("/shut", "the button, called by its tooltip", BUTTON, "Close", &[], ""),
    ("/line", "a table's row with two cells", TABLE_ROW, "Mail 1234", &["/of", "/cell"], "Mail"),
    ("/of", "a cell with a label", TABLE_CELL, "Mail", &["/of_name"], "Mail"),
    ("/of_name", "that label", LABEL, "Mail", &[], "Mail"),
    ("/cell", "a cell with a field", TABLE_CELL, SECRET, &["/cell_field"], ""),
    ("/cell_field", "the field", PASSWORD_TEXT, "", &[], ""),
];

#[test]
fn a_gtk_name_is_told_only_with_a_proof() {
    let is_in_another = |path: &str| ROWS.iter().any(|(.., held, _)| held.contains(&path));
    let (within, mut rows): (Vec<_>, Vec<_>) = ROWS.iter().partition(|row| is_in_another(row.0));
    let top = rows.len();
    rows.extend(within);
    let mut world = World::new();
    app(&mut world, top, |app| {
        let nodes = rows.iter().map(|&&(path, _, role, name, held, _)| {
            let states = match path {
                "/tip" => vec![VISIBLE, SENSITIVE],
                "/cut" | "/shut" => vec![SHOWING, FOCUSABLE],
                "/view_toggle" | "/opened_toggle" => vec![SHOWING, SENSITIVE, FOCUSABLE],
                _ => USABLE.to_vec(),
            };
            let Node { child_count, children, .. } = Node::showing("", app.references(held));
            let own = node(role, name, &states);
            let says = says(path, app);
            let text = says.text.clone().or(own.text);
            let (name, role, states) = (own.name, own.role, own.states);
            (path, Node { name, role, states, child_count, children, text, ..says })
        });
        nodes.collect()
    });
    let (desktop, window) = look(&mut world);
    let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
    assert!(!tree.truncated, "nothing says that something is missing");
    let mut wrong = Vec::new();
    for (path, case, .., expected) in ROWS {
        let handle = handle_of(window.hwnd, &world.apps[0].object(path));
        let read = tree.nodes.iter().find(|node| node.handle == handle).unwrap();
        let again = desktop.refresh(&[handle], Deadline::UIA).unwrap().remove(0).unwrap();
        let told = [read.info.name.get().as_str(), again.name.get()];
        if told != [expected, expected] {
            wrong.push(format!("{path}, {case}: {told:?}, and not {expected:?}"));
        }
    }
    assert!(wrong.is_empty(), "in the tree and by itself:\n{}", wrong.join("\n"));
}

/// GTK 4 names a window after what its app says, which can be a box with a field in it.
#[test]
fn a_gtk_windows_title_is_told_only_with_a_proof() {
    for (toolkit, expected) in [
        (Some("GTK"), ["Form", "Mail", "", "", "", "", ""]),
        (None, ["Form", "Mail", "", "", "", "", ""]),
        (Some("gtk"), ["Form", "Mail", SECRET, SECRET, SECRET, SECRET, SECRET]),
    ] {
        let mut world = World::new();
        world.serve(|app| {
            let titled = |after: &[&str], name: &str| Node {
                labelled_by: app.references(after),
                ..window(FRAME, name, &[])
            };
            let paths =
                ["/form", "/of_label", "/of_box", "/of_gone", "/unsure", "/turns", "/loses"];
            let mut turns = window(FRAME, SECRET, &[]);
            let asked = Arc::clone(&turns.asked_after);
            turns.later = Some((asked, "Form".to_owned(), words(&[SHOWING])));
            let loses = Node { loses_name: true, ..window(FRAME, SECRET, &[]) };
            let gone = Node { label_gone: true, ..window(DIALOG, SECRET, &[]) };
            let unsure = Node { relation_error: Some(NOT_SUPPORTED), ..window(FRAME, SECRET, &[]) };
            let nodes = [
                (ROOT, Node { toolkit, ..root(app, &paths) }),
                ("/form", window(FRAME, "Form", &[])),
                ("/of_label", titled(&["/mail"], "Mail")),
                ("/of_box", titled(&["/box"], SECRET)),
                ("/of_gone", gone),
                ("/unsure", unsure),
                ("/turns", turns),
                ("/loses", loses),
                ("/mail", node(LABEL, "Mail", &[SHOWING])),
                ("/box", Node { role: PANEL, ..Node::showing("", app.references(&["/field"])) }),
                ("/field", password("Pin")),
            ];
            nodes.into_iter().map(|(path, node)| (path.to_owned(), node)).collect()
        });
        let windows = world.desktop(LinuxDesktopSettings::default()).windows(true).unwrap();
        let titles: Vec<_> = windows.iter().map(|window| window.title.get().as_str()).collect();
        assert_eq!(titles, expected, "{toolkit:?}");
    }
    // An app that does not say in time what a window is named after did not answer.
    let mut world = World::new();
    world.serve(|app| {
        let late = Node { relation_error: Some(NO_REPLY), ..window(FRAME, SECRET, &[]) };
        let nodes =
            [(ROOT, Node { toolkit: Some("GTK"), ..root(app, &["/late"]) }), ("/late", late)];
        nodes.into_iter().map(|(path, node)| (path.to_owned(), node)).collect()
    });
    let windows = world.desktop(LinuxDesktopSettings::default()).windows(true);
    assert_eq!(windows, Err(PlatformError::DeadlineExceeded { call: "desktop windows" }));
}

/// A name that changes between two reads, or is not there at the second, is made of something that can
/// change.
#[test]
fn an_authors_word_is_one_that_stays() {
    let mut world = World::new();
    app(&mut world, 2, |_| {
        let field = || node(TEXT, SECRET, &USABLE);
        let mut turns = field();
        let asked = Arc::clone(&turns.asked_after);
        turns.later = Some((asked, "Address".to_owned(), words(&USABLE)));
        vec![("/turns", turns), ("/loses", Node { loses_name: true, ..field() })]
    });
    let (desktop, window) = look(&mut world);
    let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
    let names: Vec<_> = tree.nodes.iter().map(|node| node.info.name.get().as_str()).collect();
    assert_eq!(names, ["Form", "", ""], "each was named after a field, and is not any more");
}

/// The name of the first of `nodes`, in the tree, by itself and with the focus. It is right in the
/// window of an app that is made with `toolkit`.
fn told_of(
    toolkit: Option<&'static str>,
    nodes: impl FnOnce(&App) -> Vec<(&'static str, Node)>,
) -> [String; 3] {
    let mut world = World::new();
    let mut asked_after = Arc::default();
    world.serve(|app| {
        let mut nodes = nodes(app);
        asked_after = Arc::clone(&nodes[0].1.asked_after);
        nodes[0].1.states = words(&[SHOWING, SENSITIVE, FOCUSED]);
        let held = Node::showing("", app.references(&[nodes[0].0]));
        let Node { child_count, children, .. } = held;
        let front = Node { child_count, children, ..window(FRAME, "Form", &[ACTIVE]) };
        let root = Node { toolkit, ..root(app, &["/window"]) };
        let own = [(ROOT, root), ("/window", front)];
        own.into_iter().chain(nodes).map(|(path, node)| (path.to_owned(), node)).collect()
    });
    // Each of the three finds the name that it has at first.
    let name = |info: &ElementInfo| {
        asked_after.store(false, Ordering::SeqCst);
        info.name.get().clone()
    };
    let (desktop, window) = look(&mut world);
    asked_after.store(false, Ordering::SeqCst);
    // One that does not say all that is in it cannot be told to have the focus.
    let focused = desktop.focused_element(Deadline::UIA);
    let focused = focused.map_or_else(|_| String::new(), |found| name(&found.unwrap()));
    let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
    let read = name(&tree.nodes[1].info);
    let again = desktop.refresh(&[tree.nodes[1].handle.clone()], Deadline::UIA).unwrap().remove(0);
    [read, name(&again.unwrap()), focused]
}

/// What a combo box holds: its parts, each at its path.
type Parts = Vec<(&'static str, Node)>;

/// Qt and GTK 3 name a combo box by the text in it, a field's too that hides it.
#[test]
fn a_combo_box_has_the_text_of_a_field_only_while_that_displays_it() {
    let field = |text: &str| Node { text: Some(text.to_owned()), ..node(TEXT, "", &USABLE) };
    let list = || ("/list", node(LIST, "", &[]));
    let with = |part: Node| vec![list(), ("/field", part)];
    let editable = vec!["org.a11y.atspi.EditableText".to_owned()];
    let unknown = Node { role: PANEL, interfaces: editable, ..password("") };
    let named = |name: &str| node(COMBO_BOX, name, &[]);
    let silent = Node { error_name: Some(NOT_SUPPORTED), ..node(PANEL, "", &[SHOWING]) };
    let unlisted = Node { listing_error: Some(NOT_SUPPORTED), ..named("Red") };
    let described = Node { description: Some("Where to"), ..named(SECRET) };
    let rows: [(&str, Node, Parts, &str); 13] = [
        ("a password field", named("Red"), with(node(PASSWORD_TEXT, "", &USABLE)), ""),
        ("a field that hides its text", named("hunter2"), with(password("")), ""),
        ("one by what it can do", named("Red"), with(unknown), ""),
        ("a field with another text by now", named(SECRET), with(field("Berlin")), ""),
        ("a field without a text by now", named(SECRET), with(field("")), ""),
        ("a field that displays it", named("Berlin"), with(field("Berlin")), "Berlin"),
        ("an item of its list", named("Dark red"), vec![list()], "Dark red"),
        ("its last one", named("Red"), vec![list()], "Red"),
        ("no field any more", named(SECRET), vec![list()], ""),
        ("what it does not say", unlisted, vec![list()], ""),
        ("a part that is not told", named("Red"), vec![list(), ("/field", silent)], ""),
        ("nothing", named(""), with(password("")), ""),
        ("what describes it", described, with(password("")), "Where to"),
    ];
    for toolkit in [Some("Qt"), Some("gtk"), Some("Toolkit of its own"), None] {
        for (case, combo, parts, expected) in rows.clone() {
            let told = told_of(toolkit, |app| {
                let holds = |node: Node, held: &[&str]| {
                    let held = Node::showing("", app.references(held));
                    Node { child_count: held.child_count, children: held.children, ..node }
                };
                let held: Vec<_> = parts.iter().map(|(path, _)| *path).collect();
                let mut nodes = vec![("/combo", holds(combo, &held))];
                // More items than are asked at once, one of them gone, and none of them shown.
                let items = [&["/gone"][..], &["/blue"; 9], &["/dark", "/red"]].concat();
                nodes.extend(parts.into_iter().map(|(path, part)| match path {
                    "/list" => (path, holds(part, &items)),
                    _ => (path, part),
                }));
                let item = |path, name| (path, node(LIST_ITEM, name, &[]));
                nodes.extend([
                    item("/blue", "Blue"),
                    item("/dark", "Dark  red"),
                    item("/red", "Red"),
                ]);
                nodes
            });
            assert_eq!(told, [expected; 3], "{toolkit:?}, {case}");
        }
    }
    // A page's combo box has the name that its author gave it.
    for toolkit in ["Chromium", "Gecko", "WebKitGTK"] {
        let told = told_of(Some(toolkit), |app| {
            let combo = Node::showing("Town", app.references(&["/field"]));
            vec![("/combo", Node { role: COMBO_BOX, ..combo }), ("/field", password(""))]
        });
        assert_eq!(told, ["Town"; 3], "{toolkit}");
    }
}

/// `LibreOffice` names a field of its own by what it holds, where no label does.
#[test]
fn a_field_is_not_named_by_what_it_hides() {
    let after = |app: &App, field: Node| {
        let label = ("/label", node(LABEL, "Password", &[SHOWING]));
        vec![("/field", Node { labelled_by: app.references(&["/label"]), ..field }), label]
    };
    let turns = || {
        let mut field = node(TEXT, SECRET, &USABLE);
        field.later = Some((Arc::clone(&field.asked_after), "Town".to_owned(), words(&USABLE)));
        field
    };
    let by_role = || node(PASSWORD_TEXT, SECRET, &USABLE);
    for toolkit in [Some("gtk"), Some("Toolkit of its own"), None] {
        let told = |field: Node| told_of(toolkit, |_| vec![("/field", field)]);
        assert_eq!(told(by_role()), [""; 3], "{toolkit:?}, by its role");
        assert_eq!(told(password("hunter2")), [""; 3], "{toolkit:?}, by its dots");
        assert_eq!(told(node(TEXT, "Town", &USABLE)), ["Town"; 3], "{toolkit:?}, it hides nothing");
        assert_eq!(told(turns()), [""; 3], "{toolkit:?}, it hid that before");
        let labelled = told_of(toolkit, |app| after(app, password("Password")));
        assert_eq!(labelled, ["Password"; 3], "{toolkit:?}, by its label");
        let other = told_of(toolkit, |app| after(app, password("hunter2")));
        assert_eq!(other, [""; 3], "{toolkit:?}, by more than that");
    }
    for toolkit in ["Qt", "Chromium", "Gecko", "WebKitGTK"] {
        let told = told_of(Some(toolkit), |_| vec![("/field", password("Password"))]);
        assert_eq!(told, ["Password"; 3], "{toolkit}: its names of fields are their authors'");
    }
    // One of Qt's can hide its text as it is asked, or be another by then.
    let told = |field: Node| told_of(Some("Qt"), |_| vec![("/field", field)]);
    assert_eq!(told(turns()), [""; 3], "it is called something else by now");
    let field = node(TEXT, SECRET, &USABLE);
    let hides =
        Node { read: Arc::clone(&field.asked_after), turns: Some((PASSWORD_TEXT, "")), ..field };
    assert_eq!(told(hides), [""; 3], "it is a password field by now");
}

/// `LibreOffice` can be drawn by Qt, which it then says that it is made with.
#[test]
fn a_password_field_of_qt_has_the_name_that_its_label_has() {
    let label = |name: &str| Node { text: None, ..node(LABEL, name, &[SHOWING]) };
    let hidden_label = Node { role: LABEL, ..password(SECRET) };
    let described = Node { description: Some("Once more"), ..node(PASSWORD_TEXT, SECRET, &USABLE) };
    let pin = || node(PASSWORD_TEXT, "Pin", &USABLE);
    for (case, field, label, expected) in [
        ("by its text", node(PASSWORD_TEXT, SECRET, &USABLE), None, ""),
        ("by its text, and described", described, None, "Once more"),
        ("by a label, which serves no text in Qt", pin(), Some(label("Pin")), "Pin"),
        ("by one that serves it", pin(), Some(node(LABEL, "Pin", &[SHOWING])), "Pin"),
        (
            "by its text, beside a label",
            node(PASSWORD_TEXT, SECRET, &USABLE),
            Some(label("Pin")),
            "",
        ),
        (
            "by a label that hides that",
            node(PASSWORD_TEXT, SECRET, &USABLE),
            Some(hidden_label),
            "",
        ),
        (
            "by another field",
            node(PASSWORD_TEXT, SECRET, &USABLE),
            Some(node(PASSWORD_TEXT, SECRET, &USABLE)),
            "",
        ),
    ] {
        let told = told_of(Some("Qt"), |app| {
            let after = label.as_ref().map(|_| app.reference("/label"));
            let field = Node { labelled_by: after.into_iter().collect(), ..field };
            let label = label.map(|label| ("/label", label));
            [("/field", field)].into_iter().chain(label).collect()
        });
        assert_eq!(told, [expected; 3], "{case}");
    }
}

/// An app that does not say what it is made with can be one of GTK 4, which names a field after a
/// password field, too.
#[test]
fn a_field_of_an_app_that_does_not_say_what_it_is_of_needs_both_proofs() {
    let field = |name| node(TEXT, name, &USABLE);
    let combo = |name| node(COMBO_BOX, name, &USABLE);
    for (case, first, after, expected) in [
        ("a field after a password field", field(SECRET), "/pin", ""),
        ("one after a box that holds it", field(SECRET), "/box", ""),
        ("one after a label", field("Mail"), "/mail", "Mail"),
        ("a combo box after a password field, whose list has that too", combo(SECRET), "/pin", ""),
    ] {
        let told = told_of(None, |app| {
            let held = Node::showing("", app.references(&["/list"]));
            let (child_count, children) = (held.child_count, held.children);
            let first = Node { labelled_by: app.references(&[after]), ..first };
            let first = match first.role {
                COMBO_BOX => Node { child_count, children, ..first },
                _ => first,
            };
            let holds = |role, path| Node { role, ..Node::showing("", app.references(&[path])) };
            vec![
                ("/first", first),
                ("/list", holds(LIST, "/item")),
                ("/item", node(LIST_ITEM, SECRET, &[])),
                ("/box", holds(PANEL, "/pin")),
                ("/pin", node(PASSWORD_TEXT, "", &USABLE)),
                ("/mail", node(LABEL, "Mail", &[SHOWING])),
            ]
        });
        assert_eq!(told, [expected; 3], "{case}");
    }
}

/// An object that a look through what goes by its name does not come to has no name.
#[test]
fn what_is_not_reached_is_not_named() {
    let mut world = World::new();
    let labels: Vec<&'static str> = (0..70).map(|n| &*format!("/l{n}").leak()).collect();
    app(&mut world, 1, |app| {
        let held = [labels.as_slice(), &["/last"]].concat();
        let over = Node { role: BUTTON, ..Node::showing(SECRET, app.references(&held)) };
        let mut nodes = vec![("/over", over), ("/last", node(BUTTON, SECRET, &USABLE))];
        nodes.extend(labels.iter().map(|path| (*path, node(LABEL, "Mail", &[SHOWING]))));
        nodes
    });
    let (desktop, window) = look(&mut world);
    let last = handle_of(window.hwnd, &world.apps[0].object("/last"));
    let read = desktop.refresh(&[last], Deadline::UIA).unwrap().remove(0).unwrap();
    assert_eq!(read.name.get(), "");
}

/// A toolkit names a label by its text, one that hides it too.
#[test]
fn a_label_that_hides_its_text_has_no_name_in_any_app() {
    for toolkit in ["GTK", "gtk", "Chromium"] {
        let mut world = World::new();
        app(&mut world, 1, |_| vec![("/label", Node { role: LABEL, ..password(SECRET) })]);
        made_with(&world, Some(toolkit));
        let (desktop, window) = look(&mut world);
        let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
        let label = &tree.nodes[1];
        let again =
            desktop.refresh(std::slice::from_ref(&label.handle), Deadline::UIA).unwrap().remove(0);
        let told = [label.info.name.get().as_str(), again.as_ref().unwrap().name.get()];
        assert_eq!(told, ["", ""], "{toolkit}");
    }
}

/// What an object of another app displays is not what this one named its own after.
#[test]
fn a_label_of_another_app_proves_no_name() {
    let mut world = World::new();
    world.serve(|app| {
        let label = node(LABEL, "Mail", &[SHOWING]);
        vec![(ROOT.to_owned(), root(app, &[])), ("/label".to_owned(), label)]
    });
    let label = world.apps[0].reference("/label");
    app(&mut world, 1, |_| {
        vec![("/mail", Node { labelled_by: vec![label], ..node(TEXT, "Mail", &USABLE) })]
    });
    let (desktop, window) = look(&mut world);
    let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
    assert_eq!((tree.nodes.len(), tree.nodes[1].info.name.get().as_str()), (2, ""));
}
