//! Pairing: with a code and two yeses, and never without.

mod drawn;

use std::future::{Ready, pending, ready};
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::Duration;

use eileen_rt::task::spawn;
use tokio::io::duplex;
use tokio::sync::Notify;
use tokio::task::yield_now;
use tokio::time::{Instant, sleep, timeout};

use super::world::{Computer, HOME, Line, Wires, key, parts, roster};
use super::{SECOND, list};
use crate::backend::MeshError;
use crate::conn::{Accepted, End, Meeting, OPEN_DEADLINE, accept, dial_pairing};
use crate::link::{
    APPROVAL_DEADLINE, CODE_LIFETIME, Comparison, Desk, Fresh, HANDSHAKE_DEADLINE, LinkError,
    PairingCode,
};
use crate::roster::{Paired, Roster, RosterError};
use crate::serve::{
    Candidate, Invite, Later, Listener, NOT_ALLOWED, Network, NodeError, Parts, Way, Wire,
};

type Settled = Result<Paired, NodeError>;

/// The computers 1 and 2, which never met. The first one listens at [`HOME`].
fn apart(wires: &Wires) -> (Computer, Computer) {
    let home = Computer::start(parts(roster(1), wires, 1), Some(wires.listen(HOME).1));
    (home, Computer::start(parts(roster(2), wires, 2), None))
}

/// A person who says yes to whichever computer was met, and calls it `name`.
fn calls(name: &str) -> impl FnOnce(Candidate) -> Ready<Option<String>> + Send + use<> {
    let name = name.to_owned();
    move |_| ready(Some(name))
}

/// For the person of a computer that must meet nobody.
fn unasked(_: Candidate) -> Ready<Option<String>> {
    panic!("it met somebody")
}

/// What two computers show to their people, who look at both. The home's comes first.
#[derive(Default)]
struct Screens(Mutex<[Option<Comparison>; 2]>);

impl Screens {
    /// The person at the screen `here` calls whoever was met `name`, but only if the other screen
    /// shows the same.
    async fn compared(&self, here: usize, met: Candidate, name: &str) -> Option<String> {
        self.0.lock().unwrap()[here] = Some(met.comparison());
        sleep(SECOND / 10).await;
        let [home, other] = *self.0.lock().unwrap();
        (home == other).then(|| name.to_owned())
    }
}

/// The home's person, who says this to whoever comes: what to call it, or no.
async fn answers(invite: Invite, answer: Option<&str>) -> Settled {
    let guest = invite.guest().await.expect("nobody came");
    guest.settle(ready(answer.map(str::to_owned))).await
}

/// Both people say yes.
async fn pair(home: &Computer, node: &Computer, place: &str) -> (Settled, Settled) {
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let joins = node.node.join(place, &code, None, calls("desk"));
    tokio::join!(answers(invite, Some("worker")), joins)
}

#[track_caller]
fn succeeded((worker, desk): &(Settled, Settled)) {
    assert!(worker.is_ok() && desk.is_ok(), "{worker:?} {desk:?}");
}

/// How a pairing ended that came to nothing.
#[track_caller]
fn failed(pairing: &Settled) -> End {
    match pairing {
        Err(NodeError::NotPaired(end)) => *end,
        Ok(_) | Err(NodeError::NoRandom(_) | NodeError::Roster(_) | NodeError::NotKept(_)) => {
            panic!("{pairing:?}")
        }
    }
}

/// Whether it is paired with nobody, now and after the next start.
fn alone(computer: &Computer) -> bool {
    computer.node.paired().is_empty() && computer.disk.stored.lock().unwrap().is_empty()
}

/// Who says yes last, when it matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Last {
    Home,
    Node,
}

/// One person says yes at once. The other one says what `last` gives, which starts when that one's
/// computer has met the other. First what came of it there.
async fn one_after_the_other(
    home: &Computer,
    node: &Computer,
    whose: Last,
    last: impl Future<Output = Option<String>> + Send,
) -> (Settled, Settled) {
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let guest = async { invite.guest().await.unwrap() };
    match whose {
        Last::Home => {
            let settles = async { guest.await.settle(last).await };
            tokio::join!(settles, node.node.join(HOME, &code, None, calls("desk")))
        }
        Last::Node => {
            let settles = async { guest.await.settle(ready(Some("worker".to_owned()))).await };
            tokio::join!(node.node.join(HOME, &code, None, |_| last), settles)
        }
    }
}

