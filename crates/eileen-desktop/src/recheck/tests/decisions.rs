//! Buttons that send, delete or decide: what they are about can stand anywhere in the window.

use super::*;

#[test]
fn what_decides_can_be_about_a_short_list() {
    let files = "
1 Window Delete files
 2 Text These files will be deleted for good:
 3 List
  4 ListItem Report.docx
 5 Button Delete
 6 Button Cancel";
    refuses(files, 5, &[&[("Report.docx", "Budget.xlsx")]]);
    assert_eq!(why(files, 6, &files.replace("Report.docx", "Budget.xlsx")), Ok(6));
    let table = "
1 Window Approvals
 2 Document Approvals
  3 Text Expense request
  4 Table Details
   5 DataItem
    6 DataItem Requested by
     7 Text Requested by
    8 DataItem Ana
     9 Text Ana
   10 DataItem
    11 DataItem Amount
     12 Text Amount
    13 DataItem 50 EUR
     14 Text 50 EUR
  15 Button Approve
  16 Button Pay";
    for button in [15, 16] {
        refuses(table, button, &[&[("Ana", "Ben")], &[("50 EUR", "5,000 EUR")]]);
    }
    let mail = "
1 Window Inbox - Mail
 2 Window New message
  3 Text To
  4 List To
   5 ListItem ana@example.org
  6 Edit Subject
  7 Edit Message
  8 Button Send";
    refuses(mail, 8, &[&[("ana@", "everyone@")], &[("   5 ListItem ana@example.org\n", "")]]);
    // A row can have a list of its own.
    let row = "
1 Window Requests
 2 List Requests
  3 ListItem
   4 Text Expense by Ana
   5 List
    6 ListItem Taxi, 23 EUR
   7 Button Approve
  8 ListItem
   9 Text Expense by Ben
   10 Button Approve";
    refuses(row, 7, &[&[("Taxi, 23 EUR", "Hotel, 900 EUR")]]);
    // However long the list is that it is a row of, whose own lists say nothing outside it.
    let more = lines(20..40, |id| {
        format!(
            "  {id} ListItem\n   {id}1 Text Bill {id}\n   {id}2 List\n    {id}3 ListItem {id} EUR"
        )
    });
    let long = format!("{row}\n{more}\n 9 Button Print\n 12 Button Delete");
    refuses(&long, 7, &[&[("Taxi, 23 EUR", "Hotel, 900 EUR")]]);
    assert_eq!(why(&long, 7, &long.replace("20 EUR", "90 EUR")), Ok(7));
    assert_eq!(why(&long, 12, &long.replace("20 EUR", "90 EUR")), Ok(12));
    let menu = "
1 Window Files
 2 Menu
  3 MenuItem Report.docx
  4 MenuItem Rename
  5 MenuItem Delete";
    refuses(menu, 5, &[&[("Report.docx", "Budget.xlsx")]]);
    assert_eq!(why(menu, 4, &menu.replace("Delete", "Remove")), Ok(4));
}

#[test]
fn what_is_in_a_long_list_comes_and_goes() {
    // That is so wherever the list stands.
    let chat = |count: i32, first: &str, button: &str| {
        let rows = lines(2..=count, |row| format!("  {} ListItem Message {row}", 100 + row));
        let list = format!(" 2 List\n  3 ListItem {first}\n{rows}");
        [
            format!("1 Window Chat\n{list}\n 5 {button}"),
            format!("1 Window Chat\n 5 {button}\n{list}"),
        ]
    };
    for (count, button, expected) in
        [(10, "Button Send", CHANGED), (11, "Button Send", Ok(5)), (10, "Button Emoji", Ok(5))]
    {
        for (then, now) in chat(count, "One", button).iter().zip(chat(count, "Two", button)) {
            assert_eq!(why(then, 5, &now), expected, "{then}");
        }
    }
    // One more makes it a long one, and changes nothing before it.
    let [then, _] = chat(10, "One", "Button Send");
    let [now, _] = chat(11, "One", "Button Send");
    assert_eq!(why(&then, 5, &now), Ok(5));
    assert_eq!(why(&then, 5, &now.replace("ListItem One", "ListItem Two")), CHANGED);
    // The tabs and folders of a window lead to something else.
    for kind in ["TabItem", "TreeItem"] {
        let window = format!("1 Window Mail\n 2 List\n  3 {kind} Sent (2)\n 4 Button Delete");
        assert_eq!(why(&window, 4, &window.replace("(2)", "(3)")), Ok(4), "{kind}");
    }
}

