//! The bypass mode where the orders come from, one rule at a time. What the lines and the question
//! say of whom it is for is in `allow`'s tests, and what a row says in `record`'s.

use eileen_contracts::mesh::MAX_BYPASSES;
use eileen_mesh::serve::Started;

use super::super::allow::Computer;
use super::super::bypass::{
    ARE_GONE, LOOKS, ONLY_NO, RESTS, TOO_MANY, TOO_NARROW, TRY_AGAIN, UNCHANGED,
};
use super::*;

const MOMENT: Duration = Duration::from_nanos(1);
const HOUR: Duration = Duration::from_hours(1);

/// How the lines begin that say that it is on, and that it is over, for the agents on studio.
const BEGINS: &str = "From now on everything is allowed on studio, for 1 hour. Type `off` to end \
                      it. What it lets through is on record in “record”.";

pub(super) fn on_laptop(mut request: Request) -> Request {
    (request.machine, request.computer) = (MachineId::from_random([8; 16]), "laptop".to_owned());
    request
}

fn started(request: &Request) -> Started {
    let Request { machine, computer, agent, label, route, .. } = request.clone();
    Started { machine, computer, agent, label, route }
}

/// Two computers with an agent each, and another one on the first. Everything can be allowed for
/// them.
pub(super) fn paired() -> Home {
    let agents = [run(1), run_of(2, 1), on_laptop(run_of(3, 1))];
    let computers = [&agents[0], &agents[2]];
    let computers =
        computers.map(|one| Computer { machine: one.machine.clone(), label: one.computer.clone() });
    let mut home = Home::default();
    home.did.there.computers = computers.to_vec();
    home.did.there.agents = agents.iter().map(started).collect();
    home
}

/// The person types this line and passes the check for what it asks.
pub(super) fn allows(home: &mut Home, line: &str) -> Vec<String> {
    home.types(line);
    home.later(READ);
    home.checked(Ok(CheckAnswer::Allowed))
}

/// Everything is allowed for the agents on studio, for an hour.
pub(super) fn on() -> Home {
    let mut home = paired();
    allows(&mut home, "allow everything on studio");
    home
}

pub(super) fn needs<const COUNT: usize>(mut request: Request, needs: [WantNeed; COUNT]) -> Request {
    request.want.needs = needs.to_vec();
    request
}

/// Why the agents on studio are asked about again.
pub(super) fn is_over(why: &str, calls: &str) -> String {
    format!("Everything is no longer allowed on studio{why}. {calls}.")
}

#[test]
fn only_the_finger_for_the_question_that_was_read_allows_everything() {
    let mut home = paired();
    let asks = "Allow everything on studio, for 1 hour?";
    assert_eq!(home.types("allow everything on studio"), all([asks]));
    assert_eq!(home.later(READ.checked_sub(MOMENT).unwrap()), all([]), "it is being read");
    let did = home.later(MOMENT);
    let [line, opens] = did.as_slice() else { panic!("{did:?}") };
    assert_eq!(line, OPENS);
    assert!(opens.starts_with("Finger: let your agents on studio do everything without asking"));
    // A typed yes is none here either.
    for line in ["yes", "yes, go on", "allow everything", "allow everything on laptop"] {
        assert_eq!(home.types(line), all([IS_OPEN]), "{line}");
    }
    assert_eq!(home.types("hm"), all([ONLY_NO]));
    assert_eq!(home.title(), None);
    let begins = ["record: 1 began for studio, Some(3600)", "studio hears: 1 for 3600", BEGINS];
    assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), all(begins));
    assert_eq!(home.title().as_deref(), Some("1 hour left: everything allowed on studio"));
    // Nobody is asked, so nothing rings.
    assert_eq!(home.wants(run(5)), all(["record: 5 by 1", "5 runs by 1"]));
    assert_eq!(home.went(5, Ok(())), all([]));
    assert_eq!(home.types("yes"), all([NOTHING_WAITS]));
}

#[test]
fn whatever_else_comes_of_the_question_changes_nothing() {
    let late = PlatformError::DeadlineExceeded { call: "the check" };
    for (ended, says) in [
        (Ok(CheckAnswer::NotRecognized), "This computer did not take that for you."),
        (Ok(CheckAnswer::Closed), "The window closed without an answer."),
        (Ok(CheckAnswer::Busy), "This computer asks you something else right now."),
        (Err(Unasked::Taken), "Another program of Eileen's asks you something right now."),
        (Err(Unasked::System(late)), "Nobody answered this computer in time."),
    ] {
        let mut home = paired();
        for _ in 0..2 {
            assert_eq!(home.types("allow everything").len(), 1, "it can be asked again at once");
            home.later(READ);
            let says = format!("{says} {TRY_AGAIN}");
            assert_eq!(home.checked(ended.clone()), all([&says]));
        }
        assert_eq!(home.wants(run(1)), all(["rings", "asks 1"]));
        assert_eq!(home.title(), None);
    }
}

