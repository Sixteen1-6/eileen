//! Pairing: with a code and a yes, and never without.

use std::future::{pending, ready};
use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::time::{Instant, sleep, timeout};

use super::world::{Computer, HOME, Wires, key, parts, roster};
use super::{SECOND, list};
use crate::backend::MeshError;
use crate::conn::End;
use crate::link::{APPROVAL_DEADLINE, CODE_LIFETIME, HANDSHAKE_DEADLINE, LinkError, PairingCode};
use crate::roster::{Paired, RosterError};
use crate::serve::{Invite, NOT_ALLOWED, NodeError};

/// The computers 1 and 2, which never met. The first one listens at [`HOME`].
fn apart(wires: &Wires) -> (Computer, Computer) {
    let home = Computer::start(parts(roster(1), wires, 1), Some(wires.listen(HOME).1));
    (home, Computer::start(parts(roster(2), wires, 2), None))
}

/// A person's answer to whoever comes: what to call it, or no.
async fn answers(invite: Invite, answer: Option<&str>) -> Result<Paired, NodeError> {
    let guest = invite.guest().await.expect("nobody came");
    guest.settle(ready(answer.map(str::to_owned))).await
}

/// How a pairing ended that came to nothing.
#[track_caller]
fn failed(pairing: &Result<Paired, NodeError>) -> End {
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

#[tokio::test(start_paused = true)]
async fn two_computers_pair_with_a_code_and_a_yes() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let invite = home.node.invite(None).unwrap();
    // As a person copies it.
    let code = PairingCode::parse(&invite.code().text().to_lowercase()).unwrap();
    let began = Instant::now();
    let says_yes = async {
        let guest = invite.guest().await.unwrap();
        assert_eq!(guest.key().fingerprint(), node.node.fingerprint());
        guest.settle(ready(Some("worker".to_owned()))).await
    };
    let (worker, desk) = tokio::join!(says_yes, node.node.join(HOME, &code, None, "desk"));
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
async fn whom_the_person_refuses_is_not_paired() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let joins = node.node.join(HOME, &code, None, "desk");
    let (refused, turned_away) = tokio::join!(answers(invite, None), joins);
    assert_eq!((failed(&refused), failed(&turned_away)), (End::Refused, End::Refused));
    // The code was good for this one computer, once.
    let again = node.node.join(HOME, &code, None, "desk").await;
    assert_eq!(failed(&again), End::Cut);
    assert!(alone(&home) && alone(&node), "somebody was paired");
}

#[tokio::test(start_paused = true)]
async fn a_wrong_code_does_not_use_up_the_right_one() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let invite = home.node.invite(None).unwrap();
    let (right, wrong) = (invite.code().clone(), PairingCode::from_random([7; 20]));
    for _ in 0..100 {
        assert_eq!(failed(&node.node.join(HOME, &wrong, None, "desk").await), End::TurnedAway);
    }
    let joins = node.node.join(HOME, &right, None, "desk");
    let (worker, desk) = tokio::join!(answers(invite, Some("worker")), joins);
    assert!(worker.is_ok() && desk.is_ok(), "{worker:?} {desk:?}");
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
        let second = late.node.join(HOME, &code, None, "desk").await;
        assert_eq!(failed(&second), End::Cut);
        guest.settle(ready(Some("worker".to_owned()))).await
    };
    let (worker, desk) = tokio::join!(says_yes, node.node.join(HOME, &code, None, "desk"));
    assert_eq!(worker.unwrap().key(), Some(key(2)));
    assert!(desk.is_ok() && alone(&late), "{desk:?}");
}

#[tokio::test(start_paused = true)]
async fn a_code_is_good_for_a_minute_and_until_the_next_one() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let join = async |code: &PairingCode| node.node.join(HOME, code, None, "desk").await;
    let old = home.node.invite(None).unwrap();
    let began = Instant::now();
    sleep(CODE_LIFETIME).await;
    assert_eq!(failed(&join(old.code()).await), End::Cut);
    assert!(old.guest().await.is_none(), "it came too late");
    assert_eq!(began.elapsed(), CODE_LIFETIME + HANDSHAKE_DEADLINE);

    let dropped = home.node.invite(None).unwrap().code().clone();
    assert_eq!(failed(&join(&dropped).await), End::Cut);
    let (replaced, newest) = (home.node.invite(None).unwrap(), home.node.invite(None).unwrap());
    assert_eq!(failed(&join(replaced.code()).await), End::TurnedAway);
    let code = newest.code().clone();
    let (worker, desk) = tokio::join!(answers(newest, Some("worker")), join(&code));
    assert!(worker.is_ok() && desk.is_ok(), "{worker:?} {desk:?}");
}

