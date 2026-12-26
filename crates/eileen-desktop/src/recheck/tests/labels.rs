//! What an element is called that has no name, and what else a press on it reaches.

use super::*;

/// What an element of a window is called, with whether that is what it shows.
fn label(window: &str, element: i32) -> (String, bool) {
    let then = read(window);
    let chosen = chosen(&then, at(&then.tree, element));
    (chosen.label(), chosen.is_content())
}

/// What else a press on it reaches.
fn reached(window: &str, element: i32) -> Vec<(String, String)> {
    let then = read(window);
    let reached = chosen(&then, at(&then.tree, element)).reached();
    reached.into_iter().map(|own| (own.control_type, own.name.into_inner())).collect()
}

/// A window with these in it.
fn holds(inside: &str) -> String {
    format!("1 Window Shop\n{inside}")
}

#[test]
fn an_element_without_a_name_is_called_by_what_stands_in_it() {
    for kind in ["Button", "ListItem*", "TreeItem*", "Group*", "Custom*"] {
        for (inside, called) in [
            ("  3 Text Delete", "Delete"),
            ("  3 Image Bin\n  4 Text Delete", "Bin Delete"),
            ("  3 Pane\n   4 Pane\n    5 Text Delete", "Delete"),
            // What has a name itself is called that, whatever stands in it.
            ("  3 Hyperlink Delete\n   4 Text Delete", "Delete"),
            // A button at the end of it is another one, and one that fills it is what is pressed.
            ("  3 Text Save\n  4 Button> Delete", "Save"),
            ("  3 Text Save\n  4 Button>\n   5 Text Delete", "Save"),
            ("  3 Button Delete", "Delete"),
            // What somebody writes into a field is not what the field is called.
            ("  3 Edit Message\n   4 Text Delete", "Message"),
            ("  3 Edit\n   4 Text Delete", ""),
            ("  3 Pane", ""),
        ] {
            let window = holds(&format!(" 2 {kind}\n{inside}\n 9 Text Later"));
            assert_eq!(label(&window, 2), (called.to_owned(), false), "{window}");
        }
        let named = holds(&format!(" 2 {kind} Save\n  3 Text Delete"));
        assert_eq!(label(&named, 2), ("Save".to_owned(), false), "{named}");
    }
}

#[test]
fn what_a_row_shows_is_not_what_it_is_called() {
    let texts = |count: i32| lines(1..=count, |nth| format!("  {} Text {nth}", 10 + nth));
    let order = |length: usize| format!("Order {}", "x".repeat(length - 6));
    let [short, long] = [80, 81].map(order);
    for (kind, inside, called, is_content) in [
        ("ListItem*", texts(8), "1 2 3 4 5 6 7 8", false),
        ("ListItem*", texts(9), "1 2 3 4 5 6 7 8", true),
        ("Group*", texts(9), "1 2 3 4 5 6 7 8", true),
        ("Button", texts(9), "1 2 3 4 5 6 7 8 9", false),
        ("DataItem*", format!("  3 Text {short}"), &short, false),
        ("DataItem*", format!("  3 Text {long}"), &long, true),
        ("Button", format!("  3 Text {long}"), &long, false),
        // What is only chosen does nothing that it could be called by.
        ("DataItem+", "  3 Text Order".to_owned(), "Order", true),
        ("DataItem", "  3 Text Order".to_owned(), "Order", true),
        ("DataItem*+", "  3 Text Order".to_owned(), "Order", false),
    ] {
        let window = holds(&format!(" 2 {kind}\n{inside}"));
        assert_eq!(label(&window, 2), (called.to_owned(), is_content), "{window}");
    }
}

#[test]
fn what_is_only_chosen_or_filled_in_does_nothing() {
    for (pattern, does) in [
        ("Invoke", true),
        ("Toggle", true),
        ("ExpandCollapse", true),
        ("SelectionItem", false),
        ("Value", false),
    ] {
        let mut window = tree(&holds(" 2 ListItem\n  3 Text Order"));
        window.nodes[1].info.patterns = vec![pattern.to_owned()];
        let then = Read::new(Arc::new(window), ObservedSource::Tree, MonoTime(0));
        assert_eq!(chosen(&then, 1).is_content(), !does, "{pattern}");
    }
}

