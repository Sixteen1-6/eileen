//! What says what an element is for without standing beside it: what heads the parts of the window
//! that hold it, the sections and columns of a list, and what stands above several like it.

use super::*;

/// Asserts that an element is still acted on after this change.
fn accepts(then: &str, element: i32, was: &str, is: &str) {
    assert!(then.contains(was), "{was} in {then}");
    assert_eq!(why(then, element, &then.replace(was, is)), Ok(element), "{was} in {then}");
}

/// A chat whose pane starts with these elements.
fn chat(first: &str) -> String {
    format!(
        "1 Window Chats\n 2 List Chats\n  3 ListItem Ana\n  4 ListItem Ben\n 5 Pane\n  {first}\n  \
         7 List Messages\n   8 ListItem Lunch?\n  9 Pane\n   10 Text Type a message\n   11 Edit \
         Message\n   12 Button Emoji"
    )
}

#[test]
fn the_first_text_of_a_part_heads_it_and_so_does_what_stands_before_that() {
    let ben = ("Text Ana", "Text Ben");
    for first in ["6 Text Ana", "6 Image Profile\n  16 Text Ana", "6 Hyperlink Back\n  16 Text Ana"]
    {
        for element in [11, 12] {
            refuses(&chat(first), element, &[&[ben]]);
            accepts(&chat(first), element, "Lunch?", "Dinner?");
        }
    }
    for kind in ["Image", "Hyperlink"] {
        let named = chat(&format!("6 {kind} Ana\n  16 Text online"));
        refuses(&named, 12, &[&[(&format!("{kind} Ana"), &format!("{kind} Ben"))]]);
    }
    // That goes for a few of them.
    let links = |count: i32| lines(20..20 + count, |id| format!("  {id} Hyperlink Link {id}"));
    let after = |count: i32| {
        chat(&format!("{}\n  6 Text Ana\n  16 Text online", links(count).trim_start()))
    };
    refuses(&after(3), 11, &[&[ben], &[("Link 20", "Link 1")]]);
    accepts(&after(4), 11, "Text Ana", "Text Ben");
    // A person can also be a button or a group, and what is typed goes to them.
    for kind in ["Button", "Group"] {
        let named = chat(&format!("6 {kind} Ana"));
        refuses(&named, 11, &[&[(&format!("{kind} Ana"), &format!("{kind} Ben"))]]);
        accepts(&named, 12, &format!("{kind} Ana"), &format!("{kind} Ben"));
    }
    // A new text before it heads nothing, and neither does one at another place.
    let ana = chat("6 Text Ana");
    accepts(&ana, 11, "6 Text Ana", "16 Text New version\n  6 Text Ana");
    let below = |id: i32| ana.replace("  6 Text Ana\n", "") + &format!("\n  {id} Text Ana");
    assert_eq!(why(&ana, 11, &below(16)), CHANGED);
    let anew = below(6).replace("11 Edit", "21 Edit");
    assert_eq!(why(&ana, 11, &anew), Err(Stale::Alike), "not even the same one");
    // What another field is called does not head this one, and neither does an empty text.
    let form = "
1 Window Contact
 2 Edit Ana
 8 Text Apps
 3 Text Zoom
 4 Text
 5 Pane
  6 Text Phone
  7 Edit Number";
    accepts(form, 7, "Edit Ana", "Edit Ben");
    refuses(form, 7, &[&[("Zoom", "Teams")]]);
}

#[test]
fn the_nearest_text_above_the_part_of_an_element_counts() {
    let app = "
1 Window Settings
 2 Text Apps
 13 Text New
 3 Text Zoom
 4 Group
  5 Text Run in the background
  6 Button Off";
    refuses(app, 6, &[&[("Apps", "Games")], &[("Zoom", "Teams")]]);
    accepts(app, 6, "Text New", "Text Old");
    // What the element itself says does not head what holds it.
    let file = "
1 Window Files
 2 Text Zoom
 3 Pane
  4 Group
   5 Text Open
 6 Text a.txt";
    refuses(file, 4, &[&[("Zoom", "Teams")], &[("a.txt", "b.txt")]]);
    // So does the heading of a section of a list, and not that of the next one.
    let sections = "
1 Window Settings
 2 List Apps
  3 Text Allowed
  4 ListItem Zoom
   5 Button Change
  6 Text Not allowed
  7 ListItem Teams
   8 Button Change";
    refuses(sections, 8, &[&[("  6 Text Not allowed\n", "")], &[("Not allowed", "Blocked")]]);
    accepts(sections, 5, "Not allowed", "Blocked");
    // An item can go to the other section, and leave both headings as they are.
    let moved = "
1 Window Settings
 2 List Apps
  6 Text Not allowed
  4 ListItem Zoom
   5 Button Change
  3 Text Allowed
  9 ListItem Teams
   8 Button Change";
    assert_eq!(why(sections, 5, moved), CHANGED);
    // The rows of a list without a holder move up, and keep their elements.
    let days = |days: &[&str], button: &str| {
        let row = |(id, day): (i32, &&str)| {
            format!(" {id} Text {day}\n {} ListItem Run\n  {} Button {button}", id + 1, id + 2)
        };
        format!("1 Window Tasks\n{}", lines((1..).map(|at| at * 10).zip(days), row))
    };
    for button in ["Done", "Delete"] {
        let week = days(&["Monday", "Tuesday", "Wednesday", "Thursday"], button);
        assert_eq!(why(&week, 22, &week), Ok(22));
        let less = days(&["Monday", "Wednesday", "Thursday"], button);
        assert_eq!(why(&week, 22, &less), CHANGED, "{button}");
    }
}

