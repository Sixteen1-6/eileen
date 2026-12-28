//! What has the focus in the window in front: the search for it, the names it is told under, which
//! fields count as password fields, and what a silent app does to the call.

use std::time::Duration;

use eileen_contracts::desktop::{ElementInfo, Rect, WindowRef};
use eileen_contracts::ids::Untrusted;
use eileen_desktop_linux::{Atspi, DbusError, LinuxDesktopSettings, handle_of, object_of};
use eileen_platform::{Deadline, Grounding, PlatformError, TreeLimits};
use tokio::time::Instant;

use super::{ACTIVE, FRAME, TEXT, World, app_nodes, marked, root, window};
use crate::fake::{
    App, Calls, DEFUNCT, EDITABLE, FOCUSED, MANAGES_DESCENDANTS, NO_REPLY, NOT_SUPPORTED, Node,
    READ_ONLY, ROOT, SHOWING, UNKNOWN_OBJECT, count, words,
};

/// AT-SPI2's role numbers, written out.
const CHECK_BOX: u32 = 7;
const LABEL: u32 = 29;
const LIST: u32 = 31;
const LIST_ITEM: u32 = 32;
const PANEL: u32 = 39;
const PASSWORD_TEXT: u32 = 40;
const PARAGRAPH: u32 = 73;
const ENTRY: u32 = 79;
const DOCUMENT_FRAME: u32 = 82;
const DOCUMENT_WEB: u32 = 95;
const GROUPING: u32 = 99;

/// How long the desktop server gives an app for each question of a look.
const QUICK: Deadline = Deadline::after(Duration::from_millis(500));
const LATE: PlatformError = PlatformError::DeadlineExceeded { call: "focused element" };
const LEFT_OUT: PlatformError = PlatformError::Unavailable { what: "focused element" };

/// An app whose window is in front and holds `node`, and the calls that this takes.
pub(super) fn holding(node: Node) -> (World, Calls) {
    let (mut world, calls) = (World::new(), node.calls.clone());
    world.serve(|app| {
        let front = Node { child_count: 1, children: app.references(&["/x"]), ..front() };
        let nodes = [(ROOT, root(app, &["/front"])), ("/front", front), ("/x", node)];
        nodes.map(|(path, node)| (path.to_owned(), node)).into()
    });
    (world, calls)
}

fn front() -> Node {
    window(FRAME, "Front", &[ACTIVE])
}

/// An app whose window is in front and holds the first of `nodes`, which holds the next, and so on.
fn nested(nodes: Vec<Node>) -> World {
    let mut world = World::new();
    world.serve(|app| {
        let paths = (0..nodes.len()).map(|n| format!("/n{n}"));
        let paths: Vec<_> = std::iter::once("/front".to_owned()).chain(paths).collect();
        let nodes = std::iter::once(front()).chain(nodes).enumerate().map(|(n, node)| {
            let children: Vec<_> =
                paths.get(n + 1).map(|path| app.reference(path)).into_iter().collect();
            let child_count = i32::try_from(children.len()).unwrap();
            (paths[n].clone(), Node { child_count, children, ..node })
        });
        std::iter::once((ROOT.to_owned(), root(app, &["/front"]))).chain(nodes).collect()
    });
    world
}

fn focused(mut world: World) -> Result<Option<ElementInfo>, PlatformError> {
    world.desktop(LinuxDesktopSettings::default()).focused_element(Deadline::UIA)
}

