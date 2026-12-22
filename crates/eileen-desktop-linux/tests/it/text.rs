//! `Atspi::text` against fake fields: what refuses a field that hides its text (its mask, or
//! nothing displayed), what does not (a visible text that starts with a mask character, an app
//! that does not say what it displays), and how much is asked for: no more than the text's count,
//! again when it shrinks, and as much as the caller allows when the count is unknown. Then
//! `Atspi::selection`, which refuses the same fields. The refusals by role are
//! `atspi::password_text_is_refused_without_asking_for_it` and
//! `atspi::a_password_fields_selection_is_refused_without_asking_for_it`.

use eileen_dbus_linux::testing::{PrivateBus, round_trip};
use eileen_desktop_linux::{Atspi, DbusError};

use crate::atspi::members;
use crate::fake::{
    App, NO_REPLY, NOT_SUPPORTED, Node, UNKNOWN_INTERFACE, UNKNOWN_METHOD, UNKNOWN_OBJECT,
};

/// A field of role `text` that holds `text`, displays it and gives it whatever range is asked for.
fn field(text: &str) -> Node {
    Node { role: 61, text: Some(text.to_owned()), any_range: true, ..Node::default() }
}

/// A field of role `text` that holds `text` and displays `shown` for it.
fn field_showing(text: &str, shown: &str) -> Node {
    Node { shown: Some(shown.to_owned()), ..field(text) }
}

/// What a read of a field that hides its text answers.
fn refused() -> DbusError {
    DbusError::Refused { what: "accessible text", reason: "a password field" }
}

#[tokio::test]
async fn hidden_text_is_refused() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let atspi = Atspi::new(&a11y.connect().await);
    let masks = ["\u{25CF}", "\u{2022}", "\u{2731}", "\u{273A}", "*"];
    for (index, mask) in masks.into_iter().enumerate() {
        let path = format!("/hidden{index}");
        let hidden = app.add(&path, field_showing("hunter2", &mask.repeat(7))).await;
        assert_eq!(
            atspi.text(&app.object(&path), 100).await,
            Err(refused()),
            "a text field that displays {mask} for each character it holds"
        );
        assert_eq!(*hidden.text_reads.lock().unwrap(), [], "its text is never asked for");
    }
    // GTK can display the character just typed for a moment, and the mask can be one it holds.
    for (path, text) in [("/typing", "hunter2"), ("/second_mask", "h*nter2")] {
        let typing = app.add(path, field_showing(text, "******2")).await;
        assert_eq!(
            atspi.text(&app.object(path), 100).await,
            Err(refused()),
            "{path}: a field that displays masks and its last character"
        );
        assert_eq!(*typing.text_reads.lock().unwrap(), [], "{path}: its text is never asked for");
    }
}

#[tokio::test]
async fn hidden_text_that_starts_with_its_mask_is_refused() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let atspi = Atspi::new(&a11y.connect().await);
    for (path, text, shown) in [
        ("/all_masks", "****", "****"),
        (
            "/first_mask",
            "\u{25CF}unter2",
            "\u{25CF}\u{25CF}\u{25CF}\u{25CF}\u{25CF}\u{25CF}\u{25CF}",
        ),
        // A character typed since the count was read.
        ("/longer", "****", "*****"),
        // GTK can display the character just typed for a moment.
        ("/typing", "*unter2", "******2"),
    ] {
        let hidden = app.add(path, field_showing(text, shown)).await;
        assert_eq!(
            atspi.text(&app.object(path), 100).await,
            Err(refused()),
            "{path}: its first character is the mask's own"
        );
        assert_eq!(*hidden.text_reads.lock().unwrap(), [], "{path}: its text is never asked for");
    }
    let uncounted = Node { counts: vec![None], ..field_showing("****", "****") };
    app.add("/uncounted", uncounted).await;
    assert_eq!(
        atspi.text(&app.object("/uncounted"), 100).await,
        Err(refused()),
        "no count tells a whole text of mask characters from a first line of them"
    );
}

#[tokio::test]
async fn hidden_text_after_a_character_that_is_displayed_is_refused() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let atspi = Atspi::new(&a11y.connect().await);
    for (path, text, shown) in [
        // GTK can display the character just typed for a moment.
        ("/typed", "hunter2", "h******"),
        // An input method composes an accent before the text.
        ("/composed", "hunter2", "\u{B4}*******"),
        ("/blank_line", "\nhunter2", "\n*******"),
    ] {
        let hidden = app.add(path, field_showing(text, shown)).await;
        assert_eq!(
            atspi.text(&app.object(path), 100).await,
            Err(refused()),
            "{path}: the second character it displays is a mask"
        );
        assert_eq!(*hidden.text_reads.lock().unwrap(), [], "{path}: its text is never asked for");
    }
}