#[test]
fn a_no_to_it_counts_at_once_and_for_a_minute() {
    for how in ["denied", "no", "no, never", "off", "typed early"] {
        let mut home = paired();
        home.types("allow everything");
        let did = match how {
            "denied" => {
                home.later(READ);
                home.checked(Ok(CheckAnswer::Denied))
            }
            // It can do nothing but leave everything as it is.
            "typed early" => home.types_at_once("no"),
            line => {
                home.later(READ);
                let did = home.types(line);
                assert_eq!(did.first().map(String::as_str), Some("takes back"));
                assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), all([]), "it was taken back");
                did[1..].to_vec()
            }
        };
        assert_eq!(did, all([UNCHANGED]), "{how}");
        let again = "You said no to that just now. You can type it again in 59 seconds.";
        assert_eq!(home.types("allow everything on laptop"), all([again]), "{how}");
        home.later(RESTS.checked_sub(READ + MOMENT).unwrap());
        let again = "You said no to that just now. You can type it again in a second.";
        assert_eq!(home.types_at_once("allow everything"), all([again]), "{how}");
        home.later(MOMENT);
        let asks = "Allow everything on laptop and studio, for 1 hour?";
        assert_eq!(home.types_at_once("allow everything"), all([asks]), "{how}");
    }
}

#[test]
fn no_request_stands_beside_the_question() {
    let mut home = paired();
    home.wants(run(1));
    home.wants(run_of(2, 2));
    let asks = "Allow everything for Claude on studio (agent-2), for 1 hour?";
    assert_eq!(home.types("allow everything for agent-2"), all([asks]));
    assert_eq!(home.types_at_once("yes"), all([IS_OPEN]), "it is no yes to the request");
    assert_eq!(home.wants(on_laptop(run_of(3, 3))), all([]), "it waits for its turn");
    assert_eq!(home.types("no"), all(["takes back", UNCHANGED, "rings", "asks 1"]));
    assert_eq!(home.types("yes"), all([&closing(Yes::Once)]), "that window is still there");
    home.checked(Ok(CheckAnswer::Closed));
    // While the system asks for a request, that comes first.
    assert!(home.yes_opens());
    home.later(MINUTE);
    assert_eq!(home.types("allow everything"), all([IS_OPEN]));
    home.checked(Ok(CheckAnswer::Closed));
    // One whose window has yet to go keeps this one's from opening.
    home.types("yes");
    assert_eq!(home.types("no"), all(["takes back", "no to 1"]));
    assert_eq!(home.types("allow everything for agent-2"), all([asks]));
    assert_eq!(home.later(MINUTE), all([]));
    assert_eq!(home.checked(Ok(CheckAnswer::Allowed))[0], OPENS, "it opens now");
    // What waited is let through, and what it is not for is asked for.
    let begins = home.checked(Ok(CheckAnswer::Allowed));
    assert_eq!(begins[3..], all(["record: 2 by 1", "2 runs by 1", "rings", "asks 3"]));
}

#[test]
fn it_stands_in_for_a_yes_and_opens_what_eileen_blocks_and_a_wipe_takes_the_finger() {
    use WantNeed::{Bypass, Finger, Other};
    let runs = || all(["record: 5 by 1", "5 runs by 1"]);
    let mut home = on();
    assert_eq!(home.wants(run(5)), runs());
    let mut home = on();
    assert_eq!(home.wants(needs(run(5), [Bypass])), runs());
    let mut home = on();
    assert_eq!(home.wants(needs(run(5), [WantNeed::Yes, Bypass])), runs());
    // A wipe is the person's own yes each time. One that Eileen blocks is on record too, since no
    // yes alone would open it.
    for (wants, answers) in [
        (vec![Finger], all(["yes to 5"])),
        (vec![WantNeed::Yes, Finger], all(["yes to 5"])),
        (vec![Bypass, Finger], all(["record: 5 by 1", "yes to 5"])),
    ] {
        let mut home = on();
        let mut wipes = run(5);
        wipes.want.needs = wants;
        assert_eq!(home.wants(wipes), all(["rings", "asks 5"]));
        let did = home.types("yes");
        assert!(did[1].starts_with("Finger: let Claude on studio run “run 5”"), "{did:?}");
        assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), answers);
        assert_eq!(home.went(5, Ok(())), all([&format!("{WHO} was told yes.")]));
    }
    // What this Eileen cannot show is not let through unseen.
    let mut home = on();
    let last = home.wants(needs(run(5), [Bypass, Other])).pop().unwrap();
    assert_eq!(last, format!("rule for 5: {}", Rule::Unknown.for_the_agent()));
}