#[tokio::test(start_paused = true)]
async fn two_computers_pair_with_a_code_and_two_yeses() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let invite = home.node.invite(None).unwrap();
    // As a person copies it.
    let code = PairingCode::parse(&invite.code().text().to_lowercase()).unwrap();
    let (began, screens) = (Instant::now(), Screens::default());
    let says_yes = async {
        let guest = invite.guest().await.unwrap();
        assert_eq!(guest.candidate().key(), key(2));
        let answer = screens.compared(0, guest.candidate(), "worker");
        guest.settle(answer).await
    };
    let compares = |met: Candidate| {
        assert_eq!(met.key(), key(1));
        screens.compared(1, met, "desk")
    };
    let (worker, desk) = tokio::join!(says_yes, node.node.join(HOME, &code, None, compares));
    let (worker, desk) = (worker.unwrap(), desk.unwrap());
    assert_eq!((worker.label(), worker.home(), worker.reach().len()), ("worker", false, 0));
    assert_eq!((desk.label(), desk.home(), desk.reach()), ("desk", true, &[HOME.to_owned()][..]));
    home.is_up().await;
    node.is_up().await;
    assert!(began.elapsed() < SECOND, "{:?}", began.elapsed());
    list(&home, 2).await.unwrap();
    assert_eq!(home.disk.last().find(key(2)).map(Paired::label), Some("worker"));
    assert_eq!(node.disk.last().find(key(1)).map(Paired::label), Some("desk"));
}

#[tokio::test(start_paused = true)]
async fn a_no_on_either_computer_pairs_neither() {
    for (worker, desk) in [(None, Some("desk")), (Some("worker"), None), (None, None)] {
        let wires = Wires::default();
        let (home, node) = apart(&wires);
        let invite = home.node.invite(None).unwrap();
        let code = invite.code().clone();
        let joins = node.node.join(HOME, &code, None, |_| ready(desk.map(str::to_owned)));
        let (at_home, at_node) = tokio::join!(answers(invite, worker), joins);
        assert_eq!((failed(&at_home), failed(&at_node)), (End::Refused, End::Refused));
        // The code was good for this one computer, once.
        let again = node.node.join(HOME, &code, None, unasked).await;
        assert_eq!(failed(&again), End::Cut);
        assert!(alone(&home) && alone(&node), "somebody was paired");
    }
}

/// The `thief` saw the code, and answers whoever dials `between` as the `home` would.
async fn answers_for(
    home: &Computer,
    between: &mut dyn Listener,
    thief: &Roster,
    code: &PairingCode,
) -> Meeting<Wire> {
    let (stream, _) = between.accept().await.unwrap();
    let mut desk = Desk::default();
    let offer = desk.open(code.clone(), None, Duration::ZERO);
    let (about, fresh) = (home.node.about(), Fresh::new([9; 33]));
    let met = accept(stream, thief, about, || Some(offer), fresh).await;
    let Ok(Accepted::Meeting(met)) = met else { panic!("it did not come") };
    *met
}

#[tokio::test(start_paused = true)]
async fn whoever_saw_the_code_and_answers_for_the_home_is_found_out() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let (_door, mut between) = wires.listen("between:1");
    let (thief, screens) = (roster(3), Screens::default());
    let steals = async {
        let met = answers_for(&home, &mut *between, &thief, &code).await;
        met.settle(ready(true)).await
    };
    // Nobody came to the home, so it shows nothing.
    let joins = node.node.join("between:1", &code, None, |met| screens.compared(1, met, "desk"));
    let (stolen, joined) = tokio::join!(steals, joins);
    assert_eq!((stolen, failed(&joined)), (Err(End::Refused), End::Refused));
    assert!(alone(&node), "it takes orders from the thief");
}

