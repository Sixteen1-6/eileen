use std::collections::BTreeMap;
use std::future::ready;

use serde_json::json;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream, duplex, split};
use tokio::io::{ReadHalf, WriteHalf};
use tokio::net::{TcpListener, TcpSocket};
use tokio::time::Instant;

use super::*;
use crate::link::{Desk, HANDSHAKE_DEADLINE, MAGIC};
use crate::node::{GREETING_DEADLINE, MachineId, NOT_SUPPORTED, RunId};

const SERVES: &[&str] = &["agent.start"];
const SECOND: Duration = Duration::from_secs(1);

fn roster(seed: u8) -> Roster {
    Roster::new([seed; 16], [seed; 32]).unwrap()
}

/// The rosters of two paired computers.
fn paired() -> (Roster, Roster) {
    let (mut one, mut two) = (roster(1), roster(2));
    one.pair(two.keys().public(), "two", None).unwrap();
    two.pair(one.keys().public(), "one", None).unwrap();
    (one, two)
}

fn about() -> About {
    About {
        machine: MachineId::from_random([0; 16]),
        run: RunId::from_random([5; 16]),
        release: "0.1.0".to_owned(),
        can: BTreeMap::from([("agents".to_owned(), 1)]),
        serves: SERVES,
        expects: None,
    }
}

fn fresh(seed: u8) -> Fresh {
    Fresh::new([seed; 33])
}

fn code() -> PairingCode {
    PairingCode::from_random([7; 20])
}

fn offer() -> Option<Offer> {
    let mut desk = Desk::default();
    desk.open(code(), None, Duration::ZERO);
    desk.offer(Duration::ZERO)
}

fn body(name: &str) -> Body {
    json!({"name": name}).as_object().unwrap().clone()
}

type Ends = (Result<Conn<DuplexStream>, End>, Result<Accepted<DuplexStream>, End>);

/// Computer 1 dials computer 2 over a pipe that holds `room` bytes.
async fn connect(one: &Roster, two: &Roster, room: usize) -> Ends {
    connect_over(duplex(room), one, two).await
}

async fn connect_over(
    (near, far): (DuplexStream, DuplexStream),
    one: &Roster,
    two: &Roster,
) -> Ends {
    tokio::join!(
        dial(near, one, two.keys().public(), about(), fresh(3)),
        accept(far, two, about(), offer, fresh(4)),
    )
}

async fn linked(room: usize) -> (Conn<DuplexStream>, Conn<DuplexStream>) {
    linked_over(duplex(room)).await
}

async fn linked_over(
    ends: (DuplexStream, DuplexStream),
) -> (Conn<DuplexStream>, Conn<DuplexStream>) {
    let (one, two) = paired();
    match connect_over(ends, &one, &two).await {
        (Ok(near), Ok(Accepted::Linked(far))) => (near, *far),
        ends => panic!("no link: {ends:?}"),
    }
}

/// The two ends of a connection that carries `rate` bytes a second each way.
pub(crate) fn slow(rate: u32) -> (DuplexStream, DuplexStream) {
    let ((near, here), (there, far)) = (duplex(4096), duplex(4096));
    let ((from_near, to_near), (from_far, to_far)) = (split(here), split(there));
    eileen_rt::task::spawn("test.slow", carry(from_near, to_far, rate));
    eileen_rt::task::spawn("test.slow", carry(from_far, to_near, rate));
    (near, far)
}

async fn carry(mut from: ReadHalf<DuplexStream>, mut to: WriteHalf<DuplexStream>, rate: u32) {
    let mut buffer = [0; 4096];
    while let Ok(length @ 1..) = from.read(&mut buffer).await {
        tokio::time::sleep(SECOND * u32::try_from(length).unwrap() / rate).await;
        if to.write_all(&buffer[..length]).await.is_err() {
            break;
        }
    }
    drop(to.shutdown().await);
}

