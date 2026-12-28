//! What is inside a window: the tree, its limits and its deadline, what of it can be pressed, what a
//! field hides, and the reads of single elements after it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use eileen_contracts::desktop::{ElementInfo, Rect, WindowRef};
use eileen_contracts::ids::Untrusted;
use eileen_desktop_linux::{LinuxDesktop, LinuxDesktopSettings, handle_of};
use eileen_platform::{
    Automation, Deadline, ElementHandle, ElementState, ElementTree, Grounding, PlatformError,
    TreeLimits,
};
use tokio::time::Instant;

use super::{FRAME, TEXT, World, root, window};
use crate::fake::{
    App, CHECKED, Calls, DEFUNCT, EDITABLE, ENABLED, EXPANDABLE, EXPANDED, INDETERMINATE,
    MANAGES_DESCENDANTS, NO_REPLY, NOT_SUPPORTED, NULL, Node, PRESSED, READ_ONLY, ROOT, SELECTABLE,
    SELECTED, SENSITIVE, SHOWING, VISIBLE, count, words,
};

/// AT-SPI2's role numbers, written out.
const CHECK_BOX: u32 = 7;
const COMBO_BOX: u32 = 11;
const LABEL: u32 = 29;
const LIST: u32 = 31;
const LIST_ITEM: u32 = 32;
const PANEL: u32 = 39;
const PASSWORD_TEXT: u32 = 40;
const BUTTON: u32 = 43;
const SLIDER: u32 = 51;
const TABLE_CELL: u32 = 56;
const TOGGLE_BUTTON: u32 = 62;
const FILLER: u32 = 20;
const LINK: u32 = 88;
const IMAGE: u32 = 27;
const DOCUMENT_WEB: u32 = 95;
const ENTRY: u32 = 79;

pub(super) const LIMITS: TreeLimits = TreeLimits { max_depth: 64, max_nodes: 2_000 };
/// The states of a control that can be used, as GTK 4 gives them.
pub(super) const USABLE: [u32; 2] = [SHOWING, SENSITIVE];

const LATE: PlatformError = PlatformError::DeadlineExceeded { call: "accessible object" };
const NO_WINDOW: PlatformError = PlatformError::NotFound { what: "window" };

/// An app with one window, that holds the first `top` of `nodes`, each at its path. The first of its
/// objects is the toolkit's.
pub(super) fn app(
    world: &mut World,
    top: usize,
    nodes: impl FnOnce(&App) -> Vec<(&'static str, Node)>,
) {
    world.serve(|app| {
        let nodes = nodes(app);
        let held: Vec<_> = nodes.iter().take(top).map(|(path, _)| *path).collect();
        let held = Node::showing("", app.references(&held));
        let front = window(FRAME, "Form", &[]);
        let front = Node { child_count: held.child_count, children: held.children, ..front };
        let root = Node { toolkit: Some("GTK"), ..root(app, &["/window"]) };
        let own = [(ROOT, root), ("/window", front)];
        own.into_iter().chain(nodes).map(|(path, node)| (path.to_owned(), node)).collect()
    });
}

/// Has the first app say that it is made with `toolkit`.
pub(super) fn made_with(world: &World, toolkit: Option<&'static str>) {
    world.runtime.block_on(async {
        let app = &world.apps[0];
        let root = Node { toolkit, ..Node::showing("app", app.references(&["/window"])) };
        app.remove(ROOT).await;
        app.add(ROOT, root).await;
    });
}

/// An object of `role`. A label serves the text that it displays, which is its name.
pub(super) fn node(role: u32, name: &str, states: &[u32]) -> Node {
    let text = (role == LABEL).then(|| name.to_owned());
    Node { role, text, states: words(states), ..Node::showing(name, vec![]) }
}

fn paths(count: usize) -> Vec<&'static str> {
    (0..count).map(|n| &*format!("/n{n}").leak()).collect()
}

/// A desktop and the first window that it lists.
pub(super) fn look(world: &mut World) -> (LinuxDesktop, WindowRef) {
    let desktop = world.desktop(LinuxDesktopSettings::default());
    let first = desktop.windows(true).unwrap().remove(0);
    (desktop, WindowRef { hwnd: first.hwnd, pid: first.pid })
}

