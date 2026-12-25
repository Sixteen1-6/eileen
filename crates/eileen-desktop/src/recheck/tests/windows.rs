//! What tells one state of a whole window from the next: another chat or document, an item of
//! another folder, a form that goes on, and a dialog that asks something else.

use super::*;

#[test]
fn another_chat_in_the_same_window_is_noticed() {
    let chat = read(CHAT);
    let more = CHAT.replace("  13 Button", "  19 Text I am late\n  13 Button");
    let eve = CHAT.replace("  4 ListItem Ana\n", "  4 ListItem Eve\n  24 ListItem Ana\n");
    let ben = CHAT.replace("Ana, online", "Ben, away");
    for element in [17, 18] {
        let around = (element == 17).then_some(8);
        assert_eq!(check(&chat, element, &more), Ok(element), "one more message");
        assert_eq!(check(&chat, element, &ben), Err((Stale::Changed, around)));
    }
    assert_eq!(check(&chat, 17, &eve), Ok(17), "one more chat");
    let long = |chat: &str| {
        chat.replace(
            " 8 Pane",
            &format!("{}\n 8 Pane", lines(31..41, |id| format!("  {id} ListItem {id}"))),
        )
    };
    assert_eq!(why(&long(CHAT), 18, &long(&eve)), Ok(18), "one more in a long list");
    assert_eq!(check(&chat, 5, &ben), Ok(5), "an item says itself what it is");
    // The part that has the message box shows no name, and the one before it does.
    let parts =
        |who: &str| CHAT.replace("Ana, online", who).replace("  10 Text", " 20 Pane\n  10 Text");
    assert_eq!(why(&parts("Ana"), 17, &parts("Ben")), CHANGED);
}

#[test]
fn the_window_has_to_show_the_same_document() {
    let notes = "
1 Window notes.txt - Notepad
 2 Document Text editor
  3 Text Dear Ana
 4 Button Close tab";
    assert_eq!(why(notes, 2, &notes.replace("notes.txt", "*notes.txt")), Ok(2));
    assert_eq!(why(notes, 2, &notes.replace("Dear Ana", "Dear Ben")), Ok(2), "not what it is");
    let other = read(notes);
    for element in [1, 2, 4] {
        let aims = notes.replace("notes.txt", "aims.txt");
        assert_eq!(check(&other, element, &aims), Err((Stale::OtherContent, None)));
    }
    // Some windows are a pane, as Chromium's are.
    let slack = |title: &str| format!("1 Pane {title}\n 2 Button Threads");
    let then = slack("general - Acme - Slack");
    assert_eq!(why(&then, 2, &slack("general - Acme - 1 new item - Slack")), Ok(2));
    // A page and a window in the window have titles too.
    for kind in ["Document", "Window"] {
        let page = |title: &str| {
            format!("1 Window Browser\n 2 {kind} {title}\n  3 Button Next\n  4 {kind} {title}")
        };
        let then = page("(2) Inbox - Mail");
        assert_eq!(why(&then, 3, &page("(3) Inbox - Mail")), Ok(3));
        assert_eq!(why(&then, 2, &page("(3) Inbox - Mail")), Ok(2));
        assert_eq!(why(&then, 3, &page("(2) Sent - Mail")), CHANGED);
        assert_eq!(why(&then, 2, &page("(2) Sent - Mail")), CHANGED);
        // `Print` is for what stands beside it, whose title can count on too.
        let beside = |id: i32, title: &str| {
            format!("1 Window Files\n 2 Button Print\n 3 {kind} {title}\n {id} CheckBox All pages")
        };
        let then = beside(4, "(2) Aims");
        assert_eq!(why(&then, 2, &beside(4, "(3) Aims")), Ok(2), "{kind}");
        assert_eq!(why(&then, 2, &beside(5, "(3) Aims")), Ok(2), "{kind}, and a part built anew");
        assert_eq!(why(&then, 2, &beside(4, "(2) Notes")), CHANGED, "{kind}");
    }
}