#[tokio::test(start_paused = true)]
async fn whoever_sits_between_the_two_with_the_code_is_found_out() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let (_door, mut between) = wires.listen("between:1");
    let (thief, screens) = (roster(3), Screens::default());
    let steals = async {
        let from_node = answers_for(&home, &mut *between, &thief, &code).await;
        let stream = wires.open(HOME, [10, 0, 0, 3].into()).await.unwrap();
        let fresh = Fresh::new([8; 33]);
        let to_home = dial_pairing(stream, thief.keys(), code.clone(), None, fresh).await.unwrap();
        tokio::join!(from_node.settle(ready(true)), to_home.settle(ready(true)))
    };
    // Whom the two computers met is the same on both.
    let shows = |here, met: Candidate, name| {
        assert_eq!(met.key(), key(3));
        screens.compared(here, met, name)
    };
    let says = async {
        let guest = invite.guest().await.unwrap();
        let answer = shows(0, guest.candidate(), "worker");
        guest.settle(answer).await
    };
    let joins = node.node.join("between:1", &code, None, |met| shows(1, met, "desk"));
    let (stolen, worker, desk) = tokio::join!(steals, says, joins);
    let [at_home, at_node] = *screens.0.lock().unwrap();
    assert!(at_home.is_some() && at_node.is_some(), "not asked: {at_home:?}, {at_node:?}");
    assert_ne!(at_home, at_node, "both people see the same, and say yes to the thief");
    assert_eq!((failed(&worker), failed(&desk)), (End::Refused, End::Refused));
    assert_eq!(stolen, (Err(End::Refused), Err(End::Refused)));
    assert!(alone(&home) && alone(&node), "somebody is paired with the thief");
}

#[tokio::test(start_paused = true)]
async fn a_wrong_code_does_not_use_up_the_right_one() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let invite = home.node.invite(None).unwrap();
    let (right, wrong) = (invite.code().clone(), PairingCode::from_random([7; 20]));
    for _ in 0..100 {
        assert_eq!(failed(&node.node.join(HOME, &wrong, None, unasked).await), End::TurnedAway);
    }
    let joins = node.node.join(HOME, &right, None, calls("desk"));
    succeeded(&tokio::join!(answers(invite, Some("worker")), joins));
}

#[tokio::test(start_paused = true)]
async fn a_code_is_good_for_one_computer() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let late = Computer::start(parts(roster(3), &wires, 3), None);
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let says_yes = async {
        let guest = invite.guest().await.unwrap();
        // While the person thinks.
        let second = late.node.join(HOME, &code, None, unasked).await;
        assert_eq!(failed(&second), End::Cut);
        guest.settle(ready(Some("worker".to_owned()))).await
    };
    let joins = node.node.join(HOME, &code, None, calls("desk"));
    let (worker, desk) = tokio::join!(says_yes, joins);
    assert_eq!(worker.unwrap().key(), Some(key(2)));
    assert!(desk.is_ok() && alone(&late), "{desk:?}");
}

#[tokio::test(start_paused = true)]
async fn a_code_is_good_for_a_minute_and_until_the_next_one() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let comes_with =
        async |code: &PairingCode| failed(&node.node.join(HOME, code, None, unasked).await);
    let old = home.node.invite(None).unwrap();
    let began = Instant::now();
    sleep(CODE_LIFETIME).await;
    assert_eq!(comes_with(old.code()).await, End::Cut);
    assert!(old.guest().await.is_none(), "it came too late");
    assert_eq!(began.elapsed(), CODE_LIFETIME + HANDSHAKE_DEADLINE);

    let dropped = home.node.invite(None).unwrap().code().clone();
    assert_eq!(comes_with(&dropped).await, End::Cut);
    let (replaced, newest) = (home.node.invite(None).unwrap(), home.node.invite(None).unwrap());
    assert_eq!(comes_with(replaced.code()).await, End::TurnedAway);
    let code = newest.code().clone();
    let began = Instant::now();
    assert!(replaced.guest().await.is_none(), "nobody can come with it any more");
    assert_eq!(began.elapsed(), Duration::ZERO);
    let joins = node.node.join(HOME, &code, None, calls("desk"));
    succeeded(&tokio::join!(answers(newest, Some("worker")), joins));
}

#[tokio::test(start_paused = true)]
async fn a_code_that_is_taken_back_lets_in_nobody_who_is_on_the_way_with_it() {
    for replaced in [false, true] {
        let wires = Wires::default();
        wires.delay(HOME, SECOND);
        let (home, node) = apart(&wires);
        let old = home.node.invite(None).unwrap();
        let code = old.code().clone();
        let takes_back = async {
            // It has asked to pair by then, and has not proved that it knows the code.
            sleep(4 * SECOND).await;
            if replaced {
                let _newest = home.node.invite(None).unwrap();
                assert!(old.guest().await.is_none(), "the old code let it in");
            } else {
                drop(old);
            }
        };
        let joins = node.node.join(HOME, &code, None, unasked);
        let (joined, ()) = tokio::join!(joins, takes_back);
        assert_eq!(failed(&joined), End::TurnedAway, "replaced: {replaced}");
        assert!(alone(&home) && alone(&node), "somebody was paired");
    }
}

