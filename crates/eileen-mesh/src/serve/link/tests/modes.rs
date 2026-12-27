//! When a home hears of the bypass mode where its agents work.

use eileen_contracts::mesh::Bypass;

use super::*;
use crate::agents::Modes;
use crate::mode::Taken;
use crate::mode::tests::{all, mode};
use crate::node::{ASK_DEADLINE, BAD_REQUEST, MAX_OPEN};
use crate::remote::Shows;

/// A host where something shows the mode.
fn shows() -> Host {
    let host = host();
    assert!(host.modes(Modes::show));
    host
}

/// Whoever sits there can read that this one is on.
fn stands(host: &Host, number: u128) {
    host.modes(|modes| modes.stands(mode(number)));
}

/// That these are on, as its home says it and as it is answered.
fn on(these: &[Bypass]) -> Body {
    body(&ModeNow { bypass: these.to_vec() })
}

/// What `home` hears next, if it is that soon.
async fn hears(home: &mut Conn<DuplexStream>) -> Option<Heard> {
    let heard = timeout(SECOND, home.next()).await.ok()?;
    Some(heard.unwrap())
}

/// Runs a connection to `host`, and what its home does over it.
async fn over(host: &Host, home: impl AsyncFnOnce(&mut Conn<DuplexStream>)) {
    let (mut conn, here) = linked(1 << 16).await;
    let asks = async {
        home(&mut conn).await;
        conn.close().await;
    };
    assert_eq!(tokio::join!(talk(here, Some(host), None), asks).0.0, End::Closed);
}

#[tokio::test(start_paused = true)]
async fn its_home_is_answered_once_whoever_sits_here_can_read_what_is_on() {
    let host = shows();
    over(&host, async |home| {
        let both = on(&[all(1, None), all(2, None)]);
        let asked = home.ask(name::MODE, &both).unwrap();
        for number in [1, 2] {
            // Everything else goes on.
            let list = home.ask(name::LIST, &Body::new()).unwrap();
            let Some(Heard::Answer { id, .. }) = hears(home).await else { panic!("no list") };
            assert_eq!((id, hears(home).await), (list, None), "{number} cannot be read yet");
            stands(&host, number);
        }
        assert_eq!(hears(home).await, Some(Heard::Answer { id: asked, answer: Ok(both) }));
        // There is nothing to wait for where none is new.
        for these in [vec![all(2, None)], vec![]] {
            let id = home.ask(name::MODE, &on(&these)).unwrap();
            assert_eq!(hears(home).await, Some(Heard::Answer { id, answer: Ok(on(&these)) }));
        }
    })
    .await;
}

/// Its home asks again only once it has given the earlier one up.
#[tokio::test(start_paused = true)]
async fn one_that_asks_again_is_answered_what_can_be_read_by_then() {
    let host = shows();
    over(&host, async |home| {
        let one = home.ask(name::MODE, &on(&[all(1, None)])).unwrap();
        assert_eq!(hears(home).await, None);
        stands(&host, 1);
        let first = on(&[all(1, None)]);
        assert_eq!(hears(home).await, Some(Heard::Answer { id: one, answer: Ok(first.clone()) }));

        let two = home.ask(name::MODE, &on(&[all(1, None), all(2, None)])).unwrap();
        assert_eq!(hears(home).await, None);
        // One that is out of form changes nothing, and is told so at once.
        let wrong = home.ask(name::MODE, &on(&[all(1, None); 2])).unwrap();
        let Some(Heard::Answer { id, answer: Err(refusal) }) = hears(home).await else {
            panic!("it was taken")
        };
        assert_eq!((id, refusal.code.as_str(), hears(home).await), (wrong, BAD_REQUEST, None));

        let all_three = on(&[all(1, None), all(2, None), all(3, None)]);
        let three = home.ask(name::MODE, &all_three).unwrap();
        assert_eq!(hears(home).await, Some(Heard::Answer { id: two, answer: Ok(first) }));
        stands(&host, 2);
        assert_eq!(hears(home).await, None);
        stands(&host, 3);
        assert_eq!(hears(home).await, Some(Heard::Answer { id: three, answer: Ok(all_three) }));
    })
    .await;
}

/// Somebody marks text on it, say, and goes away.
#[tokio::test(start_paused = true)]
async fn a_screen_that_takes_nothing_holds_up_nothing_else() {
    let host = shows();
    let (near, far) = linked(1 << 16).await;
    let remote = Remote::new(MachineId::from_random([2; 16]), broadcast::channel(16).0);
    let asks = async {
        remote.mode(vec![all(1, None)], &mut Taken::default());
        // As often as it may leave a request without an answer, and once more.
        sleep(ASK_DEADLINE * (u32::try_from(MAX_OPEN).unwrap() + 1)).await;
        remote.carry(name::START, start(1, "work")).await.unwrap();
        assert_eq!((remote.shows(mode(1)), host.shown().len()), (Shows::NotYet, 1));
        stands(&host, 1);
        settle().await;
        assert_eq!(remote.shows(mode(1)), Shows::Yes);
    };
    tokio::select! {
        (end, _) = talk(near, None, Some(&remote)) => panic!("{end}"),
        (end, _) = talk(far, Some(&host), None) => panic!("{end}"),
        () = asks => {}
    }
}

/// Entries wait for as long as home reads long pages, and home allows by the mode meanwhile.
#[tokio::test(start_paused = true)]
async fn what_there_is_of_the_mode_is_told_ahead_of_entries_and_does_not_wait_with_them() {
    let host = shows();
    let (_home, here) = linked(1 << 16).await;
    let desk = here.peer().unwrap().machine.clone();
    let mut link = Link::new(here, Some(&host), None);
    let orders = link.orders.as_mut().unwrap();
    host.ask_by(Some(&desk), name::MODE, on(&[all(1, None), all(2, None)])).unwrap();
    host.ask_by(Some(&desk), name::START, start(1, "work")).unwrap();
    settle().await;
    for (number, quick) in [(1, true), (2, false)] {
        // That it has ended goes ahead of the answer, which would not say so of one it never had.
        orders.mode = Some(7);
        stands(&host, 2);
        host.modes(|modes| modes.end(|on| on.id == mode(number)));
        let told = timeout(SECOND, tells(Some(&mut *orders), quick)).await.unwrap().unwrap();
        let ended = body(&ModeEnded { bypass: mode(number) });
        assert_eq!(told, Told::Event(name::MODE_ENDED, ended), "quick: {quick}");
        let told = timeout(SECOND, tells(Some(&mut *orders), quick)).await.unwrap().unwrap();
        let left = if number == 1 { vec![all(2, None)] } else { vec![] };
        assert_eq!((told, orders.mode), (Told::Answer(7, on(&left)), None), "quick: {quick}");
    }
    assert!(timeout(SECOND, tells(Some(&mut *orders), false)).await.is_err());
    let told = tells(Some(orders), true).await.unwrap();
    assert!(matches!(told, Told::Event(name::ENTRY, _)), "{told:?}");
}