#[test]
fn an_item_stays_next_to_the_same_one() {
    let open = |files: &[&str]| {
        let files = lines(files.iter().zip(10..), |(file, id)| format!("  {id} ListItem {file}"));
        format!("1 Window Open\n 2 Edit Folder\n 3 List Files\n{files}\n 4 Button Open")
    };
    let then = open(&["aims.txt", "invoice.pdf", "notes.txt"]);
    for (files, expected) in [
        ("aims.txt invoice.pdf setup.exe", Ok(11)),
        ("a.txt invoice.pdf notes.txt", Ok(11)),
        ("a.txt invoice.pdf setup.exe", CHANGED),
        ("old.txt aims.txt invoice.pdf", Ok(12)),
        ("old.txt setup.exe invoice.pdf", CHANGED),
        ("setup.exe invoice.pdf", CHANGED),
        ("old.txt aims.txt notes.txt", CHANGED),
    ] {
        let files: Vec<&str> = files.split(' ').collect();
        assert_eq!(why(&then, 11, &open(&files)), expected, "{files:?}");
    }
    let one = open(&["notes.txt"]);
    assert_eq!(why(&one, 10, &open(&["notes.txt", "setup.exe"])), Ok(10));
    assert_eq!(why(&one, 10, &one.replace("10 ListItem", "20 ListItem")), Ok(20), "built anew");
    // That it was the first says nothing, and neither does another number.
    let then = open(&["aims.txt", "photo1.png"]);
    assert_eq!(why(&then, 10, &open(&["aims.txt", "photo2.png"])), CHANGED);
    let song = |time: &str| open(&["aims.txt", &format!("song, {time}")]);
    assert_eq!(why(&song("0:41"), 10, &song("0:51")), Ok(10), "a clock went on");
    let tabs = |files: &[&str]| open(files).replace("ListItem", "TabItem");
    let then = tabs(&["aims.txt", "invoice.pdf", "notes.txt"]);
    assert_eq!(why(&then, 11, &tabs(&["a", "invoice.pdf", "b"])), Ok(11), "tabs are no list");
    assert_eq!(why(&then, 11, &tabs(&["aims.txt", "b", "notes.txt"])), CHANGED);
    let close = |files: &[&str]| {
        let tab =
            |(file, id): (&&str, i32)| format!("  {id} TabItem {file}\n   {id}0 Button Close");
        format!("1 Window Code\n 2 Tab\n{}", lines(files.iter().zip(10..), tab))
    };
    let then = close(&["aims.txt", "invoice.pdf", "notes.txt"]);
    assert_eq!(why(&then, 110, &close(&["a", "invoice.pdf", "b"])), Ok(110), "nor the button");
    assert_eq!(why(&then, 110, &close(&["aims.txt", "b", "notes.txt"])), CHANGED);
    // An item is called by its first text, and its cells are in it.
    let table = |first: &str, size: &str, third: &str| {
        let row = |id: i32, name: &str, size: &str| {
            format!(
                "  {id} DataItem {name}, {size}\n   {} DataItem {name}\n    {} Text {name}\n   \
                 {} DataItem {size}\n    {} Button Open",
                id + 1,
                id + 2,
                id + 3,
                id + 4
            )
        };
        let rows = [row(10, first, size), row(20, "Budget", "2 MB"), row(30, third, size)];
        format!("1 Window Files\n 2 Table\n{}", rows.join("\n"))
    };
    let then = table("Aims", "1 MB", "Notes");
    assert_eq!(why(&then, 24, &table("Aims", "3 MB", "Photo")), Ok(24));
    assert_eq!(why(&then, 24, &table("Song", "1 MB", "Notes")), Ok(24));
    assert_eq!(why(&then, 24, &table("Song", "1 MB", "Photo")), CHANGED);
    assert_eq!(why(&then, 24, &then.replace("2 MB", "5 MB")), CHANGED);
}