#[test]
fn a_press_reaches_what_is_around_an_element_and_in_its_middle() {
    let texts = lines(20..29, |id| format!("  {id} Text {id}"));
    for (inside, element, expected) in [
        // The nearest one around it that can be pressed.
        (" 2 Button Send\n  3 Group\n   4 Image*", 4, vec![("Button", "Send")]),
        (" 2 Button Send\n  3 Button>", 3, vec![("Button", "Send")]),
        (" 2 Group Send\n  3 Button>", 3, vec![]),
        (" 2 ListItem+ Song\n  3 Image*>", 3, vec![("ListItem", "Song")]),
        // One without a name is called by what stands in it, unless that is what it shows.
        (" 2 ListItem*\n  3 Text Buy\n  4 Image*> Heart", 4, vec![("ListItem", "Buy Heart")]),
        (" 2 ListItem*\n  3 Text Buy\n  4 Text*> 5 EUR", 4, vec![("ListItem", "Buy 5 EUR")]),
        (&format!(" 2 Group*\n{texts}\n  4 Image*> Heart"), 4, vec![("Group", "")]),
        // A button does what it says, and not what the question beside it does.
        (" 2 Group*\n  3 Text Delete it?\n  4 Button> No", 4, vec![("Group", "")]),
        (" 2 Group* Delete it?\n  4 Button> No", 4, vec![("Group", "Delete it?")]),
        // What stands in the middle takes the press. In a row that is what can be pressed.
        (" 2 Group* Song\n  3 Button Buy", 2, vec![("Button", "Buy")]),
        (" 2 Group* Song\n  3 Button> Buy", 2, vec![]),
        (" 2 Group* Song\n  3 Text Buy", 2, vec![("Text", "Buy")]),
        (" 2 ListItem* Song\n  3 Text Buy", 2, vec![]),
        (" 2 ListItem* Song\n  3 Text* Buy", 2, vec![("Text", "Buy")]),
        (" 2 ListItem+ Song\n  3 Text* Buy", 2, vec![]),
        (" 2 Group* Song\n  3 Edit\n   4 Text Buy", 2, vec![]),
        (" 2 Button Song\n  3 Text Buy", 2, vec![]),
        // What cannot be pressed reaches nothing.
        (" 2 Button Send\n  3 Image", 3, vec![]),
    ] {
        let window = holds(inside);
        let expected: Vec<_> =
            expected.iter().map(|(kind, name)| ((*kind).into(), (*name).into())).collect();
        assert_eq!(reached(&window, element), expected, "{window}");
    }
}

/// By its height as well as by its width.
#[test]
fn what_stands_in_the_middle_is_where_a_click_lands() {
    let mut then = tree(&holds(" 2 Group* Song\n  3 Button Buy"));
    for (x, y, w, h, is_there) in [
        (10, 10, 80, 20, true),
        (50, 20, 1, 1, true),
        (10, 10, 40, 20, false),
        (51, 10, 39, 20, false),
        (10, 10, 80, 10, false),
        (10, 21, 80, 9, false),
    ] {
        then.nodes[2].info.rect = Rect { x, y, w, h };
        let then = Read::new(Arc::new(then.clone()), ObservedSource::Tree, MonoTime(0));
        let reached = chosen(&then, 1).reached();
        assert_eq!(!reached.is_empty(), is_there, "{x},{y} {w}x{h}");
    }
}

/// The reads of a caller who is refused as often, and chooses the same again.
fn after(then: &str, element: i32, others: &[&str]) -> Read {
    others.iter().fold(read(then), |then, now| refused(&then, element, now))
}