#[tokio::test]
async fn a_field_that_displays_nothing_of_its_text_is_refused() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let atspi = Atspi::new(&a11y.connect().await);
    let blank = app.add("/blank", field_showing("hunter2", "")).await;
    assert_eq!(
        atspi.text(&app.object("/blank"), 100).await,
        Err(refused()),
        "a field that displays nothing of the seven characters it holds hides them"
    );
    assert_eq!(*blank.text_reads.lock().unwrap(), [], "its text is never asked for");
}

#[tokio::test]
async fn a_text_whose_first_line_is_blank_is_read() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let atspi = Atspi::new(&a11y.connect().await);
    // GTK's text view displays nothing for the end of a paragraph, as the fake does.
    for (index, end) in ["\n", "\r\n", "\u{2029}"].into_iter().enumerate() {
        let path = format!("/letter{index}");
        let text = format!("{end}Dear Ada");
        let letter = app.add(&path, field(&text)).await;
        let read = atspi.text(&app.object(&path), 100).await;
        assert!(read.is_ok(), "a letter that starts with {end:?}: {read:?}");
        let whole = i32::try_from(text.chars().count()).unwrap();
        assert_eq!(*letter.text_reads.lock().unwrap(), [(0, whole)], "{end:?}: it is asked for");
    }
    app.add("/shows_nothing", field_showing("\nDear Ada", "")).await;
    let read = atspi.text(&app.object("/shows_nothing"), 100).await.unwrap();
    assert_eq!(read.get(), "\nDear Ada", "the first line is blank, not hidden");
}

#[tokio::test]
async fn a_text_is_not_asked_for_when_its_display_cannot_be_read() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let atspi = Atspi::new(&a11y.connect().await);
    let late = app.add("/late", Node { string_error: Some(NO_REPLY), ..field("hunter2") }).await;
    assert_eq!(
        atspi.text(&app.object("/late"), 100).await,
        Err(DbusError::DeadlineExceeded { call: "accessible text" }),
        "whether it hides its text is unknown"
    );
    assert_eq!(*late.text_reads.lock().unwrap(), [], "so its text is not asked for");
}

#[tokio::test]
async fn visible_text_that_starts_with_a_mask_character_is_read() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let atspi = Atspi::new(&a11y.connect().await);
    for (path, text) in [
        ("/bullets", "\u{2022} milk\n\u{2022} eggs"),
        ("/stars", "*** Terms ***"),
        ("/ruled", "***\nTerms"),
        ("/marked", "a* to e*"),
        ("/one", "a"),
    ] {
        app.add(path, field(text)).await;
        let read = atspi.text(&app.object(path), 100).await.unwrap();
        assert_eq!(read.get(), text, "{path}: it displays what it holds");
    }
}

#[tokio::test]
async fn an_app_that_does_not_say_what_it_displays_is_read_by_its_role() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let atspi = Atspi::new(&a11y.connect().await);
    // Qt 6.4 and 5.15 answer `UnknownObject` for a method their adaptor lacks.
    let unserved = [UNKNOWN_METHOD, UNKNOWN_OBJECT, UNKNOWN_INTERFACE, NOT_SUPPORTED];
    for (index, error) in unserved.into_iter().enumerate() {
        let path = format!("/plain{index}");
        app.add(&path, Node { string_error: Some(error), ..field("hello") }).await;
        let read = atspi.text(&app.object(&path), 100).await.unwrap();
        assert_eq!(read.get(), "hello", "GetStringAtOffset answers {error}");
    }
}

#[tokio::test]
async fn a_text_shorter_than_asked_for_is_read() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let atspi = Atspi::new(&a11y.connect().await);
    let short = app.add("/short", Node { any_range: false, ..field("hello") }).await;
    let read = atspi.text(&app.object("/short"), 100).await.unwrap();
    assert_eq!(read.get(), "hello", "an app that gives nothing past its text's end");
    assert_eq!(*short.text_reads.lock().unwrap(), [(0, 5)], "asked once, for its five characters");
}