/// The tree of the window that an app has with `nodes`, all of them right in it.
fn tree_of(nodes: Vec<(&'static str, Node)>) -> ElementTree {
    let mut world = World::new();
    app(&mut world, nodes.len(), |_| nodes);
    let (desktop, window) = look(&mut world);
    desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap()
}

/// Each element of `tree` by its control type, its name and its patterns.
fn told(tree: &ElementTree) -> Vec<(&str, &str, String)> {
    let told = tree.nodes.iter().map(|node| &node.info);
    told.map(|info| (info.control_type.as_str(), info.name.get().as_str(), info.patterns.join(" ")))
        .collect()
}

fn names(tree: &ElementTree) -> Vec<&str> {
    tree.nodes.iter().map(|node| node.info.name.get().as_str()).collect()
}

#[test]
fn the_window_comes_first_and_every_element_after_the_one_it_is_in() {
    let mut world = World::new();
    app(&mut world, 2, |app| {
        let field = Node {
            id: Some("mail-field".to_owned()),
            interfaces: vec!["org.a11y.atspi.EditableText".to_owned()],
            text: Some("ada@example.org".to_owned()),
            ..node(TEXT, "Mail", &[SHOWING, SENSITIVE, EDITABLE])
        };
        let send = Node { actions: vec!["click"], ..node(BUTTON, "Send \u{202E}now", &USABLE) };
        let row = Node { role: PANEL, ..Node::showing("", app.references(&["/field"])) };
        vec![("/row", row), ("/send", send), ("/field", field)]
    });
    // Of one whose names are told as they are.
    made_with(&world, Some("Chromium"));
    let (desktop, window) = look(&mut world);
    let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
    let info = |control_type: &str, name: &str, patterns: &[&str]| ElementInfo {
        control_type: control_type.to_owned(),
        name: Untrusted::new(name.to_owned()),
        automation_id: None,
        rect: Rect::default(),
        patterns: patterns.iter().map(|&pattern| pattern.to_owned()).collect(),
        is_password: false,
        window,
    };
    let mail = Some(Untrusted::new("mail-field".to_owned()));
    let expected = [
        ("/window", None, info("Window", "Form", &[])),
        ("/row", Some(0), info("Group", "", &[])),
        ("/send", Some(0), info("Button", "Send now", &["Invoke"])),
        (
            "/field",
            Some(1),
            ElementInfo { automation_id: mail, ..info("Edit", "Mail", &["Text", "Value"]) },
        ),
    ];
    assert_eq!(tree.nodes.len(), expected.len());
    for (node, (path, parent, info)) in tree.nodes.iter().zip(expected) {
        assert_eq!(node.handle, handle_of(window.hwnd, &world.apps[0].object(path)), "{path}");
        assert_eq!((node.parent, &node.info), (parent, &info), "{path}");
    }
    assert!(!tree.truncated, "all of it was read");
    let again = desktop.tree(window.hwnd, LIMITS, Deadline::UIA);
    assert_eq!(again.as_ref(), Ok(&tree), "a second read finds the same");
    let other = world.desktop(LinuxDesktopSettings::default());
    let there = other.tree(window.hwnd, LIMITS, Deadline::UIA);
    assert_eq!(there, Ok(tree), "and so does a process that has listed nothing yet");
}

/// FNV-1a 64 of the bus name, a zero byte and the path, in 53 bits, as a listing makes a window's id.
fn id_of(app: &str, path: &str) -> i64 {
    let bytes = app.bytes().chain([0]).chain(path.bytes());
    let hash = bytes.fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    });
    i64::try_from(hash & ((1 << 53) - 1)).unwrap()
}

#[test]
fn a_window_is_read_only_while_its_app_lists_it() {
    let mut world = World::new();
    let calls = Calls::default();
    app(&mut world, 1, |_| {
        let button = Node { calls: calls.clone(), ..node(BUTTON, "New", &USABLE) };
        vec![("/new", button), ("/apart", window(FRAME, "Not listed", &[]))]
    });
    // What the shell draws, and what draws the title bars of the others.
    for program in ["gnome-shell", "mutter-x11-frames"] {
        world.program(program, &[(true, "Not a window")], None);
    }
    let (desktop, form) = look(&mut world);
    let read = |hwnd| desktop.tree(hwnd, LIMITS, Deadline::UIA);
    assert_eq!(read(form.hwnd).unwrap().nodes.len(), 2);
    let programs = world.programs.iter().map(|program| program.root().0);
    let never = programs.map(|name| id_of(&name, "/w0"));
    let apart = id_of(&world.apps[0].name(), "/apart");
    assert_eq!(id_of(&world.apps[0].name(), "/window"), form.hwnd, "that is how an id is made");
    for hwnd in never.chain([apart, 7]) {
        assert_eq!(read(hwnd), Err(NO_WINDOW), "{hwnd}");
    }
    // The window closes, and its object stays on the bus.
    let asked = count(&calls.role_reads);
    world.runtime.block_on(async {
        let listed = world.apps[0].references(&["/apart"]);
        world.apps[0].remove(ROOT).await;
        world.apps[0].add(ROOT, Node::showing("app", listed)).await;
    });
    assert_eq!(read(form.hwnd), Err(NO_WINDOW), "it is not listed any more");
    assert_eq!(count(&calls.role_reads), asked, "nothing in it was asked");
    let name = world.apps[0].object("/new");
    let gone = desktop.refresh(&[handle_of(form.hwnd, &name)], Deadline::UIA);
    assert_eq!(gone, Err(NO_WINDOW));
    world.close(0);
    assert_eq!(read(form.hwnd), Err(NO_WINDOW), "its app has quit");
}