#[test]
fn the_row_with_the_focus_in_the_window_in_front_is_told() {
    let mut world = World::new();
    world.serve(|app| {
        let mut nodes = app_nodes(app, &[(false, "Behind")], None);
        nodes[1].1.children = app.references(&["/x"]);
        nodes[1].1.child_count = 1;
        nodes.push(("/x".to_owned(), marked("not this")));
        nodes
    });
    world.serve(|app| {
        let holds = |node: Node, children: &[&str]| Node {
            child_count: i32::try_from(children.len()).unwrap(),
            children: app.references(children),
            ..node
        };
        let states = words(&[SHOWING, FOCUSED]);
        let (hidden, gone) = (words(&[FOCUSED]), words(&[SHOWING, DEFUNCT]));
        let node = |role, states: &[u32]| Node { role, states: states.into(), ..Node::default() };
        let row = Node {
            name: "Inbox \u{202E}row".to_owned(),
            interfaces: vec!["org.a11y.atspi.Action".to_owned()],
            id: Some("row-\u{202E}2".to_owned()),
            ..node(LIST_ITEM, &states)
        };
        let nodes = [
            (ROOT, root(app, &["/front"])),
            // It says that it has the focus too, which counts only where nothing in it does.
            (
                "/front",
                holds(
                    window(FRAME, "Front", &[ACTIVE, FOCUSED]),
                    &["/menu", "/gone", "/mute", "/pane"],
                ),
            ),
            // What a closed menu or a page that is gone holds is not on the screen.
            ("/menu", holds(node(LIST, &words(&[])), &["/no"])),
            ("/gone", holds(node(LIST, &gone), &["/no"])),
            ("/no", node(CHECK_BOX, &hidden)),
            // Nor does it matter what does not answer beside what has the focus.
            ("/mute", Node { no_reply: true, ..Node::default() }),
            ("/pane", Node::showing("pane", app.references(&["/list"]))),
            ("/list", holds(node(LIST, &states), &["/other", "/row"])),
            ("/other", node(LIST_ITEM, &words(&[SHOWING]))),
            ("/row", row),
        ];
        nodes.map(|(path, node)| (path.to_owned(), node)).into()
    });
    let desktop = world.desktop(LinuxDesktopSettings::default());
    let front = desktop.foreground().unwrap().unwrap();
    assert_eq!(front, WindowRef { hwnd: desktop.windows(true).unwrap()[0].hwnd, ..front });
    let row = ElementInfo {
        control_type: "ListItem".to_owned(),
        name: Untrusted::new("Inbox row".to_owned()),
        automation_id: Some(Untrusted::new("row-2".to_owned())),
        rect: Rect::default(),
        patterns: vec![],
        is_password: false,
        window: front,
    };
    assert_eq!(
        desktop.focused_element(Deadline::UIA),
        Ok(Some(row)),
        "in the list that has it too"
    );
}

/// Qt Quick has every focus scope around the item with the focus say that it has it, and the plain
/// items between do not.
#[test]
fn a_password_field_is_found_deep_in_what_has_the_focus_too() {
    let scope = || Node {
        role: PANEL,
        states: words(&[SHOWING, FOCUSED]),
        ..Node::showing("page", vec![])
    };
    let plain = || Node { role: GROUPING, ..Node::showing("row", vec![]) };
    let field = || Node { role: PASSWORD_TEXT, ..marked("hunter2") };
    for nodes in [
        vec![scope(), plain(), field()],
        vec![scope(), plain(), scope(), plain(), plain(), field()],
    ] {
        let mut world = nested(nodes);
        let desktop = world.desktop(LinuxDesktopSettings::default());
        let element = desktop.focused_element(Deadline::UIA).unwrap().unwrap();
        assert_eq!((element.control_type.as_str(), element.is_password), ("Edit", true));
        let marked = desktop.selection(false, Deadline::UIA);
        assert!(matches!(marked, Err(PlatformError::Refused { .. })), "{marked:?}");
    }
    let silent = Node { no_reply: true, ..Node::default() };
    assert_eq!(focused(nested(vec![scope(), plain(), silent])), Err(LATE), "it may be the field");
    let page = focused(nested(vec![scope(), plain(), plain()])).unwrap().unwrap();
    assert_eq!((page.control_type.as_str(), page.is_password), ("Group", false), "none has it");
}