#[tokio::test(start_paused = true)]
async fn a_computer_goes_to_whoever_showed_the_code_that_it_has() {
    let wires = Wires::default();
    let (door, listener) = wires.listen(HOME);
    let home = Computer::start(parts(roster(1), &wires, 1), Some(listener));
    let old = home.node.invite(None).unwrap();
    // So narrow that the home's last word does not leave at once.
    let (near, far) = duplex(8);
    let far: Wire = Box::new(far);
    door.send(Ok((far, [10, 0, 0, 2].into()))).await.unwrap();
    let node = roster(2);
    let joins = dial_pairing(near, node.keys(), old.code().clone(), None, Fresh::new([9; 33]));
    let mut joins = std::pin::pin!(joins);
    tokio::select! {
        biased;
        () = async {
            while home.node.front().offer().is_some() {
                yield_now().await;
            }
        } => {}
        met = &mut joins => panic!("too early: {met:?}"),
    }
    // The code is used up, and nobody was handed on yet.
    let newest = home.node.invite(None).unwrap();
    let met = joins.await.unwrap();
    let guest = old.guest().await.expect("it went elsewhere");
    let paired = tokio::join!(guest.settle(ready(Some("worker".to_owned()))), async {
        met.settle(ready(true)).await
    });
    assert!(paired.0.is_ok() && paired.1 == Ok(key(1)), "{paired:?}");
    drop(newest);
}

#[tokio::test(start_paused = true)]
async fn the_minute_of_a_code_passes_while_the_computer_sleeps() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let sleeps = |time| home.node.front().sleep(time);

    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let began = Instant::now();
    let wakes = async {
        sleep(SECOND).await;
        sleeps(CODE_LIFETIME);
        assert_eq!(failed(&node.node.join(HOME, &code, None, unasked).await), End::Cut);
        // Nobody can come any more, and the person need not wait for the rest of the minute.
        sleeps(HANDSHAKE_DEADLINE);
    };
    let (guest, ()) = tokio::join!(invite.guest(), wakes);
    assert!(guest.is_none() && began.elapsed() < 3 * SECOND, "{:?}", began.elapsed());

    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    sleeps(CODE_LIFETIME / 2);
    let joins = node.node.join(HOME, &code, None, calls("desk"));
    succeeded(&tokio::join!(answers(invite, Some("worker")), joins));
}