#[tokio::test]
async fn an_empty_text_is_not_asked_for() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let atspi = Atspi::new(&a11y.connect().await);
    let empty = app.add("/empty", field("")).await;
    let read = atspi.text(&app.object("/empty"), 100).await.unwrap();
    assert_eq!(read.get(), "", "its count is 0");
    assert_eq!(*empty.text_reads.lock().unwrap(), [], "nothing is asked for");
}

#[tokio::test]
async fn a_text_that_shrinks_as_it_is_read_is_read_again() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    app.add("/shrinks", Node { counts: vec![Some(9)], any_range: false, ..field("hello") }).await;
    let mut calls = zbus::MessageStream::from(app.connection());
    let client = a11y.connect().await;
    let read = Atspi::new(&client).text(&app.object("/shrinks"), 100).await.unwrap();
    assert_eq!(read.get(), "hello", "nine characters, then five by the time they are asked for");
    round_trip(&client, Some(&app.name())).await;
    let once = ["Get", "GetStringAtOffset", "GetStringAtOffset", "GetText"];
    let expected = [&["GetRole"][..], &once, &once, &["Ping"]].concat();
    assert_eq!(members(&mut calls), expected, "each read follows a count and a check of its own");
}

#[tokio::test]
async fn a_text_whose_length_is_unknown_is_read() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let atspi = Atspi::new(&a11y.connect().await);
    for (path, count) in [("/negative", Some(-1)), ("/failed", None)] {
        let node = Node { counts: vec![count], ..field("hello") };
        let calls = app.add(path, node).await;
        let read = atspi.text(&app.object(path), 100).await.unwrap();
        assert_eq!(read.get(), "hello", "{path}: the text");
        assert_eq!(*calls.text_reads.lock().unwrap(), [(0, 100)], "{path}: as much as asked for");
    }
}

#[tokio::test]
async fn a_hidden_fields_selection_is_refused_without_asking_for_it() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let client = a11y.connect().await;
    let atspi = Atspi::new(&client);
    for (path, text, shown) in [
        ("/masked", "hunter2", "\u{25CF}\u{25CF}\u{25CF}\u{25CF}\u{25CF}\u{25CF}\u{25CF}"),
        ("/typed", "hunter2", "h******"),
        ("/all_masks", "****", "****"),
        ("/blank", "hunter2", ""),
    ] {
        app.add(path, Node { selections: vec![(0, 4)], ..field_showing(text, shown) }).await;
        let mut calls = zbus::MessageStream::from(app.connection());
        assert_eq!(
            atspi.selection(&app.object(path), 100).await,
            Err(refused()),
            "{path}: a selection in a field that hides its text"
        );
        round_trip(&client, Some(&app.name())).await;
        let asked = members(&mut calls);
        let of_it = ["GetNSelections", "GetSelection", "GetText"];
        assert!(
            !asked.iter().any(|member| of_it.contains(&member.as_str())),
            "{path}: neither the selected text nor its place is asked for: {asked:?}"
        );
    }
    let late = Node { string_error: Some(NO_REPLY), selections: vec![(0, 4)], ..field("hunter2") };
    let late = app.add("/late", late).await;
    assert_eq!(
        atspi.selection(&app.object("/late"), 100).await,
        Err(DbusError::DeadlineExceeded { call: "accessible text" }),
        "whether it hides its text is unknown"
    );
    assert_eq!(*late.text_reads.lock().unwrap(), [], "so its selection is not asked for");
}

#[tokio::test]
async fn a_selection_in_a_visible_text_is_read() {
    let a11y = PrivateBus::start();
    let app = App::start(&a11y).await;
    let atspi = Atspi::new(&a11y.connect().await);
    let bullets = "\u{2022} milk\n\u{2022} eggs";
    let unserved = Some(UNKNOWN_OBJECT);
    for (path, node, selected) in [
        ("/bullets", field(bullets), Some("\u{2022} milk")),
        ("/qt", Node { string_error: unserved, ..field(bullets) }, Some("\u{2022} milk")),
        ("/uncounted", Node { counts: vec![None], ..field(bullets) }, Some("\u{2022} milk")),
        ("/empty", field(""), None),
    ] {
        let node = Node { any_range: false, selections: vec![(0, 6)], ..node };
        app.add(path, node).await;
        let read = atspi.selection(&app.object(path), 100).await.unwrap();
        let read = read.as_ref().map(|text| text.get().as_str());
        assert_eq!(read, selected, "{path}: it displays what it holds, or does not say");
    }
}