/// A folder or a log can have more rows than a search may read in all. Here every row but the one
/// with the focus is the same object, as no more than eight of each list may be asked for.
#[test]
fn a_list_of_thousands_costs_no_more_than_the_rows_up_to_the_focus() {
    let crowds = [(3_000, &[SHOWING][..]), (1_500, &[SHOWING, MANAGES_DESCENDANTS])];
    for (rows, states) in crowds {
        let (first, second) = (Calls::default(), Calls::default());
        let mut world = World::new();
        world.serve(|app| {
            let list = |name: &str, calls: &Calls| Node {
                states: words(states),
                calls: calls.clone(),
                ..Node::showing(name, vec![app.reference(&format!("/{name}")); rows])
            };
            let mut second = list("b", &second);
            second.children[3] = app.reference("/row");
            let window =
                Node { child_count: 2, children: app.references(&["/l", "/m"]), ..front() };
            let row = Node { name: "fourth".to_owned(), ..marked("") };
            let nodes = [
                (ROOT, Node { toolkit: Some("Chromium"), ..root(app, &["/front"]) }),
                ("/front", window),
                ("/l", list("a", &first)),
                ("/m", second),
                ("/a", Node::showing("a", vec![])),
                ("/b", Node::showing("b", vec![])),
                ("/row", row),
            ];
            nodes.map(|(path, node)| (path.to_owned(), node)).into()
        });
        let desktop = world.desktop(LinuxDesktopSettings::default());
        let element = desktop.focused_element(QUICK).unwrap().unwrap();
        assert_eq!(element.name.get(), "fourth", "{rows} rows");
        let reads = [&first, &second].map(|list| count(&list.index_reads));
        assert_eq!(reads, [8, 8], "{rows} rows: eight of each list, in turn");
        assert_eq!(count(&first.listings) + count(&second.listings), 0, "never all at once");
    }
}

/// What is beside a long list is read first, wherever the list comes in the window.
#[test]
fn a_long_list_before_the_field_with_the_focus_is_not_read() {
    let rows = Calls::default();
    let mut world = World::new();
    world.serve(|app| {
        let list = Node {
            calls: rows.clone(),
            ..Node::showing("log", vec![app.reference("/none"); 3_000])
        };
        let window = Node { child_count: 2, children: app.references(&["/log", "/x"]), ..front() };
        // An app from before `GetChildren`, which is read by index too.
        let pane = Node { no_get_children: true, ..Node::showing("x", app.references(&["/y"])) };
        let nodes = [
            (ROOT, root(app, &["/front"])),
            ("/front", window),
            ("/log", list),
            ("/x", Node::showing("x", app.references(&["/pane"]))),
            ("/pane", pane),
            ("/y", marked("Dear Ada")),
        ];
        nodes.map(|(path, node)| (path.to_owned(), node)).into()
    });
    assert_eq!(focused(world).unwrap().unwrap().control_type, "Edit");
    assert_eq!(count(&rows.index_reads), 8, "one turn, as the pane has to be read by index");
}

#[test]
fn an_element_is_told_under_ui_automations_names() {
    let text = "org.a11y.atspi.EditableText";
    for (role, states, interfaces, control_type, patterns) in [
        (TEXT, &[EDITABLE][..], &[text][..], "Edit", &["Text", "Value"][..]),
        (TEXT, &[EDITABLE, READ_ONLY], &[text], "Text", &["Text"]),
        (ENTRY, &[], &[], "Text", &["Text"]),
        (DOCUMENT_WEB, &[], &[], "Document", &["Text"]),
        (DOCUMENT_FRAME, &[EDITABLE], &[], "Custom", &["Text"]),
        (200, &[EDITABLE], &[], "Custom", &["Text"]),
    ] {
        let node = Node {
            role,
            // An id with nothing in it that is shown is none.
            id: Some("\u{202E}".to_owned()),
            states: words(&[&[SHOWING, FOCUSED], states].concat()),
            interfaces: interfaces.iter().map(|&name| name.to_owned()).collect(),
            ..marked("Dear Ada")
        };
        let element = focused(holding(node).0).unwrap().unwrap();
        assert_eq!(element.control_type, control_type, "role {role}, {states:?}");
        assert_eq!(element.patterns, patterns, "role {role}, {states:?}");
        assert_eq!((element.is_password, element.automation_id), (false, None), "role {role}");
    }
}