#[test]
fn what_a_read_could_not_see_is_said() {
    let label = || node(LABEL, "Name", &[SHOWING]);
    let silent = Node { no_reply: true, ..Node::default() };
    let unlisted = Node { child_count: 1, listing_error: Some(NO_REPLY), ..label() };
    let mute = Node { silent_actions: true, actions: vec!["click"], ..node(BUTTON, "", &USABLE) };
    let long = Node { name: "a".repeat(1_001), ..label() };
    for (case, second, expected) in [
        ("all of it answers", label(), (false, 3)),
        ("an object does not answer", silent, (true, 2)),
        ("one does not say what it holds", unlisted, (true, 3)),
        ("one does not say what it can do", mute, (true, 2)),
        ("a name is cut", long, (true, 3)),
    ] {
        let tree = tree_of(vec![("/first", label()), ("/second", second)]);
        assert_eq!((tree.truncated, tree.nodes.len()), expected, "{case}");
        assert_eq!(tree.nodes[1].info.name.get(), "Name", "{case}: what answers is told");
    }
    // A page that another process puts into the window, as WebKitGTK does.
    let mut world = World::new();
    let other = world.app(&[(false, "Page")]);
    let other = world.apps[other].reference("/w0");
    app(&mut world, 1, |_| {
        vec![("/view", Node { role: PANEL, child_count: 1, children: vec![other], ..label() })]
    });
    world.roots.reverse();
    let (desktop, window) = look(&mut world);
    let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
    assert_eq!((names(&tree), tree.truncated), (vec!["Form", "Name"], true), "it is not told");
    // The limits.
    for (max_depth, max_nodes, expected) in
        [(64, 3, (false, 3)), (64, 2, (true, 2)), (1, 3, (true, 2)), (0, 3, (true, 1))]
    {
        let mut world = World::new();
        app(&mut world, 1, |app| {
            let pane = Node { role: PANEL, ..Node::showing("", app.references(&["/in"])) };
            vec![("/pane", pane), ("/in", label())]
        });
        let (desktop, window) = look(&mut world);
        let limits = TreeLimits { max_depth, max_nodes };
        let tree = desktop.tree(window.hwnd, limits, Deadline::UIA).unwrap();
        assert_eq!((tree.truncated, tree.nodes.len()), expected, "{limits:?}");
    }
}

#[test]
fn what_is_out_of_sight_is_said_of_the_window_or_the_list() {
    let hidden = || node(LABEL, "Hidden", &[]);
    let one =
        |of: Node, app: &App| Node { child_count: 1, children: app.references(&["/x"]), ..of };
    let label = node(LABEL, "Name", &[SHOWING]);
    let tree = tree_of(vec![("/a", label.clone()), ("/b", node(LIST, "Files", &[SHOWING]))]);
    let list = ("List", "Files", "ItemContainer".to_owned());
    let window = |patterns: &str| ("Window", "Form", patterns.to_owned());
    assert_eq!(told(&tree), [window(""), ("Text", "Name", "Text".to_owned()), list]);
    let tree = tree_of(vec![("/a", label), ("/b", hidden())]);
    assert_eq!(told(&tree), [window("ItemContainer"), ("Text", "Name", "Text".to_owned())]);
    let mut world = World::new();
    app(&mut world, 1, |app| {
        vec![
            ("/menu", one(node(33, "File", &[VISIBLE]), app)),
            ("/x", node(35, "Quit", &[VISIBLE])),
        ]
    });
    let (desktop, shown) = look(&mut world);
    let tree = desktop.tree(shown.hwnd, LIMITS, Deadline::UIA).unwrap();
    let menu = ("Menu", "File", String::new());
    assert_eq!(told(&tree), [window("ItemContainer"), menu], "a closed menu");
    assert!(!tree.truncated, "nothing that is on the screen is left out");
}

/// An app of which one object never answers, with more time for each question than the read has.
#[test]
fn what_was_read_is_told_before_the_deadline() {
    let last = Calls::default();
    let mut world = World::new();
    app(&mut world, 9, |_| {
        let mut nodes: Vec<_> = ["/a", "/b", "/c", "/d", "/e", "/f", "/g", "/h", "/i"]
            .into_iter()
            .map(|path| (path, node(LABEL, path, &[SHOWING])))
            .collect();
        nodes[0].1.silent = true;
        nodes[8].1.calls = last.clone();
        nodes
    });
    let deadline = Deadline::after(Duration::from_secs(1));
    let settings = LinuxDesktopSettings { patience: Duration::from_secs(9), ..Default::default() };
    let desktop = world.desktop(settings);
    let hwnd = desktop.windows(true).unwrap()[0].hwnd;
    let began = Instant::now();
    let tree = desktop.tree(hwnd, LIMITS, deadline).unwrap();
    assert!(began.elapsed() < deadline.budget(), "{:?}", began.elapsed());
    assert_eq!(names(&tree), ["Form", "/b", "/c", "/d", "/e", "/f", "/g", "/h"]);
    assert!(tree.truncated, "two are missing");
    assert_eq!(count(&last.role_reads), 0, "the ninth waits for the first, eight at a time");

    let mut hung = World::new();
    hung.serve(|app| super::app_nodes(app, &[(false, "Hung")], Some(1)));
    let (desktop, window) = look(&mut hung);
    let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA);
    assert_eq!(tree, Err(LATE), "a window whose app says nothing is no empty one");
}

/// What an app is like, a control's role, states and actions, and the patterns that it has.
type Offer = (&'static str, u32, &'static [u32], &'static [&'static str], &'static str);