#[test]
fn what_decides_goes_with_every_number_beside_it() {
    let request = |ana: &str, amount: &str, button: &str| {
        format!(
            "1 Window Approvals\n 2 Pane\n  3 Text Request\n  4 {ana}\n  5 Text {amount}\n  \
             6 Button {button}"
        )
    };
    for button in ["Approve", "Yes", "OK", "Ablehnen", "はい", "Accept"] {
        for (amount, other) in [
            ("5 %", "90 %"),
            ("50 EUR", "5,000 EUR"),
            ("VAT 19% 50 EUR", "VAT 19% 5,000 EUR"),
            ("Monday 14:00", "Monday 14:10"),
        ] {
            let then = request("Text Ana", amount, button);
            refuses(&then, 6, &[&[(amount, other)], &[("Text Ana", "Text Ben")]]);
        }
        let then = request("Button Ana", "Wants to join", button);
        refuses(&then, 6, &[&[("Button Ana", "Button Ben")]]);
        // Neither do they change once the caller has seen that they do.
        for [was, seen, now] in [["50 EUR", "60 EUR", "5,000 EUR"], ["5 %", "10 %", "90 %"]] {
            let [was, seen, now] = [was, seen, now].map(|now| request("Text Ana", now, button));
            let then = refused(&read(&was), 6, &seen);
            assert_eq!(check(&then, 6, &seen), Ok(6));
            assert!(check(&then, 6, &now).is_err(), "{now}");
        }
    }
    let then = read(&request("Text Ana", "5 %", "Mute"));
    assert_eq!(check(&then, 6, &request("Text Ana", "90 %", "Mute")), Ok(6));
    // The question can stand in another part of the window.
    let question = "
1 Window Files
 2 Pane
  3 Image Warning
  4 Text Remove Report.docx?
 5 Pane
  6 Hyperlink Learn more
  7 Button Yes
  8 Button No";
    refuses(question, 7, &[&[("Report.docx", "Budget.xlsx")]]);
    let offer = "
1 Window Offers
 2 Group Discount 5 %
  3 Pane
   4 Text Ana
   5 Button Accept";
    refuses(offer, 5, &[&[("5 %", "90 %")]]);
    // A person can be a button, and what is typed goes to them.
    let chat = "
1 Window Chat
 2 Pane
  3 Button Ana
  4 Button Call
  5 Edit Type a message
  6 Button Emoji";
    for (element, expected) in [(5, CHANGED), (6, Ok(6))] {
        let other = chat.replace("Button Ana", "Button Ben");
        assert_eq!(why(chat, element, &other), expected, "{element}");
    }
}

#[test]
fn a_toolbar_goes_with_what_is_open_and_marked() {
    let window = |toolbar: &str, status: &str| {
        format!(
            "1 Window Documents\n 2 ToolBar\n  3 Button New\n  4 Button Delete\n  5 Button \
             Properties{toolbar}\n 6 List Items View\n  7 ListItem Budget.xlsx\n  8 ListItem \
             Report.docx\n 9 StatusBar\n  10 Text {status}"
        )
    };
    let then = window("", "1 item selected");
    refuses(&then, 4, &[&[("1 item selected", "2 items selected")]]);
    assert_eq!(why(&then, 5, &window("", "2 items selected")), Ok(5));
    // What it says may change once the caller has seen twice that it does.
    let marked: Vec<String> =
        (2..7).map(|count| window("", &format!("{count} items selected"))).collect();
    assert_eq!(refusals(4, &marked), 2);
    // With many buttons, and with a text of its own, the bar is about the rest all the same.
    let tools = lines(20..50, |id| format!("  {id} Button Tool {id}"));
    for more in [tools.as_str(), "  20 Text Mail"] {
        let mail = |what: &str| {
            format!(
                "1 Window Mail\n 2 ToolBar\n  3 Button Delete\n  4 Button Flag\n{more}\n 5 Pane\n  \
                 6 Document {what}\n   7 Button Call\n    8 Text Call\n 9 StatusBar Ready"
            )
        };
        let then = mail("Invoice from Ana");
        refuses(&then, 3, &[&[("Invoice from Ana", "Contract with Ben")], &[("Ready", "Offline")]]);
        for (was, now) in [("Button Call", "Button Hang up"), ("Text Call", "Text Hang up")] {
            assert_eq!(why(&then, 3, &then.replace(was, now)), CHANGED, "{now}");
            assert_eq!(why(&then, 4, &then.replace(was, now)), Ok(4), "{now}");
        }
        assert_eq!(why(&then, 4, &then.replace("Ready", "Offline")), Ok(4));
    }
}

