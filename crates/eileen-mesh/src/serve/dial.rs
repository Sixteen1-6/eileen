//! Dialling a home until it is there.

use std::collections::BTreeMap;
use std::future::{Future, pending};
use std::sync::PoisonError;
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::{sleep, timeout};

use super::Node;
use super::keep::Contact;
use super::net::Wire;
use super::several::Several;
use crate::conn::{Conn, End, OPEN_DEADLINE, Proved, prove};
use crate::link::LinkError;
use crate::node::TalkError;
use crate::redial::Redial;

/// How long after one try the next starts beside it, so that the best way wins where all work.
const STAGGER: Duration = Duration::from_millis(100);
/// The most addresses tried for one place, the best first.
const MAX_WAYS: usize = 8;

/// Dials a home at all its places at once, first after `wait` and then again and again, until it
/// greets at one of them. Never, for a computer that has no places.
///
/// `turn` is held while the home is greeted. To the home the newest connection is the one that
/// counts, so it must never get another while one is still greeting, and nothing should drop that
/// one lightly: the home may have let go of the one before already.
///
/// Every step has [`OPEN_DEADLINE`]: finding the addresses, opening a connection, the proof and the
/// greeting. The network can go at any of them, and one that waits for an answer that was lost must
/// not wait for longer once the network is back.
pub(super) async fn dial(
    node: &Node,
    contact: &Contact,
    turn: &Mutex<()>,
    wait: Duration,
) -> Conn<Wire> {
    sleep(wait).await;
    let dial = Dial { node, contact, turn, ends: std::sync::Mutex::default() };
    let mut places = Several::new();
    for (place, late) in contact.places().iter().zip(staggered()) {
        places.push((), dial.reach(place, late));
    }
    match places.next().await {
        Some(conn) => conn,
        None => pending().await,
    }
}

fn staggered() -> impl Iterator<Item = Duration> {
    (0..).map(|step| STAGGER.saturating_mul(step))
}

struct Dial<'a> {
    node: &'a Node,
    contact: &'a Contact,
    turn: &'a Mutex<()>,
    /// How the last try at each place ended.
    ends: std::sync::Mutex<BTreeMap<&'a str, End>>,
}

impl<'a> Dial<'a> {
    /// Dials one place until the home greets there. Each place waits on its own, so that a stranger
    /// at an address the home once had holds up nobody.
    async fn reach(&self, place: &'a str, late: Duration) -> Conn<Wire> {
        sleep(late).await;
        let mut redial = Redial::default();
        loop {
            let end = match self.once(place).await {
                Ok(conn) => return conn,
                Err(end) => end,
            };
            self.failed(place, end);
            sleep(redial.after(end, Duration::ZERO, self.node.jitter())).await;
        }
    }

    async fn once(&self, place: &str) -> Result<Conn<Wire>, End> {
        let proved = self.first(place).await?;
        let _turn = self.turn.lock().await;
        let roster = self.node.roster();
        let greets = timeout(OPEN_DEADLINE, proved.greet(&roster, self.node.about()));
        let conn = greets.await.unwrap_or(Err(TalkError::Late.into()))?;
        let met = self.node.met(conn.key(), conn.peer()).await;
        met.map_err(|_| TalkError::WrongMachine)?;
        Ok(conn)
    }

    /// The first way to `place` on which the home proves its key.
    async fn first(&self, place: &str) -> Result<Proved<Wire>, End> {
        let roster = self.node.roster();
        let mut tries = Several::new();
        for opened in ways(self.node, place).await {
            let (keys, fresh) = (roster.keys(), self.node.fresh()?);
            tries.push((), async move {
                let proves = prove(opened.await?, keys, self.contact.key(), fresh);
                timeout(OPEN_DEADLINE, proves).await.unwrap_or(Err(LinkError::Late.into()))
            });
        }
        first_of(tries).await
    }

    fn failed(&self, place: &'a str, end: End) {
        let mut ends = self.ends.lock().unwrap_or_else(PoisonError::into_inner);
        ends.insert(place, end);
        let end = telling(ends.values().copied());
        drop(ends);
        self.contact.failed(end);
    }
}

/// What opens each way to `place`, one a little after the other.
pub(super) async fn ways(
    node: &Node,
    place: &str,
) -> impl Iterator<Item = impl Future<Output = Result<Wire, End>> + Send + use<>> + use<> {
    let ways = timeout(OPEN_DEADLINE, node.network().ways(place)).await.unwrap_or_default();
    ways.into_iter().take(MAX_WAYS).zip(staggered()).map(|(way, late)| async move {
        sleep(late).await;
        timeout(OPEN_DEADLINE, way).await.unwrap_or(Err(End::Unreachable))
    })
}

/// What the first of `tries` gives that succeeds. The others are dropped.
pub(super) async fn first_of<T>(mut tries: Several<'_, (), Result<T, End>>) -> Result<T, End> {
    let mut ends = Vec::new();
    while let Some(tried) = tries.next().await {
        match tried {
            Ok(one) => return Ok(one),
            Err(end) => ends.push(end),
        }
    }
    Err(telling(ends))
}

/// The end to show of several: what somebody answered at one address says more than that nobody was
/// at another.
fn telling(ends: impl IntoIterator<Item = End>) -> End {
    ends.into_iter().find(|end| *end != End::Unreachable).unwrap_or(End::Unreachable)
}