#[test]
fn no_word_changes_in_what_says_what_a_press_does() {
    let menu = |kind: &str, says: &str| {
        holds(&format!(" 5 Text Bill\n 2 {kind}\n  3 Image*>\n  4 Text {says}\n 6 Text Folder"))
    };
    for kind in ["Button", "ListItem*", "Group*", "Custom*"] {
        // Neither for the element nor for a picture in it, which does the same.
        for element in [2, 3] {
            let [then, now] = ["Archive", "Delete"].map(|says| menu(kind, says));
            assert_eq!(why(&then, element, &now), CHANGED, "{then}");
            let [once, twice] = ["Copy", "Move"].map(|says| menu(kind, says));
            let seen = after(&then, element, &[&once, &twice]);
            assert_eq!(check(&seen, element, &now).map_err(|(why, _)| why), CHANGED, "{then}");
            // One that the app has built anew says it too.
            let anew = now.replace("  4 Text", "  14 Text");
            assert_eq!(check(&seen, element, &anew).map_err(|(why, _)| why), CHANGED, "{then}");
        }
        // A number may, once a refusal has shown that it does, but not in what a row is called.
        let [then, once, now] = ["2 new", "3 new", "4 new"].map(|says| menu(kind, says));
        let seen = after(&then, 2, &[&once]);
        let expected = if kind == "ListItem*" { CHANGED } else { Ok(2) };
        assert_eq!(check(&seen, 2, &now).map_err(|(why, _)| why), expected, "{then}");
        assert_eq!(why(&then, 2, &once), CHANGED, "{then}");
    }
}

/// What has no name when a caller chooses it can have been read before all of it was there.
#[test]
fn what_comes_to_an_element_without_a_name_counts_when_a_press_does_that() {
    let app = |kind: &str, has: &str, comes: &str| {
        holds(&format!(" 9 Text Bill\n 2 {kind}\n  3 Text {has}\n{comes}"))
    };
    for kind in ["Button", "ListItem*", "Group*"] {
        for (has, comes, expected) in [
            ("", "  4 Text Delete", CHANGED),
            ("Next", "  4 Text Delete", CHANGED),
            ("Next", "  4 Button Later", CHANGED),
            ("", "  4 Text Next", Ok(2)),
            ("Next", "  4 Text page", Ok(2)),
            ("Next", "  4 Button> Delete", Ok(2)),
            ("Delete", "  4 Text it", Ok(2)),
        ] {
            let [then, now] = ["", comes].map(|comes| app(kind, has, comes));
            let (then, later) = (read(&then), tree(&now));
            let found = chosen(&then, 2).find(&later).map(|index| id(&later, index));
            assert_eq!(found.map_err(|refused| refused.why), expected, "{now}");
        }
    }
    // An id that its app gave it says it too, and a title may say more.
    let then = read(&app("Group*", "", ""));
    let mut now = tree(&app("Group*", "", "  4 Text Next"));
    now.nodes[4].info.automation_id = Some(Untrusted::new("btn-delete".to_owned()));
    assert_eq!(chosen(&then, 2).find(&now).unwrap_err().why, Stale::Changed);
    // Also where the app has built it anew with the same name.
    let then = read(&app("Group*", "Next", ""));
    let mut now = tree(&app("Group*", "Next", "").replace("  3 Text", "  13 Text"));
    assert_eq!(chosen(&then, 2).find(&now).map(|index| id(&now, index)), Ok(2));
    now.nodes[3].info.automation_id = Some(Untrusted::new("btn-delete".to_owned()));
    assert_eq!(chosen(&then, 2).find(&now).unwrap_err().why, Stale::Changed);
    for then in ["1 Window", "1 Window Shop"] {
        assert_eq!(why(then, 1, "1 Window Shop - Delete"), Ok(1), "{then}");
    }
}

/// A few elements cannot show what is new.
#[test]
fn where_something_new_would_count_the_whole_window_is_read() {
    for (inside, is_enough) in [
        ("2 Button Play", true),
        ("2 Hyperlink* Play", true),
        ("2 TabItem+", true),
        ("2 Text", true),
        ("2 Button", false),
        ("2 ListItem* Play", false),
        ("2 Group* Play", false),
        ("2 Image* Play", false),
    ] {
        let then = read(&holds(&format!(" {inside}")));
        let witnesses = chosen(&then, 1).witnesses();
        assert_eq!(witnesses.is_some(), is_enough, "{inside}");
        let is_one = witnesses.is_none_or(|few| few.contains(&then.tree.nodes[1].handle));
        assert!(is_one, "{inside}");
    }
}