#[test]
fn a_control_can_be_pressed_only_by_an_action_that_a_toolkit_names() {
    let sure = &[SHOWING, SENSITIVE, ENABLED][..];
    let rows: [Offer; 17] = [
        (
            "GTK 4's button, which never says that it is enabled",
            BUTTON,
            &USABLE,
            &["click"],
            "Invoke",
        ),
        ("GTK 3's combo box", COMBO_BOX, sure, &["press"], "Invoke"),
        ("Qt's check box", CHECK_BOX, sure, &["Toggle", "Press", "SetFocus"], "Toggle Invoke"),
        ("Qt's menu button", 129, sure, &["ShowMenu", "SetFocus"], "ExpandCollapse"),
        ("Chromium's link", LINK, sure, &["jump", "showContextMenu"], "Invoke"),
        ("Firefox's ticked box", CHECK_BOX, sure, &["uncheck"], "Toggle"),
        ("two names for one press", BUTTON, sure, &["press", "click"], "Invoke"),
        ("GTK 4's row", LIST_ITEM, sure, &["listitem.select", "listitem.scroll-to"], ""),
        ("a name nobody knows", BUTTON, sure, &["delete", "Click", "clickAncestor"], ""),
        ("an action without a name before one", BUTTON, sure, &["", "click"], "Invoke"),
        (
            "a press after eight others",
            BUTTON,
            sure,
            &["x", "x", "x", "x", "x", "x", "x", "x", "click"],
            "",
        ),
        ("greyed out", BUTTON, &[SHOWING], &["click"], ""),
        ("scrolled away", BUTTON, &[VISIBLE, SENSITIVE], &["click"], ""),
        ("a field, where it is Enter", TEXT, &[SHOWING, SENSITIVE, EDITABLE], &["activate"], ""),
        ("a password field", PASSWORD_TEXT, &USABLE, &["activate"], ""),
        ("a page", DOCUMENT_WEB, sure, &["click"], ""),
        ("a window", 69, sure, &["window.close", "activate"], ""),
    ];
    let mut world = World::new();
    let calls: Vec<_> = rows.iter().map(|_| Calls::default()).collect();
    let paths = paths(rows.len());
    app(&mut world, rows.len(), |_| {
        let nodes = rows.iter().zip(&calls).map(|((_, role, states, actions, _), calls)| Node {
            actions: actions.to_vec(),
            calls: calls.clone(),
            ..node(*role, "", states)
        });
        paths.iter().copied().zip(nodes).collect()
    });
    let (desktop, window) = look(&mut world);
    let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
    for ((case, .., patterns), node) in rows.iter().zip(&tree.nodes[1..]) {
        assert_eq!(node.info.patterns.join(" "), *patterns, "{case}");
    }
    let asked: Vec<_> = calls.iter().map(|calls| count(&calls.action_names)).collect();
    assert_eq!(asked[10..], [8, 0, 0, 0, 0, 0, 0], "eight names at most, and none in vain");
}

/// The words that a password field holds, and what a GTK 4 app makes of them for what it is in.
const HIDDEN: &str = "hunter2 correct horse";

pub(super) fn password(name: &str) -> Node {
    Node {
        text: Some(HIDDEN.to_owned()),
        shown: Some("\u{25CF}".repeat(HIDDEN.len())),
        ..node(TEXT, name, &[SHOWING, SENSITIVE, EDITABLE])
    }
}

#[test]
fn what_a_field_hides_is_nowhere_in_a_tree() {
    let dots = "\u{2022}".repeat(HIDDEN.len());
    let mut world = World::new();
    app(&mut world, 5, |app| {
        let holds = |role, name: &str, child: &str| Node {
            role,
            ..Node::showing(name, app.references(&[child]))
        };
        let by_role = Node { text: Some(HIDDEN.to_owned()), ..node(PASSWORD_TEXT, "Pin", &USABLE) };
        let unsure = Node { string_error: Some(NOT_SUPPORTED), ..password("Old") };
        vec![
            // GTK 4 gives a cell the text of the field in it, however far down.
            ("/cell", holds(TABLE_CELL, &format!("Account {HIDDEN}"), "/filler")),
            ("/pin", by_role),
            ("/label", Node { role: LABEL, name: HIDDEN.to_owned(), ..password("") }),
            ("/dots", holds(PANEL, &format!("Sign in {dots}"), "/old")),
            // Not all that is in it can be read, so it may be such a field.
            ("/unread", Node { listing_error: Some(NO_REPLY), ..holds(BUTTON, HIDDEN, "/x") }),
            ("/filler", holds(FILLER, HIDDEN, "/field")),
            ("/old", unsure),
            // What a toolkit gives the parts of a field, it takes from the field.
            (
                "/field",
                Node {
                    child_count: 1,
                    children: app.references(&["/part"]),
                    ..password("Password")
                },
            ),
            ("/part", Node { text: Some(HIDDEN.to_owned()), ..holds(LABEL, HIDDEN, "/line") }),
            ("/line", holds(PANEL, HIDDEN, "/run")),
            ("/run", Node { value: Some(2.0), ..node(LABEL, HIDDEN, &[SHOWING]) }),
        ]
    });
    let (desktop, window) = look(&mut world);
    let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
    let is_password: Vec<_> = tree.nodes.iter().map(|node| node.info.is_password).collect();
    assert_eq!(
        names(&tree),
        ["Form", "Password", "", "", "Sign in \u{2022}", "", "", "Old", "Password", "", "", ""],
        "a field keeps its author's word unless its role tells nothing of that, the cell goes by what is \
         told in it, and dots tell no length"
    );
    assert_eq!(
        is_password,
        [false, false, true, true, false, false, false, true, true, false, false, false],
        "one that does not say whether it hides its text counts too"
    );
    let handles: Vec<_> = tree.nodes.iter().map(|node| node.handle.clone()).collect();
    let again = desktop.refresh(&handles, Deadline::UIA).unwrap();
    let states = desktop.states(&handles, 100, Deadline::UIA).unwrap();
    assert!(!format!("{tree:?} {states:?}").contains("hunter2"));
    let alone: Vec<_> = again.iter().map(|info| info.as_ref().unwrap().name.get()).collect();
    assert_eq!(alone, names(&tree), "and each is told so by itself");
    assert!(states.iter().flatten().all(|state| state.value.is_none()), "{states:?}");
}