#[tokio::test(start_paused = true)]
async fn a_code_that_is_typed_at_the_last_moment_is_good() {
    let wires = Wires::default();
    wires.delay(HOME, SECOND / 2);
    let (home, node) = apart(&wires);
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let began = Instant::now();
    let joins = async {
        sleep(CODE_LIFETIME * 59 / 60).await;
        node.node.join(HOME, &code, None, calls("desk")).await
    };
    succeeded(&tokio::join!(answers(invite, Some("worker")), joins));
    assert!(began.elapsed() > CODE_LIFETIME, "{:?}", began.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_computer_with_another_fingerprint_is_not_the_one_that_was_expected() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let (one, two, other) = (key(1).fingerprint(), key(2).fingerprint(), key(3).fingerprint());
    // Whom the home expects, whom the other computer expects, and whether they pair.
    let cases = [(two, other, false), (other, one, false), (two, one, true)];
    for (by_home, by_node, pair) in cases {
        let invite = home.node.invite(Some(by_home)).unwrap();
        let code = invite.code().clone();
        let joins = node.node.join(HOME, &code, Some(by_node), calls("desk"));
        let comes = async {
            match invite.guest().await {
                Some(guest) => guest.settle(ready(Some("worker".to_owned()))).await.is_ok(),
                None => false,
            }
        };
        let (worker, desk) = tokio::join!(comes, joins);
        assert_eq!((worker, desk.is_ok()), (pair, pair), "{desk:?}");
        assert_eq!((alone(&home), alone(&node)), (!pair, !pair));
    }
}

/// The computer 1, paired with this many already.
fn paired_with(count: u8) -> Roster {
    let mut full = roster(1);
    for seed in 0..count {
        full.pair(key(100 + seed), "worker", None).unwrap();
    }
    full
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_has_no_room_says_so_before_the_other_one_pairs() {
    let wires = Wires::default();
    let home = Computer::start(parts(paired_with(16), &wires, 1), Some(wires.listen(HOME).1));
    let node = Computer::start(parts(roster(2), &wires, 2), None);
    let (worker, desk) = pair(&home, &node, HOME).await;
    assert!(matches!(worker, Err(NodeError::Roster(RosterError::Full))), "{worker:?}");
    assert_eq!(failed(&desk), End::Refused);
    assert!(alone(&node), "it is paired alone");
}

#[tokio::test(start_paused = true)]
async fn the_last_place_is_given_once_and_kept_for_nobody_who_did_not_pair() {
    let wires = Wires::default();
    let home = Computer::start(parts(paired_with(15), &wires, 1), Some(wires.listen(HOME).1));
    let [lost, first, second] =
        [2, 3, 4].map(|seed| Computer::start(parts(roster(seed), &wires, seed), None));
    let goes_silent = async {
        sleep(SECOND).await;
        wires.all(HOME, Line::Held);
        Some("worker".to_owned())
    };
    let (worker, _) = one_after_the_other(&home, &lost, Last::Home, goes_silent).await;
    assert_eq!(failed(&worker), End::Silent);

    let mut guests = Vec::new();
    for computer in [&first, &second] {
        let invite = home.node.invite(None).unwrap();
        let (node, code) = (computer.node.clone(), invite.code().clone());
        let joins = async move { node.join(HOME, &code, None, calls("desk")).await };
        guests.push((spawn("test.joins", joins), invite.guest().await.unwrap()));
    }
    let (two, one) = (guests.pop().unwrap(), guests.pop().unwrap());
    let yes = || ready(Some("worker".to_owned()));
    let at_home = tokio::join!(one.1.settle(yes()), two.1.settle(yes()));
    let full = matches!(at_home.1, Err(NodeError::Roster(RosterError::Full)));
    assert!(at_home.0.is_ok() && full, "{at_home:?}");
    let joined = [one.0.await.unwrap(), two.0.await.unwrap()];
    assert!(joined[0].is_ok() && failed(&joined[1]) == End::Refused, "{joined:?}");
    assert!(alone(&second) && alone(&lost), "it is paired alone");
}

#[tokio::test(start_paused = true)]
async fn a_pairing_that_the_other_computer_leaves_ends_at_once() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let began = Instant::now();
    let thinks = async { invite.guest().await.unwrap().settle(pending()).await };
    let gives_up = timeout(10 * SECOND, node.node.join(HOME, &code, None, |_| pending()));
    let (left, gave_up) = tokio::join!(thinks, gives_up);
    assert_eq!((failed(&left), gave_up.is_err()), (End::Cut, true));
    assert_eq!(began.elapsed(), 10 * SECOND);
    assert!(alone(&home) && alone(&node), "somebody was paired");
}

#[tokio::test(start_paused = true)]
async fn a_person_who_never_answers_holds_nobody_up_for_ever() {
    for whose in [Last::Home, Last::Node] {
        let wires = Wires::default();
        let (home, node) = apart(&wires);
        let began = Instant::now();
        let (never, waits) = one_after_the_other(&home, &node, whose, pending()).await;
        assert_eq!(failed(&never), End::Link(LinkError::Late), "{whose:?}");
        assert_eq!(failed(&waits), End::Cut, "{whose:?}");
        assert!(began.elapsed() <= APPROVAL_DEADLINE, "{:?}", began.elapsed());
    }
}

#[tokio::test(start_paused = true)]
async fn a_yes_of_the_last_second_counts() {
    for whose in [Last::Home, Last::Node] {
        let wires = Wires::default();
        let (home, node) = apart(&wires);
        let last = async {
            sleep(APPROVAL_DEADLINE.abs_diff(SECOND / 10)).await;
            wires.all(HOME, Line::Held);
            Some("other".to_owned())
        };
        let hiccup = async {
            sleep(APPROVAL_DEADLINE + SECOND / 2).await;
            wires.all(HOME, Line::Open);
        };
        let pairs = one_after_the_other(&home, &node, whose, last);
        succeeded(&tokio::join!(pairs, hiccup).0);
    }
}

#[tokio::test(start_paused = true)]
async fn a_yes_that_never_arrives_pairs_nobody() {
    for whose in [Last::Home, Last::Node] {
        let wires = Wires::default();
        let (home, node) = apart(&wires);
        let last = async {
            sleep(SECOND).await;
            wires.all(HOME, Line::Held);
            Some("other".to_owned())
        };
        let (said, waits) = one_after_the_other(&home, &node, whose, last).await;
        let late = End::Link(LinkError::Late);
        assert_eq!((failed(&said), failed(&waits)), (End::Silent, late), "{whose:?}");
        assert!(alone(&home) && alone(&node), "{whose:?}: somebody was paired");
    }
}

#[tokio::test(start_paused = true)]
async fn a_yes_can_be_taken_back_until_both_were_said() {
    // When both questions are dropped, counted from the last yes, which arrives after 0.2 s. And
    // how many computers are paired then: the one that said yes last cannot take it back, and the
    // other one can until it hears it.
    for (dropped, paired) in [(None, 0), (Some(SECOND / 10), 1), (Some(SECOND * 3 / 10), 2)] {
        for whose in [Last::Home, Last::Node] {
            let wires = Wires::default();
            wires.delay(HOME, SECOND / 5);
            let (home, node) = apart(&wires);
            let said = Notify::new();
            let last = async {
                sleep(10 * SECOND).await;
                said.notify_one();
                Some("other".to_owned())
            };
            let drops = async {
                match dropped {
                    None => sleep(5 * SECOND).await,
                    Some(after) => {
                        said.notified().await;
                        sleep(after).await;
                    }
                }
            };
            tokio::select! {
                ended = one_after_the_other(&home, &node, whose, last) => panic!("{ended:?}"),
                () = drops => {}
            }
            let hold = || home.node.paired().len() + node.node.paired().len();
            assert_eq!(hold(), 0, "{whose:?} {dropped:?}: somebody is paired already");
            tokio::join!(home.node.settled(), node.node.settled());
            let stored = |computer: &Computer| computer.disk.stored.lock().unwrap().len();
            assert_eq!(stored(&home) + stored(&node), paired, "{whose:?} {dropped:?}: settled");
            sleep(10 * SECOND).await;
            assert_eq!(hold(), paired, "{whose:?} {dropped:?}: later");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_was_paired_alone_talks_at_once_when_it_is_paired_again() {
    for whose in [Last::Home, Last::Node] {
        for passed in [1, 10, 60, 600] {
            let wires = Wires::default();
            wires.delay(HOME, SECOND / 5);
            let (home, node) = apart(&wires);
            let last = async {
                sleep(SECOND).await;
                let wires = wires.clone();
                spawn("test.cuts", async move {
                    // While the last yes is on its way.
                    sleep(SECOND / 10).await;
                    wires.all(HOME, Line::Cut);
                });
                Some("other".to_owned())
            };
            let (said, waits) = one_after_the_other(&home, &node, whose, last).await;
            assert!(said.is_ok() && failed(&waits) == End::Cut, "{said:?} {waits:?}");
            sleep(passed * SECOND).await;
            succeeded(&pair(&home, &node, HOME).await);
            let began = Instant::now();
            home.is_up().await;
            node.is_up().await;
            assert!(began.elapsed() < 2 * SECOND, "{whose:?} {passed} s: {:?}", began.elapsed());
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_name_is_joined_at_whichever_address_shows_the_code() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let other = wires.listen("other:1").1;
    let _other = Computer::start(parts(roster(3), &wires, 3), Some(other));
    wires.dark("dark:1", true);
    let place = format!("dark:1+other:1+gone:1+{HOME}");
    let paired = pair(&home, &node, &place).await;
    succeeded(&paired);
    assert_eq!(paired.1.unwrap().reach(), [place]);
}

#[tokio::test(start_paused = true)]
async fn whoever_says_nothing_at_an_address_of_the_home_holds_up_nobody() {
    let silent: Vec<_> = (1..=9).map(|number| format!("silent:{number}")).collect();
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let _doors: Vec<_> = silent.iter().map(|place| wires.listen(place)).collect();
    let began = Instant::now();
    succeeded(&pair(&home, &node, &[&silent[..7], &[HOME.to_owned()]].concat().join("+")).await);
    assert!(began.elapsed() < 2 * SECOND, "{:?}", began.elapsed());
    // Where it is not found at all, the wait ends too. More addresses than eight are not tried.
    let began = Instant::now();
    let code = PairingCode::from_random([7; 20]);
    let nobody = node.node.join(&silent.join("+"), &code, None, unasked).await;
    assert_eq!(failed(&nobody), End::Link(LinkError::Late));
    assert!(began.elapsed() < 11 * SECOND, "{:?}", began.elapsed());
    assert_eq!((wires.opened("silent:8"), wires.opened("silent:9")), (1, 0));
}

#[tokio::test(start_paused = true)]
async fn a_home_with_several_addresses_is_met_at_the_one_where_it_answers_the_code() {
    // How long bytes take to each of its two addresses, in ms. The second is dialled 100 ms after
    // the first.
    for (first, second) in [(200, 184), (200, 180), (200, 150), (500, 20), (20, 500)] {
        let wires = Wires::default();
        let (home, node) = apart(&wires);
        wires.also("other:1", HOME);
        wires.delay(HOME, Duration::from_millis(first));
        wires.delay("other:1", Duration::from_millis(second));
        succeeded(&pair(&home, &node, &format!("{HOME}+other:1")).await);
        assert_eq!(wires.opened("other:1"), 1, "{first} {second}: nothing was at stake");
    }
}

/// A network that finds nothing, and never says so.
struct Lost;

impl Network for Lost {
    fn ways<'a>(&'a self, _: &'a str) -> Later<'a, Vec<Way>> {
        Box::pin(pending())
    }
}

#[tokio::test(start_paused = true)]
async fn a_name_that_is_never_found_is_given_up() {
    let (computer, disk) = parts(roster(2), &Wires::default(), 2);
    let node = Computer::start((Parts { network: Box::new(Lost), ..computer }, disk), None);
    let began = Instant::now();
    let joined = node.node.join(HOME, &PairingCode::from_random([7; 20]), None, unasked).await;
    assert_eq!((failed(&joined), began.elapsed()), (End::Unreachable, OPEN_DEADLINE));
}

#[tokio::test(start_paused = true)]
async fn a_home_is_joined_only_where_it_can_be_dialled_again() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let code = PairingCode::from_random([7; 20]);
    let joined = node.node.join("home", &code, None, unasked).await;
    assert!(matches!(joined, Err(NodeError::Roster(RosterError::NoPlace))), "{joined:?}");
    let nowhere = node.node.join("nowhere:1", &code, None, unasked).await;
    assert_eq!(failed(&nowhere), End::Unreachable);
    // That somebody said no tells more than that nobody was at the last address.
    let _invite = home.node.invite(None).unwrap();
    let place = format!("{HOME}+nowhere:1");
    let refused = node.node.join(&place, &code, None, unasked).await;
    assert_eq!(failed(&refused), End::TurnedAway);
}

#[tokio::test(start_paused = true)]
async fn two_computers_change_their_roles_by_pairing_again() {
    let wires = Wires::default();
    let mut computers = [1, 2].map(|seed| {
        let door = wires.listen(&format!("pc:{seed}")).1;
        (seed, Computer::start(parts(roster(seed), &wires, seed), Some(door)))
    });
    for _ in 0..3 {
        let [(first, home), (second, node)] = &computers;
        succeeded(&pair(home, node, &format!("pc:{first}")).await);
        sleep(SECOND).await;
        list(home, *second).await.unwrap();
        let Err(MeshError::Refused(refusal)) = list(node, *first).await else { panic!("it was") };
        assert_eq!(refusal.code, NOT_ALLOWED);
        assert_eq!((home.node.paired().len(), node.node.paired().len()), (1, 1));
        computers.reverse();
    }
}

#[tokio::test(start_paused = true)]
async fn a_pairing_that_cannot_be_stored_says_so() {
    for at_home in [true, false] {
        let wires = Wires::default();
        let (home, node) = apart(&wires);
        let full = if at_home { &home.disk } else { &node.disk };
        full.full.store(true, Ordering::Relaxed);
        let (worker, desk) = pair(&home, &node, HOME).await;
        let (full, other) = if at_home { (worker, desk) } else { (desk, worker) };
        assert!(matches!(full, Err(NodeError::NotKept(_))), "{full:?}");
        assert!(other.is_ok(), "{other:?}");
        // It counts until Eileen ends there.
        assert!(timeout(5 * SECOND, node.is_up()).await.is_ok(), "they do not talk");
    }
}