#[test]
fn names_count_in_their_order() {
    // The same elements with other words.
    let bank = "
1 Window Bank
 2 Pane
  3 Text From
  4 Text Checking
  5 Text To
  6 Text Savings
  7 Text 500 EUR
  8 Button Transfer
  9 Button Details";
    for button in [8, 9] {
        let swapped = [("Checking", "*"), ("Savings", "Checking"), ("*", "Savings")];
        refuses(bank, button, &[&swapped]);
        // New elements for all of them.
        let anew = [("3 Text", "13 Text"), ("4 Text", "14 Text"), ("5 Text", "15 Text")];
        let anew = [&anew[..], &[("6 Text", "16 Text"), ("7 Text", "17 Text")]].concat();
        let now = anew.iter().fold(bank.to_owned(), |now, (was, is)| now.replace(was, is));
        assert_eq!(why(bank, button, &now), Ok(button));
        refuses(bank, button, &[&[&anew[..], &swapped].concat()]);
    }
    let chat = "1 Window Chat\n 2 Pane\n  3 Text Ana\n  4 Edit Type a message\n  5 Button Send";
    let team = "3 Text Team\n  6 Text Ana\n  7 Text Hello all";
    refuses(chat, 4, &[&[("3 Text Ana", team)], &[("3 Text Ana", &team.replace("3 T", "8 T"))]]);
    refuses(chat, 5, &[&[("3 Text Ana", team)], &[("3 Text Ana", &team.replace("3 T", "8 T"))]]);
    // Ana's request is done, and the buttons are those of the next one.
    let feed = "
1 Window Requests
 2 Document Requests
  3 Text Ana
  4 Text Two days off
  5 Button Accept
  6 Button Reject";
    let next = "  7 Text Accepted\n  8 Text Ben\n  9 Text Ten days off\n  10 Button Accept";
    refuses(feed, 5, &[&[("  5 Button Accept", next)]]);
    let first = "  3 Text Ben\n  4 Text Ten days off\n  5 Button Accept\n  7 Text Ana";
    let first = first.to_owned() + "\n  8 Text Two days off\n  9 Text Accepted";
    let ana = "  3 Text Ana\n  4 Text Two days off\n  5 Button Accept";
    refuses(feed, 5, &[&[(ana, &first)]]);
    // The first name in a list is that of the second row, and that row is done.
    let rows =
        "1 Window Files\n 2 List\n  3 Text\n  4 Button Open\n  5 Text Report\n  6 Button Open";
    let next = "  7 Text Done\n  8 Text Budget\n  9 Button Open";
    let gone = [("  3 Text\n  4 Button Open\n", ""), ("  6 Button Open", next)];
    refuses(rows, 6, &[&gone, &gone[1..]]);
    // One of two that said the same is another now.
    let twice = |id: i32, who: &str, button: i32| {
        format!(
            "1 Window Requests\n 2 Pane\n  {id} Text Requested by\n  {} Text Ana\n  {} Text For\n  \
             {} Text {who}\n  {button} Button Details",
            id + 1,
            id + 2,
            id + 3
        )
    };
    let then = twice(3, "Ana", 7);
    for button in [7, 17] {
        assert_eq!(why(&then, 7, &twice(13, "Ana", button)), Ok(button));
        assert!(why(&then, 7, &twice(13, "Ben", button)).is_err(), "{button}");
    }
}