/// An object of a GTK 4 app: its path, what it is like, its role, its states, its name, its children,
/// and whether the name is told.
type Named =
    (&'static str, &'static str, u32, &'static [u32], &'static str, &'static [&'static str], bool);

const OPENS: [u32; 3] = [SHOWING, SENSITIVE, EXPANDABLE];
/// Each before what is in it. The field's text is 1234, and where nothing in the row says that there is
/// a field, it is in a presentational widget.
const NAMED: [Named; 32] = [
    ("/a", "an expander over a field nobody lists", BUTTON, &OPENS, "Pin 1234", &["/pin"], false),
    ("/pin", "its label", LABEL, &USABLE, "Pin", &[], true),
    ("/b", "an expander that lists nothing", BUTTON, &OPENS, "1234", &[], false),
    ("/c", "one that is only its label", BUTTON, &OPENS, "Pin", &["/pin2"], true),
    ("/pin2", "its label", LABEL, &USABLE, "Pin", &[], true),
    ("/d", "the same text once more", BUTTON, &USABLE, "1 1", &["/one"], false),
    ("/one", "its label", LABEL, &USABLE, "1", &[], true),
    ("/e", "a cell of two", TABLE_CELL, &USABLE, "Ada Lovelace  now", &["/ada", "/now"], true),
    ("/ada", "a box, which has no name", PANEL, &USABLE, "", &["/lady"], true),
    ("/now", "the second", LABEL, &USABLE, "now", &[], true),
    ("/lady", "the first", LABEL, &USABLE, "Ada\nLovelace", &[], true),
    ("/f", "a cell that lists nothing", TABLE_CELL, &USABLE, "1234", &[], false),
    ("/g", "what holds one that is not told", TABLE_CELL, &USABLE, "Pin", &["/odd"], true),
    ("/odd", "that one", FILLER, &USABLE, "1234", &["/pin3"], false),
    ("/pin3", "its label", LABEL, &USABLE, "Pin", &[], true),
    ("/h", "a button with a tooltip", BUTTON, &USABLE, "Close", &["/icon"], false),
    ("/icon", "its icon", IMAGE, &USABLE, "", &[], true),
    ("/i", "a menu button beside a field", BUTTON, &OPENS, "1234", &["/arrow", "/popover"], false),
    ("/arrow", "the button in it, named as it is", TOGGLE_BUTTON, &USABLE, "1234", &[], false),
    ("/popover", "its popover", PANEL, &USABLE, "", &["/hidden"], true),
    ("/k", "one over a field nobody lists", BUTTON, &OPENS, "1234", &["/a3", "/p3"], false),
    ("/a3", "the button in it", TOGGLE_BUTTON, &USABLE, "1234", &[], false),
    ("/p3", "its popover", PANEL, &USABLE, "", &[], true),
    ("/j", "a menu button with a tooltip", BUTTON, &USABLE, "Menu", &["/arrow2"], false),
    ("/arrow2", "the button in it", TOGGLE_BUTTON, &USABLE, "Menu", &["/icon2"], false),
    ("/icon2", "its icon", IMAGE, &USABLE, "", &[], true),
    ("/hidden", "the field", PASSWORD_TEXT, &USABLE, "", &[], true),
    ("/cell", "a cell with a field", TABLE_CELL, &USABLE, "Show 1234", &["/show", "/by"], false),
    ("/show", "a button beside the field", BUTTON, &USABLE, "Show", &[], false),
    ("/by", "the field", PASSWORD_TEXT, &USABLE, "", &[], true),
    ("/link", "a label with a link in it", LABEL, &USABLE, "Read the terms", &["/terms"], true),
    ("/terms", "the link", LINK, &USABLE, "terms", &[], false),
];

/// GTK 4 leaves a presentational widget out of the children of what it is in, with all that is in it,
/// and not out of its name.
#[test]
fn a_gtk_name_is_told_only_if_it_is_made_of_what_was_read() {
    let is_in_another = |path: &str| NAMED.iter().any(|(.., held, _)| held.contains(&path));
    // The window holds those that are in no other.
    let (within, mut rows): (Vec<_>, Vec<_>) = NAMED.iter().partition(|row| is_in_another(row.0));
    let top = rows.len();
    rows.extend(within);
    let mut world = World::new();
    app(&mut world, top, |app| {
        let nodes = rows.iter().map(|&&(path, _, role, states, name, held, _)| {
            // A label serves the text that it displays.
            let text = (role == LABEL).then(|| name.to_owned());
            let held = Node::showing(name, app.references(held));
            (path, Node { role, states: words(states), text, ..held })
        });
        nodes.collect()
    });
    let (desktop, window) = look(&mut world);
    let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
    assert!(!tree.truncated, "nothing says that something is missing");
    for (path, case, _, _, name, _, is_told) in NAMED {
        let name = if is_told { name } else { "" };
        let handle = handle_of(window.hwnd, &world.apps[0].object(path));
        let told = tree.nodes.iter().find(|node| node.handle == handle).unwrap();
        assert_eq!(*told.info.name.get(), name, "{path}: {case}");
        let again = desktop.refresh(&[handle], Deadline::UIA).unwrap().remove(0).unwrap();
        assert_eq!(*again.name.get(), name, "{path}: {case}, by itself");
    }
}

