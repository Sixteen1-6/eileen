//! `off` at home, for the bypass mode: what it ends, what comes after it, and what it can no longer
//! call back.

use super::bypass::{allows, is_over, needs, on, on_laptop, paired};
use super::*;

#[test]
fn off_ends_all_of_it_at_once_and_what_waits_is_judged_again() {
    for line in ["off", "Stop.", "turn it off", "ask me again", "ask again"] {
        let mut home = on();
        home.did.shows.insert(1, Shows::NotYet);
        home.wants(needs(run(1), [WantNeed::Finger]));
        home.wants(run(2));
        home.wants(needs(run(3), [WantNeed::Bypass]));
        // Whoever ends it means that, however fast they type.
        let did = home.types_at_once(line);
        let blocked = format!("rule for 3: {}", Rule::Blocked.for_the_agent());
        let says = is_over(". What runs already goes on", "It let nothing through");
        let told = format!(
            "{WHO} wants something that Eileen blocks unless you allow everything, so it is told \
             no."
        );
        let behind = format!("One more request waits behind that of {WHO}.");
        let ends = "record: 1 ended, TurnedOff, 0";
        let expected = ["studio hears:", ends, &says, &told, &blocked, "rings", &behind];
        assert_eq!(did, all(expected), "{line}");
        assert_eq!(home.title(), None);
        assert!(!home.asks.off(home.did.now, &mut home.did), "nothing is on any more");
        assert_eq!(home.did(), all([]));
        assert_eq!(home.asks.due(), Some(home.did.now + 30 * MINUTE), "nothing is looked at");
    }
    // What ran is counted, and the file that has it is named.
    for (count, ran) in [(1, "1 call"), (2, "2 calls")] {
        let mut home = on();
        for number in 1..=count {
            home.wants(run(number));
            home.went(number, Ok(()));
        }
        let calls = format!("It let {ran} through, as “record” says");
        let says = is_over(". What runs already goes on", &calls);
        assert_eq!(home.types("off").last(), Some(&says));
    }
}

#[test]
fn off_comes_before_whatever_else_is_due_by_then() {
    let says = is_over(". What runs already goes on", "It let nothing through");
    let over = |asks| all(["studio hears:", "record: 1 ended, TurnedOff, 0", &says, "rings", asks]);
    // What its computer shows just now would go through.
    let mut home = on();
    home.did.shows.insert(1, Shows::NotYet);
    home.wants(run(1));
    home.did.shows.insert(1, Shows::Yes);
    assert_eq!(home.types_at_once("off"), over("asks 1"));
    // What ran out while this computer slept has no turn any more.
    let mut home = on();
    home.did.shows.insert(1, Shows::NotYet);
    home.wants(run(1));
    home.did.now += SECOND;
    home.wants(run(2));
    home.did.now += (30 * MINUTE).checked_sub(SECOND).unwrap();
    assert_eq!(home.types_at_once("off"), over("asks 2"));
}

#[test]
fn off_is_heard_between_the_calls_that_go_through() {
    let waiting = || {
        let mut home = on();
        home.did.shows.insert(1, Shows::NotYet);
        for number in 1..=3 {
            home.wants(run(number));
        }
        home.did.shows.insert(1, Shows::Yes);
        // Each row waits for the disk, and there can be hundreds of them.
        assert_eq!(home.look(), all(["record: 1 by 1", "1 runs by 1"]));
        home
    };
    let mut home = waiting();
    let says = is_over(". What runs already goes on", "It let 1 call through, as “record” says");
    let mut did = home.types_at_once("off");
    assert!(did.remove(3).starts_with("A yes was on its way to this call by then"), "{did:?}");
    let ends = ["studio hears:", "record: 1 ended, TurnedOff, 1", &says, "rings", "asks 2"];
    assert_eq!(did, all(ends));
    // Without it they follow at once.
    let runs = ["record: 2 by 1", "2 runs by 1", "record: 3 by 1", "3 runs by 1"];
    assert_eq!(waiting().later(Duration::ZERO), all(runs));
}