#[test]
fn an_item_goes_with_what_stands_above_its_list() {
    let settings = "
1 Window Settings
 2 Pane
  3 Text Camera
  4 Text Let apps use it
  5 List Apps
   6 ListItem
    7 Text Zoom
    8 Button Change
   9 ListItem
    10 Text Teams
    11 Button Change
  12 Text Help";
    // That is what comes first, and what stands right above it.
    refuses(settings, 8, &[&[("Camera", "Microphone")], &[("Let apps", "No apps")]]);
    let more = settings.replace("  4 Text Let", "  13 Text On\n  4 Text Let");
    assert_eq!(why(&more, 8, &more.replace("Text On", "Text Off")), Ok(8));
    assert_eq!(why(settings, 8, &settings.replace("Help", "Feedback")), Ok(8));
    let after = settings.replace("  3 Text Camera\n  4 Text Let apps use it\n", "");
    assert_eq!(why(&after, 8, &after.replace("Help", "Feedback")), Ok(8), "nothing heads it");
    let menu = "
1 Window Chat
 2 Document general
  3 Text Ana
  4 Text Lunch?
  5 Menu Message actions
   6 MenuItem Copy link
   7 MenuItem Pin";
    refuses(menu, 7, &[&[("Ana", "Ben")]]);
    // The picture at a file is no name for it.
    let icons = "
1 Window Drive
 2 List Files
  3 ListItem
   4 Image PDF
   5 Text aims.pdf
   6 Button Open
  7 ListItem
   8 Image PDF
   9 Text notes.pdf
   10 Button Open";
    refuses(icons, 10, &[&[("aims.pdf", "rent.pdf")], &[("notes.pdf", "rent.pdf")]]);
}

#[test]
fn what_moves_by_itself_stops_nothing_for_long() {
    // What a button says does not count for the ones beside it, however it says it.
    let call = "
1 Window Call
 2 ToolBar
  3 Button Mute
   4 Text Mute
  5 Button Raise hand
   6 Text Raise hand
 7 ToolTip Raise hand (Ctrl+Y)
 8 ListItem Ana
  9 Text Ana
  10 Button Follow
   11 Text Follow";
    for (was, now, element) in [
        ("Mute", "Unmute", 5),
        (" 7 ToolTip Raise hand (Ctrl+Y)\n", "", 5),
        ("Text Follow", "Text Unfollow", 8),
    ] {
        assert_eq!(why(call, element, &call.replace(was, now)), Ok(element), "{now}");
    }
    refuses(call, 5, &[&[("6 Text Raise hand", "6 Text Lower hand")]]);
    // A number that goes on changing stops a caller once.
    let mail = |unread: u32| {
        format!(
            "1 Window Mail\n 2 Tree Folders\n  3 TreeItem Inbox {unread} unread\n  4 TreeItem \
             Drafts\n 5 Text {unread} unread\n 6 Pane\n  7 Text Lunch?\n  8 Button Print"
        )
    };
    for element in [4, 8] {
        let then = read(&mail(3));
        assert_eq!(check(&then, element, &mail(4)).unwrap_err().0, Stale::Changed, "{element}");
        let then = refused(&then, element, &mail(4));
        assert_eq!(check(&then, element, &mail(5)), Ok(element), "{element}");
    }
}

#[test]
fn what_decides_can_be_about_anything_that_the_window_shows() {
    for (window, element, was, is) in [
        // A button, a field, or a group that only its name shows.
        (
            "2 Pane\n  3 Text To\n  4 Button ana@\n 5 Pane\n  6 Text Draft saved\n  7 Button Send",
            7,
            "ana@",
            "everyone@",
        ),
        ("2 Edit To\n  3 Text Ana\n 4 Edit Message\n 5 Button Send", 5, "Ana", "Everyone"),
        ("2 ComboBox To\n  3 Text Ana\n 4 Pane\n  5 Button Transfer", 5, "Ana", "Ben"),
        ("2 Group Ana\n 3 Pane\n  4 Text Type a message\n  5 Button Send", 5, "Ana", "Ben"),
        // What comes after it, and what heads its column.
        (
            "2 Text Expense\n 3 Button Approve\n 4 Table\n  5 DataItem\n   6 DataItem 50 EUR",
            3,
            "50 EUR",
            "5,000 EUR",
        ),
        (
            "2 Table\n  3 Header\n   4 HeaderItem 10 EUR a month\n  5 DataItem\n   6 Button Buy",
            6,
            "10 EUR",
            "100 EUR",
        ),
        // It says what is meant in the first line, and has a text of its own.
        (
            "2 Hyperlink Users\n 3 Text Ana\n 4 Pane\n  5 Text Danger zone\n  6 Button Suspend",
            6,
            "Ana",
            "Ben",
        ),
        ("2 Text Interest 3.5 %\n 3 Pane\n  4 Text I agree\n  5 Button Sign", 5, "3.5", "9.9"),
    ] {
        let window = format!("1 Window Any\n {window}");
        refuses(&window, element, &[&[(was, is)]]);
    }
    // A time or a percentage in the title is what it decides on too.
    for (title, was, is) in
        [("Dentist - 10:00 - Calendar", "10:00", "17:30"), ("Offer 5 % - Shop", "5 %", "90 %")]
    {
        let then = format!("1 Window {title}\n 2 Button Accept");
        assert_eq!(why(&then, 2, &then), Ok(2));
        assert_eq!(why(&then, 2, &then.replace(was, is)), Err(Stale::OtherContent), "{title}");
    }
}