#[test]
fn only_an_item_of_the_same_list_is_a_neighbour() {
    for (then, element, was, now, expected) in [
        // The list's own header, what is in the item, and the item that it is in.
        (
            "3 HeaderItem Name\n  4 ListItem a\n  5 ListItem b",
            4,
            "ListItem b",
            "ListItem c",
            CHANGED,
        ),
        ("3 ListItem a\n   4 ListItem a1\n  5 ListItem b", 3, "a1", "a2", Ok(3)),
        ("3 ListItem a\n  4 MenuItem More\n  5 ListItem b", 3, "ListItem b", "ListItem c", CHANGED),
        ("3 ListItem a\n   4 ListItem a1\n   5 ListItem a2", 4, "a2", "a3", CHANGED),
        // Each item can have a holder of its own.
        (
            "3 Group\n   4 ListItem a\n  5 Group\n   6 ListItem b",
            4,
            "ListItem b",
            "ListItem c",
            CHANGED,
        ),
        // One whose first text is not there yet is called by the next.
        (
            "3 ListItem\n   4 Text\n   5 Text a\n  6 ListItem\n   7 Text\n   8 Text b",
            3,
            "Text b",
            "Text c",
            CHANGED,
        ),
        // What is in an item of a tree is not what it is called.
        ("3 TreeItem a\n   4 TreeItem\n    5 Text a1", 3, "a1", "a2", Ok(3)),
    ] {
        let then = format!("1 Window Files\n 2 List Files\n  {then}");
        assert_eq!(why(&then, element, &then), Ok(element));
        assert_eq!(why(&then, element, &then.replace(was, now)), expected, "{was} in {then}");
    }
}

#[test]
fn what_is_in_an_item_or_a_button_is_what_it_says() {
    let window = "
1 Window Shop
 2 List Hotels
  3 ListItem
   4 Text Hotel Rome
   5 Text Two nights
 6 Button
  7 Text Book
  8 Text Two rooms
 9 Edit Name
  10 Text Ana";
    assert_eq!(why(window, 3, &window.replace("Two nights", "Three nights")), CHANGED);
    assert_eq!(why(window, 6, &window.replace("Two rooms", "Three rooms")), CHANGED);
    assert_eq!(why(window, 9, &window.replace("Ana", "Ana B")), Ok(9), "what is typed is not");
}

#[test]
fn a_window_without_a_text_is_known_by_its_buttons() {
    let tools = "1 Window Tools\n 2 Button Cut\n 3 Button Paste\n 4 CheckBox Grid";
    assert_eq!(why(tools, 3, &tools.replace("Cut", "Copy")), Ok(3));
    assert_eq!(why(tools, 3, &tools.replace(" 2 Button Cut\n", "")), CHANGED);
    assert_eq!(why(tools, 3, &tools.replace("Grid", "Ruler")), CHANGED);
    // Where there is a text, the nearest part that has one is what counts.
    let mail = "
1 Window Mail
 2 Pane
  3 Text Lunch?
  4 Text Ana
  5 Text Noon
  6 ToolBar
   7 CheckBox Bold
   8 Button Flag";
    refuses(mail, 8, &[&[("Text Ana", "Text Ben")]]);
}

#[test]
fn a_clock_that_heads_a_part_goes_on() {
    let player =
        |time: &str| format!("1 Window Player\n 2 Pane\n  3 Text {time}\n  4 Button Pause");
    assert_eq!(why(&player("0:41"), 4, &player("0:51")), Ok(4));
    assert_eq!(why(&player("0:41"), 4, &player("3:41")), CHANGED);
}

#[test]
fn an_item_of_a_tree_stays_under_the_same_ones() {
    let tree = |files: &[&str]| {
        let files = lines(files.iter().zip(10..), |(file, id)| format!("  {id} TreeItem {file}"));
        format!("1 Window Code\n 2 Tree Files\n{files}")
    };
    let then = tree(&["client", "src", "index.ts", "server", "test"]);
    assert_eq!(why(&then, 12, &tree(&["client", "src", "index.ts", "docs"])), Ok(12));
    let moved = tree(&["client", "server", "src", "index.ts", "test"]);
    assert_eq!(why(&then, 12, &moved), CHANGED);
    let same_place = tree(&["server", "src", "index.ts", "test"]);
    assert_eq!(why(&then, 12, &same_place), CHANGED);
    // The three before it count.
    let deep = tree(&["app", "client", "src", "ui", "index.ts"]);
    let other = |first: &str, second: &str| tree(&[first, second, "src", "ui", "index.ts"]);
    assert_eq!(why(&deep, 14, &other("web", "client")), Ok(14));
    assert_eq!(why(&deep, 14, &other("app", "server")), CHANGED);
    let first = tree(&["index.ts", "server"]);
    assert_eq!(why(&first, 10, &tree(&["index.ts", "docs"])), Ok(10));
    assert_eq!(why(&first, 10, &tree(&["client", "index.ts", "server"])), CHANGED);
    // Where the tree has levels, what is in an item is not what it is.
    let levels = "
1 Window Code
 2 Tree Files
  3 TreeItem client
   4 TreeItem index.ts
   5 TreeItem readme.md
  6 TreeItem server
   7 TreeItem index.ts";
    assert_eq!(why(levels, 3, &levels.replace("readme.md", "aims.md")), Ok(3));
    assert_eq!(why(levels, 7, &levels.replace("server", "docs")), CHANGED);
}

