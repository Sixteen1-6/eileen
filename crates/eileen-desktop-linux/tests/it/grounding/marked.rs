//! The marked text of the element with the focus: whose it is, how much of it is told, and when it
//! is not. That a field which hides its text gives none is in `focus`.

use std::sync::Arc;

use eileen_contracts::desktop::{Selection, SelectionSource};
use eileen_contracts::ids::Untrusted;
use eileen_desktop_linux::LinuxDesktopSettings;
use eileen_platform::{Deadline, Grounding, PlatformError};

use super::focus::holding;
use super::processes::MARKED;
use super::{ACTIVE, FRAME, TEXT, World, marked, root, window};
use crate::fake::{Node, ROOT, SHOWING, words};

const PASSWORD_TEXT: u32 = 40;

fn selection(mut world: World) -> Result<Option<String>, PlatformError> {
    let marked = world.desktop(LinuxDesktopSettings::default()).selection(false, Deadline::UIA)?;
    Ok(marked.map(|marked| marked.text.into_inner()))
}

#[test]
fn the_marked_text_is_told_and_no_other() {
    let field =
        Node { marked: vec![(5, 8), (-1, 4), (9, 9), (14, 17)], ..marked("Dear Ada, and Bob!") };
    let (mut world, calls) = holding(field);
    let desktop = world.desktop(LinuxDesktopSettings::default());
    let text = Untrusted::new("Ada\nBob".to_owned());
    let expected = Selection { text, source: SelectionSource::TextPattern };
    assert_eq!(desktop.selection(false, Deadline::UIA), Ok(Some(expected.clone())));
    assert_eq!(*calls.text_reads.lock().unwrap(), [(5, 8), (14, 17)], "nothing else is read");
    assert_eq!(desktop.selection(true, Deadline::UIA), Ok(Some(expected)), "no clipboard needed");
}

/// A field says nothing before its marked text is read of what it is when it is read.
#[test]
fn a_marked_text_that_is_not_displayed_once_it_is_read_is_refused() {
    for (held, turns, why) in [
        (
            "hunter2",
            Some((TEXT, "\u{25CF}\u{25CF}\u{25CF}\u{25CF}\u{25CF}")),
            "hidden from then on",
        ),
        ("hunter2", None, "hidden at that moment"),
        ("hello", Some((PASSWORD_TEXT, "hello")), "a password field by then"),
        (
            "\u{25CF}\u{25CF}\u{25CF}\u{25CF}\u{25CF}",
            Some((TEXT, "\u{25CF}\u{25CF}\u{25CF}\u{25CF}\u{25CF}")),
            "hidden by then in GTK 4.18, which gives the dots",
        ),
    ] {
        let told = selection(holding(Node { held: Some(held), turns, ..marked("hello") }).0);
        assert!(matches!(told, Err(PlatformError::Refused { .. })), "{why}: {told:?}");
    }
    // Lines of a text, one of them alone and one from its middle on.
    let marks = vec![(0, 5), (5, 8), (6, 12), (11, 12)];
    let letter = Node { marked: marks, ..marked("Dear\nAda,\nhi") };
    assert_eq!(selection(holding(letter).0), Ok(Some("Dear\n\nAda\nda,\nhi\ni".to_owned())));
}

/// An app can say that it has any number of marked ranges, and each costs a call or two.
#[test]
fn no_more_than_64_marked_ranges_are_read() {
    let field = Node { marked: vec![(0, 1); 65], ..marked("x") };
    let (world, calls) = holding(field);
    let lines = selection(world).unwrap().unwrap();
    assert_eq!(lines.split('\n').count(), 64);
    assert_eq!(calls.text_reads.lock().unwrap().len(), 64, "the last is not asked for");
}

#[test]
fn without_marked_text_there_is_none() {
    for ranges in [vec![], vec![(-1, -1)], vec![(5, 5)], vec![(-1, 5)]] {
        let (mut world, calls) = holding(Node { marked: ranges.clone(), ..marked("Dear Ada") });
        let desktop = world.desktop(LinuxDesktopSettings::default());
        assert_eq!(desktop.selection(false, Deadline::UIA), Ok(None), "{ranges:?}");
        assert_eq!(*calls.text_reads.lock().unwrap(), [], "{ranges:?}: nothing is read");
        let clipboard = Err(PlatformError::Unavailable { what: "the clipboard" });
        assert_eq!(desktop.selection(true, Deadline::UIA), clipboard, "{ranges:?}");
    }
    assert_eq!(selection(holding(Node::showing("x", vec![])).0), Ok(None), "nothing has the focus");
}