/// So does the name of the button that an icon stands in, and that of a button in the middle.
#[test]
fn no_word_changes_in_what_a_press_reaches() {
    let app = |around: &str, middle: &str| {
        holds(&format!(
            " 9 Text Bill\n 2 Button {around}\n  3 Image*\n 4 Group* Song\n  5 Button {middle}"
        ))
    };
    for (element, around, middle) in [(3, "Delete", "Play"), (4, "Play", "Delete")] {
        let then = app("Play", "Play");
        let [once, twice] = ["Pause", "Stop"].map(|says| {
            let [around, middle] = if element == 3 { [says, "Play"] } else { ["Play", says] };
            app(around, middle)
        });
        let seen = after(&then, element, &[&once, &twice]);
        let now = app(around, middle);
        assert_eq!(check(&seen, element, &now).map_err(|(why, _)| why), CHANGED, "{now}");
        assert_eq!(check(&seen, element, &twice), Ok(element));
    }
    // A button with a name in a box that has one and does something itself.
    let [then, once, twice, now] = ["Play it", "Pause it", "Stop it", "Delete it"]
        .map(|says| holds(&format!(" 9 Text Bill\n 2 Group* {says}\n  3 Button> Later")));
    let seen = after(&then, 3, &[&once, &twice]);
    assert_eq!(check(&seen, 3, &now).map_err(|(why, _)| why), CHANGED);
}

/// What else the row shows does not say what a press on it does.
#[test]
fn what_is_in_the_middle_counts_however_much_a_row_shows() {
    let row = |says: &str| {
        let texts = lines(20..60, |id| format!("  {id} Text {id}"));
        holds(&format!(" 2 ListItem*\n{texts}\n  3 Button {says}"))
    };
    let then = row("Play 5");
    for (says, expected) in [("Play 5", Ok(2)), ("Play 6", Ok(2)), ("Stop 5", CHANGED)] {
        assert_eq!(why(&then, 2, &row(says)), expected, "{says}");
    }
}

/// The button around an icon, by the id that its app has given it.
#[test]
fn an_id_of_what_a_press_reaches_can_decide() {
    let window = |file: &str, says: &str| {
        let texts = lines(20..60, |id| format!(" {id} Text Line {id}"));
        let files = format!(" 7 Text Files\n 8 Text {file}\n 4 Pane\n{texts}");
        let mut tree = tree(&holds(&format!("{files}\n 2 Button\n  3 Image*")));
        let button = tree.nodes.iter_mut().rev().nth(1).unwrap();
        button.info.automation_id = Some(Untrusted::new(says.to_owned()));
        tree
    };
    for (says, expected) in [("btn-delete", CHANGED), ("btn-rename", Ok(3))] {
        let [then, now] = ["Bill.pdf", "Song.mp3"].map(|file| window(file, says));
        let then = Read::new(Arc::new(then), ObservedSource::Tree, MonoTime(0));
        let found = chosen(&then, at(&then.tree, 3)).find(&now).map(|index| id(&now, index));
        assert_eq!(found.map_err(|refused| refused.why), expected, "{says}");
    }
}

/// Nor where a press does something to the field, such as opening its list.
#[test]
fn what_somebody_writes_into_a_field_does_not_count_for_it() {
    for kind in ["Edit", "Edit*", "ComboBox*"] {
        let [then, now] = ["Hello", "Bye"].map(|says| {
            let field = format!("  2 {kind} Note\n   3 Text {says}");
            holds(&format!(" 5 ListItem\n  6 Text Bill\n{field}"))
        });
        assert_eq!(why(&then, 2, &now), Ok(2), "{kind}");
    }
}

/// The name of a thing that is only chosen says what is shown. One that a press does something to
/// can be a menu's `Delete`, for which all counts that its window shows.
#[test]
fn an_item_that_does_something_can_decide() {
    let far = |kind: &str, says: &str, file: &str| {
        let texts = lines(20..60, |id| format!(" {id} Text Line {id}"));
        let list = format!(" 5 List\n  2 {kind}\n   6 Text {says}");
        holds(&format!(" 7 Text Files\n 3 Text {file}\n 4 Pane\n{texts}\n{list}"))
    };
    for (kind, says, expected) in [
        ("ListItem*", "Delete", CHANGED),
        ("ListItem*", "Rename", Ok(2)),
        ("ListItem+", "Delete", Ok(2)),
        ("Group*", "Delete", CHANGED),
        ("Group*", "Rename", Ok(2)),
    ] {
        let [then, now] = ["Bill.pdf", "Song.mp3"].map(|file| far(kind, says, file));
        assert_eq!(why(&then, 2, &now), expected, "{kind} {says}");
        assert_eq!(why(&then, 2, &then), Ok(2), "{kind} {says}");
    }
}