#[tokio::test]
async fn two_computers_pair_then_link_over_tcp_and_one_asks_the_other() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (mut one, mut two) = (roster(1), roster(2));

    let (near, far) = tokio::join!(
        async {
            let stream = tcp(address).await?;
            let meeting = dial_pairing(stream, one.keys(), code(), None, fresh(3)).await?;
            meeting.settle(ready(true)).await
        },
        async {
            let (stream, _) = listener.accept().await.unwrap();
            let accepted = accept(stream, &two, about(), offer, fresh(4)).await?;
            let Accepted::Meeting(meeting) = accepted else { panic!("it asked to pair") };
            assert_eq!(meeting.machine(), one.keys().public(), "shown before anybody approves");
            meeting.settle(ready(true)).await
        },
    );
    one.pair(near.unwrap(), "two", None).unwrap();
    two.pair(far.unwrap(), "one", None).unwrap();

    let (near, far) = tokio::join!(
        async {
            let stream = tcp(address).await?;
            dial(stream, &one, two.keys().public(), about(), fresh(5)).await
        },
        async {
            let (stream, _) = listener.accept().await.unwrap();
            accept(stream, &two, about(), || panic!("a link takes no offer"), fresh(6)).await
        },
    );
    let mut near = near.unwrap();
    let Accepted::Linked(mut far) = far.unwrap() else { panic!("it asked to link") };
    assert_eq!(near.peer().unwrap().machine, *two.machine(), "the roster's id, not the caller's");
    assert_eq!(near.key(), two.keys().public());

    let id = near.ask("agent.start", &body("claude")).unwrap();
    let serve = async {
        let asked = far.next().await.unwrap();
        assert_eq!(asked, Heard::Ask { id, name: "agent.start".to_owned(), with: body("claude") });
        far.answer(id, Ok(body("a1"))).unwrap();
        far.tell("agent.said", &body("hello")).unwrap();
        far.next().await
    };
    let client = async {
        assert_eq!(near.next().await, Ok(Heard::Answer { id, answer: Ok(body("a1")) }));
        let said = Heard::Event { name: "agent.said".to_owned(), with: body("hello") };
        assert_eq!(near.next().await, Ok(said));
        near.close().await;
    };
    assert_eq!(tokio::join!(serve, client).0, Err(End::Closed), "a goodbye, not a cut");
}