#[test]
fn a_control_decides_by_what_it_is_called() {
    let decides = |control: &str| {
        let window = format!(
            "1 Window Mail\n 2 ToolBar\n  3 Text Inbox\n  4 {control}\n 5 Pane\n  6 Text Lunch?"
        );
        assert_eq!(why(&window, 4, &window), Ok(4));
        why(&window, 4, &window.replace("Lunch?", "Contract")) == CHANGED
    };
    for name in [
        "Delete",
        "Forward",
        "Archive",
        "Report spam",
        "Call",
        "Join",
        "Restart",
        "Shut down",
        "Restore",
        "End task",
        "Suspend",
        "Revoke",
        "Refund",
        "Sign",
        "Order",
        "Weiterleiten",
        "Transférer",
        "Reenviar",
        "Inoltra",
        "Encaminhar",
        "Doorsturen",
        "Przekaż dalej",
        "Переслать",
        "転送",
        "转发",
        "轉寄",
        "전달",
    ] {
        assert!(decides(&format!("Button {name}")), "{name}");
    }
    for name in [
        "Flag",
        "Print",
        "Next",
        "Weiter",
        "Mute",
        "Sign in",
        "Sign out",
        "Address book",
        "Order history",
        "Order by date",
        "Sort order",
    ] {
        assert!(!decides(&format!("Button {name}")), "{name}");
    }
    // A button can be called by the text in it. A field, a page or an item is no button.
    assert!(decides("Button\n   7 Text Delete"));
    assert!(!decides("Group\n   7 Text Delete"));
    assert!(!decides("Button Flag\n   7 Text Delete"));
    for kind in ["MenuItem", "SplitButton", "Hyperlink", "Text"] {
        assert!(decides(&format!("{kind} Delete")), "{kind}");
    }
    for kind in ["Edit", "ComboBox", "Document", "ListItem", "TabItem", "TreeItem", "DataItem"] {
        assert!(!decides(&format!("{kind} Delete")), "{kind}");
    }
}

#[test]
fn what_decides_in_a_row_goes_with_the_texts_in_no_other() {
    let requests = "
1 Window Requests
 2 ToolBar
  3 Button Mute
 4 Text Requests
 5 List Since 0:41
  6 ListItem
   7 Text Ana
   8 Button Approve
  9 ListItem
   10 Text Ben
   11 Button Approve
  17 ListItem
   18 Text Dan
   19 Button Approve
 12 List Done
  13 ListItem Cleo
 14 Pane
  15 Text A fee of 5 %
  20 Text It is 9:41";
    refuses(requests, 11, &[&[("5 %", "90 %")], &[("A fee", "No fee")], &[("0:41", "0:51")]]);
    let news = (" 4 Text Requests", " 16 Text New version\n 4 Text Requests");
    let clock = ("9:41", "9:42");
    for (was, now) in
        [("Button Mute", "Button Unmute"), ("Cleo", "Eve"), ("Text Dan", "Text Eve"), clock, news]
    {
        assert_eq!(why(requests, 11, &requests.replace(was, now)), Ok(11), "{now}");
    }
    let open = requests.replace("Approve", "Open");
    for (was, now) in [("A fee", "No fee"), ("5 %", "90 %"), ("0:41", "0:51")] {
        assert_eq!(why(&open, 11, &open.replace(was, now)), Ok(11), "{now}");
    }
}