#[test]
fn it_is_for_those_alone_that_the_question_named() {
    let mut home = paired();
    allows(&mut home, "allow everything for agent-2");
    assert_eq!(home.wants(run_of(2, 1)), all(["record: 1 by 1", "1 runs by 1"]));
    assert_eq!(home.wants(run(2)), all(["rings", "asks 2"]), "another agent there");
    // One of the same id elsewhere is another one.
    home.says_no(2);
    assert_eq!(home.wants(on_laptop(run_of(2, 3))), all(["rings", "asks 3"]));
    // All on a computer are those that are started there later too.
    let mut home = on();
    assert_eq!(home.wants(run_of(9, 1)), all(["record: 1 by 1", "1 runs by 1"]));
    assert_eq!(home.wants(on_laptop(run_of(3, 2))), all(["rings", "asks 2"]));
}

#[test]
fn an_agent_that_was_stopped_works_on_under_it_and_is_stopped_again_after_it() {
    let mut home = paired();
    for number in 1..=3 {
        home.wants(run(number));
        home.says_no(number);
    }
    allows(&mut home, "allow everything on studio");
    assert_eq!(home.wants(run(4)), all(["record: 4 by 1", "4 runs by 1"]));
    home.went(4, Ok(()));
    // Its three noes are what the person means then.
    let again = home.types("ask again");
    assert_eq!(again, all([&format!("You are asked again about {WHO}.")]));
    assert!(home.title().is_some());
    // With nobody stopped the same words are about everything.
    assert_eq!(home.types("ask again").first().unwrap(), "studio hears:");
    assert_eq!(home.title(), None);
}

#[test]
fn nothing_goes_through_before_its_computer_shows_it() {
    let mut home = paired();
    home.did.shows.insert(1, Shows::NotYet);
    home.wants(run(1));
    allows(&mut home, "allow everything on studio");
    // It is not asked for any more, and not let through yet.
    assert_eq!(home.types("yes"), all([NOTHING_WAITS]));
    assert_eq!(home.wants(run(2)), all([]));
    // The mode changes nothing about a wipe.
    assert_eq!(home.wants(needs(run(3), [WantNeed::Finger])), all(["rings", "asks 3"]));
    let late = "It has not begun on studio yet. It begins once a window there shows it.";
    let behind = format!("2 more requests wait behind that of {WHO}.");
    let did = home.later(PATIENCE);
    assert_eq!(did, all([late, "rings", &behind]), "whoever waits for it hears that");
    // From then on they are asked about these too, or nobody would hear of them for as long.
    assert_eq!(home.types("no"), all(["no to 3"]));
    assert_eq!(home.went(3, Ok(())).last().unwrap(), "asks 1");
    // What Eileen blocks otherwise waits for the mode alone.
    assert_eq!(home.wants(needs(run(4), [WantNeed::Bypass])), all([]));
    assert_eq!(home.later(4 * MINUTE), all([]), "that line comes once");
    assert_eq!(home.later(MINUTE), all([late]), "and with those that say what is allowed");
    home.did.shows.insert(1, Shows::Yes);
    assert_eq!(home.look(), all(["record: 1 by 1", "1 runs by 1"]));
    let runs = ["record: 2 by 1", "2 runs by 1", "record: 4 by 1", "4 runs by 1"];
    assert_eq!(home.later(Duration::ZERO), all(runs));
}

#[test]
fn nothing_waits_in_silence_where_it_is_not_shown_any_more() {
    let mut home = on();
    home.later(SECOND);
    home.did.shows.insert(1, Shows::NotYet);
    assert_eq!(home.later(MINUTE), all([]), "nothing waits for it");
    let rests = "It rests on studio, where nothing shows it just now, so you are asked again. It \
                 goes on once a window there shows it.";
    assert_eq!(home.wants(run(1)), all([rests, "rings", "asks 1"]));
    assert_eq!(home.wants(needs(run(2), [WantNeed::Bypass])), all([]), "nobody can allow that");
    // A line that says what is allowed says that as well.
    assert_eq!(home.later(4 * MINUTE), all([rests]));
    home.did.shows.insert(1, Shows::Yes);
    let mut did = home.later(SECOND);
    did.extend(home.later(Duration::ZERO));
    assert_eq!(did, all(["record: 1 by 1", "1 runs by 1", "record: 2 by 1", "2 runs by 1"]));
    // Where a connection comes back quickly nobody has to know.
    let mut home = on();
    home.later(SECOND);
    home.did.shows.insert(1, Shows::NotYet);
    home.wants(run(1));
    assert_eq!(home.later(PATIENCE.checked_sub(MOMENT).unwrap()), all([]));
    home.did.shows.insert(1, Shows::Yes);
    assert_eq!(home.look(), all(["record: 1 by 1", "1 runs by 1"]));
}

