//! A request that left by itself, or the question of the bypass mode, and the answer that the person
//! may have had in mind for it.

use super::bypass::{allows, needs, on_laptop, paired};
use super::*;

/// What comes of an answer that may have been for the request before this one.
fn was_for_another(number: u64) -> Vec<String> {
    all([FOR_GONE, "rings", &format!("asks {number}")])
}

#[test]
fn the_first_answer_after_a_request_left_by_itself_is_not_for_the_next_one() {
    let answers = ["yes", "y", "always", "yes please", "no", "no, use the tests"];
    for (line, after) in answers.into_iter().flat_map(|line| [(line, READ), (line, 20 * MINUTE)]) {
        for closes in [true, false] {
            let mut home = Home::default();
            let mut first = run(1);
            first.want.waits_s = 60;
            home.wants(first);
            home.wants(run_of(2, 2));
            let left = if closes { home.closes(1) } else { home.later(MINUTE) };
            assert_eq!(left[1..], all(["rings", "asks 2"]));
            // Whenever it comes.
            home.later(after);
            assert_eq!(home.types_at_once(line), was_for_another(2), "{line:?} {after:?}");
            // That one is read again now, and answered.
            assert_eq!(home.types_at_once("no"), all([EARLY]));
            assert_eq!(home.types("no"), all(["no to 2"]));
        }
    }
}

/// Two agents of one computer want something long. The person reads the first one through, and just
/// as they type, the second takes its place.
#[test]
fn a_yes_opens_no_check_for_what_took_the_place_of_the_request_that_was_read() {
    let long = |agent, number, last: &str| {
        let mut request = run_of(agent, number);
        let steps = format!("{}{last}", "echo step\n".repeat(30));
        request.want.shows.push(WantText { what: text("then"), text: text(&steps) });
        request
    };
    let mut home = Home::default();
    home.wants(long(1, 1, "cargo test"));
    home.wants(long(2, 2, "rm -rf ~/Projects"));
    let gone = "Claude on studio (agent-1) no longer waits for your answer.";
    assert_eq!(home.closes(1), all([gone, "rings", "asks 2"]));
    home.later(Duration::from_millis(1_100));
    assert_eq!(home.types_at_once("yes"), was_for_another(2));
    // The system's window cannot show it, and says whose it is.
    let opens = "Person: let Claude on studio (agent-2) do what stands in Eileen's window";
    assert_eq!(home.types("yes"), all([OPENS, opens]));
}

#[test]
fn a_line_that_is_no_answer_leaves_the_next_answer_in_doubt() {
    let mut home = Home::default();
    home.wants(run(1));
    home.wants(run(2));
    home.closes(1);
    assert_eq!(home.types_at_once(""), all([EARLY]));
    assert_eq!(home.types(""), all([answers(Yes::Once)]));
    assert_eq!(home.types("hm"), all([answers(Yes::Once)]));
    assert_eq!(home.types("ask again"), all(["You are asked about every agent already."]));
    assert_eq!(home.types("yes"), was_for_another(2));
    assert!(home.yes_opens());
}

#[test]
fn an_answer_where_nothing_stands_was_the_one_for_the_request_that_is_gone() {
    let mut home = Home::default();
    home.wants(run(1));
    home.closes(1);
    // The person has read so, and what they type next is for what they see then.
    assert_eq!(home.types("yes"), all(["Nothing waits for your answer."]));
    home.wants(run(2));
    assert!(home.yes_opens());
}

/// Whoever read only that they were too early would type the same again, for a request that they
/// take for the one before it.
#[test]
fn an_answer_just_after_a_request_left_by_itself_is_not_only_too_early() {
    let mut home = Home::default();
    home.wants(run(1));
    home.wants(run(2));
    home.closes(1);
    assert_eq!(home.types_at_once("yes"), was_for_another(2));
    // Now they have read whose it is, so the next one is only too early.
    assert_eq!(home.types_at_once("yes"), all([EARLY]));
    assert!(home.yes_opens());
}

#[test]
fn an_answer_is_in_doubt_only_after_what_the_person_could_have_answered() {
    let of_the_first = |did: fn(&mut Home)| {
        let mut home = Home::default();
        home.wants(run(1));
        home.wants(run(2));
        did(&mut home);
        home.types("yes")
    };
    let opens = |number| {
        let opens = format!("Person: let Claude on studio run “run {number}” in /home/kim/shop");
        all([OPENS, &opens])
    };
    // One that never stood left.
    let waits = |home: &mut Home| drop(home.closes(2));
    assert_eq!(of_the_first(waits), opens(1));
    // The person had answered the one that left, whatever became of that.
    let told = |home: &mut Home| drop(home.says_no(1));
    assert_eq!(of_the_first(told), opens(2));
    let late = |home: &mut Home| {
        home.types("no");
        home.closes(1);
        home.asks.settled(&Key::of(&run(1)), Err(away()), home.did.now, &mut home.did);
        home.did();
    };
    assert_eq!(of_the_first(late), opens(2));
}

#[test]
fn an_answer_that_may_be_for_the_question_about_everything_answers_no_request() {
    for line in ["yes", "always", "no", "no, use the tests"] {
        let mut home = paired();
        home.wants(run(1));
        home.types("allow everything");
        home.later(READ);
        let ended = home.checked(Ok(CheckAnswer::Closed));
        assert_eq!(ended[1..], all(["rings", "asks 1"]));
        home.later(20 * MINUTE);
        assert_eq!(home.types(line), all([FOR_MODE, "rings", "asks 1"]), "{line}");
        assert_eq!(home.types("no"), all(["no to 1"]));
    }
}

#[test]
fn a_request_that_the_question_about_everything_hides_leaves_by_itself_too() {
    for closes in [true, false] {
        let mut home = paired();
        let mut first = run(1);
        first.want.waits_s = 60;
        home.wants(first);
        home.wants(run_of(2, 2));
        home.types("allow everything");
        if closes {
            home.closes(1)
        } else {
            home.later(MINUTE)
        };
        // This answers the question, and the person has not read that the first one is gone.
        assert_eq!(home.types("no").last().unwrap(), "asks 2");
        assert_eq!(home.types("yes"), was_for_another(2), "{closes}");
    }
}

/// Deleting a disk needs both the bypass mode and the finger.
#[test]
fn what_only_the_mode_opens_leaves_once_that_is_over_or_not_shown() {
    for (is_hidden, is_over) in [(false, true), (false, false), (true, true), (true, false)] {
        let mut home = paired();
        allows(&mut home, "allow everything on studio for 5 minutes");
        home.wants(needs(run(1), [WantNeed::Bypass, WantNeed::Finger]));
        home.wants(on_laptop(run_of(3, 2)));
        if is_hidden {
            home.types("allow everything on laptop");
        }
        if is_over {
            home.later(5 * MINUTE);
        } else {
            home.did.shows.insert(1, Shows::NotYet);
            home.look();
        }
        if is_hidden {
            home.types("no");
            home.checked(Ok(CheckAnswer::Closed));
        }
        assert_eq!(home.types("yes"), was_for_another(2), "{is_hidden} {is_over}");
        assert!(home.yes_opens());
    }
}
