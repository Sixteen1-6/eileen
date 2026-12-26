//! By what a press is judged, and when the user's yes to it counts.

use super::*;
use crate::categories::Category;

/// The same call for another element of its read.
fn at(args: &Value, index: u32) -> Value {
    let mut args = args.clone();
    args["element"]["index"] = json!(index);
    args
}

/// What the film shows, from the top.
fn shows(desktop: &Desktop, title: &str, inside: &[(&str, &str)]) {
    let film = window(2, "film.exe", title);
    let inside: Vec<_> = inside.iter().map(|(kind, name)| element(&film, kind, name)).collect();
    desktop.screen.show(&[window(1, "notepad.exe", "Notes"), film.clone()]);
    desktop.screen.fill(&film, &inside);
}

/// Puts an element of the film into another one.
fn hold(desktop: &Desktop, held: usize, holder: u32) {
    lock(&desktop.screen.inside.trees).get_mut(&2).unwrap().nodes[held].parent = Some(holder);
}

/// What the user is asked to say yes to, with the reasons.
fn asked(answer: &Answer) -> (Control, Vec<Reason>) {
    let question = answer.question.clone().unwrap_or_else(|| panic!("{}", text(answer)));
    let Deed::Press(control) = question.deed else { panic!("it closes something") };
    (control, question.reasons)
}

/// Many an icon has its words beside it, in the same button. And a page can make a button of
/// anything.
#[tokio::test(start_paused = true)]
async fn what_has_no_name_does_what_stands_in_it() {
    for kind in ["Button", "ListItem*", "TreeItem*", "Group*"] {
        let desktop = with_buttons();
        for (says, sends) in [("Go on", false), ("Send now", true)] {
            shows(&desktop, "Film", &[(kind, ""), ("Text", says)]);
            hold(&desktop, 2, 1);
            let args = at(&desktop.aim(&SOMEBODY, 2, "").await, 1);
            let answer = desktop.press(&SOMEBODY, &args, None).await;
            if sends {
                let (control, reasons) = asked(&answer);
                let asked = (control.name.get().as_str(), reasons);
                assert_eq!(asked, (says, vec![Reason::SendLikeControl]), "{kind}");
            } else {
                let kind = kind.trim_end_matches('*');
                let pressed = format!("Pressed {kind} \"Go on\" in hwnd 2.\n");
                assert_eq!(text(&answer), pressed);
            }
        }
        assert_eq!(desktop.pressed(), [(2, 1)]);
    }
}

/// A row of a list is chosen to be read, whatever it is about.
#[tokio::test(start_paused = true)]
async fn what_a_row_shows_needs_no_yes() {
    let desktop = with_buttons();
    shows(&desktop, "Mail", &[("DataItem+", ""), ("Text", "Ana"), ("Text", "Confirm your order")]);
    hold(&desktop, 2, 1);
    hold(&desktop, 3, 1);
    let args = at(&desktop.aim(&SOMEBODY, 2, "Ana").await, 1);
    let answer = desktop.press(&SOMEBODY, &args, None).await;
    assert_eq!(text(&answer), "Pressed DataItem \"Ana Confirm your order\" in hwnd 2.\n");
}

/// The nearest one around it counts that does something itself.
#[tokio::test(start_paused = true)]
async fn what_is_in_a_button_that_sends_does_so_too() {
    let (send, icon, arrow) = (("Button", "Send"), ("Group", "Icon"), ("Button", "Arrow"));
    let (row, says, arrow_there) = (("ListItem*", ""), ("Text", "Send"), ("Image*", "Arrow"));
    for (inside, held, sends) in [
        (vec![send, arrow], vec![], false),
        (vec![send, arrow], vec![(2, 1)], true),
        (vec![send, icon, arrow], vec![(2, 1), (3, 2)], true),
        (vec![("Group", "Send"), arrow], vec![(2, 1)], false),
        (vec![row, says, arrow_there], vec![(2, 1), (3, 1)], true),
        (vec![row, says, arrow_there], vec![(2, 1)], false),
        // What stands in the middle of it takes the press.
        (vec![("Group*", "Arrow"), send], vec![(2, 1)], true),
        (vec![("Group*", "Arrow"), send], vec![], false),
    ] {
        let desktop = with_buttons();
        shows(&desktop, "Film", &inside);
        for (held, holder) in held {
            hold(&desktop, held, holder);
        }
        let answer = desktop.press_in(&SOMEBODY, 2, "Arrow").await;
        assert_eq!(answer.result.is_error, sends, "{inside:?}: {}", text(&answer));
        if sends {
            let (control, reasons) = asked(&answer);
            let asked = (control.name.get().as_str(), reasons);
            assert_eq!(asked, ("Arrow", vec![Reason::SendLikeControl]), "{inside:?}");
        }
    }
}