/// The other computer can answer at any moment, also between two looks of one turn.
#[test]
fn the_person_hears_that_it_cannot_begin_before_they_are_asked_again() {
    for looks in 0..6 {
        let mut home = paired();
        home.did.shows.insert(1, Shows::NotYet);
        assert_eq!(home.wants(run(1)), all(["rings", "asks 1"]));
        home.did.until_none.set(Some(looks));
        let mut did = allows(&mut home, "allow everything on studio");
        did.extend(home.later(LOOKS));
        let is_told = |line: &String| line.starts_with("It cannot begin on studio, ");
        let told = did.iter().position(is_told).unwrap();
        assert_eq!(did[told + 1..], all(["rings", "asks 1"]), "{looks}: {did:?}");
        assert!(!did[..told].contains(&"asks 1".to_owned()), "{looks}: {did:?}");
    }
}

#[test]
fn a_computer_that_shows_it_no_more_ends_it_there_and_says_why() {
    let is_over = |why: &str| {
        format!("Everything is no longer allowed on studio: {why}. It let nothing through.")
    };
    let cannot = |why: &str| format!("It cannot begin on studio, since {why}");
    for (was_shown, is_paired, shows, why, says) in [
        (true, true, Shows::No, End::There, {
            is_over(
                "somebody ended it there, its window there stood still, or Eileen was started again there",
            )
        }),
        (true, false, Shows::No, End::Unpaired, {
            is_over("this computer is not paired with it any more")
        }),
        (false, true, Shows::No, End::NotShown, {
            cannot(
                "nothing there would show it. Run `eileen mesh serve` in a window there, then type \
                 it here again.",
            )
        }),
        (false, true, Shows::TooOld, End::TooOld, {
            cannot("the Eileen there is older and does not know it. Update it there.")
        }),
    ] {
        let mut home = paired();
        home.did.shows.insert(1, if was_shown { Shows::Yes } else { Shows::NotYet });
        allows(&mut home, "allow everything on studio");
        if !is_paired {
            home.did.there.computers.remove(0);
        }
        home.did.shows.insert(1, shows);
        let ends = format!("record: 1 ended, {why:?}, 0");
        let hears = if is_paired { "studio hears:" } else { "nobody hears:" };
        assert_eq!(home.later(LOOKS), all([hears, &ends, &says]));
        assert_eq!(home.title(), None);
        assert_eq!(home.wants(run(1)), all(["rings", "asks 1"]));
    }
    // An agent takes its own along.
    let mut home = paired();
    allows(&mut home, "allow everything for agent-2 until I turn it off");
    home.did.there.agents.retain(|one| one.agent != run_of(2, 1).agent);
    home.did.shows.insert(1, Shows::No);
    let says = "Everything is no longer allowed for Claude on studio (agent-2): no such agent runs \
                there any more. It let nothing through.";
    let ends = "record: 1 ended, AgentEnded, 0";
    assert_eq!(home.later(LOOKS), all(["studio hears:", ends, says]));
    // Two that end at once say so each.
    let mut home = paired();
    allows(&mut home, "allow everything");
    home.did.shows.extend([(1, Shows::No), (2, Shows::TooOld)]);
    let did = home.later(LOOKS);
    assert_eq!(did[2..4], all(["record: 1 ended, There, 0", "record: 2 ended, TooOld, 0"]));
    assert!(did[4].starts_with("Everything is no longer allowed on studio: "), "{did:?}");
    assert!(did[5].starts_with("It cannot begin on laptop, "), "{did:?}");
}

#[test]
fn each_computer_ends_by_itself_and_those_that_go_on_are_named() {
    let mut home = paired();
    let begins = allows(&mut home, "allow everything for 2 hours");
    assert_eq!(
        begins[..4],
        all([
            "record: 1 began for studio, Some(7200)",
            "record: 2 began for laptop, Some(7200)",
            "studio hears: 1 for 7200",
            "laptop hears: 2 for 7200",
        ])
    );
    let title = "2 hours left: everything allowed on laptop and studio";
    assert_eq!(home.title().as_deref(), Some(title));
    home.did.shows.insert(1, Shows::No);
    let did = home.later(LOOKS);
    assert_eq!(did[..2], all(["studio hears:", "record: 1 ended, There, 0"]));
    let title = "2 hours left: everything allowed on laptop";
    assert_eq!(home.title().as_deref(), Some(title));
    assert_eq!(home.wants(on_laptop(run_of(3, 1))), all(["record: 1 by 2", "1 runs by 2"]));
    assert_eq!(home.wants(run(2)), all(["rings", "asks 2"]));
}