#[test]
fn a_cell_goes_with_the_heads_of_the_columns() {
    let hours = "
1 Window Hours
 2 Button Next week
 3 Table Hours
  4 Header
   5 HeaderItem Mon 2 March
   6 HeaderItem Tue 3 March
  7 DataItem
   8 Text Website
   9 Edit Hours
   10 Edit Hours";
    let monday = ("Mon 2", "Mon 9");
    refuses(hours, 9, &[&[monday, ("Tue 3", "Tue 10")]]);
    refuses(hours, 10, &[&[monday, ("Tue 3", "Tue 10")]]);
    for button in ["Choose", "Book"] {
        let rooms = hours.replace("Edit Hours", &format!("Button {button}"));
        refuses(&rooms, 9, &[&[monday, ("Tue 3", "Tue 10")]]);
    }
}

#[test]
fn what_stands_above_several_that_read_alike_is_about_each_of_them() {
    let rows = "
1 Window People
 2 Group
  3 Text Cleo
  4 Button Open
  5 Text Work
  6 Button Open
 7 Group
  8 Text Ana
  9 Button Open
  10 Text Work
  11 Button Open";
    refuses(rows, 6, &[&[("Cleo", "Dan")]]);
    for (window, elements) in [
        (
            "1 Window Users\n 2 Text Ana\n 3 Text Role admin\n 4 Button Open\n 5 Text Role \
             editor\n 6 Button Open",
            [4, 6],
        ),
        ("1 Window Customers\n 2 Text Ana\n 3 Text Phone\n 4 Edit\n 5 Text Mail\n 6 Edit", [4, 6]),
        // It stands above what holds them all, or before what holds each.
        (
            "1 Window Users\n 2 Text Ana\n 3 Pane\n  4 Text Role admin\n  5 Button Open\n  6 Text \
             Role editor\n  7 Button Open",
            [5, 7],
        ),
        (
            "1 Window People\n 2 Text Ana\n 3 Group\n  4 Text Mobile\n  5 Button Open\n 6 Group\n  \
             7 Text Work\n  8 Button Open",
            [5, 8],
        ),
        // They are in one of several rows.
        (rows, [9, 11]),
        (
            "1 Window Rights\n 2 Table Rights\n  3 DataItem\n   4 DataItem Cleo\n   5 \
             DataItem\n    6 CheckBox\n   7 DataItem\n    8 CheckBox\n  9 DataItem\n   10 \
             DataItem Ana\n   11 DataItem\n    12 CheckBox\n   13 DataItem\n    14 CheckBox",
            [12, 14],
        ),
        // Several stand between two of them, or nothing does.
        (
            "1 Window Survey\n 2 Text Ana\n 3 Text Allergies?\n 4 RadioButton Yes\n 5 RadioButton \
             No\n 6 Text Injuries?\n 7 RadioButton Yes\n 8 RadioButton No",
            [4, 7],
        ),
        (
            "1 Window Rooms\n 2 Text Ana\n 3 Button Open\n 4 Button Open\n 5 Text Cleo\n 6 Button \
             Open\n 7 Button Open",
            [3, 4],
        ),
        ("1 Window Rooms\n 2 Text Rooms\n 5 Text Ana\n 3 Button Open\n 4 Button Open", [3, 4]),
    ] {
        for element in elements {
            refuses(window, element, &[&[("Ana", "Ben")]]);
            accepts(window, element, "\n 2 ", "\n 99 Text New version\n 2 ");
        }
    }
}