#[tokio::test(start_paused = true)]
async fn a_person_who_does_not_approve_ends_the_pairing_at_both_ends() {
    for (here, there) in [(false, true), (true, false), (false, false)] {
        let (near, far) = duplex(4096);
        let (one, two) = (roster(1), roster(2));
        // The other person takes a minute, which is longer than machines are given.
        let slowly = async {
            tokio::time::sleep(60 * SECOND).await;
            there
        };
        let ends = tokio::join!(
            async {
                let meeting = dial_pairing(near, one.keys(), code(), None, fresh(3)).await?;
                meeting.settle(ready(here)).await
            },
            async {
                match accept(far, &two, about(), offer, fresh(4)).await? {
                    Accepted::Meeting(meeting) => meeting.settle(slowly).await,
                    Accepted::Linked(_) => panic!("it asked to pair"),
                }
            },
        );
        assert_eq!(ends, (Err(End::Refused), Err(End::Refused)), "{here} and {there}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_yes_after_a_sleep_pairs_only_while_the_question_is_open() {
    let (one, two) = (roster(1), roster(2));
    // The other person said yes before this computer went to sleep, so this yes is the last word.
    // Chance decides whether it or the time is looked at first.
    for (slept, pairs) in [(60 * SECOND, true), (3600 * SECOND, false)].repeat(20) {
        let (near, far) = duplex(4096);
        let (near, far) = tokio::join!(
            dial_pairing(near, one.keys(), code(), None, fresh(3)),
            accept(far, &two, about(), offer, fresh(4)),
        );
        let (mut near, Ok(Accepted::Meeting(far))) = (near.unwrap(), far) else {
            panic!("it asked to pair");
        };
        let sleeps = async {
            near.pipe.step(&mut near.line, None, &mut near.events).await?;
            near.pipe.sleep(slept);
            near.settle(ready(true)).await
        };
        let (near, far) = tokio::join!(sleeps, far.settle(ready(true)));
        if pairs {
            assert_eq!((near, far), (Ok(two.keys().public()), Ok(one.keys().public())));
        } else {
            assert_eq!((near, far), (Err(End::Link(LinkError::Late)), Err(End::Cut)));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn whoever_is_not_accepted_learns_only_that() {
    let (one, two) = paired();
    let pair = async |typed: PairingCode, offer: Option<Offer>| {
        let (near, far) = duplex(4096);
        let (near, far) = tokio::join!(
            dial_pairing(near, one.keys(), typed, None, fresh(3)),
            accept(far, &two, about(), || offer, fresh(4)),
        );
        (near.unwrap_err(), far.unwrap_err())
    };
    let wrong = pair(PairingCode::from_random([8; 20]), offer()).await;
    assert_eq!(wrong, (End::TurnedAway, End::Link(LinkError::WrongCode)));
    let closed = pair(code(), None).await;
    assert_eq!(closed, (End::Cut, End::NoOffer), "not even an answer");

    let (near, far) = connect(&one, &roster(2), 4096).await;
    assert_eq!(near.unwrap_err(), End::TurnedAway);
    assert_eq!(far.unwrap_err(), End::Link(LinkError::NotPaired), "forgotten there");
}

#[tokio::test(start_paused = true)]
async fn only_a_computer_that_holds_the_code_uses_it_up() {
    let (one, two) = (roster(1), roster(2));
    let mut desk = Desk::default();
    desk.open(code(), None, Duration::ZERO);
    let accepts = |far| accept(far, &two, about(), || desk.offer(Duration::ZERO), fresh(4));
    let version = LinkError::NoCommonVersion;
    for (hello, end) in [([3, 1, 1, 1], End::Cut), ([3, 1, 1, 9], End::Link(version))] {
        let (mut stranger, far) = duplex(4096);
        stranger.write_all(&[MAGIC.as_slice(), &hello].concat()).await.unwrap();
        drop(stranger);
        assert_eq!(accepts(far).await.unwrap_err(), end, "it asks to pair and says no more");
    }
    let tries = async |typed| {
        let (near, far) = duplex(4096);
        let dials = dial_pairing(near, one.keys(), typed, None, fresh(3));
        tokio::join!(dials, accepts(far)).1.err()
    };
    let wrong = tries(PairingCode::from_random([8; 20])).await;
    assert_eq!(wrong, Some(End::Link(LinkError::WrongCode)));
    // Two that hold it at the same moment, and one after them.
    let both = tokio::join!(tries(code()), tries(code()));
    assert!(matches!(both, (None, Some(End::NoOffer)) | (Some(End::NoOffer), None)), "{both:?}");
    assert_eq!(tries(code()).await, Some(End::NoOffer));
}

#[tokio::test(start_paused = true)]
async fn a_known_key_with_another_machines_id_does_not_get_to_talk() {
    let (mut one, two) = paired();
    one.met(two.keys().public(), &MachineId::from_random([9; 16])).unwrap();
    let (near, _) = connect(&one, &two, 4096).await;
    assert_eq!(near.unwrap_err(), End::Talk(TalkError::WrongMachine));
}

#[tokio::test(start_paused = true)]
async fn a_quiet_connection_stays_up_and_a_silent_one_ends() {
    let (mut near, mut far) = linked(4096).await;
    let quiet = Instant::now();
    let hour = tokio::time::sleep(3600 * SECOND);
    tokio::select! {
        heard = near.next() => panic!("nothing was said: {heard:?}"),
        heard = far.next() => panic!("nothing was said: {heard:?}"),
        () = hour => {}
    }
    assert_eq!(quiet.elapsed(), 3600 * SECOND);
    assert!(near.quiet() <= SIGN_EVERY, "{:?}", near.quiet());

    // The other computer sleeps: the connection is there, and nobody moves it.
    let id = near.ask("agent.start", &Body::new()).unwrap();
    let silent = Instant::now();
    assert_eq!(near.next().await, Ok(Heard::Expired(id)), "a request ends before the connection");
    let id = near.ask("agent.start", &Body::new()).unwrap();
    assert_eq!(near.next().await, Err(End::Silent));
    let waited = silent.elapsed();
    assert!(waited <= SILENT_AFTER && waited + SIGN_EVERY >= SILENT_AFTER, "{waited:?}");
    assert_eq!(near.quiet(), SILENT_AFTER);
    assert_eq!(near.unanswered(), [id], "the caller knows what it cannot count on");
    drop(far);
}

#[tokio::test(start_paused = true)]
async fn bytes_that_are_no_record_are_no_sign_of_life() {
    let (mut near, mut far) = linked(4096).await;
    // The other computer is gone. Somebody on the path sends the header of the largest record,
    // and then a byte now and then.
    let started = Instant::now();
    let path = async {
        near.pipe.write_raw(&[0x40, 0x00]).await.unwrap();
        loop {
            tokio::time::sleep(SECOND).await;
            near.pipe.write_raw(&[0]).await.unwrap();
        }
    };
    let end = tokio::select! { end = far.next() => end, () = path => unreachable!() };
    assert_eq!((end, started.elapsed()), (Err(End::Silent), SILENT_AFTER));
}

#[tokio::test(start_paused = true)]
async fn a_node_that_is_heard_and_confirms_nothing_is_given_up() {
    let (mut near, mut far) = linked(4096).await;
    let started = Instant::now();
    let deaf = async {
        loop {
            tokio::time::sleep(SIGN_EVERY).await;
            let mut out = Vec::new();
            near.line.sign(&mut out).unwrap();
            near.pipe.write_raw(&out).await.unwrap();
        }
    };
    let end = tokio::select! { end = far.next() => end, () = deaf => unreachable!() };
    assert_eq!(end, Err(End::Held));
    let after = started.elapsed();
    assert!((HELD_AFTER..=HELD_AFTER + SIGN_EVERY).contains(&after), "{after:?}");
}

/// Reads one frame of the link as it is on the wire.
async fn frame(from: &mut ReadHalf<DuplexStream>) -> Vec<u8> {
    let mut frame = vec![0; 2];
    from.read_exact(&mut frame).await.unwrap();
    let length = usize::from(u16::from_be_bytes([frame[0], frame[1]]));
    frame.resize(2 + length, 0);
    from.read_exact(&mut frame[2..]).await.unwrap();
    frame
}

#[tokio::test(start_paused = true)]
async fn nobody_on_the_path_can_hold_an_order_back_for_long() {
    let (one, two) = paired();
    let ((near, here), (there, far)) = (duplex(1 << 20), duplex(1 << 20));
    let ((mut from_near, mut to_near), (mut from_far, mut to_far)) = (split(here), split(there));
    let started = Instant::now();
    // What the node says passes at once. After ten seconds, what the home says is handed on one
    // record at a time, often enough that the node always hears something.
    let path = async {
        let back = tokio::io::copy(&mut from_far, &mut to_near);
        let out = async {
            let mut hello = [0; 11];
            from_near.read_exact(&mut hello).await.unwrap();
            to_far.write_all(&hello).await.unwrap();
            loop {
                let frame = frame(&mut from_near).await;
                if started.elapsed() > 10 * SECOND {
                    tokio::time::sleep(20 * SECOND).await;
                }
                if to_far.write_all(&frame).await.is_err() {
                    // The node has given up. The home does not learn it from here.
                    std::future::pending::<()>().await;
                }
            }
        };
        tokio::join!(back, out).1;
    };
    let home = async {
        let mut conn = dial(near, &one, two.keys().public(), about(), fresh(3)).await.unwrap();
        let mut every = tokio::time::interval(SECOND);
        loop {
            tokio::select! {
                heard = conn.next() => if let Err(end) = heard { break end },
                now = every.tick() => {
                    let second = (now - started).as_secs().to_string();
                    conn.tell("agent.said", &body(&second)).unwrap();
                }
            }
        }
    };
    let node = async {
        let accepted = accept(far, &two, about(), offer, fresh(4)).await;
        let Ok(Accepted::Linked(mut conn)) = accepted else { panic!("no link") };
        let mut latest = Duration::ZERO;
        loop {
            match conn.next().await {
                Ok(Heard::Event { with, .. }) => {
                    let said: u64 = with["name"].as_str().unwrap().parse().unwrap();
                    latest = latest.max(started.elapsed().abs_diff(Duration::from_secs(said)));
                }
                Ok(heard) => panic!("{heard:?}"),
                Err(end) => break (end, latest),
            }
        }
    };
    let ends = async { tokio::join!(home, node) };
    let (home, (node, latest)) =
        tokio::select! { ends = ends => ends, () = path => unreachable!() };
    assert_eq!(node, End::Held);
    assert!(matches!(home, End::Held | End::Silent), "{home:?}");
    assert!(latest > 20 * SECOND, "some of it came late: {latest:?}");
    assert!(latest <= HELD_AFTER + SIGN_EVERY, "{latest:?}");
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_slept_takes_no_order_from_before() {
    // For less than a silence, for a little more, and for long.
    for (time, takes) in [(20 * SECOND, true), (40 * SECOND, false), (3600 * SECOND, false)] {
        let (mut near, mut far) = linked(4096).await;
        let id = near.ask("agent.start", &body("claude")).unwrap();
        near.pipe.flush().await.unwrap();
        far.pipe.sleep(time);
        let quiet = far.quiet();
        assert!(quiet.abs_diff(time) < SECOND, "whoever can dial does so at once: {quiet:?}");
        let ask = Heard::Ask { id, name: "agent.start".to_owned(), with: body("claude") };
        let expected = if takes { Ok(ask) } else { Err(End::Silent) };
        assert_eq!(far.next().await, expected, "{time:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_sleeps_while_it_waits_takes_no_order_from_before() {
    // Its clock goes on meanwhile, as on Windows. When it wakes, both the order and a timer are
    // there, and chance decides which is looked at first.
    for _ in 0..20 {
        let (mut near, mut far) = linked(4096).await;
        let sleeps = async {
            near.ask("agent.start", &body("claude")).unwrap();
            near.pipe.flush().await.unwrap();
            tokio::time::advance(SILENT_AFTER).await;
            std::future::pending::<()>().await;
        };
        let heard = tokio::select! {
            biased;
            heard = far.next() => heard,
            () = sleeps => unreachable!(),
        };
        assert_eq!(heard, Err(End::Silent));
    }
}

#[tokio::test(start_paused = true)]
async fn a_cut_is_no_goodbye_but_what_came_before_it_is_heard() {
    let (mut near, mut far) = linked(4096).await;
    far.tell("agent.ended", &body("a1")).unwrap();
    let sent = timeout(SECOND, far.next()).await;
    assert!(sent.is_err(), "it only sends");
    drop(far);
    // This end has something to send too, which must not hide what was received.
    near.tell("agent.said", &body("x")).unwrap();
    let ended = Heard::Event { name: "agent.ended".to_owned(), with: body("a1") };
    assert_eq!(near.next().await, Ok(ended));
    assert_eq!(near.next().await, Err(End::Cut));
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_only_proved_its_key_was_never_there() {
    let (one, two) = paired();
    let (near, far) = duplex(4096);
    let proves = async {
        let proved = prove(near, one.keys(), two.keys().public(), fresh(3)).await;
        drop(proved.unwrap());
    };
    let (far, ()) = tokio::join!(accept(far, &two, about(), offer, fresh(4)), proves);
    assert_eq!(far.unwrap_err(), End::TurnedAway, "it hung up before the link was up");
}

#[tokio::test(start_paused = true)]
async fn large_messages_cross_each_other_in_a_narrow_pipe() {
    let (mut near, mut far) = linked(7).await;
    let large = body(&"x".repeat(200_000));
    near.tell("file", &large).unwrap();
    far.tell("file", &large).unwrap();
    let heard = Heard::Event { name: "file".to_owned(), with: large };
    // Each keeps going until both have it, since sending is part of listening.
    let (mut got_near, mut got_far) = (None, None);
    while got_near.is_none() || got_far.is_none() {
        tokio::select! {
            heard = near.next() => got_near = Some(heard.unwrap()),
            heard = far.next() => got_far = Some(heard.unwrap()),
        }
    }
    assert_eq!((got_near.as_ref(), got_far.as_ref()), (Some(&heard), Some(&heard)));
}

#[tokio::test(start_paused = true)]
async fn what_waits_to_be_sent_is_bounded() {
    let (mut near, _far) = linked(4096).await;
    let large = body(&"x".repeat(1_000_000));
    let mut sent = 0;
    while near.tell("file", &large).is_ok() {
        sent += 1;
    }
    assert_eq!(sent, 2, "up to the limit and one more");
    assert_eq!(near.ask("agent.start", &Body::new()), Err(ConnError::Busy));
}

/// Serves every request with `answer` until the connection ends.
async fn serve(node: &mut Conn<DuplexStream>, answer: Result<Body, Refusal>) -> End {
    loop {
        // What one read may ask for, on top of all that may be open.
        assert!(node.pipe.unsent() < 2 * MAX_OPEN * 130 * 1024, "{} wait", node.pipe.unsent());
        match node.next().await {
            Ok(Heard::Ask { id, .. }) => node.answer(id, answer.clone()).unwrap(),
            Ok(_) => {}
            Err(end) => break end,
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_node_that_asks_and_never_reads_is_cut_off() {
    let page = body(&"x".repeat(128 * 1024));
    // The connection itself refuses the first, since nobody serves it.
    for (name, answer) in [
        ("hologram.show", Ok(Body::new())),
        ("agent.start", Err(Refusal::new("not_allowed", "no"))),
        ("agent.start", Ok(page)),
    ] {
        // So narrow that fewer arrive at once than may be open.
        let (mut near, mut far) = linked(1000).await;
        let flood = async {
            for id in 0_u64.. {
                let mut out = Vec::new();
                let ask = json!({"id": id, "ask": name}).to_string();
                near.line.send(ask.as_bytes(), &mut out).unwrap();
                if near.pipe.write_raw(&out).await.is_err() {
                    break;
                }
            }
            std::future::pending::<()>().await;
        };
        let end = tokio::select! { end = serve(&mut far, answer) => end, () = flood => continue };
        let why = "requests from a node that reads no answers";
        assert_eq!(end, End::Link(LinkError::Protocol(why)), "{name}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_node_that_asks_as_much_as_it_may_gets_every_answer() {
    let (mut near, mut far) = linked(4096).await;
    let page = body(&"x".repeat(128 * 1024));
    let asks = async {
        for _ in 0..3 {
            for _ in 0..MAX_OPEN {
                near.ask("agent.start", &Body::new()).unwrap();
            }
            for _ in 0..MAX_OPEN {
                let heard = near.next().await.unwrap();
                assert!(matches!(heard, Heard::Answer { answer: Ok(_), .. }), "{heard:?}");
            }
        }
    };
    tokio::select! { end = serve(&mut far, Ok(page)) => panic!("{end}"), () = asks => {} }
}

#[tokio::test(start_paused = true)]
async fn a_slow_connection_cuts_off_nobody_who_keeps_the_rules() {
    // So slow that the last answers of a full round come after their requests expired.
    let (mut near, mut far) = linked_over(slow(64 * 1024)).await;
    let page = body(&"x".repeat(32 * 1024));
    let asks = async {
        let (started, mut expired) = (Instant::now(), 0);
        while started.elapsed() < 90 * SECOND {
            while near.ask("agent.start", &Body::new()).is_ok() {}
            match near.next().await {
                Ok(Heard::Expired(_)) => expired += 1,
                Ok(Heard::Answer { answer: Ok(_), .. }) => {}
                heard => panic!("{heard:?}"),
            }
        }
        expired
    };
    let expired = tokio::select! {
        end = serve(&mut far, Ok(page)) => panic!("{end}"),
        expired = asks => expired,
    };
    assert!(expired > 0, "it was fast enough");
}

#[tokio::test(start_paused = true)]
async fn what_comes_with_a_goodbye_is_heard_before_it() {
    let (mut near, mut far) = linked(1 << 16).await;
    let id = near.ask("agent.start", &Body::new()).unwrap();
    let asked = tokio::select! { heard = far.next() => heard, _ = near.next() => unreachable!() };
    assert!(matches!(asked, Ok(Heard::Ask { .. })));
    far.tell("agent.said", &body("one")).unwrap();
    // A newer release may ask what this one does not serve, and nobody waits for that answer.
    far.ask("hologram.show", &Body::new()).unwrap();
    far.tell("agent.said", &body("two")).unwrap();
    far.answer(id, Ok(body("done"))).unwrap();
    far.close().await;
    let said = |text| Ok(Heard::Event { name: "agent.said".to_owned(), with: body(text) });
    assert_eq!(near.next().await, said("one"));
    assert_eq!(near.next_or_room().await, said("two").map(Some));
    assert_eq!(near.next().await, Ok(Heard::Answer { id, answer: Ok(body("done")) }));
    assert_eq!(near.next_or_room().await, Err(End::Closed));
    assert_eq!(near.unanswered(), Vec::<u64>::new());
}

#[tokio::test]
async fn the_last_words_arrive_over_tcp_though_the_other_computer_still_talks() {
    let (one, two) = paired();
    let (dials, listens) = (TcpSocket::new_v4().unwrap(), TcpSocket::new_v4().unwrap());
    // Nearly all of it still waits on the computer that says it when that computer is done.
    dials.set_recv_buffer_size(4096).unwrap();
    listens.set_send_buffer_size(1 << 20).unwrap();
    listens.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let listener = listens.listen(1).unwrap();
    let address = listener.local_addr().unwrap();
    let (near, far) = tokio::join!(
        async {
            let stream = dials.connect(address).await.unwrap();
            dial(stream, &one, two.keys().public(), about(), fresh(3)).await.unwrap()
        },
        async {
            let (stream, _) = listener.accept().await.unwrap();
            accept(stream, &two, about(), offer, fresh(4)).await.unwrap()
        },
    );
    let (mut near, Accepted::Linked(mut far)) = (near, far) else { panic!("it asked to link") };
    for _ in 0..8 {
        far.tell("agent.said", &body(&"x".repeat(100_000))).unwrap();
    }
    // Nobody reads this any more.
    near.ask("agent.start", &Body::new()).unwrap();
    near.pipe.flush().await.unwrap();
    let says = async move { far.leave().await };
    let hears = async move {
        let mut heard = 0;
        loop {
            match near.next().await {
                Ok(Heard::Event { .. }) => heard += 1,
                Ok(other) => panic!("{other:?}"),
                Err(end) => break (heard, end),
            }
        }
    };
    assert_eq!(tokio::join!(says, hears).1, (8, End::Closed), "all of it, and a goodbye");
}

#[tokio::test(start_paused = true)]
async fn room_that_was_there_still_is_after_the_connection_spoke_for_itself() {
    let (mut near, mut far) = linked(4096).await;
    near.pipe.queue(&vec![0; MAX_UNSENT - SPARE - 1 - near.pipe.unsent()]);
    assert!(near.has_room());
    for _ in 0..MAX_OPEN {
        far.ask("hologram.show", &Body::new()).unwrap();
    }
    // It refuses them all and says that it is there, and the other computer reads nothing.
    let waits = async { tokio::join!(far.pipe.flush(), near.next()) };
    assert!(timeout(SIGN_EVERY * 2, waits).await.is_err(), "there is nothing to hear");
    assert_eq!((near.pipe.owed(), near.has_room()), (MAX_OPEN, false));
    assert_eq!(near.tell("agent.said", &body("one")), Ok(()), "what saw room gets it");
}

#[tokio::test(start_paused = true)]
async fn a_request_is_heard_while_there_is_no_room() {
    let (mut near, mut far) = linked(4096).await;
    let id = far.ask("agent.start", &Body::new()).unwrap();
    far.pipe.flush().await.unwrap();
    while near.tell("file", &body(&"x".repeat(1_000_000))).is_ok() {}
    let ask = Heard::Ask { id, name: "agent.start".to_owned(), with: Body::new() };
    assert_eq!(near.next_or_room().await, Ok(Some(ask)), "the other end reads nothing");
    assert!(!near.has_room());
}

#[tokio::test(start_paused = true)]
async fn a_request_nobody_serves_is_refused_over_the_connection() {
    let (mut near, mut far) = linked(4096).await;
    let id = near.ask("hologram.show", &Body::new()).unwrap();
    let answer = tokio::select! { heard = near.next() => heard, _ = far.next() => unreachable!() };
    let Ok(Heard::Answer { id: same, answer: Err(refusal) }) = answer else { panic!("{answer:?}") };
    assert_eq!((same, refusal.code.as_str()), (id, NOT_SUPPORTED));
}

#[tokio::test(start_paused = true)]
async fn strangers_are_let_go_in_time() {
    let two = roster(2);
    for sent in [&b""[..], b"EIL", &[MAGIC.as_slice(), &[9]].concat()] {
        let (mut near, far) = duplex(4096);
        near.write_all(sent).await.unwrap();
        let started = Instant::now();
        let end = accept(far, &two, about(), offer, fresh(4)).await.unwrap_err();
        assert_eq!(end, End::Link(LinkError::Late), "{sent:?}");
        assert_eq!(started.elapsed(), HANDSHAKE_DEADLINE, "{sent:?}");
    }
    // A hello at the last moment gets no more time for what comes after it, to pair or to link.
    for hello in [[3, 1, 1, 1], [3, 2, 1, 1]] {
        let (mut near, far) = duplex(4096);
        let started = Instant::now();
        let slow = async {
            tokio::time::sleep_until(started + HANDSHAKE_DEADLINE.abs_diff(SECOND)).await;
            near.write_all(&[MAGIC.as_slice(), &hello].concat()).await.unwrap();
            std::future::pending::<()>().await;
        };
        let accepts = accept(far, &two, about(), offer, fresh(4));
        let end = tokio::select! { end = accepts => end.unwrap_err(), () = slow => unreachable!() };
        let took = started.elapsed();
        assert_eq!((end, took), (End::Link(LinkError::Late), HANDSHAKE_DEADLINE), "{hello:?}");
    }

    let (mut near, far) = duplex(4096);
    near.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
    let end = accept(far, &two, about(), offer, fresh(4)).await.unwrap_err();
    assert_eq!(end, End::Link(LinkError::Hello));
    let (near, far) = duplex(4096);
    drop(near);
    let end = accept(far, &two, about(), offer, fresh(4)).await.unwrap_err();
    assert_eq!(end, End::Cut);
}

#[tokio::test(start_paused = true)]
async fn what_follows_a_hello_at_once_is_read_too() {
    let (one, two) = paired();
    let (mut near, far) = duplex(4096);
    let (_, mut sent) = Line::dial_link(one.keys(), two.keys().public(), fresh(3), Duration::ZERO);
    sent.extend_from_slice(&[0xff; 600]);
    near.write_all(&sent).await.unwrap();
    let started = Instant::now();
    let end = accept(far, &two, about(), offer, fresh(4)).await.unwrap_err();
    assert!(matches!(end, End::Link(_)), "{end:?}");
    assert_eq!(started.elapsed(), Duration::ZERO, "refused for what it said, not for silence");
}

#[tokio::test(start_paused = true)]
async fn a_computer_that_answers_byte_by_byte_gets_no_longer() {
    let (one, two) = paired();
    let (near, mut far) = duplex(4096);
    let started = Instant::now();
    let slow = async {
        for byte in MAGIC {
            tokio::time::sleep(HANDSHAKE_DEADLINE * 2 / 3).await;
            if far.write_all(&[byte]).await.is_err() {
                break;
            }
        }
        std::future::pending::<()>().await;
    };
    let end = tokio::select! {
        end = dial(near, &one, two.keys().public(), about(), fresh(3)) => end.unwrap_err(),
        () = slow => unreachable!(),
    };
    assert_eq!(end, End::Link(LinkError::Late));
    assert_eq!(started.elapsed(), HANDSHAKE_DEADLINE);
}

#[tokio::test(start_paused = true)]
async fn a_dialer_that_speaks_only_later_versions_is_told_so() {
    let (mut near, far) = duplex(4096);
    near.write_all(&[MAGIC.as_slice(), &[3, 2, 1, 9]].concat()).await.unwrap();
    let end = accept(far, &roster(2), about(), offer, fresh(4)).await.unwrap_err();
    assert_eq!(end, End::Link(LinkError::NoCommonVersion));
    let mut answer = Vec::new();
    near.read_to_end(&mut answer).await.unwrap();
    assert_eq!(answer, [MAGIC.as_slice(), &[1, 0]].concat(), "none of its versions");
}

#[tokio::test(start_paused = true)]
async fn a_linked_node_that_never_greets_is_let_go() {
    let (one, two) = paired();
    let (near, far) = duplex(4096);
    let mute = async {
        let mut pipe = Pipe::new(near);
        let peer = two.keys().public();
        let (mut line, hello) = Line::dial_link(one.keys(), peer, fresh(3), pipe.now());
        pipe.queue(&hello);
        let mut events = VecDeque::new();
        while pipe.step(&mut line, None, &mut events).await.is_ok() {}
    };
    let started = Instant::now();
    let (end, ()) = tokio::join!(accept(far, &two, about(), offer, fresh(4)), mute);
    assert_eq!(end.unwrap_err(), End::Talk(TalkError::Late));
    assert_eq!(started.elapsed(), GREETING_DEADLINE);
}

#[tokio::test]
async fn an_address_nobody_listens_at_is_unreachable() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    assert_eq!(tcp(address).await.unwrap_err(), End::Unreachable);
}