#[test]
fn what_nobody_knows_is_an_error_and_not_nothing() {
    assert_eq!(focused(holding(Node::showing("x", vec![])).0), Ok(None), "all of it was read");
    let mut none = World::new();
    none.app(&[(false, "Behind")]);
    assert_eq!(focused(none), Ok(None), "no window is in front");
    let mut itself = World::new();
    itself.serve(|app| {
        let front = window(FRAME, "Front", &[ACTIVE, FOCUSED]);
        vec![(ROOT.to_owned(), root(app, &["/front"])), ("/front".to_owned(), front)]
    });
    let window = focused(itself).unwrap().map(|window| window.control_type);
    assert_eq!(window.as_deref(), Some("Window"), "nothing in it says that it has the focus");
    let silent = Node { no_reply: true, ..Node::default() };
    assert_eq!(focused(holding(silent).0), Err(LATE), "an object did not answer");
    let unlisted = Node { child_count: 1, listing_error: Some(NO_REPLY), ..front() };
    assert_eq!(focused(holding(unlisted).0), Err(LATE), "one did not say what it holds");
    // A list that has one row fewer than it says, or whose second does not come, read by index.
    for states in [&[SHOWING, MANAGES_DESCENDANTS][..], &[SHOWING, MANAGES_DESCENDANTS, FOCUSED]] {
        let mut world = World::new();
        world.serve(|app| {
            let front = Node { child_count: 1, children: app.references(&["/x"]), ..front() };
            let list = Node { child_count: 2, ..Node::showing("list", app.references(&["/row"])) };
            let list = Node { states: words(states), ..list };
            let row = Node::showing("row", vec![]);
            let nodes =
                [(ROOT, root(app, &["/front"])), ("/front", front), ("/x", list), ("/row", row)];
            nodes.map(|(path, node)| (path.to_owned(), node)).into()
        });
        assert_eq!(focused(world), Err(LATE), "{states:?}: a row did not come");
    }
    // A web view whose page did not come: the page may have the focus in a password field.
    let view = Node { child_count: 1, listing_error: Some(NO_REPLY), ..marked("") };
    assert_eq!(focused(holding(view).0), Err(LATE), "what has the focus did not say what it holds");
    for view in [None, Some(marked(""))] {
        let mut world = World::new();
        let other = world.app(&[(false, "Other")]);
        let children = vec![world.apps[other].reference("/w0")];
        let view = view.unwrap_or_else(|| Node::showing("view", vec![]));
        world.serve(|app| {
            let front = Node { child_count: 1, children: app.references(&["/x"]), ..front() };
            let view = Node { child_count: 1, children, ..view };
            let nodes = [(ROOT, root(app, &["/front"])), ("/front", front), ("/x", view)];
            nodes.map(|(path, node)| (path.to_owned(), node)).into()
        });
        assert_eq!(focused(world), Err(LEFT_OUT), "a part of the window is another app's");
    }
}

#[tokio::test]
async fn a_search_reads_no_more_than_its_limits() {
    let a11y = eileen_dbus_linux::testing::PrivateBus::start();
    let app = App::start(&a11y).await;
    // A wide window whose twentieth child holds the focus three levels down.
    let paths: Vec<_> = (0..20).map(|n| format!("/n{n}")).collect();
    let paths: Vec<_> = paths.iter().map(String::as_str).collect();
    app.add("/front", Node::showing("front", app.references(&paths))).await;
    for path in &paths[..19] {
        app.add(path, Node::showing(path, vec![])).await;
    }
    app.tree(&[("/n19", &["/a"]), ("/a", &["/b"])]).await;
    app.add("/b", marked("here")).await;
    let (atspi, window) = (Atspi::new(&a11y.connect().await), app.object("/front"));
    let search = async |max_depth, max_nodes| {
        let found = atspi.focused(&window, TreeLimits { max_depth, max_nodes }).await;
        found.map(|found| found.map(|found| found.object))
    };
    let left_out = Err(DbusError::Unavailable { what: "focused element" });
    let field = app.object("/b");
    assert_eq!(search(3, 23).await, Ok(Some(field.clone())));
    assert_eq!(search(2, 23).await, left_out, "it is one level further down");
    assert_eq!(search(3, 22).await, left_out, "it is one object more");
    assert_eq!(search(3, 5).await, left_out, "the first level alone is more");
    // Two lists that each have room for theirs, and not for both.
    app.tree(&[("/two", &["/l", "/r"]), ("/l", &["/l1", "/l2"]), ("/r", &["/r1", "/r2"])]).await;
    app.tree(&[("/l1", &[]), ("/l2", &[]), ("/r1", &[]), ("/r2", &[])]).await;
    let search = async |max_nodes| {
        atspi.focused(&app.object("/two"), TreeLimits { max_depth: 3, max_nodes }).await
    };
    assert_eq!(search(7).await, Ok(None));
    assert_eq!(search(6).await, Err(DbusError::Unavailable { what: "focused element" }));
    // A list that answers each index with the same row takes no more of the search than others.
    let row =
        Node { child_count: 1_000, ..Node::showing("same", vec![app.reference("/l2"); 1_000]) };
    let calls = app.add("/same", row).await;
    let limits = TreeLimits { max_depth: 3, max_nodes: 9 };
    assert_eq!(atspi.focused(&app.object("/same"), limits).await.map(|_| None), left_out);
    assert_eq!(count(&calls.index_reads), 9);
    // What has the focus on the last level, and holds something there is no level left for.
    let list = Node { states: words(&[SHOWING, FOCUSED]), ..Node::showing("list", vec![]) };
    let list = Node { child_count: 1, children: app.references(&["/l1"]), ..list };
    app.add("/list", list).await;
    app.tree(&[("/top", &["/list"])]).await;
    let search = async |max_depth| {
        let limits = TreeLimits { max_depth, max_nodes: 9 };
        let found = atspi.focused(&app.object("/top"), limits).await;
        found.map(|found| found.map(|found| found.object))
    };
    assert_eq!(search(2).await, Ok(Some(app.object("/list"))));
    assert_eq!(search(1).await, left_out, "what it holds is one level further down");

    // A handle finds the element again from another connection, without anything kept.
    let handle = handle_of(7, &field);
    assert_ne!(handle, handle_of(7, &app.object("/a")));
    let again = Atspi::new(&a11y.connect().await);
    let read = again.accessible(&object_of(&handle).unwrap()).await;
    assert_eq!(read, atspi.accessible(&field).await);
}