#[test]
fn its_time_is_counted_here_also_when_the_other_computer_still_shows_it() {
    // A timer rings late after a sleep, so whatever comes first has the clock looked at.
    let mut home = on();
    home.did.now += HOUR.checked_sub(MOMENT).unwrap();
    assert_eq!(home.wants(run(1)).last().unwrap(), "1 runs by 1");
    let mut home = on();
    home.did.now += HOUR;
    let ends = "record: 1 ended, Time, 0";
    let says = is_over(": the time is over", "It let nothing through");
    let over = ["studio hears:", ends, &says, "rings", "asks 1"];
    assert_eq!(home.wants(run(1)), all(over));
    // What the person asks for then is a new one, which stands below the end of that.
    let mut home = on();
    home.did.now += HOUR;
    let asks = "Allow everything on studio, for 1 hour?";
    let over = ["studio hears:", ends, &says, asks];
    assert_eq!(home.types_at_once("allow everything on studio"), all(over));
    // So is one whose check they pass then.
    let mut home = on();
    home.types("allow everything on studio");
    home.later(READ);
    home.did.now += HOUR;
    let did = home.checked(Ok(CheckAnswer::Allowed));
    let begins = "record: 2 began for studio, Some(3600)";
    assert_eq!(did[..4], all(["studio hears:", ends, &says, begins]));
    // The other computer may count a little faster, and nobody ended it there then.
    let mut home = on();
    home.later(HOUR.checked_sub(2 * SECOND).unwrap());
    home.did.shows.insert(1, Shows::No);
    assert_eq!(home.later(SECOND), all(["studio hears:", ends, &says]));
    // Without an end it goes on.
    let mut home = home_until_off();
    home.later(49 * HOUR);
    assert_eq!(home.wants(run(1)).last().unwrap(), "1 runs by 1");
    let title = "until you turn it off: everything allowed on studio";
    assert_eq!(home.title().as_deref(), Some(title));
}

#[test]
fn the_next_one_stands_at_once_where_the_time_ran_out_as_one_was_shown() {
    let mut home = paired();
    allows(&mut home, "allow everything on studio for 1 minute");
    home.did.stands_still = MINUTE;
    home.open.push(needs(run(1), [WantNeed::Bypass, WantNeed::Finger]));
    let did = home.wants(needs(run(2), [WantNeed::Finger]));
    assert_eq!(did[..4], all(["rings", "asks 1", "studio hears:", "record: 1 ended, Time, 0"]));
    let rule = format!("rule for 1: {}", Rule::Blocked.for_the_agent());
    assert_eq!(did[6..], all([rule.as_str(), "rings", "asks 2"]), "and not at the next event");
}

fn home_until_off() -> Home {
    let mut home = paired();
    let begins = allows(&mut home, "allow everything on studio until I turn it off");
    assert_eq!(begins[..2], all(["record: 1 began for studio, None", "studio hears: 1"]));
    home
}

#[test]
fn a_line_every_five_minutes_and_the_title_say_that_it_is_on() {
    let mut home = on();
    home.wants(run(1));
    home.went(1, Ok(()));
    let mut lines = home.later(HOUR.checked_sub(MOMENT).unwrap());
    let still = |left: &str, ran: &str| {
        format!(
            "Everything is still allowed on studio, for {left} more. It let {ran} through so far. \
             Type `off` to end it."
        )
    };
    assert_eq!(lines.len(), 11);
    assert_eq!(lines[0], still("55 minutes", "1 call"));
    assert_eq!(lines[10], still("5 minutes", "1 call"));
    assert_eq!(
        home.title().as_deref(),
        Some("less than a minute left: everything allowed on studio")
    );
    lines = home.later(MOMENT);
    assert_eq!(lines[1], "record: 1 ended, Time, 1");
    assert_eq!(home.later(HOUR), all([]));
}

#[test]
fn the_last_line_names_each_file_that_says_what_ran() {
    let mut home = paired();
    allows(&mut home, "allow everything on studio");
    home.wants(run(1));
    home.went(1, Ok(()));
    home.did.file = "record of the next day";
    let says = "It let 1 call through, as the files from “record” to “record of the next day” say";
    let over = is_over(". What runs already goes on", says);
    assert_eq!(home.types_at_once("off").last(), Some(&over));
}