/// GTK 4 can name an object after any other (`labelled-by`), with what that holds. The button of
/// libadwaita's `AdwSplitButton` goes by the whole of it, its open popover included.
#[test]
fn a_gtk_name_that_is_anothers_is_told_only_if_that_is_a_label() {
    // Its path, its role, its name, what it is named after, and whether the name is told.
    type After = (&'static str, u32, &'static str, &'static [&'static str], bool);
    const NAMES: [After; 12] = [
        ("/action", BUTTON, "1234", &["/split"], false),
        ("/save", BUTTON, "Save", &["/split"], true),
        ("/mail", ENTRY, "Mail", &["/label"], true),
        ("/second", ENTRY, "Mail 1234", &["/label", "/shown"], false),
        ("/lost", ENTRY, "1234", &["/nowhere"], false),
        ("/many", ENTRY, "Mail Mail Mail Mail Mail", &["/label"; 5], false),
        ("/inner", ENTRY, "1234", &["/split"], false),
        ("/cell", TABLE_CELL, "1234", &[], false),
        ("/choice", COMBO_BOX, "1234", &["/split"], false),
        ("/arrow", TOGGLE_BUTTON, "1234", &[], false),
        ("/toggle", TOGGLE_BUTTON, "1234", &["/split"], false),
        ("/third", ENTRY, "Ada", &["/typed"], false),
    ];
    let label = |name: &str| Node { text: Some(name.to_owned()), ..node(LABEL, name, &[SHOWING]) };
    let serve = |world: &mut World| {
        app(world, 11, |app| {
            let of = |path: &'static str, held: &[&str]| {
                let (_, role, name, after, _) =
                    NAMES.into_iter().find(|row| row.0 == path).unwrap();
                let labelled_by = app.references(after);
                let held = Node::showing(name, app.references(held));
                (path, Node { role, states: words(&USABLE), labelled_by, ..held })
            };
            let split = Node::showing("", app.references(&["/action", "/save", "/field"]));
            vec![
                ("/split", Node { role: PANEL, ..split }),
                ("/label", label("Mail")),
                of("/mail", &[]),
                of("/second", &[]),
                of("/lost", &[]),
                of("/many", &[]),
                of("/cell", &["/inner"]),
                of("/choice", &["/arrow"]),
                of("/toggle", &[]),
                of("/third", &[]),
                ("/typed", Node { text: Some("Ada".to_owned()), ..node(TEXT, "", &USABLE) }),
                of("/action", &[]),
                of("/save", &["/words"]),
                ("/words", label("Save")),
                ("/field", node(PASSWORD_TEXT, "", &USABLE)),
                // A label that hides its text, and is none of the window's.
                ("/shown", Node { role: LABEL, ..password("1234") }),
                of("/inner", &[]),
                of("/arrow", &[]),
            ]
        });
    };
    for toolkit in ["GTK", "Chromium"] {
        let mut world = World::new();
        serve(&mut world);
        made_with(&world, Some(toolkit));
        let (desktop, window) = look(&mut world);
        let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
        assert!(!tree.truncated, "nothing is missing");
        for (path, _, name, _, is_told) in NAMES {
            let name = if is_told || toolkit != "GTK" { name } else { "" };
            let handle = handle_of(window.hwnd, &world.apps[0].object(path));
            let told = tree.nodes.iter().find(|node| node.handle == handle).unwrap();
            assert_eq!(*told.info.name.get(), name, "{toolkit}: {path}");
            let again = desktop.refresh(&[handle], Deadline::UIA).unwrap().remove(0).unwrap();
            assert_eq!(*again.name.get(), name, "{toolkit}: {path}, by itself");
        }
    }
    // What an app does not say of a name is not taken for harmless.
    for (error, expected) in [(NOT_SUPPORTED, Ok("")), (NO_REPLY, Err(LATE))] {
        let mut world = World::new();
        app(&mut world, 1, |_| {
            vec![("/mail", Node { relation_error: Some(error), ..node(ENTRY, "Mail", &USABLE) })]
        });
        let (desktop, window) = look(&mut world);
        let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
        assert_eq!(tree.truncated, expected.is_err(), "{error}");
        assert_eq!(names(&tree)[1..], expected.clone().into_iter().collect::<Vec<_>>(), "{error}");
        let handle = handle_of(window.hwnd, &world.apps[0].object("/mail"));
        let again = desktop.refresh(&[handle], Deadline::UIA);
        let again = again.map(|found| found[0].as_ref().unwrap().name.get().clone());
        assert_eq!(again, expected.map(str::to_owned), "{error}, by itself");
    }
}

