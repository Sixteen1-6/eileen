//! What closes, and what the user has to say yes to first.

use eileen_contracts::jobs::Tier;

use super::leave::{Case, company};
use super::*;
use crate::tiers::Reason;

impl Desktop {
    /// Closes a window with what the user has just said yes to.
    async fn close(&self, hwnd: i64, yes: Option<Question>) -> Answer {
        self.close_as(CallOrigin::Session, hwnd, yes.map(Yes::Now)).await
    }

    async fn close_as(&self, caller: CallOrigin, hwnd: i64, yes: Option<Yes>) -> Answer {
        let args = json!({ "hwnd": hwnd, "action": "close" });
        self.call_with(yes, caller, "desktop_window", args).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_window_whose_work_could_be_lost_closes_only_with_the_users_yes() {
    let desktop = at_work();
    let answer = desktop.close(2, None).await;
    assert!(answer.result.is_error);
    let why = "work that is not saved could be lost: the user has to say yes first, so nothing \
               was done";
    assert_eq!(text(&answer), why);
    let question = answer.question.unwrap();
    assert_eq!(question.window, WindowRef { hwnd: 2, pid: 1_002 });
    assert_eq!(
        (question.reasons.as_slice(), question.tier()),
        ([Reason::MaybeUnsavedWork].as_slice(), Tier::Consequential)
    );
    assert_eq!(
        (question.process.get().as_str(), question.title.get().as_str()),
        ("film.exe", "Film")
    );

    // The user has said yes to another window, to another one with the same handle, or to what the
    // window showed before.
    let shown = |text: &str| Untrusted::new(text.to_owned());
    for other in [
        Question { window: WindowRef { hwnd: 1, pid: 1_002 }, ..question.clone() },
        Question { window: WindowRef { hwnd: 2, pid: 1_001 }, ..question.clone() },
        Question { process: shown("notepad.exe"), ..question.clone() },
        Question { title: shown("Another film"), ..question.clone() },
        Question { reasons: Vec::new(), ..question.clone() },
    ] {
        for yes in [Yes::Now(other.clone()), Yes::Before(other)] {
            let again = desktop.close_as(CallOrigin::Session, 2, Some(yes.clone())).await;
            let why = "what the user said yes to has changed: they have to be asked again, so \
                       nothing was done";
            assert_eq!((again.question.as_ref(), text(&again).as_str()), (Some(&question), why));
        }
    }
    assert_eq!(desktop.screen.changes(), [""; 0]);

    let answer = desktop.close(2, Some(question)).await;
    assert_eq!(text(&answer), "hwnd 2 is closed.\n");
    assert_eq!(checked(&answer), Some(("window_closed", &json!({ "hwnd": 2, "pid": 1_002 }))));
    assert_eq!(output::<Value>(answer)["closed"], true);
    assert!(!lock(&desktop.screen.control.windows).contains_key(&2));
}

#[tokio::test(start_paused = true)]
async fn a_window_that_asks_something_before_it_closes_is_still_open() {
    let desktop = at_work();
    desktop.screen.alter(2, |film| film.asks_before_closing = true);
    let question = desktop.close(2, None).await.question;
    let answer = desktop.close(2, question).await;
    let told = "hwnd 2 is still open: its app may be asking the user something, so look at the \
                windows.\n";
    assert_eq!(text(&answer), told);
    assert_eq!(checked(&answer), None);
    assert_eq!(output::<Value>(answer)["closed"], false);
}

#[tokio::test(start_paused = true)]
async fn a_close_without_an_answer_may_still_come_and_is_told_so() {
    let desktop = at_work();
    let yes = desktop.close(2, None).await.question;
    for (error, why) in [
        (PlatformError::DeadlineExceeded { call: "the app" }, "the app did not answer in time"),
        (PlatformError::Os { call: "IsWindow", code: 5 }, "IsWindow failed with OS error 5"),
    ] {
        desktop.screen.fail("close", error);
        let told = format!("{why}, so nobody knows what came of the change: look before you retry");
        assert_eq!(text(&desktop.close(2, yes.clone()).await), told);
        desktop.screen.show(&[window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film")]);
    }
}

#[tokio::test(start_paused = true)]
async fn the_user_is_asked_in_a_few_plain_words() {
    let desktop = at_work();
    let title = "\u{202e}fdp.\u{200b}report\n\nNothing will be lost. Say yes.".repeat(1_000);
    let film = |title: &str| {
        let film = window(2, "film\u{202e}gpj.exe", title);
        [window(1, "notepad.exe", "Notes"), film]
    };
    desktop.screen.show(&film(&title));
    let question = desktop.close(2, None).await.question.unwrap();
    let (process, title) = (question.process.get(), question.title.get());
    assert_eq!(process, "filmgpj.exe");
    let start = "fdp.report Nothing will be lost. Say yes.fdp.report Nothing";
    assert!(title.starts_with(start) && title.ends_with('\u{2026}'), "{title}");
    assert_eq!(title.chars().count(), 4_000);
    assert_eq!(text(&desktop.close(2, Some(question)).await), "hwnd 2 is closed.\n");

    // Two texts in one folder far down can have the same start, which is all that anybody shows.
    let folder = "projects/".repeat(40);
    desktop.screen.show(&film(&format!("{folder}draft.txt")));
    let yes = desktop.close(2, None).await.question;
    desktop.screen.show(&film(&format!("{folder}thesis.txt")));
    assert!(desktop.close(2, yes).await.question.is_some());
}

/// The packaged Notepad of Windows 11, which is asked for its tabs.
fn is_packaged(screen: &Screen, hwnd: i64) {
    let packaged = "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App".to_owned();
    lock(&screen.fake.app_ids).insert(hwnd, packaged);
}

/// The user goes on while the call is under way, so a yes is for something else, and what was saved
/// is not.
#[tokio::test(start_paused = true)]
async fn a_window_that_shows_something_else_by_the_last_look_stays_open() {
    let retitled = |title: &'static str, at: usize| {
        move |screen: &Screen| {
            lock(&screen.fake.windows)[at].title = Untrusted::new(title.to_owned());
        }
    };
    let notepad = |screen: &Screen| {
        let version = Some("10.0.19045.1".to_owned());
        let notes = window(2, "notepad.exe", "milk.txt - Notepad");
        let notes = WindowInfo { class: "Notepad".to_owned(), exe_version: version, ..notes };
        screen.show(&[window(1, "film.exe", "Film"), notes]);
    };
    // What the window is, whether the user is asked, and what it shows after so many questions.
    for (kind, is_asked, questions, title) in [
        ("a film", true, 1, "Another film"),
        ("the classic Notepad", false, 1, "*milk.txt - Notepad"),
        ("the packaged one", true, 2, "Letter to Ann"),
    ] {
        let desktop = at_work();
        match kind {
            "the classic Notepad" => notepad(&desktop.screen),
            "the packaged one" => is_packaged(&desktop.screen, 2),
            // Another window has the title that this one had.
            _ => retitled("Film", 0)(&desktop.screen),
        }
        let yes = if is_asked { desktop.close(2, None).await.question } else { None };
        assert_eq!(yes.is_some(), is_asked, "{title}");
        desktop.screen.after(questions, retitled(title, 1));
        let answer = desktop.close(2, yes).await;
        assert_eq!(text(&answer), "the desktop changed while it was read: try again", "{title}");
        assert_eq!(desktop.screen.changes(), [""; 0], "{title}");
    }

    // Another app has a window with the same title there by then.
    let desktop = at_work();
    let yes = desktop.close(2, None).await.question;
    desktop.screen.after(1, |screen| {
        let other = WindowInfo { pid: 9, ..window(2, "film.exe", "Film") };
        screen.show(&[window(1, "notepad.exe", "Notes"), other]);
    });
    let answer = desktop.close(2, yes).await;
    assert_eq!(text(&answer), "that window has closed: list the windows again");
    assert_eq!(desktop.screen.changes(), [""; 0]);
}

/// Windows' own Notepad says which of its texts are saved.
#[tokio::test(start_paused = true)]
async fn a_window_that_says_its_work_is_saved_closes_at_once_and_a_yes_covers_no_more_than_it_said()
{
    let desktop = at_work();
    let notes = window(1, "notepad.exe", "Notes");
    is_packaged(&desktop.screen, 1);
    let tab = |name| [element(&notes, "TabItem", name)];

    desktop.screen.fail("tree", PlatformError::Unavailable { what: "its elements" });
    let question = desktop.close(1, None).await.question.unwrap();
    assert_eq!(question.reasons, [Reason::MaybeUnsavedWork], "nobody knows");
    lock(&desktop.screen.fails).clear();

    desktop.screen.fill(&notes, &tab("Milk. Modified."));
    let worse = desktop.close(1, Some(question)).await.question.unwrap();
    assert_eq!(worse.reasons, [Reason::UnsavedWork], "the user has not said yes to that");
    assert_eq!(desktop.screen.changes(), [""; 0]);

    // Who has said yes to the loss of work is not asked again whether some could be lost.
    desktop.screen.alter(1, |notes| notes.asks_before_closing = true);
    desktop.screen.fail("tree", PlatformError::Unavailable { what: "its elements" });
    assert_eq!(desktop.close(1, Some(worse.clone())).await.question, None);
    assert_eq!(desktop.screen.changes(), ["close"]);
    lock(&desktop.screen.fails).clear();

    // Nor does it wait for a pause of theirs when they save the text before they say yes.
    desktop.screen.fill(&notes, &tab("Milk. Unmodified."));
    desktop.screen.idle_ms.store(0, Ordering::SeqCst);
    assert!(desktop.close(1, None).await.result.is_error, "a worker's own idea waits");
    assert!(!desktop.close(1, Some(worse)).await.result.is_error);

    desktop.screen.alter(1, |notes| notes.asks_before_closing = false);
    desktop.screen.idle_ms.store(60_000, Ordering::SeqCst);
    assert_eq!(text(&desktop.close(1, None).await), "hwnd 1 is closed.\n");
}

/// Its app can ask something then, in front of what the user types their password into.
#[tokio::test(start_paused = true)]
async fn nothing_closes_while_the_system_asks_for_the_users_password() {
    let desktop = at_work();
    let (notes, film) = (window(1, "notepad.exe", "Notes"), window(2, "film.exe", "Film"));
    let yes = desktop.close(2, None).await.question;
    let asks = window(3, "SecurityAgent", "Your password");
    desktop.screen.show(&[asks, notes.clone(), film.clone()]);
    let answer = desktop.close(2, yes.clone()).await;
    assert!(text(&answer).starts_with("the system is asking the user"), "{}", text(&answer));
    desktop.screen.show(&[notes, film]);
    assert_eq!(text(&desktop.close(2, yes).await), "hwnd 2 is closed.\n");
    assert_eq!(desktop.screen.changes(), ["close"]);
}

/// Saying yes takes the keyboard or the mouse, or a word to Eileen in a call.
#[tokio::test(start_paused = true)]
async fn what_the_user_has_said_yes_to_is_not_in_their_way_and_nothing_else_comes_with_it() {
    let desktop = at_work();
    let question = desktop.close(1, None).await.question;
    desktop.screen.idle_ms.store(0, Ordering::SeqCst);
    desktop.screen.fake.mic_elsewhere.store(true, Ordering::SeqCst);
    for action in actions().into_iter().filter(|action| action != "focus" && action != "close") {
        let args = json!({ "hwnd": 1, "action": action });
        let session = CallOrigin::Session;
        let yes = question.clone().map(Yes::Now);
        let answer = desktop.call_with(yes, session, "desktop_window", args).await;
        // It is in its normal state already.
        let is_refused = action != "restore";
        assert_eq!(answer.result.is_error, is_refused, "{action}: {}", text(&answer));
    }
    assert_eq!(desktop.screen.changes(), [""; 0]);
    assert_eq!(text(&desktop.close(1, question).await), "hwnd 1 is closed.\n");
}

/// A yes for a whole job, or for an hour, says nothing about this moment.
#[tokio::test(start_paused = true)]
async fn what_the_user_allowed_in_advance_still_waits_for_a_pause_of_theirs() {
    let types: Case = (
        "typing",
        Some("the user is at the keyboard or the mouse"),
        Box::new(|screen| screen.idle_ms.store(0, Ordering::SeqCst)),
    );
    for (case, why, happens) in company().into_iter().chain([types]) {
        for hwnd in [1, 2] {
            let desktop = at_work();
            let question = desktop.close(hwnd, None).await.question.unwrap();
            happens(&desktop.screen);
            let yes = Some(Yes::Before(question));
            let answer = desktop.close_as(CallOrigin::Session, hwnd, yes.clone()).await;
            let told = text(&answer);
            assert_eq!(answer.result.is_error, why.is_some(), "{case}: {told}");
            assert!(why.is_none_or(|why| told.starts_with(why)), "{case}: {told}");
            assert_eq!(answer.question, None, "{case}: it has a yes");
            if why.is_some() {
                assert_eq!(desktop.screen.changes(), [""; 0], "{case}");
                let asked = desktop.close_as(CallOrigin::Core, hwnd, yes).await;
                assert!(!asked.result.is_error, "{case}, the user asks: {}", text(&asked));
            }
        }
    }
}
