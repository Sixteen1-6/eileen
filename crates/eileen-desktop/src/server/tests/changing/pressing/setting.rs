//! What goes into a field, what does not, and what the answer says of it.

use eileen_contracts::tools::desktop::SetValueOutput;
use eileen_trace::redact::SecretKind;

use super::*;
use crate::categories::Category;

const NOTHING_DONE: &str = "so nothing was done: ask the user to type it themselves";

/// A window with a text, a field, a button and two password fields, in front and behind. Not every
/// system says of these that they can be set.
fn with_fields() -> Desktop {
    let desktop = with_buttons();
    holds(&desktop, "eggs");
    for hwnd in [1, 2] {
        let shop = window(hwnd, "film.exe", "Shop");
        let [title, field, add, mut password, mut code] = [
            ("Text", "List"),
            ("Edit=", "Item"),
            ("Button", "Add"),
            ("Edit=", "Password"),
            ("Edit", "Code"),
        ]
        .map(|(kind, name)| element(&shop, kind, name));
        (password.is_password, code.is_password) = (true, true);
        desktop.screen.fill(&shop, &[title, field, add, password, code]);
    }
    desktop
}

/// A field holds this from now on, whatever was put there.
fn holds(desktop: &Desktop, now: &str) {
    *lock(&desktop.screen.inside.verification) = Some(found("holds", json!(now)));
}

impl Desktop {
    async fn set(&self, caller: &CallOrigin, args: &Value, text: &str, yes: Option<Yes>) -> Answer {
        let mut args = args.clone();
        args["value"] = json!(text);
        self.call_with(yes, caller.clone(), "desktop_set_value", args).await
    }

    /// Reads a window and puts a text into something there at once.
    async fn set_in(&self, hwnd: i64, name: &str, text: &str) -> Answer {
        let args = self.aim(&SOMEBODY, hwnd, name).await;
        self.set(&SOMEBODY, &args, text, None).await
    }

    /// What was put where since the last time, by its place in its window.
    fn written(&self) -> Vec<(i64, i32, String)> {
        let written = std::mem::take(&mut *lock(&self.screen.inside.values_set));
        written.into_iter().map(|(it, text)| (it.hwnd, it.runtime_id[0], text)).collect()
    }
}

#[tokio::test(start_paused = true)]
async fn a_text_goes_into_a_field_where_it_stands_and_the_answer_says_so() {
    let desktop = with_fields();
    let answer = desktop.set_in(2, "Item", "eggs").await;
    assert_eq!(text(&answer), "Set Edit \"Item\" in hwnd 2. It holds that now.\n");
    assert_eq!(desktop.written(), [(2, 2, "eggs".to_owned())]);
    assert_eq!((desktop.screen.changes(), desktop.pressed()), (vec!["write"], vec![]));
    assert_eq!(checked(&answer), Some(("holds", &json!("eggs"))));
    assert_eq!(
        (answer.result.rung, answer.observed),
        (Some(Rung::Uia), Some(ObservedSource::Tree))
    );
    let SetValueOutput { selector, verified } = output(answer);
    assert_eq!((selector.unwrap().name.unwrap().get().as_str(), verified), ("Item", true));
    // Where the user can see it, they are shown the field, and never the text.
    assert_eq!(*lock(&desktop.screen.shown), []);
    desktop.set_in(1, "Item", "eggs").await;
    assert_eq!(*lock(&desktop.screen.shown), [(PLACE, "Set \"Item\"".to_owned(), 400)]);
}

#[tokio::test(start_paused = true)]
async fn the_answer_says_what_a_field_holds_once_it_was_set() {
    let long = "a".repeat(100);
    for (put, kind, saw, told, seen) in [
        ("eggs", "holds", json!("eggs"), "It holds that now", json!("eggs")),
        ("1934", "holds", json!("1,934"), "It holds \"1,934\" now", json!("1,934")),
        ("eggs", "holds", json!(long), "It holds something longer now", Value::Null),
        ("", "holds", json!(""), "It is empty now", json!("")),
        ("abc", "holds", json!(""), "It is empty now", json!("")),
        ("50", "holds", json!(50.0), "It holds that now", json!("50")),
        // What a slider makes of it, which has half as many digits.
        ("0.3", "holds", json!(f64::from(0.3_f32)), "It holds that now", json!("0.3")),
        ("150", "holds", json!(100), "It holds \"100\" now", json!("100")),
        (
            "abc",
            "kept",
            json!("a note of the user's"),
            "It did not take that, and holds what it held before",
            Value::Null,
        ),
        ("eggs", "gone", Value::Null, "It is gone now", Value::Null),
        ("eggs", "begun", json!(true), "Its app is not done with that yet", Value::Null),
        ("eggs", "answered", Value::Null, "Nothing says what it holds now", Value::Null),
        ("eggs", "holds", Value::Null, "Nothing says what it holds now", Value::Null),
    ] {
        let desktop = with_fields();
        *lock(&desktop.screen.inside.verification) = Some(found(kind, saw.clone()));
        let answer = desktop.set_in(2, "Item", put).await;
        assert_eq!(text(&answer), format!("Set Edit \"Item\" in hwnd 2. {told}.\n"));
        assert_eq!(checked(&answer), Some((kind, &seen)), "{put} {saw}");
        let SetValueOutput { verified, .. } = output(answer);
        assert_eq!(verified, told == "It holds that now" || put.is_empty(), "{put} {saw}");
    }
}