/// What a button says that it holds and is not told can have been a field, which is gone by now, and
/// one beside its icon need not be listed.
#[test]
fn a_gtk_button_with_something_in_it_that_is_not_told_has_no_name() {
    let image = |states: &[u32]| node(IMAGE, "", states);
    for (case, count, is_listed, is_by_index, child) in [
        ("its icon", 1, true, false, image(&[SHOWING])),
        ("one that is gone", 1, true, false, image(&[SHOWING, DEFUNCT])),
        ("one that is not shown", 1, true, false, image(&[])),
        ("one that is not listed", 1, false, false, image(&[])),
        ("one that is null", 1, false, true, image(&[])),
    ] {
        let mut world = World::new();
        app(&mut world, 1, |app| {
            let mut states = USABLE.to_vec();
            let mut children = if is_listed { app.references(&["/x"]) } else { vec![] };
            if is_by_index {
                states.push(MANAGES_DESCENDANTS);
                children.push((String::new(), NULL.try_into().unwrap()));
            }
            let buy = Node { child_count: count, children, ..node(BUTTON, "Buy", &states) };
            vec![("/buy", buy), ("/x", child)]
        });
        let (desktop, window) = look(&mut world);
        let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
        assert_eq!(names(&tree)[1], "", "{case}");
        let handle = tree.nodes[1].handle.clone();
        let again = desktop.refresh(&[handle], Deadline::UIA).unwrap().remove(0).unwrap();
        assert_eq!(*again.name.get(), "", "{case}, by itself");
    }
}

/// Only GTK 4's names come from the field's own text, and a list of thousands is never read whole.
#[test]
fn a_name_is_kept_where_no_field_can_have_given_it() {
    for (toolkit, expected) in
        [(Some("Chromium"), "Buy"), (Some("gtk"), "Buy"), (Some("GTK"), ""), (None, "")]
    {
        let mut world = World::new();
        app(&mut world, 1, |app| {
            let button = node(BUTTON, "Buy", &USABLE);
            let silent = Node { silent: true, ..node(LABEL, "Buy", &[SHOWING]) };
            let held = Node { child_count: 1, children: app.references(&["/x"]), ..button };
            vec![("/buy", held), ("/x", silent)]
        });
        made_with(&world, toolkit);
        let patience = Duration::from_secs(9);
        let desktop = world.desktop(LinuxDesktopSettings { patience, ..Default::default() });
        let hwnd = desktop.windows(true).unwrap()[0].hwnd;
        for limits in [TreeLimits { max_depth: 1, ..LIMITS }, TreeLimits { max_nodes: 2, ..LIMITS }]
        {
            let tree = desktop.tree(hwnd, limits, Deadline::UIA).unwrap();
            assert_eq!(names(&tree), ["Form", expected], "{toolkit:?}, not entered: {limits:?}");
        }
        let tree = desktop.tree(hwnd, LIMITS, Deadline::after(Duration::from_secs(1))).unwrap();
        assert_eq!(names(&tree), ["Form", expected], "{toolkit:?}, whose time was up in it");
    }
}

#[test]
fn elements_are_read_again_as_they_are_now() {
    let changed = Arc::new(AtomicBool::new(false));
    let mut world = World::new();
    app(&mut world, 4, |app| {
        let later = |name: &str, states: &[u32]| {
            Some((Arc::clone(&changed), name.to_owned(), words(states)))
        };
        let button = |name: &str| Node { actions: vec!["click"], ..node(BUTTON, name, &USABLE) };
        vec![
            ("/send", Node { later: later("Delete", &USABLE), ..button("Send") }),
            ("/hidden", Node { later: later("Next", &[SENSITIVE]), ..button("Next") }),
            ("/gone", button("Gone")),
            ("/ok", Node { child_count: 1, children: app.references(&["/label"]), ..button("OK") }),
            ("/label", node(LABEL, "OK", &[SHOWING])),
        ]
    });
    // Of one whose buttons say their own names.
    made_with(&world, Some("gtk"));
    let (desktop, window) = look(&mut world);
    let tree = desktop.tree(window.hwnd, LIMITS, Deadline::UIA).unwrap();
    let nodes = &tree.nodes[..5];
    let handles: Vec<_> = nodes.iter().map(|node| node.handle.clone()).collect();
    let told: Vec<_> = nodes.iter().map(|node| Some(node.info.clone())).collect();
    assert_eq!(desktop.refresh(&handles, Deadline::UIA), Ok(told.clone()), "as the tree told them");
    changed.store(true, Ordering::SeqCst);
    world.runtime.block_on(world.apps[0].remove("/gone"));
    let turned: Vec<_> = handles.iter().rev().cloned().collect();
    let again = desktop.refresh(&turned, Deadline::UIA).unwrap();
    let delete =
        ElementInfo { name: Untrusted::new("Delete".to_owned()), ..told[1].clone().unwrap() };
    let window_now = told[0].clone();
    assert_eq!(again, [told[4].clone(), None, None, Some(delete), window_now], "in their order");
    let states = desktop.states(&turned, 10, Deadline::UIA).unwrap();
    assert_eq!(
        states.iter().map(Option::is_some).collect::<Vec<_>>(),
        [true, false, false, true, true]
    );
    assert_eq!(desktop.refresh(&[], Deadline::UIA), Ok(vec![]));
}