#[test]
fn what_says_as_much_before_the_first_of_several_is_of_that_one_alone() {
    let results = "
1 Window Search
 2 Hyperlink First
 3 Text Price
 4 Button Open
 5 Hyperlink Second
 6 Text Price
 7 Button Open
 8 Hyperlink Third
 9 Text Price
 10 Button Open";
    refuses(results, 7, &[&[("Second", "Other")]]);
    accepts(results, 7, "First", "Other");
    accepts(results, 10, "First", "Other");
    let longer = "
1 Window People
 2 Group
  3 Text Ana
  4 Text Head of all
  5 Button Open
 6 Group
  7 Text Ben
  8 Button Open";
    accepts(longer, 8, "Ana", "Cleo");
    // Rows of two that read alike go up, and leave their elements to the next one.
    let phones = |kind: &str, names: &[&str], button: &str| {
        let row = |(id, name): (i32, &&str)| {
            format!(
                " {id}0 {kind}\n  {id}1 Text {name}\n  {id}2 Text Mobile\n  {id}3 Button \
                 {button}\n  {id}4 Text Work\n  {id}5 Button {button}"
            )
        };
        format!("1 Window People\n{}", lines((1..).zip(names), row))
    };
    for kind in ["Group", "ListItem"] {
        for button in ["Open", "Delete"] {
            let then = phones(kind, &["Ana", "Ben", "Cleo"], button);
            let now = phones(kind, &["Ben", "Cleo"], button);
            for element in [23, 25] {
                assert_eq!(why(&then, element, &then), Ok(element));
                assert_eq!(why(&then, element, &now), CHANGED, "{button} in a {kind}");
            }
        }
    }
}

#[test]
fn a_row_can_be_called_by_a_button_or_by_what_stands_in_a_field() {
    for kind in ["Group", "ListItem", "DataItem"] {
        for inner in ["Button {}", "Edit Task\n   {id}4 Text {}"] {
            let rows = |names: &[&str]| {
                let row = |(id, name): (i32, &&str)| {
                    let inner = inner.replace("{}", name).replace("{id}", &id.to_string());
                    format!(" {id}0 {kind}\n  {id}1 {inner}\n  {id}2 Button Open")
                };
                format!("1 Window People\n{}", lines((1..).zip(names), row))
            };
            let then = rows(&["Ana", "Ben", "Cleo"]);
            assert_eq!(why(&then, 12, &then), Ok(12));
            assert_eq!(why(&then, 12, &rows(&["Ben", "Cleo"])), CHANGED, "{inner} in a {kind}");
        }
        // Where a text tells the rows apart, a button may say something else.
        let song = |says: [&str; 2]| {
            let row = |(id, says): (i32, &str)| {
                format!(
                    " {id}0 {kind}\n  {id}1 Text Song {id}\n  {id}2 Button {says}\n  {id}3 \
                     Button Open"
                )
            };
            format!("1 Window Songs\n{}", lines((1..).zip(says), row))
        };
        assert_eq!(why(&song(["Play", "Pause"]), 13, &song(["Pause", "Play"])), Ok(13), "{kind}");
        // Neither does it count where nothing does, nor for an item that starts with a button.
        let same = song(["Play", "Play"]).replace("Song 2", "Song 1");
        accepts(&same, 13, "12 Button Play", "12 Button Pause");
        let first =
            song(["Play", "Play"]).replace("  11 Text", "  14 Button\n   15 Text Play\n  11 Text");
        accepts(&first, 13, "15 Text Play", "15 Text Pause");
    }
}

#[test]
fn a_neighbour_is_known_by_what_the_item_does_not_say_as_well() {
    let files = |names: [&str; 3]| {
        let row = |(id, name): (i32, &str)| {
            format!("  {id}0 ListItem\n   {id}1 Text PDF\n   {id}2 Text {name}")
        };
        format!("1 Window Drive\n 2 List Files\n{}", lines((1..).zip(names), row))
    };
    let then = files(["aims", "notes", "rent"]);
    assert_eq!(why(&then, 20, &files(["aims", "notes", "seats"])), Ok(20));
    assert_eq!(why(&then, 20, &files(["cats", "notes", "dogs"])), CHANGED, "another folder");
    let tasks = |names: [&str; 3]| files(names).replace("1 Text PDF\n", "1 Edit Task\n ");
    let then = tasks(["Call", "Wait", "Rest"]);
    assert_eq!(why(&then, 20, &tasks(["Call", "Wait", "Shop"])), Ok(20));
    assert_eq!(why(&then, 20, &tasks(["Walk", "Wait", "Shop"])), CHANGED, "another list");
    // Where it says nothing else, it is called by its first text.
    let same = files(["notes", "notes", "notes"]);
    refuses(&same, 20, &[&[("11 Text PDF", "11 Text ZIP")], &[("31 Text PDF", "31 Text ZIP")]]);
}