#[test]
fn a_form_goes_on_while_it_is_filled_in() {
    let form = "
1 Window Sign up
 2 Text Your account
 3 Edit First name
 4 Text Required
 5 Edit Last name
 6 Text Required
 7 Button Next";
    let filled = form.replacen(" 4 Text Required\n", "", 1);
    assert_eq!(why(form, 5, &filled), Ok(5));
    for id in [4, 14] {
        let other = form.replace("4 Text Required", &format!("{id} Text Too short"));
        assert_eq!(why(form, 5, &other), CHANGED, "{id}");
    }
    assert_eq!(why(form, 5, &filled.replace("6 Text Required", "6 Text Too short")), CHANGED);
}

#[test]
fn an_answer_goes_to_the_question_it_was_chosen_for() {
    let question = "
1 Window Files
 2 Text Delete Report.docx?
 3 Button Yes
 4 Button No";
    let next = question.replace("Report.docx", "Budget.xlsx");
    assert_eq!(check(&read(question), 3, question), Ok(3));
    assert_eq!(check(&read(question), 3, &next), Err((Stale::Changed, None)));
    let inside = |question: &str| format!("30 Window Studio{}", question.replace('\n', "\n "));
    assert_eq!(why(&inside(question), 3, &inside(&next)), CHANGED);
    let copying = |percent: u32, megabytes: u32| {
        format!(
            "1 Window {percent}% complete\n 2 Text Copying 40 items\n 3 Text {percent}% complete\n \
             4 Text {megabytes} MB of 90 MB\n 5 Button Cancel"
        )
    };
    let then = read(&copying(43, 12));
    assert_eq!(check(&then, 5, &copying(57, 12)), Ok(5));
    assert_eq!(check(&then, 5, &copying(57, 13)), Err((Stale::Changed, None)));
    let then = refused(&then, 5, &copying(57, 13));
    assert_eq!(check(&then, 5, &copying(61, 14)), Ok(5), "it wants to cancel, however far it is");
}

#[test]
fn an_item_that_only_its_place_tells_apart_stays_between_the_same_ones() {
    let list = |names: &str| {
        let row = |(id, name): (i32, &str)| {
            format!("  {id} ListItem\n   {} Text {name}\n   {} Button Call", id + 1, id + 2)
        };
        let rows = lines((1..).map(|at| at * 10).zip(names.split(' ')), row);
        format!("1 Window People\n 2 List People\n{rows}")
    };
    let then = list("Ana Ben Ben Cleo");
    for (names, expected) in [
        ("Ana Ben Ben Cleo", Ok(22)),
        ("Ana Ben Ben Dan", Ok(22)),
        ("Ben Ben Cleo", CHANGED),
        ("Ana Ben Cleo", CHANGED),
        ("Dan Ben Ben Cleo", CHANGED),
    ] {
        assert_eq!(why(&then, 22, &list(names)), expected, "{names}");
    }
    // Before the first and after the last there is nothing.
    let then = list("Ben Ben Ben");
    assert_eq!(why(&then, 12, &list("Ben Ben Ben Ana")), Ok(12));
    assert_eq!(why(&then, 22, &list("Ben Ben")), CHANGED);
    assert_eq!(why(&then, 32, &list("Ana Ben Ben")), Ok(32));
    let anew = then.replace(" 20 ListItem", " 40 ListItem").replace(" 21 Text", " 41 Text");
    assert_eq!((why(&then, 12, &anew), why(&then, 32, &anew)), (Ok(12), Ok(32)));
}