/// The cursor goes there and back for a text, and a page can check a while later what it was given.
#[tokio::test(start_paused = true)]
async fn an_app_has_longer_for_a_text_than_for_a_press() {
    let desktop = with_fields();
    *lock(&desktop.screen.takes) = Duration::from_millis(2_900);
    let answer = desktop.set_in(2, "Item", "eggs").await;
    assert_eq!(text(&answer), "Set Edit \"Item\" in hwnd 2. It holds that now.\n");
    let answer = desktop.press_in(&SOMEBODY, 2, "Add").await;
    assert!(text(&answer).contains("nobody knows what came of the change"), "{}", text(&answer));
}

/// The user's cursor can be elsewhere than they left it, and a text of theirs can be gone.
#[tokio::test(start_paused = true)]
async fn the_answer_says_what_else_has_changed() {
    let gone = " What it held before is gone.";
    let (here, moved) = (" The cursor is in it now.", " The user's cursor is not where it was.");
    let kept = "It did not take that, and holds what it held before.";
    for (kind, now, also, told) in [
        ("holds", json!("eggs"), json!(["replaced"]), format!("It holds that now.{gone}")),
        ("holds", json!("Eggs"), json!(["here"]), format!("It holds \"Eggs\" now.{here}")),
        ("holds", json!("eggs"), json!(["replaced", "moved"]), {
            format!("It holds that now.{gone}{moved}")
        }),
        ("kept", json!("a note"), json!(["here"]), format!("{kept}{here}")),
        (
            "begun",
            Value::Null,
            json!(["moved"]),
            format!("Its app is not done with that yet.{moved}"),
        ),
        // What nobody here knows is left out.
        ("holds", json!("eggs"), json!(["saved", 1]), "It holds that now.".to_owned()),
        ("holds", json!("eggs"), json!("here"), "It holds that now.".to_owned()),
    ] {
        let desktop = with_fields();
        let saw = json!({"now": now, "also": also});
        *lock(&desktop.screen.inside.verification) = Some(found(kind, saw));
        let answer = desktop.set_in(2, "Item", "eggs").await;
        assert_eq!(text(&answer), format!("Set Edit \"Item\" in hwnd 2. {told}\n"));
        let is_it = told.starts_with("It holds that now");
        let seen = if kind == "holds" { now } else { Value::Null };
        assert_eq!(checked(&answer), Some((kind, &seen)), "{told}");
        assert_eq!(output::<SetValueOutput>(answer).verified, is_it, "{told}");
    }
}