#[test]
fn an_element_that_is_gone_and_one_that_does_not_answer_are_told_apart() {
    let mut world = World::new();
    app(&mut world, 6, |app| {
        let text = |name: &str| Node {
            text: Some("Dear Ada,".to_owned()),
            ..node(LABEL, name, &[SHOWING])
        };
        let silent =
            Node { silent_actions: true, actions: vec!["click"], ..node(BUTTON, "", &USABLE) };
        vec![
            ("/ok", node(LABEL, "OK", &[SHOWING])),
            ("/hung", Node { no_reply: true, ..Node::default() }),
            ("/half", silent),
            ("/idless", Node { id_silent: true, ..node(LABEL, "", &[SHOWING]) }),
            ("/row", Node { role: PANEL, ..Node::showing("", app.references(&["/send"])) }),
            ("/orphan", Node { orphan: true, ..text("Orphan") }),
            ("/send", text("Send")),
        ]
    });
    let other = world.app(&[(false, "Other")]);
    let other = world.apps[other].object("/w0");
    let (desktop, window) = look(&mut world);
    let of = |path: &str| handle_of(window.hwnd, &world.apps[0].object(path));
    let refresh = |handles: &[ElementHandle]| desktop.refresh(handles, Deadline::UIA);
    let found = refresh(&[of("/ok"), of("/never")]).unwrap();
    assert_eq!(found.iter().map(Option::is_some).collect::<Vec<_>>(), [true, false]);
    // What an element is in can go before it, or not be said. That it is in no field is then unknown.
    world.runtime.block_on(world.apps[0].remove("/row"));
    for path in ["/send", "/orphan"] {
        let found = refresh(&[of("/ok"), of(path)]).unwrap();
        let names = found.iter().map(|info| info.as_ref().unwrap().name.get().as_str());
        assert_eq!(names.collect::<Vec<_>>(), ["OK", ""], "{path}");
        let states = desktop.states(&[of(path)], 10, Deadline::UIA).unwrap();
        assert_eq!(states[0].as_ref().unwrap().value, None, "{path}");
    }
    for path in ["/hung", "/half", "/idless"] {
        assert_eq!(refresh(&[of("/ok"), of(path)]), Err(LATE), "{path}");
    }
    assert_eq!(desktop.states(&[of("/hung")], 10, Deadline::UIA), Err(LATE));
    let foreign =
        [handle_of(window.hwnd, &other), ElementHandle { hwnd: window.hwnd, runtime_id: vec![1] }];
    for handle in foreign {
        let refused = refresh(&[handle]);
        assert!(matches!(refused, Err(PlatformError::Invalid { .. })), "{refused:?}");
    }
    let nowhere = ElementHandle { hwnd: 7, ..of("/ok") };
    assert_eq!(refresh(&[nowhere]), Err(NO_WINDOW));

    let mut hung = World::new();
    hung.serve(|app| super::app_nodes(app, &[(false, "Hung")], Some(1)));
    let (desktop, window) = look(&mut hung);
    let handle = handle_of(window.hwnd, &hung.apps[0].object("/w0"));
    assert_eq!(desktop.refresh(&[handle], Deadline::UIA), Err(LATE), "its app is still there");
}

#[test]
fn how_an_element_stands_is_told_by_its_states() {
    let state = |value: Option<&str>, is_disabled, is_on, is_open| ElementState {
        value: value.map(|value| Untrusted::new(value.to_owned())),
        is_disabled,
        is_on,
        is_open,
    };
    let field =
        |states: &[u32]| Node { text: Some("Dear Ada,".to_owned()), ..node(TEXT, "", states) };
    let on = |role, states: &[u32]| node(role, "", &[&USABLE, states].concat());
    let rows = [
        (field(&[SHOWING, SENSITIVE, EDITABLE]), state(Some("Dear"), false, None, None)),
        (field(&[SHOWING, READ_ONLY]), state(Some("Dear"), false, None, None)),
        (password("Password"), state(None, false, None, None)),
        // It was hidden while its text was read.
        (Node { held: Some(HIDDEN), ..field(&[SHOWING]) }, state(None, true, None, None)),
        (Node { value: Some(1.0), ..on(PASSWORD_TEXT, &[]) }, state(None, false, None, None)),
        (Node { value: Some(0.5), ..on(SLIDER, &[]) }, state(Some("0.5"), false, None, None)),
        (node(BUTTON, "", &[SHOWING]), state(None, true, None, None)),
        (on(CHECK_BOX, &[CHECKED]), state(None, false, Some(true), None)),
        (on(CHECK_BOX, &[]), state(None, false, Some(false), None)),
        (on(CHECK_BOX, &[INDETERMINATE]), state(None, false, None, None)),
        (on(TOGGLE_BUTTON, &[PRESSED]), state(None, false, Some(true), None)),
        (on(LIST_ITEM, &[SELECTABLE]), state(None, false, Some(false), None)),
        (on(LIST_ITEM, &[SELECTABLE, SELECTED]), state(None, false, Some(true), None)),
        (on(129, &[EXPANDABLE]), state(None, false, None, Some(false))),
        (on(129, &[EXPANDABLE, EXPANDED]), state(None, false, None, Some(true))),
    ];
    let mut world = World::new();
    let paths = paths(rows.len());
    let (nodes, expected): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
    app(&mut world, paths.len(), |_| paths.iter().copied().zip(nodes).collect());
    let (desktop, window) = look(&mut world);
    let of = |path: &&str| handle_of(window.hwnd, &world.apps[0].object(path));
    let handles: Vec<_> = paths.iter().map(of).collect();
    let states = desktop.states(&handles, 4, Deadline::UIA).unwrap();
    for ((path, state), expected) in paths.iter().zip(states).zip(expected) {
        assert_eq!(state, Some(expected), "{path}");
    }
}
