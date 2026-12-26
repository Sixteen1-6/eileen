//! What the system says when a request comes: whether it can ask the person now.

use super::*;

const NO_PASSWORD: PlatformError = PlatformError::Refused {
    what: "the check of the person",
    reason: "this account has no password",
};

/// What the agent hears then.
fn no(number: u64) -> String {
    let says = Rule::NoCheck("this account has no password").for_the_agent();
    assert!(says.contains("(this account has no password)"), "{says}");
    format!("rule for {number}: {says}")
}

#[test]
fn a_request_that_comes_while_the_system_cannot_ask_is_a_no_at_once() {
    let line = format!(
        "{WHO} needs your yes, but this computer cannot check that it is you: this account has no \
         password. So it is told no."
    );
    let mut home = Home::default();
    home.did.cannot = Some(NO_PASSWORD);
    for number in 1..=3 {
        assert_eq!(home.wants(run(number)), all([&line, &no(number)]));
        home.went(number, Ok(()));
    }
    assert_eq!(home.wants(run(4)), all([&no(4)]), "an agent cannot fill the terminal so");
    home.went(4, Ok(()));
    // These are none of the person's noes, and the next request is looked at anew.
    home.did.cannot = None;
    assert_eq!(home.wants(run(5)), all(["rings", "asks 5"]));
}

#[test]
fn whatever_else_the_system_says_lets_the_person_be_asked() {
    for cannot in [
        None,
        Some(PlatformError::DeadlineExceeded { call: "the check of the person" }),
        Some(PlatformError::Os { call: "evaluatePolicy", code: -7 }),
        Some(PlatformError::Unavailable { what: "the check of the person" }),
    ] {
        let mut home = Home::default();
        home.did.cannot.clone_from(&cannot);
        assert_eq!(home.wants(run(1)), all(["rings", "asks 1"]), "{cannot:?}");
    }
}

#[test]
fn what_came_while_the_system_could_ask_waits_on() {
    let mut home = Home::default();
    home.wants(run(1));
    home.wants(run(2));
    home.did.cannot = Some(NO_PASSWORD);
    assert_eq!(home.wants(run(3)).last(), Some(&no(3)));
    assert_eq!(home.says_no(1).last().unwrap(), "asks 2");
    assert!(home.yes_opens(), "it may be able to again by then");
}

#[test]
fn one_look_is_for_all_that_came_until_the_system_said_so() {
    for cannot in [None, Some(NO_PASSWORD)] {
        let mut home = Home::default();
        for number in 1..=3 {
            home.open.push(run(number));
            // `Did` allows one look at a time.
            home.asks.look(home.open.clone(), home.did.now, &mut home.did);
            home.asks.typed("", home.did.now, home.did.now, &mut home.did);
            assert_eq!(
                home.did.all,
                all([]),
                "nobody is asked before, nor told that nothing waits"
            );
        }
        // One of them leaves meanwhile.
        home.open.remove(1);
        home.asks.look(home.open.clone(), home.did.now, &mut home.did);
        home.did.cannot.clone_from(&cannot);
        let did = home.did();
        if cannot.is_none() {
            assert_eq!(did, all(["rings", "asks 1"]));
            assert!(home.did.posed.contains("One more waits behind it."), "{}", home.did.posed);
        } else {
            assert_eq!([&did[1], &did[3]], [&no(1), &no(3)]);
        }
        assert!(!home.did.looks, "it is over");
    }
}

#[test]
fn what_nobody_is_asked_about_needs_no_look() {
    let mut home = Home::default();
    let mut blocked = run(1);
    blocked.want.needs = vec![WantNeed::Bypass];
    home.open.push(blocked);
    home.asks.look(home.open.clone(), home.did.now, &mut home.did);
    assert!(!home.did.looks);
    assert_eq!(home.did().len(), 2, "it is told no at once");
}

/// So the person may be asked after all.
#[test]
fn a_no_that_did_not_get_there_is_judged_again() {
    let mut home = Home::default();
    home.did.cannot = Some(NO_PASSWORD);
    assert_eq!(home.wants(run(1)).last(), Some(&no(1)));
    assert_eq!(home.went(1, Err(away())), all([]));
    assert_eq!(home.later(AGAIN), all([&no(1)]), "and the person has read of it");
    home.went(1, Err(away()));
    home.did.cannot = None;
    assert_eq!(home.later(AGAIN), all(["rings", "asks 1"]));
}