#[test]
fn what_cannot_be_put_on_record_is_not_let_through() {
    let failed = "Eileen could not write down what it lets through (no storage space).";
    let mut home = paired();
    home.did.full = true;
    let says = format!("{failed} So nothing changed.");
    assert_eq!(home.types("allow everything on studio"), all([&says]), "nobody is asked");
    // It fails once the person has allowed it.
    home.did.full = false;
    home.types("allow everything on studio");
    home.later(READ);
    home.did.full = true;
    assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), all([&says]));
    assert_eq!(home.title(), None);
    // It fails at a call. The ones before it are asked for as well.
    let ended = is_over(", since nobody could read later what ran", "It let nothing through");
    let mut home = on();
    home.did.shows.insert(1, Shows::NotYet);
    home.wants(run(1));
    home.wants(run(2));
    home.did.shows.insert(1, Shows::Yes);
    home.did.full = true;
    assert_eq!(home.look(), all([failed, "studio hears:", &ended, "rings", "asks 1"]));
    // Also those that wait for another computer to show it, and still in their order.
    let mut home = paired();
    home.did.shows.insert(2, Shows::NotYet);
    allows(&mut home, "allow everything");
    home.wants(on_laptop(run_of(3, 1)));
    home.did.full = true;
    let did = home.wants(run(2));
    assert_eq!(did[..3], all([failed, "studio hears:", "laptop hears:"]));
    assert_eq!(did[4..], all(["rings", "asks 1"]));
    // A wipe has the person's yes by then, and that alone does not open it.
    let mut home = on();
    home.wants(needs(run(1), [WantNeed::Bypass, WantNeed::Finger]));
    home.types("yes");
    home.did.full = true;
    let did = home.checked(Ok(CheckAnswer::Allowed));
    assert_eq!(did[..3], all([failed, "studio hears:", &ended]));
    assert_eq!(did.last().unwrap(), &format!("rule for 1: {}", Rule::Blocked.for_the_agent()));
}

#[test]
fn a_request_that_stood_is_still_the_one_that_waits_when_the_record_is_lost() {
    let mut home = paired();
    home.did.shows.insert(1, Shows::NotYet);
    home.wants(run(1));
    allows(&mut home, "allow everything on studio");
    assert_eq!(home.later(PATIENCE).last().unwrap(), "asks 1", "it has not begun there");
    home.did.shows.insert(1, Shows::Yes);
    home.did.full = true;
    let failed = "Eileen could not write down what it lets through (no storage space).";
    let ended = is_over(", since nobody could read later what ran", "It let nothing through");
    assert_eq!(home.look(), all([failed, "studio hears:", &ended]));
    // So the next line is for it, and not for one that is gone.
    let asks_the_system = home.types("yes").pop().unwrap();
    assert!(asks_the_system.starts_with("Person: let Claude on studio run “run 1”"));
}

#[test]
fn a_yes_by_it_that_does_not_get_there_goes_again_and_is_on_record_once() {
    let mut home = on();
    home.wants(run(1));
    assert_eq!(home.went(1, Err(away())), all([]), "the person has nothing to do about it");
    assert_eq!(home.later(SOON.checked_sub(MOMENT).unwrap()), all([]));
    assert_eq!(home.later(MOMENT), all(["1 runs by 1"]));
    assert_eq!(home.went(1, Err(MeshError::NoAnswer)), all([]));
    // It is over by then, so the person is asked. That yes may have got there all the same.
    home.types_at_once("off");
    assert_eq!(home.later(SOON), all(["rings", "asks 1"]));
    home.types("no");
    let late = format!("Your no came too late: {WHO} no longer waits for it.");
    assert_eq!(home.went(1, Err(refused(NOT_OPEN))), all([&late]));
}

#[test]
fn a_computer_that_takes_no_yes_by_it_has_ended_it() {
    let mut home = on();
    home.wants(run(1));
    let says = is_over(
        ": somebody ended it there, its window there stood still, or Eileen was started again there",
        "It let 1 call through, as “record” says",
    );
    let ends = "record: 1 ended, There, 1";
    let did = home.went(1, Err(refused(NO_MODE)));
    assert_eq!(did, all(["studio hears:", ends, &says, "rings", "asks 1"]));
    // The same with the person's finger for a wipe.
    let mut home = on();
    home.wants(needs(run(1), [WantNeed::Bypass, WantNeed::Finger]));
    home.types("yes");
    home.checked(Ok(CheckAnswer::Allowed));
    let did = home.went(1, Err(refused(NO_MODE)));
    assert_eq!(did[..4], all([NO_MORE, "studio hears:", ends, &says]));
    assert_eq!(did.last().unwrap(), &format!("rule for 1: {}", Rule::Blocked.for_the_agent()));
    // Not one that began while that yes was on its way.
    let mut home = on();
    home.wants(run(1));
    allows(&mut home, "allow everything on studio for 2 hours");
    let did = home.went(1, Err(refused(NO_MODE)));
    assert_eq!(did, all(["record: 1 by 2", "1 runs by 2"]));
    // One that is over there by then is not asked for again.
    let mut home = on();
    let request = run(1);
    home.wants(request.clone());
    home.closes(1);
    let went = Err(refused(NO_MODE));
    home.asks.settled(&Key::of(&request), went, home.did.now, &mut home.did);
    assert_eq!(home.did(), all([]));
}

