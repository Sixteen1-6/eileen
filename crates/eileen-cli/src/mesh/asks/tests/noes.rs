//! A no of the person's and the bypass mode: nothing that they said no to goes through by it.

use super::bypass::{allows, on};
use super::*;

/// The mode is on and not shown there for so long that the person is asked about `run 1`.
fn asked_meanwhile() -> Home {
    let mut home = on();
    home.later(SECOND);
    home.did.shows.insert(1, Shows::NotYet);
    home.wants(run(1));
    assert_eq!(home.later(PATIENCE).last().unwrap(), "asks 1");
    home.later(READ);
    home
}

#[test]
fn a_no_counts_although_the_mode_begins_there_at_that_moment() {
    let begins = |line: &str| {
        let mut home = asked_meanwhile();
        home.did.shows.insert(1, Shows::Yes);
        home.types_at_once(line)
    };
    assert_eq!(begins("no"), all(["no to 1"]));
    assert_eq!(begins("no, not in there"), all(["no to 1: not in there"]));
    // Whoever wanted it to run has what they wanted.
    assert_eq!(begins("yes")[..2], all(["record: 1 by 1", "1 runs by 1"]));
    // The same with a no in the system's window.
    let mut home = asked_meanwhile();
    home.types("yes");
    home.did.shows.insert(1, Shows::Yes);
    assert_eq!(home.checked(Ok(CheckAnswer::Denied)), all(["no to 1"]));
}

#[test]
fn a_no_that_did_not_get_there_is_not_undone_by_the_mode() {
    let refused = |error| {
        let mut home = asked_meanwhile();
        home.types_at_once("no");
        home.did.shows.insert(1, Shows::Yes);
        assert_eq!(home.went(1, Err(error)).last().unwrap(), "asks 1");
        home
    };
    for error in [away(), MeshError::NoAnswer] {
        let mut home = refused(error);
        // The others go through meanwhile.
        assert_eq!(home.wants(run(2)), all(["record: 2 by 1", "2 runs by 1"]));
        assert_eq!(home.later(MINUTE), all([]));
        assert_eq!(home.types("no"), all(["no to 1"]));
    }
    // Only they take it back, and what they say then counts like any yes.
    let mut home = refused(away());
    assert!(home.yes_opens());
    assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), all(["yes to 1"]));
    let did = home.went(1, Err(away()));
    assert!(did.ends_with(&all(["record: 1 by 1", "1 runs by 1"])), "{did:?}");
    // Allowing everything anew says nothing of this one.
    let mut home = refused(away());
    let mut did = allows(&mut home, "allow everything on studio until I turn it off");
    assert_eq!(did.pop().unwrap(), "asks 1");
    assert!(!did.iter().any(|line| line.contains("1 runs")), "{did:?}");
}
