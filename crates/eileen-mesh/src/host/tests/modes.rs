//! What a session knows of the bypass mode, and hears of it.

use eileen_contracts::mesh::ModeNow;

use super::*;
use crate::mode::tests::all;

const SECOND: Duration = Duration::from_secs(1);

/// A host where something shows the mode, and its home, which has started agent 1.
fn shows(task: &str) -> (Host, MachineId) {
    let host = host();
    let desk = home(&host, &[can::PERMITS, can::BYPASS]);
    assert!(host.modes(Modes::show));
    host.ask_by(Some(&desk), name::START, start(1, task)).unwrap();
    (host, desk)
}

/// `desk` has these on. Gives how many are shown.
fn say(host: &Host, desk: &MachineId, these: &[Bypass]) -> usize {
    let now = body(&ModeNow { bypass: these.to_vec() });
    let answer = host.ask_by(Some(desk), name::MODE, now).unwrap();
    serde_json::from_value::<ModeNow>(Value::Object(answer)).unwrap().bypass.len()
}

#[tokio::test(start_paused = true)]
async fn an_agent_that_starts_while_it_is_on_knows_and_hears_when_it_is_over() {
    let (host, desk) = shows("work");
    assert_eq!(say(&host, &desk, &[all(1, None)]), 1);
    host.ask_by(Some(&desk), name::START, start(2, "work")).unwrap();
    // It is not for one that nobody is known to have started.
    host.ask(name::START, start(3, "work")).unwrap();
    settle().await;
    let heard = |number| events(&host, number)[2..].to_vec();
    let (on, over) = (hears(Covered::UntilOff), hears(Covered::No));
    assert_eq!([heard(1), heard(2), heard(3)], [vec![on.clone()], vec![on.clone()], vec![]]);
    assert_eq!(say(&host, &desk, &[]), 0);
    settle().await;
    assert_eq!([heard(1), heard(2)], [vec![on.clone(), over.clone()], vec![on, over]]);
}

#[tokio::test(start_paused = true)]
async fn a_session_that_does_not_look_hears_what_is_on_and_of_nothing_that_never_was() {
    let (host, desk) = shows("heedless");
    settle().await;
    let heard = |number| events(&host, number)[2..].to_vec();
    assert_eq!(heard(1), []);
    say(&host, &desk, &[all(1, None)]);
    host.ask_by(Some(&desk), name::START, start(2, "heedless")).unwrap();
    settle().await;
    let on = vec![hears(Covered::UntilOff)];
    assert_eq!([heard(1), heard(2)], [on.clone(), on]);
}

#[tokio::test(start_paused = true)]
async fn a_session_hears_of_it_ahead_of_all_else_and_nothing_once_it_must_end() {
    let (host, desk) = shows("hang");
    let (tells, told) = channel::bounded("test", MAX_ORDERS);
    let mut session = Session { host: host.clone(), agent: id(1), told, covered: false };
    assert_eq!(session.covered(), Covered::No);
    tells.try_send(Told::Interrupt).unwrap();
    say(&host, &desk, &[all(1, 600)]);
    let ten_minutes = Covered::For(600 * SECOND);
    assert_eq!(session.next().await, Some(Told::Mode(ten_minutes)));
    assert_eq!(session.next().await, Some(Told::Interrupt));
    // For how long yet is no news, nor that another one covers it too.
    say(&host, &desk, &[all(1, 60), all(2, None)]);
    assert!(timeout(SECOND, session.next()).await.is_err());
    assert_eq!(session.covered(), Covered::UntilOff);
    // On and off, with nobody to hear it.
    say(&host, &desk, &[]);
    say(&host, &desk, &[all(3, None)]);
    assert!(timeout(SECOND, session.next()).await.is_err());
    say(&host, &desk, &[]);
    assert_eq!(session.next().await, Some(Told::Mode(Covered::No)));
    // Nor is what it saw by itself.
    say(&host, &desk, &[all(4, None)]);
    assert_eq!(session.covered(), Covered::UntilOff);
    assert!(timeout(SECOND, session.next()).await.is_err());

    say(&host, &desk, &[]);
    drop(tells);
    assert_eq!(session.next().await, None);
}

#[tokio::test(start_paused = true)]
async fn a_home_that_was_forgotten_or_is_another_run_has_none_on() {
    let (host, desk) = shows("work");
    say(&host, &desk, &[all(1, None)]);
    settle().await;
    // The same run greets over another connection, and then another run.
    let mut peer = peer(&[can::PERMITS, can::BYPASS]);
    host.greeted(&peer);
    assert_eq!(host.shown().len(), 1);
    peer.run = RunId::from_random([9; 16]);
    host.greeted(&peer);
    assert_eq!(host.shown().len(), 0);

    assert_eq!(say(&host, &desk, &[all(2, None)]), 1);
    host.keep_homes(|home| *home == desk);
    assert_eq!(host.shown().len(), 1);
    host.keep_homes(|_| false);
    assert_eq!(host.shown().len(), 0);
    // What it still says over the connection that is being closed counts for nothing.
    assert_eq!(say(&host, &desk, &[all(3, None)]), 0);
    settle().await;
    let (on, over) = (hears(Covered::UntilOff), hears(Covered::No));
    assert_eq!(events(&host, 1)[2..], [on, over]);
}