#[test]
fn what_it_could_not_show_is_told_no_though_everything_is_allowed() {
    let mut home = on();
    home.wants(run(1));
    let unknown = format!(
        "{WHO} wants something that this Eileen cannot show you, so it is told no. Update Eileen \
         here."
    );
    let rule = format!("rule for 1: {}", Rule::Unknown.for_the_agent());
    assert_eq!(home.went(1, Err(refused(NOT_SHOWN))), all([&unknown, &rule]));
}

#[test]
fn a_number_picks_one_of_the_agents_that_share_a_name() {
    let mut home = paired();
    let mut second = started(&run_of(2, 1));
    second.agent = AgentId::from_parts(60_000, 4);
    home.did.there.agents.push(second);
    home.did.there.now = WallTime(180_000_000);
    let lists = "2 agents are called agent-2. Type the number of the one that you mean. 1: Claude on \
                 studio (agent-2 #00004), started 2 minutes ago 2: Claude on studio (agent-2 \
                 #00002), started 3 minutes ago";
    for (number, piece, agent) in
        [(1, "00004", AgentId::from_parts(60_000, 4)), (2, "00002", run_of(2, 1).agent)]
    {
        assert_eq!(home.types("allow everything for agent-2 for 30 minutes"), all([lists]));
        for wrong in ["0", "3"] {
            assert_eq!(home.types(wrong), all(["Type a number from 1 to 2."]));
        }
        let asks =
            format!("Allow everything for Claude on studio (agent-2 #{piece}), for 30 minutes?");
        assert_eq!(home.types(&number.to_string()), all([&asks]));
        home.later(READ);
        home.checked(Ok(CheckAnswer::Allowed));
        let mut request = run_of(2, 1);
        request.agent = agent;
        assert!(home.wants(request).last().unwrap().starts_with("1 runs by "), "{number}");
        home.closes(1);
        home.types("off");
    }
    // Whatever else is typed is no answer to that list, and then a number is none either.
    for line in ["hm", "off"] {
        home.types("allow everything for agent-2");
        home.types(line);
        assert_eq!(home.types("1"), all([NOTHING_WAITS]), "{line}");
    }
    // Nor is a number alone to anything else.
    home.wants(run(1));
    assert_eq!(home.types("1"), all([answers(Yes::Once)]));
}

#[test]
fn whoever_is_gone_by_then_is_not_allowed_anything() {
    let mut home = paired();
    home.types("allow everything on studio");
    home.later(READ);
    home.did.there.computers.remove(0);
    assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), all([ARE_GONE]));
    assert_eq!(home.title(), None);
}

#[test]
fn the_same_again_is_not_asked_for_and_more_of_it_takes_the_place_of_less() {
    let mut home = on();
    let has = "Everything is allowed already on studio, for 1 hour more. Type `off` to end that.";
    for line in
        ["allow everything on studio for 5 minutes", "allow everything for fix-login for 1 m"]
    {
        assert_eq!(home.types(line), all([has]), "{line}");
    }
    // It asks for what is new alone, and says so.
    let asks = "Allow everything on laptop, for 30 minutes?";
    assert_eq!(home.types("allow everything for 30 minutes"), all([asks]));
    home.later(READ);
    let did = home.checked(Ok(CheckAnswer::Allowed));
    let begins = ["record: 2 began for laptop, Some(1800)", "laptop hears: 2 for 1800"];
    assert_eq!(did[..2], all(begins));
    let title = "1 hour left: everything allowed on studio and 1 more";
    assert_eq!(home.title().as_deref(), Some(title));
    let both = "Everything is still allowed on studio, for 55 minutes more, and on laptop, for 25 \
                minutes more. It let nothing through so far. Type `off` to end it.";
    assert_eq!(home.later(5 * MINUTE), all([both]));
    // Longer than before, and for both at once.
    let did = allows(&mut home, "allow everything for 2 hours");
    let begins = [
        "record: 3 began for studio, Some(7200)",
        "record: 4 began for laptop, Some(7200)",
        "studio hears: 3 for 7200",
        "laptop hears: 4 for 7200",
        "record: 1 ended, Replaced, 0",
        "record: 2 ended, Replaced, 0",
    ];
    assert_eq!(did[..6], all(begins));
    // A shorter time for one agent of those stays beside it.
    let has = "Everything is allowed already on laptop and studio, for 2 hours more. Type `off` to \
               end that.";
    assert_eq!(home.types("allow everything for agent-2 for 1 hour"), all([has]));
    let did = allows(&mut home, "allow everything for agent-2 until I turn it off");
    let begins = "record: 5 began for Claude on studio (agent-2), None";
    assert_eq!(did[..2], all([begins, "studio hears: 3 for 7197 5"]));
}