#[test]
fn one_call_goes_through_in_each_turn_of_the_terminal() {
    let mut home = on();
    home.did.shows.insert(1, Shows::NotYet);
    for number in 1..=3 {
        home.wants(run(number));
    }
    home.did.shows.insert(1, Shows::Yes);
    assert_eq!(home.look(), all(["record: 1 by 1", "1 runs by 1"]));
    // The next turn does what is due, and brings the news of the first call as well.
    home.asks.hears();
    home.asks.tick(home.did.now, &mut home.did);
    home.asks.settled(&Key::of(&run(1)), Ok(()), home.did.now, &mut home.did);
    assert_eq!(home.did(), all(["record: 2 by 1", "2 runs by 1"]), "`off` may have been typed");
    assert_eq!(home.asks.due(), Some(Duration::ZERO), "the next turn comes at once");
    // So does the person's own yes to a wipe, before whatever waits for its turn.
    let mut home = paired();
    home.did.shows.insert(2, Shows::NotYet);
    allows(&mut home, "allow everything");
    home.wants(needs(run(1), [WantNeed::Bypass, WantNeed::Finger]));
    home.wants(on_laptop(run_of(3, 2)));
    home.types("yes");
    home.did.shows.insert(2, Shows::Yes);
    let did = home.checked(Ok(CheckAnswer::Allowed));
    assert_eq!(did, all(["record: 1 by 1", "yes to 1"]));
    assert_eq!(home.later(Duration::ZERO), all(["record: 2 by 2", "2 runs by 2"]));
    // A yes that goes again takes a turn too, although its row is there.
    let mut home = on();
    for number in 1..=2 {
        home.wants(run(number));
    }
    for number in 1..=2 {
        home.went(number, Err(away()));
    }
    home.did.now += SOON;
    for runs in ["1 runs by 1", "2 runs by 1"] {
        home.asks.hears();
        home.asks.tick(home.did.now, &mut home.did);
        assert_eq!(home.did(), all([runs]));
    }
}

#[test]
fn off_names_the_calls_that_may_still_run() {
    let ends = |calls: &str| {
        let calls = format!("It let {calls} through, as “record” says");
        is_over(". What runs already goes on", &calls)
    };
    let one = "A yes was on its way to this call by then, so it may still run:";
    let agent = format!("  agent          | {WHO}");
    // Its yes is on its way, or nobody heard whether it got there.
    for went in [None, Some(MeshError::NoAnswer)] {
        let mut home = on();
        home.wants(run(1));
        if let Some(error) = went {
            home.went(1, Err(error));
        }
        let did = home.types_at_once("off");
        let names = format!("{one} {agent}   call           | Bash: run 1");
        assert_eq!(did[2..4], [ends("1 call"), names]);
        assert!(!home.types_at_once("off").iter().any(|line| line.starts_with(one)), "once");
    }
    // It got there, it did not, or it was a no.
    for went in [Ok(()), Err(away())] {
        let mut home = on();
        home.wants(run(1));
        home.went(1, went);
        assert!(!home.types_at_once("off").iter().any(|line| line.starts_with(one)));
    }
    // So does the person's own yes to a wipe, which the mode has to let through as well.
    let mut home = on();
    home.wants(needs(run(1), [WantNeed::Bypass, WantNeed::Finger]));
    home.types("yes");
    home.checked(Ok(CheckAnswer::Allowed));
    assert!(home.types_at_once("off")[3].starts_with(one));
    // One that went out before the person allowed everything for longer runs there under that. All
    // that went through since they first did is counted.
    let mut home = on();
    for number in 1..=2 {
        home.wants(run(number));
    }
    home.went(1, Ok(()));
    home.did.file = "record of the next day";
    allows(&mut home, "allow everything on studio for 2 hours");
    let did = home.types_at_once("off");
    let files = "as the files from “record” to “record of the next day” say";
    let calls = format!("It let 2 calls through, {files}");
    assert_eq!(did[1], "record: 2 ended, TurnedOff, 0", "each row is of its own time");
    assert_eq!(did[2], is_over(". What runs already goes on", &calls));
    assert!(did[3].starts_with(one) && did[3].ends_with("Bash: run 2"), "{did:?}");
    // Hundreds of them do not push the line above off the screen.
    let mut home = on();
    for number in 1..=8 {
        home.wants(run(number));
    }
    let did = home.types_at_once("off");
    let several = "A yes was on its way to each of these 8 calls by then, so they may still run:";
    assert_eq!(did[2], ends("8 calls"));
    assert!(did[3].starts_with(several) && did[3].ends_with("The record names the other 3."));
    assert_eq!(did[3].matches("| Bash: run ").count(), 5, "{did:?}");
    // The other computer ended it, so it takes no such yes any more.
    let mut home = on();
    home.wants(run(1));
    home.did.shows.insert(1, Shows::No);
    assert!(!home.look().iter().any(|line| line.starts_with(one)));
}