#[test]
fn an_app_that_has_no_way_to_say_what_is_marked_refuses() {
    let missing = Err(PlatformError::Unavailable { what: "marked text" });
    assert_eq!(selection(holding(Node { text: None, ..marked("") }).0), missing);
}

/// The desktop server takes 4,000 characters for a text that may go on, so a cut one has that many,
/// however much of it `sanitize` takes out.
#[test]
fn a_long_marked_text_is_cut_at_4000_characters() {
    let long = "\u{1F600}\u{202E}é".repeat(3_000);
    let expected: String = "\u{1F600}é".repeat(2_000);
    let (mut world, calls) = holding(marked(&long));
    let desktop = world.desktop(LinuxDesktopSettings::default());
    let told = desktop.selection(false, Deadline::UIA).unwrap().unwrap().text.into_inner();
    assert!(told == expected, "{} characters", told.chars().count());
    assert_eq!(*calls.text_reads.lock().unwrap(), [(0, 4_000), (4_000, 8_000)], "and no further");
    // An app that gives more than it was asked for, and one with a character less.
    let all = Node { any_range: true, marked: vec![(0, 5)], ..marked(&"x".repeat(9_000)) };
    assert_eq!(selection(holding(all).0).unwrap().unwrap().len(), 4_000);
    let short = "x".repeat(3_999);
    assert_eq!(selection(holding(marked(&short)).0), Ok(Some(short)));
}

/// The user goes to another window while the text is read: of another app, or of the same one.
#[test]
fn it_is_told_only_while_the_same_window_is_in_front() {
    let nothing = words(&[SHOWING]);
    for is_same_app in [None, Some(true), Some(false)] {
        let mut world = World::new();
        let field = marked("Dear Ada");
        let read = Arc::clone(&field.read);
        let becomes =
            |states: &[u32]| Some((Arc::clone(&read), "Then".to_owned(), states.to_vec()));
        let other =
            Node { later: becomes(&words(&[SHOWING, ACTIVE])), ..window(FRAME, "Other", &[]) };
        let mut front = window(FRAME, "Front", &[ACTIVE]);
        if is_same_app.is_some() {
            front.later = becomes(&nothing);
        }
        world.serve(|app| {
            front.children = app.references(&["/x"]);
            front.child_count = 1;
            let mut nodes = vec![("/front", front), ("/x", field)];
            if is_same_app == Some(true) {
                nodes.extend([(ROOT, root(app, &["/front", "/other"])), ("/other", other.clone())]);
            } else {
                nodes.push((ROOT, root(app, &["/front"])));
            }
            nodes.into_iter().map(|(path, node)| (path.to_owned(), node)).collect()
        });
        if is_same_app == Some(false) {
            world.serve(|app| {
                let nodes = [(ROOT, root(app, &["/other"])), ("/other", other.clone())];
                nodes.map(|(path, node)| (path.to_owned(), node)).into()
            });
        }
        let expected = is_same_app.is_none().then(|| "Dear Ada".to_owned());
        assert_eq!(
            selection(world),
            Ok(expected),
            "another window of the same app: {is_same_app:?}"
        );
    }
}

/// A browser names a window as a private one a moment after it opened.
#[test]
fn a_private_windows_marked_text_is_never_told() {
    let (page, private) =
        ("News \u{2014} Mozilla Firefox", "News \u{2014} Mozilla Firefox Private Browsing");
    let turning = format!("{page}\t{private}");
    for (exe, title, expected) in [
        ("firefox", page, Some(MARKED)),
        ("firefox", private, None),
        ("firefox", &turning, None),
        ("xdg-dbus-proxy", "Notes", None),
        ("nautilus", private, Some(MARKED)),
    ] {
        let mut world = World::new();
        world.program(exe, &[(true, title)], None);
        assert_eq!(selection(world), Ok(expected.map(str::to_owned)), "{exe}: {title}");
    }
}
