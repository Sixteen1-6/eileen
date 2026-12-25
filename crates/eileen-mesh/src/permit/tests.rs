use eileen_contracts::ids::{AgentId, Untrusted};
use eileen_contracts::mesh::{WantCovers, WantReason, WantText};
use serde_json::json;

use super::*;

fn text(text: &str) -> Untrusted<String> {
    Untrusted::new(text.to_owned())
}

/// A command that needs all of `needs`.
pub(crate) fn want(needs: &[WantNeed]) -> Want {
    Want {
        tool: text("Bash"),
        folder: text("/home/dana/site"),
        shows: vec![WantText {
            what: text("command"),
            text: text("echo \"né\"\n\t\\ \u{1} \u{7f}"),
        }],
        needs: needs.to_vec(),
        covers: WantCovers::ThisCall,
        why: Vec::new(),
        waits_s: 1800,
    }
}

/// The answer `answer` to `want`, by somebody who was shown all of it.
pub(crate) fn permit(want: &Want, answer: PermitAnswer, by: PermitBy) -> PermitAgent {
    let agent = AgentId::from_parts(1, 1);
    PermitAgent { agent, request: 3, shown: digest(want).unwrap(), answer, by, words: None }
}

#[test]
fn the_digest_is_the_same_wherever_it_is_made() {
    // Worked out by another program from the text that RFC 8785 gives, so that a later release, or
    // one in another language, can be held to it.
    let digest_of = "5df8bb5a460b9597fddb1474689d0e322ca2dd12e0427f6a084a4f529fa0146a";
    let want = want(&[WantNeed::Yes]);
    assert_eq!(digest(&want).unwrap(), digest_of);

    let other_reasons = Want {
        why: vec![WantReason { rule: text("network"), text: text("It sends."), about: None }],
        waits_s: 20,
        ..want.clone()
    };
    assert_eq!(digest(&other_reasons).unwrap(), digest_of, "it is the same call");
    for covers in [WantCovers::SameCall, WantCovers::Other] {
        let offers_more = Want { covers, ..want.clone() };
        assert_eq!(digest(&offers_more).unwrap(), digest_of, "the yes says what it is for");
    }
    let changed = [
        Want { tool: text("Bash "), ..want.clone() },
        Want { folder: text("/home/dana"), ..want.clone() },
        Want { shows: Vec::new(), ..want.clone() },
        Want { needs: vec![WantNeed::Finger], ..want },
    ];
    for changed in changed {
        assert_ne!(digest(&changed).unwrap(), digest_of, "{changed:?}");
    }
}

#[test]
fn whatever_this_release_leaves_out_gives_another_digest() {
    let whole = |later: &Value| written(later.as_object().unwrap().clone());
    let sent = serde_json::to_value(want(&[WantNeed::Yes])).unwrap();
    let mut later = Vec::new();
    for (pointer, value) in
        [("", json!("until")), ("/shows/0", json!("also")), ("/needs", json!("two_people"))]
    {
        let mut sent = sent.clone();
        let place = sent.pointer_mut(pointer).unwrap();
        if let Some(fields) = place.as_object_mut() {
            fields.insert("later".to_owned(), value);
        } else {
            place.as_array_mut().unwrap().push(value);
        }
        later.push(sent);
    }
    for later in later {
        let read: Want = serde_json::from_value(later.clone()).unwrap();
        let shown = serde_json::to_value(read).unwrap();
        assert_ne!(whole(&shown), whole(&later), "it is shown without a part");
    }
    // What says nothing changes nothing.
    let mut later = sent.clone();
    later["later"] = Value::Null;
    later["shows"][0]["later"] = Value::Null;
    assert_eq!(whole(&later), whole(&sent));
}

#[test]
fn a_yes_counts_only_from_who_can_give_all_that_the_call_needs() {
    use PermitBy::{Bypass as Mode, Other, Person, Rule};
    use WantNeed::{Bypass, Finger, Other as Unknown, Yes};
    let table: [(&[WantNeed], &[PermitBy]); 9] = [
        (&[Yes], &[Person, Mode]),
        (&[Finger], &[Person]),
        (&[Yes, Finger], &[Person]),
        (&[Bypass], &[Mode]),
        (&[Bypass, Finger], &[Mode]),
        (&[Unknown], &[]),
        (&[Yes, Unknown], &[]),
        (&[Bypass, Unknown], &[]),
        (&[], &[]),
    ];
    for (needs, who) in table {
        let want = want(needs);
        for by in [Person, Mode, Rule, Other] {
            let yes = allows(&want, &permit(&want, PermitAnswer::AllowOnce, by));
            let expected = if who.contains(&by) { Ok(true) } else { Err(BAD_REQUEST.to_owned()) };
            assert_eq!(yes.map_err(|refusal| refusal.code), expected, "{needs:?} by {by:?}");
            // Anybody can say no to anything, also to what they could not read.
            let no = PermitAgent { shown: String::new(), ..permit(&want, PermitAnswer::Deny, by) };
            assert_eq!(allows(&want, &no), Ok(false), "{needs:?} by {by:?}");
            let maybe = allows(&want, &permit(&want, PermitAnswer::Other, by));
            assert_eq!(maybe.unwrap_err().code, BAD_REQUEST);
        }
    }
}

/// What the bypass mode allowed is over with the mode, and what a finger allowed with the call.
#[test]
fn a_yes_that_lasts_is_the_persons_and_only_where_the_request_offers_it() {
    use WantCovers::{Other, SameCall, ThisCall};
    use WantNeed::{Bypass, Finger, Yes};
    for (needs, covers, by, lasts) in [
        (&[Yes][..], SameCall, PermitBy::Person, true),
        (&[Yes], ThisCall, PermitBy::Person, false),
        (&[Yes], Other, PermitBy::Person, false),
        (&[Finger], SameCall, PermitBy::Person, false),
        (&[Yes, Finger], SameCall, PermitBy::Person, false),
        (&[Yes], SameCall, PermitBy::Bypass, false),
        (&[Bypass], SameCall, PermitBy::Bypass, false),
    ] {
        let want = Want { covers, ..want(needs) };
        let given = allows(&want, &permit(&want, PermitAnswer::AllowSame, by));
        let expected = if lasts { Ok(true) } else { Err(BAD_REQUEST.to_owned()) };
        assert_eq!(given.map_err(|refusal| refusal.code), expected, "{needs:?} {covers:?} {by:?}");
        let once = allows(&want, &permit(&want, PermitAnswer::AllowOnce, by));
        assert_eq!(once, Ok(true), "{needs:?} {covers:?} {by:?}: this one call");
    }
}

#[test]
fn a_yes_to_something_else_is_none() {
    let want = want(&[WantNeed::Yes]);
    let yes = permit(&want, PermitAnswer::AllowOnce, PermitBy::Person);
    let shown = [String::new(), yes.shown.to_uppercase(), yes.shown.replacen('0', "1", 1)];
    for shown in shown {
        let refusal = allows(&want, &PermitAgent { shown, ..yes.clone() }).unwrap_err();
        assert_eq!(refusal.code, NOT_SHOWN);
    }
    let elsewhere = Want { folder: text("/home/dana"), ..want };
    assert_eq!(allows(&elsewhere, &yes).unwrap_err().code, NOT_SHOWN);
}
