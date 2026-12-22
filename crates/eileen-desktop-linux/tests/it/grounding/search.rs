//! Where the search for the focused element ends, and what time that leaves to ask the field it
//! found whether it hides its text.

use std::time::Duration;

use eileen_desktop_linux::LinuxDesktopSettings;
use eileen_platform::{Deadline, Grounding};

use super::{ACTIVE, FRAME, TEXT, World, focused, root, settings, window};
use crate::fake::{FOCUSED, Node, SHOWING, count, words};

/// How long a listing that never answers waits: the call timeout ends it.
const HOUR: Option<Duration> = Some(Duration::from_secs(3_600));

/// The settings with `call_timeout`.
fn waiting(call_timeout: Duration) -> LinuxDesktopSettings {
    LinuxDesktopSettings { call_timeout, ..settings() }
}

#[test]
fn a_focus_search_ends_once_the_focus_is_known() {
    let mut world = World::new();
    let letter = Some("Dear Ada".to_owned());
    let field = Node { role: TEXT, text: letter.clone(), ..Node::default() };
    let field = Node { states: words(&[SHOWING, FOCUSED]), selections: vec![(0, 8)], ..field };
    let calls = field.calls.clone();
    let stuck = Node { slow_listing: HOUR, ..Node::showing("stuck", vec![]) };
    let stuck_calls = stuck.calls.clone();
    world.app(|app| {
        let front = window(FRAME, "Front", &[ACTIVE], app.references(&["/field", "/stuck"]));
        let stuck = Node { child_count: 1, ..stuck };
        vec![root(app, &["/front"]), ("/front", front), ("/field", field), ("/stuck", stuck)]
    });
    // One listing that never answers costs 900 ms, past four fifths of 1,100 ms.
    let desktop = world.desktop(waiting(Duration::from_millis(900)));
    let deadline = Deadline::after(Duration::from_millis(1_100));
    let element = desktop.focused_element(deadline).unwrap().unwrap();
    assert_eq!(
        (element.control_type.as_str(), element.is_password, count(&calls.text_uses)),
        ("text", false, 3),
        "the field is asked what it displays, however slow the rest of its window"
    );
    let selection = desktop.selection(false, deadline).unwrap();
    assert_eq!(selection.map(|selection| selection.text.get().clone()), letter, "and selects it");
    assert_eq!(count(&stuck_calls.listings), 0, "nothing past the focus is listed");
}

#[test]
fn a_window_that_has_the_focus_itself_is_the_focused_element() {
    let mut world = World::new();
    world.app(|app| {
        let front = window(FRAME, "Front", &[ACTIVE, FOCUSED], app.references(&["/plain"]));
        let plain = Node::showing("plain", vec![]);
        vec![root(app, &["/front"]), ("/front", front), ("/plain", plain)]
    });
    let element = world.desktop(settings()).focused_element(Deadline::UIA).unwrap().unwrap();
    assert_eq!(element.control_type, "frame", "none of its children has the focus");
}

#[test]
fn a_field_found_as_the_search_runs_out_is_still_asked() {
    // The field's own children never answer, which costs the 1,300 ms call timeout, past four
    // fifths of 1,600 ms. Half of the 300 ms left is the field's to say what it displays.
    let letter = Some("Dear Ada".to_owned());
    let field = Node { role: TEXT, text: letter, child_count: 1, ..Node::default() };
    let (mut world, calls) = focused(Node { slow_listing: HOUR, ..field });
    let desktop = world.desktop(waiting(Duration::from_millis(1_300)));
    let element = desktop.focused_element(Deadline::after(Duration::from_millis(1_600)));
    let element = element.expect("within the deadline").expect("the focused field");
    assert_eq!(count(&calls.listings), 1, "its children were asked for");
    assert_eq!(
        (element.is_password, count(&calls.text_uses)),
        (false, 3),
        "a field that answers at once is heard after a search that took all its time"
    );
}

#[test]
fn a_field_is_asked_before_its_box_is_read() {
    // The box takes 600 ms, past half of the second the whole call has.
    let (text, extents) = (Some("Dear Ada".to_owned()), Some((0, 0, 10, 10)));
    let slow_extents = Duration::from_millis(600);
    let (mut world, _calls) =
        focused(Node { role: TEXT, text, extents, slow_extents, ..Node::default() });
    let element =
        world.desktop(settings()).focused_element(Deadline::after(Duration::from_secs(1)));
    let element = element.expect("within the deadline").expect("the focused field");
    assert_eq!(
        (element.is_password, element.rect.w),
        (false, 10),
        "a box that is slow to come does not use up the time to ask the field"
    );
}