#[test]
fn no_more_than_a_computer_can_be_told_of() {
    let mut home = paired();
    let label = |number: u8| format!("agent-{number}");
    for number in 10..=10 + u8::try_from(MAX_BYPASSES).unwrap() {
        home.did.there.agents.push(started(&run_of(number, 1)));
    }
    for number in 10..10 + u8::try_from(MAX_BYPASSES).unwrap() {
        let line = format!("allow everything for {}", label(number));
        assert!(allows(&mut home, &line).last().unwrap().starts_with("From now on"), "{number}");
    }
    let one_more = format!("allow everything for {}", label(26));
    assert_eq!(home.types(&one_more), all([TOO_MANY]));
    // For longer it takes the place of what was there, and the whole computer that of all.
    let longer = format!("allow everything for {} for 2 hours", label(10));
    assert_eq!(allows(&mut home, &longer)[2], "record: 1 ended, Replaced, 0");
    let did = allows(&mut home, "allow everything on studio for 3 hours");
    assert_eq!(did.iter().filter(|line| line.contains("Replaced")).count(), MAX_BYPASSES);
    assert_eq!(home.types(&one_more).len(), 1, "it is allowed already");
}

#[test]
fn a_terminal_that_is_gone_opens_no_window_for_everything() {
    let nobody = |home: &mut Home| {
        assert!(!home.asks.mode.is_asked() && home.asks.check.is_none());
        let rule = format!("rule for 5: {}", Rule::Nobody.for_the_agent());
        assert_eq!(home.wants(run(5)), all([&rule]), "it does not ring for nobody");
    };
    // It goes before the question, before its window, or just before something else is told.
    let mut home = paired();
    home.did.torn = true;
    home.types("allow everything");
    nobody(&mut home);
    let mut home = paired();
    home.types("allow everything");
    home.did.torn = true;
    assert_eq!(home.later(READ), all([OPENS]));
    nobody(&mut home);
    let mut home = paired();
    home.types("allow everything");
    home.did.torn = true;
    home.did.now += READ;
    let did = home.wants(needs(run(1), [WantNeed::Other]));
    assert!(did.iter().all(|line| !line.starts_with("Finger: ")), "{did:?}");
    nobody(&mut home);
}

#[test]
fn a_window_that_is_too_narrow_for_the_question_shows_none() {
    let mut home = paired();
    home.did.columns = Some(LEAST_COLUMNS - 1);
    assert_eq!(home.types("allow everything"), all([TOO_NARROW]));
    home.did.columns = Some(LEAST_COLUMNS);
    assert_eq!(home.types("allow everything").len(), 1);
}

#[test]
fn once_nobody_can_type_or_read_or_it_ends_it_is_over() {
    let mut home = on();
    home.wants(run(1));
    home.asks.leave(home.did.now, &mut home.did);
    let says = is_over(
        ", since nobody could see or end it here",
        "It let 1 call through, as “record” says",
    );
    let did = home.did();
    assert_eq!(did[..4], all([LEFT, "studio hears:", "record: 1 ended, Nobody, 1", &says]));
    let rule = format!("rule for 2: {}", Rule::Nobody.for_the_agent());
    assert_eq!(home.wants(run(2)), all([&rule]));

    let mut home = on();
    home.did.torn = true;
    home.later(5 * MINUTE);
    assert_eq!(home.title(), None, "nobody reads the line that says so");

    // The question goes with whoever could answer it.
    let mut home = paired();
    home.types("allow everything");
    home.later(READ);
    home.asks.leave(home.did.now, &mut home.did);
    assert_eq!(home.did(), all([LEFT, "takes back"]));
    assert_eq!(home.checked(Ok(CheckAnswer::Allowed)), all([]));

    let mut home = on();
    home.wants(needs(run(1), [WantNeed::Finger]));
    home.types("yes");
    home.asks.stops(home.did.now, &mut home.did);
    let says = is_over(", since `eileen mesh serve` ends here", "It let nothing through");
    let ends = "record: 1 ended, Stopped, 0";
    assert_eq!(home.did(), all(["takes back", "studio hears:", ends, &says]));
    assert_eq!(home.title(), None);
}
