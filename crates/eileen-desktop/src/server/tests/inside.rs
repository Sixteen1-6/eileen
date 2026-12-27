//! What a caller learns of the inside of a window, and which windows nobody looks into.

use eileen_contracts::tools::DISPATCH_MAX_LINE_BYTES;
use eileen_contracts::tools::desktop::{SelectionOutput, SnapshotId, TreeOutput};

use super::super::desk::ROUNDS;
use super::*;
use crate::hangs::PAUSE;

fn inside(hwnd: i64) -> Value {
    json!({ "hwnd": hwnd })
}

/// A call about an earlier read.
fn again(hwnd: i64, snapshot: u32, more: &Value) -> Value {
    let mut args = json!({ "hwnd": hwnd, "snapshot_id": snapshot });
    args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    args
}

/// A desktop with a letter open, a button and a text in it.
fn with_letter() -> (Desktop, WindowInfo) {
    let desktop = Desktop::new();
    let letter = window(1, "winword.exe", "Letter");
    desktop.screen.show(std::slice::from_ref(&letter));
    let inside = [element(&letter, "Button", "Save"), element(&letter, "Text", "Dear Ann")];
    desktop.screen.fill(&letter, &inside);
    (desktop, letter)
}

#[tokio::test(start_paused = true)]
async fn a_window_is_outlined_and_can_be_asked_about_again() {
    let (desktop, letter) = with_letter();
    let first = desktop.call("desktop_tree", inside(1)).await;
    let outline = "snapshot_id 40\n0 Window \"Letter\"\n 1 Button \"Save\" click\n \
                   2 Text \"Dear Ann\"\n";
    assert_eq!(text(&first), outline);
    assert_eq!(desktop.screen.asked(), ["windows", "tree", "windows"]);
    let first = output::<TreeOutput>(first);
    assert_eq!((first.snapshot_id, first.elements.len()), (SnapshotId(40), 3));

    // The user writes on, and closes the window.
    desktop.screen.fill(&letter, &[element(&letter, "Text", "Dear Bob")]);
    assert!(desktop.say("desktop_tree", inside(1)).await.contains("snapshot_id 41\n"));
    desktop.screen.show(&[]);
    desktop.screen.asked();
    assert_eq!(desktop.say("desktop_tree", again(1, 40, &json!({}))).await, outline);
    let part = desktop.say("desktop_tree", again(1, 40, &json!({ "subtree": 1 }))).await;
    assert_eq!(part, "snapshot_id 40\n1 Button \"Save\" click @155,75 90x30\n");
    let found = desktop.say("desktop_tree", again(1, 41, &json!({ "query": "bob" }))).await;
    assert!(found.contains("1 Text \"Dear Bob\" @"), "{found}");
    assert_eq!(desktop.screen.asked(), [""; 0], "an index means the read that it came with");
}

#[tokio::test(start_paused = true)]
async fn a_read_answers_its_caller_about_its_window() {
    let (desktop, letter) = with_letter();
    let sums = window(2, "excel.exe", "Sums");
    desktop.screen.show(&[letter, sums.clone()]);
    desktop.screen.fill(&sums, &[]);
    let (own, other) = (CallOrigin::Session, CallOrigin::Core);
    let ask = |caller: &CallOrigin, args| desktop.call_as(caller.clone(), "desktop_tree", args);
    assert!(text(&ask(&own, inside(1)).await).starts_with("snapshot_id 40\n"));
    for (caller, args, answer) in [
        (&own, again(1, 40, &json!({})), "snapshot_id 40\n0 Window"),
        (&other, again(1, 40, &json!({})), "snapshot 40 is not kept any more: read the window"),
        (&own, again(1, 41, &json!({})), "snapshot 41 is not kept any more: read the window"),
        (&own, again(2, 40, &json!({})), "snapshot 40 is of window 1"),
        (&own, again(1, 40, &json!({ "subtree": 9 })), "snapshot 40 has no element 9"),
        (&own, json!({ "hwnd": 1, "subtree": 1 }), "subtree and page go on from an earlier"),
        (&own, json!({ "hwnd": 1, "page": 2 }), "subtree and page go on from an earlier"),
        (&other, inside(2), "snapshot_id 41\n0 Window \"Sums\"\n"),
        (&other, again(2, 41, &json!({})), "snapshot_id 41\n0 Window \"Sums\"\n"),
        (&own, again(2, 41, &json!({})), "snapshot 41 is not kept any more: read the window"),
    ] {
        let said = text(&ask(caller, args).await);
        assert!(said.starts_with(answer), "{said}");
    }
}

