//! Two whole nodes over a simulated network, each run drawn from one seed: bytes arrive late and
//! in pieces, and the network cuts, goes silent or damages a byte wherever the seed says. Time is
//! paused, so a run of minutes takes milliseconds. A failure names its seed; put it in `SEEDS`'
//! place to run it alone.

use std::collections::BTreeMap;
use std::future::ready;
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eileen_mesh::conn::{
    Accepted, Conn, End, OPEN_DEADLINE, SILENT_AFTER, accept, dial, dial_pairing,
};
use eileen_mesh::link::{Desk, Fresh, LinkError, MachineKeys, PairingCode, PublicKey};
use eileen_mesh::node::{About, Body, Heard, MachineId, RunId, TalkError};
use eileen_mesh::redial::Redial;
use eileen_mesh::roster::Roster;
use tokio::io::{
    AsyncReadExt as _, AsyncWriteExt as _, DuplexStream, ReadHalf, WriteHalf, duplex, split,
};
use tokio::time::{Instant, sleep, timeout};

const SEEDS: Range<u64> = 0..300;
const SECOND: Duration = Duration::from_secs(1);
/// BUILD.md section 6.13: how long a link may take to return once the network does.
const BACK_WITHIN: Duration = Duration::from_secs(10);

/// `SplitMix64`, so that a seed means the same on every OS and in every release.
pub(super) struct Draw(pub(super) u64);

