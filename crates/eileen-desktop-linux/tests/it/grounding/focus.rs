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
    App, Calls, DEFUNCT, EDITABLE, FOCUSED, NO_REPLY, NOT_SUPPORTED, Node, READ_ONLY, ROOT,
    SHOWING, UNKNOWN_OBJECT, count, words,
};

/// AT-SPI2's role numbers, written out.
const CHECK_BOX: u32 = 7;
const LABEL: u32 = 29;
const LIST: u32 = 31;
const LIST_ITEM: u32 = 32;
const PASSWORD_TEXT: u32 = 40;
const PARAGRAPH: u32 = 73;
const ENTRY: u32 = 79;
const DOCUMENT_FRAME: u32 = 82;
const DOCUMENT_WEB: u32 = 95;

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
