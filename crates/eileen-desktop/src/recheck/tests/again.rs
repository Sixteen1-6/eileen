//! A caller that was refused, and chooses the same element again in the read that it got.

use super::*;

#[test]
fn a_caller_is_refused_twice_at_most() {
    let online = ["online", "typing", "online", "typing", "online"];
    let left = ["58", "48", "38", "28", "18"];
    let banners = ["31 Text Sale", "32 Text Shoes", "33 Text Bags", "34 Text Hats", "35 Text Sale"];
    for (window, element, says, times) in [
        // A line below a name, or the name itself, goes between two words.
        ("2 Pane\n  3 Text Ana\n  4 Text {}\n  5 Text Lunch?\n  6 Edit Message", 6, online, 2),
        ("2 Pane\n  3 Text {}\n  4 Text Lunch?\n  6 Edit Message", 6, online, 2),
        ("2 Text Connecting{}\n 6 Button Close", 6, [".", "..", "...", ".", ".."], 2),
        // So does the text above the part that it is in, and a button beside a field.
        ("2 Text {}\n 3 Pane\n  4 Text Notes\n  6 Edit Message", 6, online, 2),
        ("2 Text Music\n 6 Edit Search\n 7 Button {}", 6, online, 2),
        // One in a part of its own is built anew each time.
        ("2 Pane\n  {}\n 3 Pane\n  4 Text Notes\n  6 Edit Message", 6, banners, 2),
        // What the window says of itself is none of what stands beside `Send`.
        ("2 Text Ana\n 6 Button Send\n 3 StatusBar\n  4 Text {}", 6, online, 2),
        // A number goes on.
        ("2 Text Welcome\n 3 Text {} seconds left\n 6 Button Next", 6, left, 1),
        ("2 Text {} seconds left\n 6 Button Next", 6, left, 2),
        ("2 Text Shoes\n 3 Text Ends in {} s\n 6 Button Buy now", 6, left, 2),
        ("2 Text Shoes\n 3 Text 0:{} left\n 6 Button Buy now", 6, left, 1),
        ("2 Text Shoes\n 3 Text 0:{} left\n 6 Button Next", 6, left, 0),
        ("2 Text DAX\n 3 Text {}%\n 6 Button Next", 6, ["+5", "-1", "+7", "-3", "+2"], 2),
        ("2 Text {}%\n 3 Pane\n  4 Text Copying\n  6 Button Next", 6, left, 0),
        ("2 Text Ticket {}\n 3 Pane\n  4 Text Notes\n  6 Edit Message", 6, left, 1),
        ("2 Pane Ticket {}\n  3 Pane\n   4 Text Notes\n   6 Edit Message", 6, left, 2),
        // Another chat of a list says what was written last, or goes.
        ("2 List\n  6 ListItem Ana\n  4 ListItem Ben, {}", 6, online, 2),
        ("2 List\n  6 ListItem\n   4 Text setup.exe\n   5 Text {} s left", 5, left, 4),
        ("2 List\n  6 ListItem\n   4 Text setup.exe\n   5 Text {} s left", 6, left, 1),
        // Beside what decides words never change, because these can be what it decides on.
        ("2 Text Ana\n 3 Text {}\n 6 Button Send", 6, online, 4),
    ] {
        let reads = says.map(|says| format!("1 Window Any\n {}", window.replace("{}", says)));
        assert_eq!(refusals(element, &reads), times, "{window}");
    }
    // Far from it they do, and a heading counts however far it is.
    let far = lines(20..20 + i32::try_from(NAMES).unwrap(), |id| format!(" {id} Text Line {id}"));
    for (window, says, times) in [
        ("6 Button Send\n{far}\n 4 Text {}", online, 2),
        ("6 Button Send\n{far}\n 4 Text {}%", left, 1),
        ("6 Button Send\n{far}\n 4 Text 0:{}", left, 0),
        ("4 Text Ticket {}\n{far}\n 6 Edit Message", left, 2),
        ("4 Text {}%\n{far}\n 6 Edit Message", left, 0),
        ("4 Text Ana\n 5 Text {}\n{far}\n 6 Edit Message", online, 0),
    ] {
        let window = window.replace("{far}", &far);
        let reads = says.map(|says| format!("1 Window Any\n {}", window.replace("{}", says)));
        assert_eq!(refusals(6, &reads), times, "{window}");
    }
    // What a refusal has shown to change may not change less than before.
    let copying = |done: u32, file: &str| {
        format!("1 Window Copy\n 2 Pane\n  3 Text {done}%\n  4 Text {file}\n  6 Button Pause")
    };
    let then = refused(&read(&copying(43, "aims.txt")), 6, &copying(44, "rent.txt"));
    assert_eq!(check(&then, 6, &copying(45, "rent.txt")), Ok(6));
    // One that was built anew has only the names to be known by.
    let ticket = |number: u32, id: u32| {
        format!(
            "1 Window Help\n 2 Text Ticket {number}\n 3 Pane\n  4 Text Zoom\n  {id} Button Open"
        )
    };
    let then = refused(&read(&ticket(41, 5)), 5, &ticket(42, 5));
    assert_eq!(check(&then, 5, &ticket(43, 5)), Ok(5));
    assert!(check(&then, 5, &ticket(43, 6)).is_err());
    // The first messages of a chat go, whether they are items or texts.
    for (kind, element, times) in
        [("ListItem", 4, 0), ("ListItem", 5, 0), ("Text", 4, 2), ("Text", 5, 2)]
    {
        let reads: Vec<String> = (0..5)
            .map(|nth| {
                let last = lines(nth..nth + 12, |id| format!("  {} {kind} Message {id}", 100 + id));
                format!(
                    "1 Window Chat\n 2 Text Ana\n 3 List Messages\n{last}\n 4 Edit Say\n 5 Button \
                     Send"
                )
            })
            .collect();
        assert_eq!(refusals(element, &reads), times, "{element} beside a {kind}");
    }
}