impl Draw {
    pub(super) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub(super) fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }

    pub(super) fn byte(&mut self) -> u8 {
        self.next().to_le_bytes()[0]
    }

    pub(super) fn fresh(&mut self) -> Fresh {
        Fresh::new(std::array::from_fn(|_| self.byte()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    None,
    /// Both ends see the connection close.
    Cut,
    /// Nothing arrives any more, and nobody is told.
    Silence,
    /// One bit changes on the way.
    Damage,
}

/// One direction of a connection: hands on what it reads until its fault, at byte `at`.
async fn carry(
    mut from: ReadHalf<DuplexStream>,
    mut to: WriteHalf<DuplexStream>,
    (fault, at): (Fault, usize),
    mut draw: Draw,
    seen: Arc<Mutex<Vec<u8>>>,
) {
    let mut passed = 0;
    let mut buffer = [0; 400];
    loop {
        let piece = 1 + usize::try_from(draw.below(400)).unwrap();
        let Ok(length @ 1..) = from.read(&mut buffer[..piece]).await else { return };
        sleep(Duration::from_millis(draw.below(40))).await;
        let bytes = &mut buffer[..length];
        seen.lock().unwrap().extend_from_slice(bytes);
        if (passed..passed + length).contains(&at) {
            let before = at - passed;
            match fault {
                Fault::None => {}
                Fault::Damage => bytes[before] ^= 1 << draw.below(8),
                Fault::Cut | Fault::Silence => {
                    // What came before the fault still arrives.
                    if to.write_all(&bytes[..before]).await.is_err() || fault == Fault::Cut {
                        return;
                    }
                    std::future::pending::<()>().await;
                }
            }
        }
        passed += length;
        if to.write_all(bytes).await.is_err() {
            return;
        }
    }
}

/// A network between two streams. It ends when either direction does, which closes both.
pub(super) struct Net {
    pub(super) near: DuplexStream,
    pub(super) far: DuplexStream,
    pub(super) run: std::pin::Pin<Box<dyn Future<Output = ()> + Send>>,
    /// What the dialer sent.
    seen: Arc<Mutex<Vec<u8>>>,
}

pub(super) fn net(draw: &mut Draw, fault: Fault, within: u64) -> Net {
    let (near, inner_near) = duplex(1024);
    let (inner_far, far) = duplex(1024);
    let ((near_read, near_write), (far_read, far_write)) = (split(inner_near), split(inner_far));
    let at = usize::try_from(draw.below(within)).unwrap();
    let (out, back) = if draw.below(2) == 0 {
        ((fault, at), (Fault::None, 0))
    } else {
        ((Fault::None, 0), (fault, at))
    };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let out = carry(near_read, far_write, out, Draw(draw.next()), Arc::clone(&seen));
    let back = carry(far_read, near_write, back, Draw(draw.next()), Arc::default());
    let run = Box::pin(async move {
        tokio::select! { () = out => {}, () = back => {} }
    });
    Net { near, far, run, seen }
}

pub(super) fn roster(seed: u8) -> Roster {
    Roster::new([seed; 16], [seed; 32]).unwrap()
}

pub(super) fn paired() -> (Roster, Roster) {
    let (mut one, mut two) = (roster(1), roster(2));
    one.pair(two.keys().public(), "two", None).unwrap();
    two.pair(one.keys().public(), "one", None).unwrap();
    (one, two)
}

pub(super) fn about() -> About {
    About {
        machine: MachineId::from_random([0; 16]),
        run: RunId::from_random([5; 16]),
        release: "0.1.0".to_owned(),
        can: BTreeMap::new(),
        serves: &[],
        expects: None,
    }
}

pub(super) fn fault(draw: &mut Draw) -> Fault {
    [Fault::None, Fault::Cut, Fault::Silence, Fault::Damage]
        [usize::try_from(draw.below(4)).unwrap()]
}

fn numbered(number: u64) -> Body {
    let filler = "x".repeat(usize::try_from(number * 37 % 900).unwrap());
    serde_json::json!({"number": number, "filler": filler}).as_object().unwrap().clone()
}

async fn pair_once(
    net: Net,
    (one, two): (&MachineKeys, &Roster),
    draw: &mut Draw,
) -> (Result<PublicKey, End>, Result<PublicKey, End>) {
    let Net { near, far, run, .. } = net;
    let code: [u8; 20] = std::array::from_fn(|_| draw.byte());
    let mut desk = Desk::default();
    desk.open(PairingCode::from_random(code), None, Duration::ZERO);
    let (fresh_near, fresh_far) = (draw.fresh(), draw.fresh());
    let ends = async {
        tokio::join!(
            async {
                let code = PairingCode::from_random(code);
                dial_pairing(near, one, code, None, fresh_near).await?.settle(ready(true)).await
            },
            async {
                let offer = || desk.offer(Duration::ZERO);
                match accept(far, two, about(), offer, fresh_far).await? {
                    Accepted::Meeting(meeting) => meeting.settle(ready(true)).await,
                    Accepted::Linked(_) => panic!("it asked to pair"),
                }
            },
        )
    };
    tokio::pin!(ends);
    tokio::select! {
        ends = &mut ends => ends,
        () = run => ends.await,
    }
}

#[tokio::test(start_paused = true)]
async fn pairing_over_a_bad_network_pins_the_right_key_or_ends() {
    let (mut both, mut neither) = (0, 0);
    for seed in SEEDS {
        let mut draw = Draw(seed);
        let (one, two) = (roster(1), roster(2));
        let fault = fault(&mut draw);
        let net = net(&mut draw, fault, 300);
        let ends = timeout(180 * SECOND, pair_once(net, (one.keys(), &two), &mut draw)).await;
        let ends = ends.unwrap_or_else(|_| panic!("seed {seed}: {fault:?} left somebody waiting"));
        if let Ok(key) = ends.0 {
            assert_eq!(key, two.keys().public(), "seed {seed}");
        }
        if let Ok(key) = ends.1 {
            assert_eq!(key, one.keys().public(), "seed {seed}");
        }
        match ends {
            (Ok(_), Ok(_)) => both += 1,
            (Err(_), Err(_)) => neither += 1,
            // The last word was lost: one pinned a key the other did not. It links to nobody.
            _ => {}
        }
        assert!(
            fault != Fault::None || (ends.0.is_ok() && ends.1.is_ok()),
            "seed {seed}: {ends:?}"
        );
    }
    assert!(both > 50 && neither > 50, "both kinds of run happen: {both} and {neither}");
}

/// Sends numbered events for a while and says how many.
async fn say(conn: &mut Conn<DuplexStream>, first: u64, draw: &mut Draw) -> (u64, End) {
    let mut number = first;
    loop {
        let pause = sleep(Duration::from_millis(draw.below(3000)));
        tokio::select! {
            heard = conn.next() => match heard {
                Ok(heard) => panic!("the listener says nothing: {heard:?}"),
                Err(end) => return (number, end),
            },
            () = pause => {
                if conn.tell("said", &numbered(number)).is_ok() {
                    number += 1;
                }
            }
        }
    }
}

/// Checks that what is heard is what was said, from `first` on, with none missing, twice or out
/// of order, and gives the next number.
async fn listen(conn: &mut Conn<DuplexStream>, first: u64) -> (u64, End) {
    let mut number = first;
    loop {
        match conn.next().await {
            Ok(Heard::Event { name, with }) => {
                assert_eq!((name.as_str(), &with), ("said", &numbered(number)));
                number += 1;
            }
            Ok(heard) => panic!("nobody said this: {heard:?}"),
            Err(end) => return (number, end),
        }
    }
}

/// How far one end got, why it ended and when.
type Ended = (u64, End, Instant);

/// Links the two computers, and lets one talk to the other until the network fails.
async fn talk_once(
    net: Net,
    rosters: (&Roster, &Roster),
    said: u64,
    draw: &mut Draw,
) -> (Ended, Ended) {
    let (one, two) = rosters;
    let Net { near, far, run, .. } = net;
    let (fresh_near, fresh_far) = (draw.fresh(), draw.fresh());
    let ends = async {
        tokio::join!(
            async {
                let peer = two.keys().public();
                let (reached, end) = match dial(near, one, peer, about(), fresh_near).await {
                    Ok(mut conn) => say(&mut conn, said, draw).await,
                    Err(end) => (said, end),
                };
                (reached, end, Instant::now())
            },
            async {
                let (reached, end) = match accept(far, two, about(), || None, fresh_far).await {
                    Ok(Accepted::Linked(mut conn)) => listen(&mut conn, said).await,
                    Ok(Accepted::Meeting(_)) => panic!("it asked to link"),
                    Err(end) => (said, end),
                };
                (reached, end, Instant::now())
            },
        )
    };
    tokio::pin!(ends);
    tokio::select! {
        ends = &mut ends => ends,
        () = run => ends.await,
    }
}

#[tokio::test(start_paused = true)]
async fn both_ends_notice_every_fault_and_no_message_is_changed_doubled_or_skipped() {
    let mut talked = 0;
    for seed in SEEDS.take(100) {
        let mut draw = Draw(seed);
        let (one, two) = paired();
        let mut said = 0;
        for round in 0..3 {
            let fault = [Fault::Cut, Fault::Silence, Fault::Damage]
                [usize::try_from(draw.below(3)).unwrap()];
            let net = net(&mut draw, fault, 2000);
            let ends = timeout(3600 * SECOND, talk_once(net, (&one, &two), said, &mut draw)).await;
            let (dialer, listener) =
                ends.unwrap_or_else(|_| panic!("seed {seed} round {round}: {fault:?} never ended"));
            assert!(listener.0 <= dialer.0, "seed {seed}: more was heard than said");
            // Only a damaged byte is ever called damage.
            for end in [dialer.1, listener.1] {
                let lost = matches!(
                    end,
                    End::Cut
                        | End::Silent
                        | End::Held
                        | End::TurnedAway
                        | End::Link(LinkError::Late)
                        | End::Talk(TalkError::Late)
                );
                assert!(lost || fault == Fault::Damage, "seed {seed}: {fault:?} ended as {end:?}");
            }
            let apart = dialer.2.max(listener.2) - dialer.2.min(listener.2);
            assert!(apart <= SILENT_AFTER, "seed {seed}: one end hung {apart:?} longer");
            talked += u32::from(listener.0 > said);
            said = dialer.0;
        }
    }
    assert!(talked > 150, "most rounds talk before their fault: {talked}");
}

#[tokio::test(start_paused = true)]
async fn a_link_is_back_within_ten_seconds_of_the_network() {
    for seed in SEEDS {
        let mut draw = Draw(seed);
        let (one, two) = paired();
        let mut redial = Redial::default();
        // An outage of up to five minutes, in which every dial hangs until it is given up.
        let back = Instant::now() + Duration::from_millis(draw.below(300_000));
        while Instant::now() < back {
            sleep(OPEN_DEADLINE).await;
            sleep(redial.after(End::Unreachable, Duration::ZERO, draw.byte())).await;
        }
        let Net { near, far, run, .. } = net(&mut draw, Fault::None, 1);
        let (fresh_near, fresh_far) = (draw.fresh(), draw.fresh());
        let linked = async {
            tokio::join!(
                dial(near, &one, two.keys().public(), about(), fresh_near),
                accept(far, &two, about(), || None, fresh_far),
            )
        };
        tokio::select! {
            ends = linked => assert!(ends.0.is_ok() && ends.1.is_ok(), "seed {seed}: {ends:?}"),
            () = run => panic!("seed {seed}: the network ended"),
        }
        let took = Instant::now().duration_since(back);
        assert!(took < BACK_WITHIN, "seed {seed}: {took:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_recorded_connection_played_again_opens_nothing() {
    for seed in SEEDS.take(50) {
        let mut draw = Draw(seed);
        let (one, two) = paired();
        let Net { near, far, run, seen } = net(&mut draw, Fault::None, 1);
        let (fresh_near, fresh_far) = (draw.fresh(), draw.fresh());
        let talk = async {
            let (near, far) = tokio::join!(
                dial(near, &one, two.keys().public(), about(), fresh_near),
                accept(far, &two, about(), || None, fresh_far),
            );
            let (mut near, Ok(Accepted::Linked(mut far))) = (near.unwrap(), far) else {
                panic!("seed {seed}: no link");
            };
            near.tell("said", &numbered(0)).unwrap();
            tokio::select! {
                end = near.next() => panic!("{end:?}"),
                heard = far.next() => assert!(heard.is_ok()),
            }
        };
        tokio::select! { () = talk => {}, () = run => panic!("the network ended") }

        let recorded = seen.lock().unwrap().clone();
        let (mut thief, far) = duplex(recorded.len());
        thief.write_all(&recorded).await.unwrap();
        let end = accept(far, &two, about(), || None, draw.fresh()).await;
        assert!(matches!(end, Err(End::Link(_))), "seed {seed}: {end:?}");
    }
}