#[test]
fn a_field_that_hides_its_text_or_does_not_say_is_a_password_field_whatever_its_role() {
    let mask = || Some("\u{25CF}".repeat(7));
    let hidden = |role| Node { role, shown: mask(), ..marked("hunter2") };
    let says = |error| Node { string_error: Some(error), ..marked("hunter2") };
    for (node, why) in [
        (hidden(TEXT), "it displays a mask"),
        (hidden(ENTRY), "a browser's"),
        (hidden(PARAGRAPH), "a role that no text field has"),
        (hidden(LABEL), "nor this"),
        (hidden(200), "nor one that nobody knows"),
        (says(NO_REPLY), "what it displays does not come"),
        (says("com.example.Busy"), "an error of the app's own"),
        (says(UNKNOWN_OBJECT), "Qt before 6.5 cannot say"),
        (says(NOT_SUPPORTED), "nor an app that says so"),
        (Node { counts: vec![Some(-1); 9], ..hidden(TEXT) }, "its count is no count"),
        (Node { counts: vec![None; 9], ..marked("hunter2") }, "its count fails"),
    ] {
        let (mut world, calls) = holding(node);
        let desktop = world.desktop(LinuxDesktopSettings::default());
        assert!(desktop.focused_element(Deadline::UIA).unwrap().unwrap().is_password, "{why}");
        let marked = desktop.selection(false, Deadline::UIA);
        assert!(matches!(marked, Err(PlatformError::Refused { .. })), "{why}: {marked:?}");
        assert_eq!(count(&calls.marked_reads), 0, "{why}: nor is its marked text's length asked");
        assert_eq!(*calls.text_reads.lock().unwrap(), [], "{why}: nor its text");
    }
    let (mut world, calls) = holding(Node { role: PASSWORD_TEXT, ..marked("hunter2") });
    let desktop = world.desktop(LinuxDesktopSettings::default());
    assert!(desktop.focused_element(Deadline::UIA).unwrap().unwrap().is_password);
    assert!(matches!(desktop.selection(true, Deadline::UIA), Err(PlatformError::Refused { .. })));
    assert_eq!(count(&calls.text_uses), 0, "its role says it: nothing is asked of its text");
}

#[test]
fn a_field_that_displays_its_text_is_no_password_field() {
    for text in ["Dear Ada", "\u{2022} milk\n\u{2022} eggs", ""] {
        let element = focused(holding(marked(text)).0).unwrap().unwrap();
        assert!(!element.is_password, "{text:?}");
    }
    let button = Node { text: None, ..marked("") };
    assert!(!focused(holding(button).0).unwrap().unwrap().is_password, "it has no text to hide");
}