#[tokio::test(start_paused = true)]
async fn endless_names_make_neither_an_answer_endless_nor_what_is_kept_for_the_next_one() {
    let (desktop, letter) = with_letter();
    let long = "\u{4f60}".repeat(20_000);
    desktop.screen.fill(&letter, &vec![element(&letter, "Text", &long); 100]);
    let answer = desktop.call("desktop_tree", inside(1)).await;
    let bytes = whole(&answer).len();
    assert!(bytes < DISPATCH_MAX_LINE_BYTES / 4, "{bytes} bytes");
    let names = output::<TreeOutput>(answer).elements.into_iter().map(|it| it.info.name);
    let names: Vec<_> = names.map(Untrusted::into_inner).collect();
    assert_eq!(names[1], "\u{4f60}".repeat(3_999) + "\u{2026}", "a recipe sees that it goes on");
    let id = SnapshotId(FIRST);
    let kept = lock(&desktop.server.0.snapshots).get(&CallOrigin::Session, 1, id).cloned();
    let kept = kept.unwrap().tree;
    let count: usize = kept.nodes.iter().map(|node| node.info.name.get().chars().count()).sum();
    assert!(count < 1_050_000, "{count} characters");
}

/// A window that may not be read, with why.
type LeftAlone = (WindowInfo, &'static str);

/// How an answer begins that has no marked text, because of the window in front.
const NOT_READ: &str = "the window in front is not read: ";

#[tokio::test(start_paused = true)]
async fn nobody_looks_into_a_window_that_is_left_alone() {
    let some = |process| window(1, process, "SECRET title");
    let cases: [LeftAlone; 7] = [
        (WindowInfo { is_eileen: true, ..some("eileen.exe") }, "that window is Eileen's own, "),
        (some("claude.exe"), "that window is the Claude app's, which these tools leave alone"),
        (
            WindowInfo { is_private: true, ..some("chrome.exe") },
            "the user keeps that window private",
        ),
        (some("signal"), "the user keeps that window private"),
        (some(""), "nothing says which app that window belongs to, so Eileen leaves it alone"),
        (WindowInfo { is_cloaked: true, ..some("a.exe") }, "that window is hidden or on another "),
        (window(2, "a.exe", ""), "no window has the hwnd 1 now: list the windows again"),
    ];
    for (at, (window, why)) in cases.into_iter().enumerate() {
        let desktop = Desktop::new();
        desktop.screen.show(std::slice::from_ref(&window));
        desktop.screen.fill(&window, &[element(&window, "Text", "SECRET text")]);
        desktop.screen.focus(element(&window, "Edit", "SECRET name"), "SECRET text");
        let refused = desktop.refuse("desktop_tree", inside(1)).await;
        assert!(refused.starts_with(why) && !refused.contains("SECRET"), "{refused}");
        assert_eq!(desktop.screen.asked(), ["windows"], "{refused}");
        // The other two are not in front.
        if at < 5 {
            let refused = desktop.refuse("desktop_selection", copied(true)).await;
            assert!(refused.starts_with(&format!("{NOT_READ}{why}")), "{refused}");
            assert_eq!(desktop.screen.asked(), ["windows"], "{refused}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_window_that_turns_private_or_closes_while_it_is_read_gives_nothing() {
    let tab = window(1, "firefox.exe", "");
    let private = vec![WindowInfo { is_private: true, ..tab.clone() }];
    let other = vec![WindowInfo { pid: 7, ..tab.clone() }];
    for (then, why) in [
        (private, "the user keeps that window private"),
        (other, "the desktop changed while it was read: try again"),
        (Vec::new(), "no window has the hwnd 1 now: list the windows again"),
    ] {
        for questions in 1..=2 {
            let desktop = Desktop::new();
            desktop.screen.show(std::slice::from_ref(&tab));
            desktop.screen.fill(&tab, &[element(&tab, "Text", "SECRET text")]);
            let then = then.clone();
            desktop.screen.after(questions, move |screen| screen.show(&then));
            assert_eq!(desktop.refuse("desktop_tree", inside(1)).await, why, "{questions}");
            let kept = desktop.refuse("desktop_tree", again(1, FIRST, &json!({}))).await;
            assert!(kept.contains("is not kept any more"), "{kept}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn what_was_read_of_another_window_does_not_count() {
    let changed = "the desktop changed while it was read: try again";
    let (desktop, letter) = with_letter();
    // The handle went to a window of another app.
    let other = WindowInfo { pid: 7, ..letter.clone() };
    desktop.screen.fill(&other, &[element(&other, "Text", "SECRET")]);
    assert_eq!(desktop.refuse("desktop_tree", inside(1)).await, changed);
    // A window holds itself at least, so this one was not read at all.
    let nothing = ElementTree { nodes: Vec::new(), truncated: false };
    lock(&desktop.screen.inside.trees).insert(1, nothing);
    assert_eq!(desktop.refuse("desktop_tree", inside(1)).await, changed);
    desktop.screen.fill(&letter, &[]);
    let outline = desktop.say("desktop_tree", inside(1)).await;
    assert_eq!(outline, "snapshot_id 40\n0 Window \"Letter\"\n", "neither was kept");
}

#[tokio::test(start_paused = true)]
async fn an_outline_counts_as_from_the_web_when_strangers_can_have_written_it() {
    let (web, own) = (ObservedSource::Web, ObservedSource::Tree);
    for (process, title, holds, took) in [
        ("notepad.exe", "Notes", "Text", (own, Rung::Uia)),
        ("winword.exe", "Letter", "Document", (own, Rung::Uia)),
        ("chrome.exe", "News", "Button", (own, Rung::Uia)),
        ("chrome.exe", "News", "Document", (web, Rung::Dom)),
        ("chrome.exe", "Inbox - ann@example.com - Gmail", "Button", (web, Rung::Uia)),
        ("slack.exe", "general", "Text", (web, Rung::Uia)),
        ("slack.exe", "general", "Document", (web, Rung::Dom)),
        ("ApplicationFrameHost.exe", "", "Text", (web, Rung::Uia)),
    ] {
        let desktop = Desktop::new();
        if process == "ApplicationFrameHost.exe" {
            // It draws the frame of a packaged app, and only the system can say which.
            let chat = "5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App".to_owned();
            lock(&desktop.screen.fake.app_ids).insert(1, chat);
        }
        let app = window(1, process, title);
        desktop.screen.show(std::slice::from_ref(&app));
        desktop.screen.fill(&app, &[element(&app, holds, "What a stranger wrote")]);
        let took = (Some(took.0), Some(took.1));
        let first = desktop.call("desktop_tree", inside(1)).await;
        assert_eq!((first.observed, first.result.rung), took, "{process} {holds}");
        // Also when the same window shows something else by now.
        let other = window(1, "notepad.exe", "Notes");
        desktop.screen.show(std::slice::from_ref(&other));
        desktop.screen.fill(&other, &[]);
        let later = desktop.call("desktop_tree", again(1, FIRST, &json!({}))).await;
        assert_eq!((later.observed, later.result.rung), took, "{process} {holds}, later");
    }
}

/// The bars of a browser alone look like a whole window.
#[tokio::test(start_paused = true)]
async fn a_browsers_window_without_its_page_says_so() {
    let told = "Only 3 elements were read, and the window holds more.\nNothing on this browser's \
                page was read: it is blank, or the browser has not said yet what is there. Read \
                the window again in a few seconds.\n";
    for (process, title, kinds, is_missing) in [
        ("chrome.exe", "News", ["Button", "Text"], true),
        ("chrome.exe", "News", ["Button", "Document"], true),
        ("chrome.exe", "Inbox - ann@example.com - Gmail", ["Button", "Text"], true),
        ("chrome.exe", "News", ["Document", "Text"], false),
        ("winword.exe", "Letter", ["Button", "Document"], false),
    ] {
        let desktop = Desktop::new();
        let app = window(1, process, title);
        desktop.screen.show(std::slice::from_ref(&app));
        desktop.screen.fill(&app, &kinds.map(|kind| element(&app, kind, "Something")));
        // The second stands in the first.
        lock(&desktop.screen.inside.trees).get_mut(&1).unwrap().nodes[2].parent = Some(1);
        let first = desktop.call("desktop_tree", inside(1)).await;
        assert_eq!(text(&first).ends_with(told), is_missing, "{}", text(&first));
        assert_eq!(output::<TreeOutput>(first).truncated, is_missing, "{process} {kinds:?}");
        let later = desktop.say("desktop_tree", again(1, FIRST, &json!({ "subtree": 1 }))).await;
        assert_eq!(later.ends_with(told), is_missing, "{later}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_app_that_hangs_is_left_alone_for_a_while_and_no_other_one() {
    let (desktop, letter) = with_letter();
    let sums = window(2, "excel.exe", "Sums");
    desktop.screen.show(&[letter, sums.clone()]);
    desktop.screen.fill(&sums, &[]);
    let silent = "the app did not answer in time: try again, or ask the user to look at it";
    desktop.screen.fail("tree", PlatformError::DeadlineExceeded { call: "tree" });
    assert_eq!(desktop.refuse("desktop_tree", inside(1)).await, silent);
    lock(&desktop.screen.fails).clear();
    desktop.screen.asked();
    let paused = desktop.refuse("desktop_tree", inside(1)).await;
    assert!(paused.starts_with("the app is not answering, so nothing was done: try again in 5 s"));
    assert_eq!(desktop.screen.asked(), ["windows"]);
    desktop.say("desktop_tree", inside(2)).await;
    tokio::time::advance(PAUSE).await;
    desktop.say("desktop_tree", inside(1)).await;
    // The marked text is a question to the app like any other.
    desktop.screen.fail("focus", PlatformError::DeadlineExceeded { call: "focus" });
    assert_eq!(desktop.refuse("desktop_selection", copied(false)).await, silent);
    lock(&desktop.screen.fails).clear();
    desktop.screen.asked();
    for (tool, args) in [("desktop_selection", copied(false)), ("desktop_tree", inside(1))] {
        assert_eq!(desktop.refuse(tool, args).await, paused);
    }
    let state = desktop.say("desktop_state", summary()).await;
    assert!(state.contains("\nNot known right now: focused_element, selection.\n"), "{state}");
    let asked = desktop.screen.asked();
    assert!(!asked.contains(&"focus") && !asked.contains(&"tree"), "{asked:?}");
    tokio::time::advance(PAUSE).await;
    desktop.say("desktop_state", summary()).await;
    desktop.say("desktop_tree", inside(1)).await;
    // An error is an answer, and the app is asked again at once.
    let gone = PlatformError::NotFound { what: "the window" };
    desktop.screen.fail("tree", gone);
    for _ in 0..2 {
        assert_eq!(desktop.refuse("desktop_tree", inside(1)).await, "the window was not found");
    }
}

#[tokio::test(start_paused = true)]
async fn one_call_finds_out_whether_an_app_is_back_and_no_other_waits_with_it() {
    let (desktop, _) = with_letter();
    desktop.screen.fail("tree", PlatformError::DeadlineExceeded { call: "tree" });
    desktop.refuse("desktop_tree", inside(1)).await;
    lock(&desktop.screen.fails).clear();
    tokio::time::advance(PAUSE).await;
    let (gate, (tries, has_tried)) = (Arc::new(Barrier::new(2)), oneshot::channel());
    let held = Arc::clone(&gate);
    // The app is slow with its second question, which is the first that is about its elements.
    desktop.screen.after(2, move |_| {
        tries.send(()).unwrap();
        held.wait();
    });
    let meanwhile = async {
        has_tried.await.unwrap();
        let other = desktop.call("desktop_tree", inside(1)).await;
        gate.wait();
        text(&other)
    };
    let (outline, other) = tokio::join!(desktop.say("desktop_tree", inside(1)), meanwhile);
    assert!(other.starts_with("the app is not answering, so nothing was done"), "{other}");
    assert!(outline.contains("\"Dear Ann\""), "{outline}");
    desktop.say("desktop_tree", inside(1)).await;
}

#[tokio::test(start_paused = true)]
async fn the_marked_text_is_read_whole_from_the_window_in_front() {
    let (desktop, letter) = with_letter();
    let _password = desktop.redactor.add_literal("hunter2-password").unwrap();
    let page = element(&letter, "Document", "Page 1");
    let long = "\u{4f60}".repeat(3_999);
    for (marks, said, is_partial) in [
        ("Dear Ann,\u{b}thank you", "Dear Ann,\\nthank you".to_owned(), false),
        // What is around a text belongs to it, and so does a bullet of Word.
        ("\n\t  return x \n", "\\n\\t  return x \\n".to_owned(), false),
        ("\u{f0b7} First point", "\u{f0b7} First point".to_owned(), false),
        (&long, long.clone(), false),
        ("Dear\u{fffc} Ann", "Dear Ann".to_owned(), true),
        ("a key: AKIAIOSFODNN7EXAMPLE", "a key: [redacted:aws_key]".to_owned(), true),
        ("hunter2-password it is", "[redacted:secret] it is".to_owned(), true),
        (&"\u{4f60}".repeat(9_000), format!("{long}\u{4f60}"), true),
    ] {
        desktop.screen.focus(page.clone(), marks);
        let part = if is_partial { ", in part" } else { "" };
        let said = format!("Marked text in hwnd 1 winword.exe{part}: \"{said}\"\n");
        for args in [copied(false), json!({ "hwnd": 1, "allow_clipboard": true })] {
            let answer = desktop.call("desktop_selection", args).await;
            assert_eq!(text(&answer), said);
            let took = (answer.observed, answer.result.rung);
            assert_eq!(took, (Some(ObservedSource::Selection), Some(Rung::Uia)));
            let SelectionOutput { selection, partial } = output(answer);
            assert_eq!(selection.unwrap().source, SelectionSource::TextPattern);
            assert_eq!(partial, is_partial);
        }
    }
    desktop.screen.asked();
    let why = desktop.refuse("desktop_selection", json!({ "hwnd": 2, "allow_clipboard": true }));
    assert_eq!(why.await, "only the window in front has marked text, and hwnd 2 is not in front");
    assert_eq!(desktop.screen.asked(), ["windows"], "nobody asks for the text of another one");
}

#[tokio::test(start_paused = true)]
async fn the_marked_text_fits_whatever_its_window_is_called() {
    let desktop = Desktop::new();
    let long = "\u{4f60}".repeat(9_000);
    let page = WindowInfo { hwnd: i64::MIN, ..window(1, &long, "Page") };
    desktop.screen.show(std::slice::from_ref(&page));
    desktop.screen.focus(element(&page, "Document", "Page"), &long);
    // The call holds the answer to the budget.
    let said = desktop.say("desktop_selection", copied(false)).await;
    assert!(said.starts_with(&format!("Marked text in hwnd {} \"\u{4f60}", i64::MIN)), "{said}");
    assert!(said.contains("\u{2026}\", in part: \"\u{4f60}"), "{said}");
}

/// A window can turn out to be of another one after the text was read.
#[tokio::test(start_paused = true)]
async fn marked_text_that_a_call_did_not_ask_for_is_not_told() {
    let (desktop, letter) = with_letter();
    let sums = window(2, "excel.exe", "Sums");
    desktop.screen.show(&[letter.clone(), sums.clone()]);
    desktop.screen.focus(element(&letter, "Document", "Page 1"), "Dear Ann");
    desktop.screen.after(1, move |screen| {
        screen.show(&[sums.clone(), letter]);
        screen.focus(element(&sums, "Edit", "A1"), "SECRET");
    });
    let why = desktop.refuse("desktop_selection", json!({ "hwnd": 1, "allow_clipboard": false }));
    assert_eq!(why.await, "only the window in front has marked text, and hwnd 1 is not in front");
}

#[tokio::test(start_paused = true)]
async fn a_slow_app_has_more_time_when_only_its_marked_text_is_asked_for() {
    let (desktop, letter) = with_letter();
    desktop.screen.focus(element(&letter, "Document", "Page 1"), "Dear Ann");
    *lock(&desktop.screen.takes) = Duration::from_millis(1_500);
    let state = desktop.say("desktop_state", summary()).await;
    assert!(state.contains("\nNot known right now: focused_element, selection.\n"), "{state}");
    let text = desktop.say("desktop_selection", copied(false)).await;
    assert_eq!(text, "Marked text in hwnd 1 winword.exe: \"Dear Ann\"\n");
}

#[tokio::test(start_paused = true)]
async fn a_caller_learns_why_there_is_no_marked_text() {
    let (desktop, letter) = with_letter();
    let refuse = async |is_allowed| {
        let why = desktop.refuse("desktop_selection", copied(is_allowed)).await;
        assert!(!why.contains("SECRET"), "{why}");
        why
    };
    // Nothing has the focus, nothing is marked, and then no window is in front.
    for step in 0..3 {
        match step {
            0 => {}
            1 => desktop.screen.focus(element(&letter, "Edit", "Body"), " \u{200b}"),
            _ => desktop.screen.leave(),
        }
        assert_eq!(refuse(false).await, "nothing is selected");
        let unread = "nothing is selected, and the clipboard cannot be read";
        assert_eq!(refuse(true).await, unread);
    }
    let why = desktop.refuse("desktop_selection", json!({ "hwnd": 1, "allow_clipboard": false }));
    assert_eq!(why.await, "only the window in front has marked text, and hwnd 1 is not in front");

    desktop.screen.show(std::slice::from_ref(&letter));
    let field = ElementInfo { is_password: true, ..element(&letter, "Edit", "Password") };
    desktop.screen.focus(field, "SECRET");
    desktop.screen.asked();
    let why = refuse(true).await;
    assert_eq!(why, "the focus is in a password field, which Eileen does not read");
    let chat = window(2, "Signal.exe", "SECRET");
    desktop.screen.show(std::slice::from_ref(&chat));
    desktop.screen.focus(element(&chat, "Edit", "SECRET"), "SECRET");
    let why = refuse(true).await;
    assert_eq!(why, format!("{NOT_READ}the user keeps that window private"));
    let asked = desktop.screen.asked();
    assert!(!asked.contains(&"selection"), "{asked:?}");
}

#[tokio::test(start_paused = true)]
async fn marked_text_that_could_not_be_read_is_not_taken_for_none() {
    for (question, error, why) in [
        (
            "focus",
            PlatformError::DeadlineExceeded { call: "focus" },
            "the app did not answer in time",
        ),
        (
            "selection",
            PlatformError::Unavailable { what: "marked text" },
            "marked text is not avail",
        ),
    ] {
        let (desktop, letter) = with_letter();
        desktop.screen.focus(element(&letter, "Edit", "Body"), "milk");
        desktop.screen.fail(question, error);
        let refused = desktop.refuse("desktop_selection", copied(true)).await;
        assert!(refused.starts_with(why), "{refused}");
    }
    // The user goes from field to field.
    let (desktop, letter) = with_letter();
    desktop.screen.always(move |screen, count| {
        screen.focus(element(&letter, "Edit", &format!("field {count}")), "milk");
    });
    let refused = desktop.refuse("desktop_selection", copied(true)).await;
    assert_eq!(refused, "the desktop changed while it was read: try again");
    let asked = desktop.screen.asked();
    assert_eq!(asked.iter().filter(|question| **question == "selection").count(), ROUNDS);
    // A launcher stands over the letter and takes the keys. To try again would not help.
    let (desktop, _) = with_letter();
    let launcher = window(2, "launcher.exe", "");
    desktop.screen.focus(element(&launcher, "Edit", "Search"), "SECRET");
    let refused = desktop.refuse("desktop_selection", copied(true)).await;
    let elsewhere =
        "what has the focus is not in the window in front, so nothing there counts as marked";
    assert_eq!(refused, elsewhere);
    assert!(!desktop.screen.asked().contains(&"selection"));
}
