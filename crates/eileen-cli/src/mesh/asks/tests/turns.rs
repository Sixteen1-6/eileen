//! A call that two times of the bypass mode let through in turn, since its computer shows now the one
//! and now the other: what is on record of it, and what the person reads of it when they turn it off.

use super::bypass::{allows, paired};
use super::*;

/// How the line begins that names a call whose yes may have got there.
const MAY_RUN: &str = "A yes was on its way to this call by then, so it may still run:";

/// Everything is allowed twice for the agent that wants this, by 1 and by 2, and it runs by 1.
fn runs_by_one() -> Home {
    let mut home = paired();
    allows(&mut home, "allow everything for agent-2 until I turn it off");
    allows(&mut home, "allow everything on studio");
    assert_eq!(home.wants(run_of(2, 1)), all(["record: 1 by 1", "1 runs by 1"]));
    home
}

#[test]
fn it_is_on_record_once_for_each_of_them() {
    let mut home = runs_by_one();
    let no_mode = || Err(refused(NO_MODE));
    home.did.shows.insert(1, Shows::NotYet);
    assert_eq!(home.went(1, no_mode()), all(["record: 1 by 2", "1 runs by 2"]));
    home.did.shows.insert(1, Shows::Yes);
    assert_eq!(home.went(1, no_mode()), all(["1 runs by 1"]));
    // Its last yes went by the first one again, so that is the one that is over there.
    let did = home.went(1, no_mode());
    assert_eq!(did[..2], all(["studio hears: 2 for 3600", "record: 1 ended, There, 1"]));
    assert_eq!(did[3..], all(["1 runs by 2"]));
    let did = home.types_at_once("off");
    assert_eq!(did[1], "record: 2 ended, TurnedOff, 1");
    assert!(did[3].starts_with(MAY_RUN), "{did:?}");
}

#[test]
fn off_names_it_whichever_of_them_its_yes_went_by() {
    let is_named = |did: &[String]| did.iter().any(|line| line.starts_with(MAY_RUN));
    // The one that it went by is over there, and its computer still takes that yes by the other one.
    let mut home = runs_by_one();
    home.did.shows.insert(1, Shows::No);
    let did = home.look();
    assert_eq!(did[1], "record: 1 ended, There, 1");
    assert!(!is_named(&did), "everything is still allowed for it: {did:?}");
    assert!(is_named(&home.types_at_once("off")));
    // Nobody hears whether the yes by the first one got there, and that by the second one did not.
    let mut home = runs_by_one();
    home.did.shows.insert(1, Shows::NotYet);
    home.went(1, Err(MeshError::NoAnswer));
    assert_eq!(home.later(SOON), all(["record: 1 by 2", "1 runs by 2"]));
    home.went(1, Err(away()));
    home.did.shows.insert(2, Shows::No);
    assert_eq!(home.look()[1], "record: 2 ended, There, 1");
    // One that the person allows then takes the place of the first one. It has not begun there, so
    // only the yes that nobody heard of is left.
    home.did.shows.insert(3, Shows::NotYet);
    let did = allows(&mut home, "allow everything on studio until I turn it off");
    assert!(did.contains(&"record: 1 ended, Replaced, 1".to_owned()), "{did:?}");
    assert!(!did.iter().any(|line| line == "1 runs by 3"), "{did:?}");
    assert!(is_named(&home.types_at_once("off")));
}