#[test]
fn another_number_beside_what_decides_is_never_taken_for_the_first() {
    let total = |total: &str| {
        format!(
            "1 Window Checkout\n 2 Text Total {total} EUR\n 3 Pane\n  4 Text Secure payment\n  5 \
             Button Pay now"
        )
    };
    let then = refused(&read(&total("50")), 5, &total("60"));
    assert_eq!(check(&then, 5, &total("60")), Ok(5));
    assert!(check(&then, 5, &total("5,000")).is_err());
}

#[test]
fn what_the_caller_has_typed_does_not_stop_it() {
    let chat = "
1 Window Chat
 2 Text Ana
 3 Text Type a message
 4 Edit Message
 6 Text Return sends
 5 Button Send
 7 Text Free up to 90 letters";
    // Hints go once something is typed, and some apps call a field by what stands in it.
    let typed = "
1 Window Chat
 2 Text Ana
 4 Edit Hello
  8 Text Hello
 5 Button Send
 7 Text Free up to 90 letters";
    assert_eq!(why(chat, 5, typed), CHANGED);
    let mut then = read(chat);
    then.typed = vec![ElementHandle { hwnd: 7, runtime_id: vec![42, 4] }];
    assert_eq!(check(&then, 5, typed), Ok(5));
    for gone in [" 2 Text Ana\n", "\n 7 Text Free up to 90 letters"] {
        assert!(check(&then, 5, &typed.replace(gone, "")).is_err(), "{gone}");
    }
    // Where something new stands there, or a button has gone, or it stood in another part, that
    // was no hint.
    for (first, is, is_for_all) in [
        ("2 Text Ana", "22 Text Ben", true),
        ("2 Text Ana", "22 Button Ben", false),
        ("2 Button Ana", "", true),
        ("2 Pane\n  3 Text Ana", "2 Pane", true),
    ] {
        for (button, is_refused) in [("Send", true), ("Emoji", is_for_all)] {
            let window = format!("1 Window Chat\n {first}\n 4 Edit Message\n 5 Button {button}");
            let now =
                window.replace(&format!(" {first}\n"), &format!(" {is}\n")).replace("\n \n", "\n");
            let mut then = read(&window);
            assert_eq!(check(&then, 5, &window), Ok(5));
            then.typed = vec![ElementHandle { hwnd: 7, runtime_id: vec![42, 4] }];
            assert_eq!(check(&then, 5, &now).is_err(), is_refused, "{button}, {first} to {is}");
        }
    }
    // A hint can head the window for what stands elsewhere in it.
    let window = "1 Window Chat\n 2 Text Say\n 4 Edit\n 3 Text All read it\n 6 Pane\n  7 Text \
                  Pictures\n  5 Button Smile";
    let mut then = read(window);
    let gone = window.replace(" 2 Text Say\n", "");
    assert!(check(&then, 5, &gone).is_err());
    then.typed = vec![ElementHandle { hwnd: 7, runtime_id: vec![42, 4] }];
    assert_eq!(check(&then, 5, &gone), Ok(5));
    assert!(check(&then, 5, &window.replace("2 Text Say", "22 Text Ben")).is_err());
    // It says more now, and another field may not.
    let mut then = read(typed);
    then.typed = vec![ElementHandle { hwnd: 7, runtime_id: vec![42, 4] }];
    assert_eq!(check(&then, 5, &typed.replace("Hello", "Hello Ana")), Ok(5));
    then.typed.clear();
    assert!(check(&then, 5, &typed.replace("8 Text Hello", "8 Text Hello Ana")).is_err());
    // The field heads nothing for the next one either.
    let form = "1 Window Form\n 2 Edit Ana\n 3 Pane\n  4 Edit";
    let mut then = read(form);
    assert!(check(&then, 4, &form.replace("Ana", "Ben")).is_err());
    then.typed = vec![ElementHandle { hwnd: 7, runtime_id: vec![42, 2] }];
    assert_eq!(check(&then, 4, &form.replace("Ana", "Ben")), Ok(4));
}

