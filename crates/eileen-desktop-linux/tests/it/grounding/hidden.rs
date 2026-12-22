//! The focused field and its selection when the field's role does not say that it hides its text,
//! as a libadwaita password row's does not: which fields are `is_password`, which are asked, and
//! what a question that fails or comes late does. The rule itself is `text`'s, on the client, and
//! the role's part is `a_focused_password_field_says_so_and_its_selection_is_never_read`.

use std::time::Duration;

use eileen_desktop_linux::LinuxDesktopSettings;
use eileen_platform::{Deadline, Grounding, PlatformError};

use super::{
    ACTIVE, FRAME, LIST_ITEM, PASSWORD_TEXT, TEXT, World, focused, root, settings, window,
};
use crate::fake::{FOCUSED, NO_REPLY, NOT_SUPPORTED, Node, SHOWING, UNKNOWN_OBJECT, count, words};

/// AT-SPI2's role number of a one-line field in a browser.
const ENTRY: u32 = 79;
/// AT-SPI2's role number of a paragraph of a page.
const PARAGRAPH: u32 = 73;

/// A field of `role` that holds `text`, all of it selected, and displays it.
fn field(role: u32, text: &str) -> Node {
    let whole = i32::try_from(text.chars().count()).unwrap();
    let selections = if whole == 0 { vec![] } else { vec![(0, whole)] };
    Node { role, text: Some(text.to_owned()), selections, ..Node::default() }
}

/// A password in a field of `role` that displays a mask for it.
fn hidden(role: u32) -> Node {
    Node { shown: Some("\u{25CF}".repeat(7)), ..field(role, "hunter2") }
}

/// Whether `field`, focused, is `is_password`.
fn is_password(field: Node) -> bool {
    let (mut world, _calls) = focused(field);
    let element = world.desktop(settings()).focused_element(Deadline::UIA).unwrap();
    element.expect("the focused field").is_password
}

#[test]
fn a_focused_field_that_hides_its_text_is_a_password_field_whatever_its_role() {
    for role in [TEXT, ENTRY] {
        let (mut world, calls) = focused(hidden(role));
        let desktop = world.desktop(settings());
        let element = desktop.focused_element(Deadline::UIA).unwrap().unwrap();
        assert!(element.is_password, "role {role}: it displays a mask for what it holds");
        let selection = desktop.selection(false, Deadline::UIA);
        assert_eq!(selection, Ok(None), "role {role}: its selection refused");
        assert_eq!(
            desktop.selection(true, Deadline::UIA),
            Err(PlatformError::Unavailable { what: "clipboard" }),
            "role {role}: and the clipboard, allowed, not read yet"
        );
        assert_eq!(*calls.text_reads.lock().unwrap(), [], "role {role}: its text never asked for");
    }
}

#[test]
fn a_focused_field_that_displays_its_text_is_no_password_field() {
    let unserved = |error| Node { string_error: Some(error), ..field(TEXT, "hello") };
    for (field, what) in [
        (field(TEXT, "Dear Ada"), "it displays what it holds, as a password row shown does"),
        (field(TEXT, "\u{2022} milk\n\u{2022} eggs"), "a visible text that starts with a bullet"),
        (field(ENTRY, "eileen"), "a browser's field"),
        (field(TEXT, ""), "an empty field, which displays no mask either"),
        (unserved(UNKNOWN_OBJECT), "Qt before 6.5 does not say what it displays"),
        (unserved(NOT_SUPPORTED), "nor does an app that says so"),
        (Node { counts: vec![Some(-1)], ..field(TEXT, "hello") }, "a count that is not known"),
    ] {
        assert!(!is_password(field), "{what}");
    }
    let (mut world, _calls) = focused(field(TEXT, "\u{2022} milk"));
    let selection = world.desktop(settings()).selection(false, Deadline::UIA).unwrap();
    let selected = selection.as_ref().map(|selection| selection.text.get().as_str());
    assert_eq!(selected, Some("\u{2022} milk"), "and its selection is read");
}

#[test]
fn only_the_focused_text_field_is_asked_whether_it_hides_its_text() {
    let mut world = World::new();
    let (other, focused_field) = (field(TEXT, "elsewhere"), field(TEXT, "here"));
    let (other_calls, calls) = (other.calls.clone(), focused_field.calls.clone());
    world.app(|app| {
        let front = window(FRAME, "Front", &[ACTIVE], app.references(&["/other", "/field"]));
        let states = words(&[SHOWING, FOCUSED]);
        vec![
            root(app, &["/front"]),
            ("/front", front),
            ("/other", other),
            ("/field", Node { states, ..focused_field }),
        ]
    });
    let desktop = world.desktop(settings());
    assert!(desktop.focused_element(Deadline::UIA).unwrap().is_some(), "the field is found");
    assert_eq!(count(&other_calls.text_uses), 0, "the walk asks nothing of a field it passes");
    assert_eq!(count(&calls.text_uses), 3, "its count and its first two characters as displayed");
    for (role, password) in [(LIST_ITEM, false), (PARAGRAPH, false), (PASSWORD_TEXT, true)] {
        let (mut world, calls) = focused(hidden(role));
        let element = world.desktop(settings()).focused_element(Deadline::UIA).unwrap().unwrap();
        assert_eq!(element.is_password, password, "role {role} says it alone");
        assert_eq!(count(&calls.text_uses), 0, "role {role} is not asked");
    }
    let no_text = Node { role: TEXT, ..Node::default() };
    assert!(!is_password(no_text), "a text field without Text has nothing to ask");
}

#[test]
fn a_field_that_cannot_say_whether_it_hides_its_text_is_a_password_field() {
    let hello = || field(TEXT, "hello");
    for (field, what) in [
        (Node { string_error: Some(NO_REPLY), ..hello() }, "what it displays past its timeout"),
        (Node { string_error: Some("com.example.Busy"), ..hello() }, "an error the app chose"),
        (Node { counts: vec![None], ..hello() }, "a count that fails"),
    ] {
        let (mut world, calls) = focused(field);
        let element = world.desktop(settings()).focused_element(Deadline::UIA).unwrap().unwrap();
        assert_eq!(
            (element.control_type.as_str(), element.is_password),
            ("text", true),
            "the element is answered, and counts as a password field: {what}"
        );
        assert_eq!(*calls.text_reads.lock().unwrap(), [], "its text is not asked for: {what}");
    }
}

#[test]
fn a_field_that_says_too_late_whether_it_hides_its_text_is_a_password_field() {
    // Four fifths of the deadline are 800 ms, room for the search on a loaded runner, and leave
    // 200 ms for the answer. The call timeout, past the deadline, never ends the question.
    let (mut world, calls) = focused(Node { silent_string: true, ..field(TEXT, "hello") });
    let patient = LinuxDesktopSettings { call_timeout: Duration::from_secs(5), ..settings() };
    let element = world.desktop(patient).focused_element(Deadline::after(Duration::from_secs(1)));
    let element = element.expect("within the deadline").expect("the focused field");
    assert!(element.is_password, "whether it hides its text is not known in the search's time");
    assert_eq!(count(&calls.text_uses), 2, "its count, and what it displays, never answered");
}