#[tokio::test(start_paused = true)]
async fn the_minute_of_a_code_passes_while_the_computer_sleeps() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let sleeps = |time| home.node.front().open().unwrap().sleep(time);
    let join = async |code: &PairingCode| node.node.join(HOME, code, None, "desk").await;

    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let began = Instant::now();
    let wakes = async {
        sleep(SECOND).await;
        sleeps(CODE_LIFETIME);
        assert_eq!(failed(&join(&code).await), End::Cut);
        // Nobody can come any more, and the person need not wait for the rest of the minute.
        sleeps(HANDSHAKE_DEADLINE);
    };
    let (guest, ()) = tokio::join!(invite.guest(), wakes);
    assert!(guest.is_none() && began.elapsed() < 3 * SECOND, "{:?}", began.elapsed());

    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    sleeps(CODE_LIFETIME / 2);
    let (worker, desk) = tokio::join!(answers(invite, Some("worker")), join(&code));
    assert!(worker.is_ok() && desk.is_ok(), "{worker:?} {desk:?}");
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
        node.node.join(HOME, &code, None, "desk").await
    };
    let (worker, desk) = tokio::join!(answers(invite, Some("worker")), joins);
    assert!(worker.is_ok() && desk.is_ok(), "{worker:?} {desk:?}");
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
        let joins = node.node.join(HOME, &code, Some(by_node), "desk");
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

#[tokio::test(start_paused = true)]
async fn a_computer_that_has_no_room_says_so_before_the_other_one_pairs() {
    let wires = Wires::default();
    let mut full = roster(1);
    for seed in 10..26 {
        full.pair(key(seed), "worker", None).unwrap();
    }
    let home = Computer::start(parts(full, &wires, 1), Some(wires.listen(HOME).1));
    let node = Computer::start(parts(roster(2), &wires, 2), None);
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let joins = node.node.join(HOME, &code, None, "desk");
    let (worker, desk) = tokio::join!(answers(invite, Some("worker")), joins);
    assert!(matches!(worker, Err(NodeError::Roster(RosterError::Full))), "{worker:?}");
    assert_eq!(failed(&desk), End::Refused);
    assert!(alone(&node), "it is paired alone");
}

#[tokio::test(start_paused = true)]
async fn a_pairing_that_the_other_computer_leaves_ends_at_once() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let began = Instant::now();
    let thinks = async { invite.guest().await.unwrap().settle(pending()).await };
    let gives_up = timeout(10 * SECOND, node.node.join(HOME, &code, None, "desk"));
    let (left, gave_up) = tokio::join!(thinks, gives_up);
    assert_eq!((failed(&left), gave_up.is_err()), (End::Cut, true));
    assert_eq!(began.elapsed(), 10 * SECOND);
    assert!(alone(&home) && alone(&node), "somebody was paired");
}

#[tokio::test(start_paused = true)]
async fn a_person_who_never_answers_holds_nobody_up_for_ever() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let thinks = async { invite.guest().await.unwrap().settle(pending()).await };
    let began = Instant::now();
    let (worker, desk) = tokio::join!(thinks, node.node.join(HOME, &code, None, "desk"));
    assert_eq!(failed(&worker), End::Link(LinkError::Late));
    failed(&desk);
    assert!(began.elapsed() <= APPROVAL_DEADLINE, "{:?}", began.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_name_is_joined_at_whichever_address_shows_the_code() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let other = wires.listen("other:1").1;
    let _other = Computer::start(parts(roster(3), &wires, 3), Some(other));
    wires.dark("dark:1", true);
    let place = format!("dark:1+other:1+gone:1+{HOME}");
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let joins = node.node.join(&place, &code, None, "desk");
    let (worker, desk) = tokio::join!(answers(invite, Some("worker")), joins);
    assert!(worker.is_ok(), "{worker:?}");
    assert_eq!(desk.unwrap().reach(), [place]);
}

#[tokio::test(start_paused = true)]
async fn a_home_is_joined_only_where_it_can_be_dialled_again() {
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    let code = PairingCode::from_random([7; 20]);
    let joined = node.node.join("home", &code, None, "desk").await;
    assert!(matches!(joined, Err(NodeError::Roster(RosterError::NoPlace))), "{joined:?}");
    let nowhere = node.node.join("nowhere:1", &code, None, "desk").await;
    assert_eq!(failed(&nowhere), End::Unreachable);
    // That somebody said no tells more than that nobody was at the last address.
    let _invite = home.node.invite(None).unwrap();
    let place = format!("{HOME}+nowhere:1");
    let refused = node.node.join(&place, &code, None, "desk").await;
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
        let invite = home.node.invite(None).unwrap();
        let (code, place) = (invite.code().clone(), format!("pc:{first}"));
        let joins = node.node.join(&place, &code, None, "desk");
        let (worker, desk) = tokio::join!(answers(invite, Some("worker")), joins);
        assert!(worker.is_ok() && desk.is_ok(), "{worker:?} {desk:?}");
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
    let wires = Wires::default();
    let (home, node) = apart(&wires);
    node.disk.full.store(true, Ordering::Relaxed);
    let invite = home.node.invite(None).unwrap();
    let code = invite.code().clone();
    let joins = node.node.join(HOME, &code, None, "desk");
    let (worker, desk) = tokio::join!(answers(invite, Some("worker")), joins);
    assert!(worker.is_ok(), "{worker:?}");
    assert!(matches!(desk, Err(NodeError::NotKept(_))), "{desk:?}");
    // It counts until Eileen ends there.
    assert!(timeout(Duration::from_secs(5), node.is_up()).await.is_ok(), "they do not talk");
}