/// What nobody would see in a question about it does not go in either.
#[tokio::test(start_paused = true)]
async fn a_text_goes_in_as_it_can_be_shown_and_no_longer_than_that() {
    let longest = "é".repeat(LONGEST_TEXT);
    for (put, goes_in) in [
        ("two\r\nlines", Some("two\nlines")),
        ("eg\u{202e}gs\u{0}", Some("eggs")),
        (&longest, Some(&longest)),
        (&format!("{longest}\u{0}"), Some(&longest)),
        (&format!("{longest}s"), None),
    ] {
        let desktop = with_fields();
        let answer = desktop.set_in(2, "Item", put).await;
        let written = desktop.written().into_iter().map(|(.., text)| text).collect::<Vec<_>>();
        assert_eq!(written, goes_in.into_iter().collect::<Vec<_>>());
        if goes_in.is_none() {
            assert_eq!(text(&answer), "at most 10000 characters go into a field at once");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn what_takes_no_text_and_what_only_the_user_types_is_refused() {
    let none = "that element cannot be set, at least not now: those with \"set\" can".to_owned();
    let password = format!("that is a password field, {NOTHING_DONE}");
    let secret = format!("that text holds a secret or a card number, {NOTHING_DONE}");
    for (name, put, why) in [
        ("List", "eggs", &none),
        ("Add", "eggs", &none),
        ("Password", "eggs", &password),
        ("Code", "1234", &password),
        ("Item", "4111 1111 1111 1111", &secret),
        ("Item", "my card: 4111-1111-\u{200b}1111-1111", &secret),
    ] {
        for (caller, _) in callers() {
            let desktop = with_fields();
            let args = desktop.aim(&caller, 2, name).await;
            let answer = desktop.set(&caller, &args, put, None).await;
            assert!(answer.result.is_error && answer.question.is_none(), "{caller:?} {name}");
            assert_eq!(text(&answer), *why, "{caller:?} {name}");
            assert_eq!((desktop.written(), desktop.screen.changes()), (vec![], vec![]));
        }
    }
    // A yes changes nothing about that.
    let desktop = with_fields();
    let args = desktop.aim(&SOMEBODY, 2, "Item").await;
    let field = Control {
        element: serde_json::from_value(args["element"].clone()).unwrap(),
        kind: Untrusted::new("Edit".to_owned()),
        name: Untrusted::new("Item".to_owned()),
        row: None,
    };
    let put = "4111 1111 1111 1111";
    let yes = Yes::Now(Question {
        deed: Deed::Set { field, text: Untrusted::new(put.to_owned()) },
        window: reference_to(&window(2, "film.exe", "Shop")),
        reasons: vec![Reason::Secret(SecretKind::CardNumber)],
        process: Untrusted::new("film.exe".to_owned()),
        title: Untrusted::new("Shop".to_owned()),
    });
    let answer = desktop.set(&SOMEBODY, &args, put, Some(yes)).await;
    assert_eq!((text(&answer), desktop.written()), (secret, vec![]));
}

/// Its app greys it out while its caller thinks, or while the user is shown what comes.
#[tokio::test(start_paused = true)]
async fn what_can_do_nothing_any_more_by_the_last_look_is_left_alone() {
    let greys_out = |screen: &Screen| {
        for node in &mut lock(&screen.inside.trees).get_mut(&1).unwrap().nodes {
            node.info.patterns.clear();
        }
    };
    for (name, tool, why) in [
        ("Item", "desktop_set_value", "that element cannot be set, at least not now"),
        ("Add", "desktop_click_element", "that element cannot be pressed, at least not now"),
    ] {
        for is_shown in [false, true] {
            let desktop = with_fields();
            let mut args = desktop.aim(&SOMEBODY, 1, name).await;
            args["value"] = json!("eggs");
            let goes_on = async {
                sleep(Duration::from_millis(if is_shown { 200 } else { 0 })).await;
                greys_out(&desktop.screen);
            };
            let call = desktop.call_as(SOMEBODY, tool, args);
            let answer = if is_shown {
                tokio::join!(call, goes_on).0
            } else {
                goes_on.await;
                call.await
            };
            assert!(text(&answer).starts_with(why), "{name} {is_shown}: {}", text(&answer));
            assert_eq!((desktop.written(), desktop.pressed()), (vec![], vec![]));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_yes_is_for_one_text_in_one_field() {
    let desktop = with_fields();
    let mail = window(2, "outlook.exe", "New mail");
    let inside = [element(&mail, "Edit=", "Subject"), element(&mail, "Edit=", "Message")];
    desktop.screen.show(&[window(1, "a.exe", "A"), mail.clone()]);
    desktop.screen.fill(&mail, &inside);
    let user = CallOrigin::Core;
    let args = desktop.aim(&user, 2, "Message").await;
    let two = "Hi Ana,\nsee you";
    let answer = desktop.set(&user, &args, two, None).await;
    let question = answer.question.unwrap();
    assert_eq!(question.reasons, [Reason::SendsMessage(Category::Mail)]);
    let Deed::Set { field, text: shown } = question.deed.clone() else { panic!("{question:?}") };
    assert_eq!((field.name.get().as_str(), shown.get().as_str()), ("Message", two));

    let with = |deed: Deed| Question { deed, ..question.clone() };
    let subject = desktop.aim(&user, 2, "Subject").await;
    let newer = desktop.aim(&user, 2, "Message").await;
    for (args, put, yes) in [
        (&args, "Hi Ana,\nsee me", question.clone()),
        (&subject, two, question.clone()),
        (&newer, two, question.clone()),
        (&args, two, with(Deed::Press(field.clone()))),
        (&args, two, with(Deed::Close)),
    ] {
        let answer = desktop.set(&user, args, put, Some(Yes::Now(yes))).await;
        assert!(answer.question.is_some(), "{put}: {}", text(&answer));
        assert_eq!(desktop.written(), []);
    }
    desktop.set(&user, &args, two, Some(Yes::Now(question))).await;
    assert_eq!(desktop.written(), [(2, 2, two.to_owned())]);
    // Without a line break there is nothing to ask about.
    desktop.set(&user, &newer, "Hi Ana", None).await;
    assert_eq!(desktop.written(), [(2, 2, "Hi Ana".to_owned())]);
}

/// Some apps call a field by what stands in it, and some make a new one for that.
#[tokio::test(start_paused = true)]
async fn what_a_caller_has_written_itself_does_not_stop_its_next_call() {
    for (is_answered, is_its_own, is_new) in
        [(true, true, false), (true, true, true), (false, true, true), (true, false, true)]
    {
        let desktop = with_fields();
        desktop.screen.upon("write", move |screen, _| {
            for node in &mut lock(&screen.inside.trees).get_mut(&2).unwrap().nodes {
                if node.info.name.get() == "Item" {
                    node.info.name = Untrusted::new("eggs and milk".to_owned());
                    node.handle.runtime_id[0] += if is_new { 70 } else { 0 };
                }
            }
        });
        if !is_answered {
            desktop.screen.fail("write", PlatformError::DeadlineExceeded { call: "the app" });
        }
        let by_somebody = desktop.aim(&SOMEBODY, 2, "Add").await;
        let other = desktop.aim(&CallOrigin::Core, 2, "Add").await;
        let mut field = by_somebody.clone();
        field["element"]["index"] = json!(2);
        let answer = desktop.set(&SOMEBODY, &field, "eggs and milk", None).await;
        assert_eq!(answer.result.is_error, !is_answered, "{}", text(&answer));
        // An app that gave no answer is left alone for a while.
        sleep(crate::hangs::PAUSE).await;
        let (caller, args) =
            if is_its_own { (&SOMEBODY, &by_somebody) } else { (&CallOrigin::Core, &other) };
        let answer = desktop.press(caller, args, None).await;
        assert_eq!(desktop.pressed().len(), usize::from(is_its_own), "{}", text(&answer));
        // The field itself can be named by the same read as long as it is the same one.
        desktop.written();
        let answer = desktop.set(&SOMEBODY, &field, "eggs", None).await;
        let written = if is_new { vec![] } else { vec![(2, 2, "eggs".to_owned())] };
        assert_eq!(desktop.written(), written, "{}", text(&answer));
    }
}

/// A field that its app has built anew by the time a text goes in, and empties once that is added.
#[tokio::test(start_paused = true)]
async fn what_stands_in_a_field_is_no_reason_and_what_a_press_changes_is_one() {
    let desktop = with_fields();
    let change = |index: usize, name: &str, number: i32| {
        let mut trees = lock(&desktop.screen.inside.trees);
        let node = &mut trees.get_mut(&2).unwrap().nodes[index];
        node.info.name = Untrusted::new(name.to_owned());
        node.handle.runtime_id = vec![number];
        drop(trees);
    };
    let mut add = desktop.aim(&SOMEBODY, 2, "Add").await;
    let mut field = add.clone();
    field["element"]["index"] = json!(2);
    change(2, "Item", 72);
    desktop.set(&SOMEBODY, &field, "eggs and milk", None).await;
    assert_eq!(desktop.written(), [(2, 72, "eggs and milk".to_owned())]);
    change(2, "eggs and milk", 72);
    desktop.press(&SOMEBODY, &add, None).await;
    assert_eq!(desktop.pressed(), [(2, 3)]);
    // A press says nothing about what the button is called from now on.
    change(3, "Added", 3);
    let answer = desktop.press(&SOMEBODY, &add, None).await;
    assert_eq!((answer.result.is_error, desktop.pressed()), (true, vec![]));
    // What is there now is known to be the caller's own writing as well.
    assert!(text(&answer).contains("snapshot_id 41\n"), "{}", text(&answer));
    add["element"]["snapshot_id"] = json!(41);
    change(2, "Item", 72);
    let answer = desktop.press(&SOMEBODY, &add, None).await;
    assert_eq!(desktop.pressed(), [(2, 3)], "{}", text(&answer));
}