/// A press there can start a program or give away a permission, whatever the button is called.
#[tokio::test(start_paused = true)]
async fn in_a_terminal_and_in_the_systems_own_tools_every_press_needs_a_yes() {
    for (process, reason) in [
        ("cmd.exe", Reason::SensitiveApp(Category::Terminal)),
        ("regedit.exe", Reason::SensitiveApp(Category::System)),
        ("SystemSettings.exe", Reason::SecuritySettings),
    ] {
        for (caller, is_the_user) in callers() {
            let desktop = with_buttons();
            desktop.screen.show(&[window(1, "a.exe", "A"), window(2, process, "Film")]);
            let answer = desktop.press_in(&caller, 2, "Play").await;
            let (_, reasons) = asked(&answer);
            let others = (!is_the_user).then_some(Reason::AppNotAllowed);
            let expected: Vec<_> = [reason].into_iter().chain(others).collect();
            assert_eq!(reasons, expected, "{caller:?} {process}");
            assert_eq!(desktop.pressed(), []);
        }
    }
}

/// An editor marks its title once something is not saved. The user is asked about the window that
/// was read, so that their yes still counts then.
#[tokio::test(start_paused = true)]
async fn the_user_is_asked_about_the_window_as_it_was_read() {
    let desktop = with_buttons();
    let inside = [("Text", "Reel 1"), ("Button", "Send")];
    shows(&desktop, "Letter", &inside);
    let args = desktop.aim(&SOMEBODY, 2, "Send").await;
    let answer = desktop.press(&SOMEBODY, &args, None).await;
    shows(&desktop, "* Letter", &inside);
    let later = desktop.press(&SOMEBODY, &args, None).await;
    assert_eq!(answer.question, later.question);
    let question = answer.question.unwrap();
    assert_eq!(question.title.get(), "Letter");
    desktop.press(&SOMEBODY, &args, Some(Yes::Now(question))).await;
    assert_eq!(desktop.pressed(), [(2, 2)]);
}

#[tokio::test(start_paused = true)]
async fn a_clock_beside_a_button_may_go_on_by_the_time_that_has_passed() {
    for (passes, is_pressed) in [(10, true), (0, false)] {
        let desktop = with_buttons();
        shows(&desktop, "Film", &[("Text", "0:41"), ("Button", "Play")]);
        // What has passed before it was read does not count.
        tokio::time::advance(Duration::from_secs(60)).await;
        let args = desktop.aim(&SOMEBODY, 2, "Play").await;
        tokio::time::advance(Duration::from_secs(passes)).await;
        shows(&desktop, "Film", &[("Text", "0:51"), ("Button", "Play")]);
        let answer = desktop.press(&SOMEBODY, &args, None).await;
        assert_eq!(desktop.pressed().len(), usize::from(is_pressed), "{}", text(&answer));
    }
}

/// The caller has seen it change, and chose the same again.
#[tokio::test(start_paused = true)]
async fn a_number_that_a_refusal_has_shown_to_change_may_do_so_again() {
    let desktop = with_buttons();
    let count = |count: &str| {
        let inside = [("Text", "Reel 1"), ("Text", count), ("Button", "Play")];
        shows(&desktop, "Film", &inside);
    };
    count("3 new");
    let args = desktop.aim(&SOMEBODY, 2, "Play").await;
    count("4 new");
    let refused = desktop.press(&SOMEBODY, &args, None).await;
    assert!(text(&refused).contains("This is there now:\nsnapshot_id 41\n"), "{}", text(&refused));
    count("5 new");
    let args = json!({ "hwnd": 2, "element": { "snapshot_id": 41, "index": 3 } });
    let again = desktop.press(&SOMEBODY, &args, None).await;
    assert_eq!(desktop.pressed(), [(2, 3)], "{}", text(&again));
}

/// Whoever has just said yes to a press waits for it. What they allowed in advance does not come
/// while they do something else there.
#[tokio::test(start_paused = true)]
async fn only_a_yes_of_this_moment_presses_where_the_user_is_at_work() {
    let desktop = with_buttons();
    desktop.screen.idle_ms.store(0, Ordering::SeqCst);
    let args = desktop.aim(&SOMEBODY, 1, "Send").await;
    let question = desktop.press(&SOMEBODY, &args, None).await.question.unwrap();
    let before = desktop.press(&SOMEBODY, &args, Some(Yes::Before(question.clone()))).await;
    let why = "the user is at the keyboard or the mouse";
    assert!(text(&before).starts_with(why), "{}", text(&before));
    assert_eq!(desktop.pressed(), []);
    desktop.press(&SOMEBODY, &args, Some(Yes::Now(question))).await;
    assert_eq!(desktop.pressed(), [(1, 3)]);
}

#[tokio::test(start_paused = true)]
async fn what_the_platform_saw_is_as_clean_as_an_answer() {
    let desktop = with_buttons();
    let saw = json!({ "title": "\u{202e}x".repeat(5_000) });
    *lock(&desktop.screen.inside.verification) = Some(found("title_change", saw));
    let answer = desktop.press_in(&SOMEBODY, 2, "Play").await;
    let (kind, saw) = checked(&answer).unwrap();
    let title = saw["title"].as_str().unwrap();
    assert!(kind == "title_change" && title.starts_with("xx") && title.chars().count() <= 4_000);
    assert!(!whole(&answer).contains('\u{202e}'));
}