/// Some apps call a field by what stands in it.
#[test]
fn a_field_that_the_caller_has_written_into_can_take_another_text() {
    let form = "
1 Window Form
 2 Text Name
 3 Edit Ana
 4 Text Town
 5 Edit Boston
  6 Button Clear
 7 Button Save";
    let after = |typed: i32, element: i32, now: &str| {
        let mut then = read(form);
        then.typed = vec![ElementHandle { hwnd: 7, runtime_id: vec![42, typed] }];
        check(&then, element, now)
    };
    let now = form.replace("Boston", "New York");
    assert_eq!(why(form, 5, &now), CHANGED);
    assert_eq!(after(5, 5, &now), Ok(5));
    assert!(after(3, 5, &now).is_err(), "it has written into another one");
    for (was, is) in [("Town", "Country"), ("5 Edit", "5 Document"), ("5 Edit", "15 Edit")] {
        assert!(after(5, 5, &now.replace(was, is)).is_err(), "{is}");
    }
    // What is in it is none of the caller's words.
    assert_eq!(after(5, 6, form), Ok(6));
    assert!(after(5, 6, &form.replace("Clear", "Send")).is_err());
    // The hint beside it goes with the first text.
    let form = form.replace(" 5 Edit", " 8 Text Where to\n 5 Edit");
    let mut then = read(&form);
    then.typed = vec![ElementHandle { hwnd: 7, runtime_id: vec![42, 5] }];
    assert_eq!(check(&then, 5, &now), Ok(5));
    assert!(check(&then, 5, &now.replace("Town", "Country")).is_err());
}

#[test]
fn a_refusal_says_what_has_changed() {
    let ids = |of: &[ElementHandle]| -> Vec<i32> {
        of.iter().map(|handle| handle.runtime_id[1]).collect()
    };
    let chat = |state: &str, count: u32| {
        format!(
            "1 Window Chat\n 2 Pane\n  3 Text Ana\n  4 Text {state}\n  5 Text {count} new\n  6 \
             Edit Message"
        )
    };
    let then = refused(&read(&chat("online", 3)), 6, &chat("typing", 3));
    assert_eq!((ids(&then.moving.changed), ids(&then.moving.restless)), (vec![4], vec![]));
    let then = refused(&then, 6, &chat("online", 3));
    assert_eq!((ids(&then.moving.changed), ids(&then.moving.restless)), (vec![4], vec![4]));
    // It goes on being known, whether it changes again or not, and once is enough.
    for state in ["online", "typing"] {
        let then = refused(&then, 6, &chat(state, 4));
        assert_eq!((ids(&then.moving.changed), ids(&then.moving.restless)), (vec![4, 5], vec![4]));
        assert_eq!(check(&then, 6, &chat("away", 5)), Ok(6));
    }
    // One that has gone up to the place of another has not changed.
    let gone = chat("online", 3).replace("  3 Text Ana\n", "");
    assert_eq!(refused(&read(&chat("online", 3)), 6, &gone).moving, Moving::NONE);
}