#[test]
fn nothing_has_the_focus_while_the_shell_has_the_keyboard() {
    let (mut world, calls) = holding(marked("Dear Ada"));
    world.program("gnome-shell", &[(true, "Main stage")], None);
    let desktop = world.desktop(LinuxDesktopSettings::default());
    assert_eq!(desktop.focused_element(Deadline::UIA), Ok(None));
    assert_eq!(desktop.selection(false, Deadline::UIA), Ok(None));
    assert_eq!(count(&calls.role_reads), 0, "nobody looks into the window behind it");
}

#[test]
fn an_app_that_does_not_answer_ends_the_call_within_its_deadline() {
    let silent = Node { silent: true, ..marked("Dear Ada") };
    let (in_front, _) = holding(silent);
    let (mut behind, _) = holding(marked("Dear Ada"));
    behind.serve(|app| app_nodes(app, &[(false, "Hung")], Some(1)));
    for (mut world, who) in [(in_front, "in front"), (behind, "behind")] {
        let desktop = world.desktop(LinuxDesktopSettings::default());
        assert!(desktop.windows(true).is_ok(), "{who}: it answers once");
        let began = Instant::now();
        assert_eq!(desktop.focused_element(QUICK), Err(LATE), "{who}");
        assert!(began.elapsed() < QUICK.budget() * 2, "{who}: {:?}", began.elapsed());
        let began = Instant::now();
        let late = Err(PlatformError::DeadlineExceeded { call: "marked text" });
        assert_eq!(desktop.selection(false, QUICK), late, "{who}");
        assert!(began.elapsed() < QUICK.budget() * 2, "{who}: {:?}", began.elapsed());
    }
}

/// Each step answers within the deadline, and the steps of a call together do not.
#[test]
fn one_deadline_covers_every_step_of_a_call() {
    let slow = Some(QUICK.budget() * 3 / 5);
    // The windows take three fifths of it, and then what is in the window as much, or a second look
    // at the windows does.
    let world = |in_window, field: Node| {
        let mut world = World::new();
        world.serve(|app| {
            let children = app.references(&["/x"]);
            let front = Node { child_count: 1, children, slow_listing: in_window, ..front() };
            let root = Node { slow_listing: slow, ..root(app, &["/front"]) };
            let nodes = [(ROOT, root), ("/front", front), ("/x", field)];
            nodes.map(|(path, node)| (path.to_owned(), node)).into()
        });
        world
    };
    let late = Err(PlatformError::DeadlineExceeded { call: "marked text" });
    let unmarked = Node { marked: vec![], ..marked("Dear Ada") };
    let mut twice = world(slow, unmarked);
    let desktop = twice.desktop(LinuxDesktopSettings::default());
    assert_eq!(desktop.focused_element(QUICK), Err(LATE));
    assert_eq!(desktop.selection(false, QUICK), late, "nothing is marked, so it looks once");
    let mut again = world(None, marked("Dear Ada"));
    let desktop = again.desktop(LinuxDesktopSettings::default());
    assert!(desktop.focused_element(Deadline::UIA).unwrap().is_some(), "it answers in time");
    assert_eq!(desktop.selection(false, QUICK), late, "the second look is not");
}

/// The bus refuses a connection that waits for too many answers at once.
#[test]
fn no_more_than_eight_objects_are_asked_at_once() {
    let ninth = Calls::default();
    let mut world = World::new();
    world.serve(|app| {
        let paths: Vec<_> = (0..9).map(|n| format!("/n{n}")).collect();
        let children = paths.iter().map(|path| app.reference(path)).collect();
        let window = Node { child_count: 9, children, ..front() };
        let mut nodes =
            vec![(ROOT.to_owned(), root(app, &["/front"])), ("/front".to_owned(), window)];
        nodes.extend(paths.into_iter().enumerate().map(|(n, path)| {
            let calls = if n == 8 { ninth.clone() } else { Calls::default() };
            (path, Node { silent: n == 0, calls, ..Node::showing("row", vec![]) })
        }));
        nodes
    });
    let desktop = world.desktop(LinuxDesktopSettings::default());
    assert_eq!(desktop.focused_element(QUICK), Err(LATE));
    assert_eq!(count(&ninth.role_reads), 0, "the ninth waits for the first");
}
