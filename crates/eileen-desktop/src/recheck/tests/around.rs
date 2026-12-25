//! How the names around an element are looked for in the second read.

use super::*;

/// A toolbar whose `Delete` is about the mail that is open below it.
const MAIL: &str = "
1 Window Mail
 2 ToolBar
  3 Text Inbox
  4 Button Delete
 5 Pane
  6 Text Lunch?
 7 Pane
  8 Text Ready";

#[test]
fn a_name_goes_by_its_own_element() {
    // Another mail is open, and the name of the first one is in a new text.
    let other = MAIL.replace("Lunch?", "Contract").replace("  8 T", "  9 Text Lunch?\n  8 T");
    assert_eq!(why(MAIL, 4, &other), CHANGED);
    // A new text above what heads the window does not head it.
    let mail =
        "1 Window Mail\n 2 Text Inbox\n 3 Pane\n  4 Text Lunch?\n  5 Button Archive\n 7 Text Ready";
    let news = mail.replace(" 2 Text", " 6 Text New version\n 2 Text");
    assert_eq!(why(mail, 5, &news), Ok(5));
    assert_eq!(why(mail, 5, &news.replace("4 Text", "14 Text")), Ok(5), "that is built anew");
}

#[test]
fn a_name_that_was_built_anew_is_the_same() {
    for (anew, expected) in [
        ("16 Text Lunch?", Ok(4)),
        ("16 Hyperlink Lunch?", Ok(4)),
        ("9 Text New version\n  6 Text Lunch?", Ok(4)),
        // With something new next to it, it can be about something else.
        ("9 Text Contract\n  16 Text Lunch?", CHANGED),
        ("16 Text Lunch?\n  9 Text Contract", CHANGED),
    ] {
        assert_eq!(why(MAIL, 4, &MAIL.replace("6 Text Lunch?", anew)), expected, "{anew}");
    }
    let more = MAIL.replace("8 Text Ready", "18 Text Ready\n  9 Text Contract");
    assert_eq!(why(MAIL, 4, &more), CHANGED, "at the end of the window too");
    // Another bar that has a button of the same name takes nothing away.
    let bar = MAIL.replace(" 7 Pane", " 9 ToolBar\n  10 Button Delete\n 7 Pane");
    assert_eq!(why(MAIL, 4, &bar), Ok(4));
    let request = "
1 Window Requests
 2 Pane
  3 Text Request from
  4 Text Ana
  5 Button Details";
    let copy = ("4 Text Ana", "6 Text Ben\n  7 Text with a copy to\n  8 Text Ana");
    refuses(request, 5, &[&[copy]]);
    // Neither does a number stop a caller that has seen it change, however the app shows it.
    let live = |id: i32, count: &str| {
        format!(
            "1 Window Live\n {id} Text {count} watching\n 3 Pane\n  4 Text Volume\n  5 Button \
             Subtitles"
        )
    };
    let then = refused(&read(&live(2, "1,234")), 5, &live(2, "1,240"));
    assert_eq!(check(&then, 5, &live(2, "1,251")), Ok(5));
    assert_eq!(check(&then, 5, &live(6, "1,251")), Ok(5));
    let anew: Vec<String> =
        (2..6).zip(["10", "11", "12", "13"]).map(|(id, count)| live(10 * id, count)).collect();
    assert_eq!(refusals(5, &anew), 1);
}

#[test]
fn a_long_page_may_go_on() {
    let page = |last: usize, button: &str| {
        let texts = lines(1..=last, |line| format!("  1{line:02} Text Line {line}"));
        format!(
            "1 Window Page\n 2 Document Page\n  3 Text Top\n  4 Button Print\n{texts}\n  {button}"
        )
    };
    let then = page(NAMES + 4, "5 Edit Notes");
    let later = page(NAMES + 8, "5 Edit Notes");
    assert_eq!(why(&then, 5, &later), Ok(5));
    assert_eq!(why(&then, 5, &later.replace("  3 Text", "  13 Text")), Ok(5), "that is built anew");
    assert_eq!(why(&then, 5, &then.replace("  1", "  2")), Ok(5), "and all the others");
    // A button far above what decides does not count for it, and does not hide what stands there.
    let then = page(NAMES + 4, "5 Button Approve");
    assert_eq!(why(&then, 5, &page(NAMES + 4, "6 Button Approve")), Ok(6));
    let other = page(NAMES + 4, "6 Button Approve").replace("Text Top", "Text Bottom");
    assert_eq!(why(&then, 5, &other), Err(Stale::Alike));
}

#[test]
fn a_new_button_moves_no_other_away() {
    let bar = |first: i32, text: i32| {
        let buttons = lines(first..29, |id| format!("  {id} Button Tool {id}"));
        format!("1 Window Draw\n 2 ToolBar\n  3 Button Pen\n{buttons}\n {text} Text Sketch")
    };
    for text in [4, 14] {
        assert_eq!(why(&bar(20, 4), 3, &bar(19, text)), Ok(3), "{text}");
    }
    // A picture on a button says nothing.
    let friend = "
1 Window Requests
 2 Pane
  3 Button Ana
   4 Image
  5 Button Accept";
    assert_eq!(why(friend, 5, &friend.replace("   4 Image\n", "")), Ok(5));
}

#[test]
fn what_a_row_is_called_never_changes() {
    // Its name is in a part of the row.
    let disks = "
1 Window Disks
 2 Group
  3 Group
   4 Text Disk 5%
   5 Button Open
  6 Text 120 GB
 7 Group
  8 Group
   9 Text Disk 9%
   10 Button Open
  11 Text 500 GB";
    assert_eq!(why(disks, 5, &disks.replace("5%", "6%")), CHANGED);
    assert_eq!(why(disks, 5, &disks.replace("9%", "8%")), Ok(5));
    // It is a link.
    let folder = "
1 Window Drive
 2 List Files
  3 ListItem
   4 Hyperlink aims.txt
  5 ListItem
   6 Hyperlink notes.txt";
    assert_eq!(why(folder, 6, &folder.replace("aims.txt", "rent.txt")), CHANGED);
    // It stands after the only button.
    let player =
        |track: u32| format!("1 Window Player\n 2 Pane\n  3 Button Play\n  4 Text Track {track}");
    let then = refused(&read(&player(1)), 3, &player(2));
    assert_eq!(check(&then, 3, &player(2)), Ok(3));
    assert_eq!(check(&then, 3, &player(3)).map_err(|(why, _)| why), CHANGED);
}

#[test]
fn another_one_has_to_say_as_much_and_as_often() {
    let one = "1 Window People\n 2 Group\n  3 Text New\n  4 Text New";
    let other = "\n 6 Group\n  7 Text New\n  8 Button Open";
    for then in [format!("{one}\n  5 Button Open"), format!("{one}\n  5 Button Open{other}")] {
        assert_eq!(why(&then, 5, &format!("{one}{other}")), Err(Stale::Alike), "{then}");
    }
    // What is in a long list is no part of what it says.
    let items = lines(20..35, |id| format!("  {id} ListItem Message {id}"));
    let chat = format!("1 Window Chat\n 2 Text Ana\n 3 List\n{items}\n 5 Button Send");
    assert_eq!(why(&chat, 5, &chat.replace("5 Button", "6 Button")), Ok(6));
}
