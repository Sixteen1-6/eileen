//! Dialling a home until it is there.

use std::future::pending;
use std::time::Duration;

use tokio::sync::Mutex;
use tokio::time::{sleep, timeout};

use super::Node;
use super::keep::Contact;
use super::net::Wire;
use super::several::Several;
use crate::conn::{Conn, End, OPEN_DEADLINE, Proved, prove};
use crate::node::TalkError;
use crate::redial::Redial;

/// How long after one try the next starts beside it, so that the best way wins where all work.
const STAGGER: Duration = Duration::from_millis(100);
/// The most addresses tried for one place.
const MAX_WAYS: usize = 4;

/// Dials a home at all its places at once, first after `wait` and then again and again, until it
/// greets at one of them. Never, for a computer that has no places.
pub(super) async fn dial(node: &Node, contact: &Contact, wait: Duration) -> Conn<Wire> {
    sleep(wait).await;
    let turn = Mutex::new(());
    let mut places = Several::new();
    for (place, late) in contact.places().iter().zip(staggered()) {
        places.push((), reach(node, contact, place, late, &turn));
    }
    match places.next().await {
        Some(conn) => conn,
        None => pending().await,
    }
}

fn staggered() -> impl Iterator<Item = Duration> {
    (0..).map(|step| STAGGER.saturating_mul(step))
}

/// Dials one place until the home greets there. Each place waits on its own, so that a stranger at
/// an address the home once had holds up nobody.
async fn reach(
    node: &Node,
    contact: &Contact,
    place: &str,
    late: Duration,
    turn: &Mutex<()>,
) -> Conn<Wire> {
    sleep(late).await;
    let mut redial = Redial::default();
    loop {
        let end = match once(node, contact, place, turn).await {
            Ok(conn) => return conn,
            Err(end) => end,
        };
        contact.failed(end);
        sleep(redial.after(end, node.jitter())).await;
    }
}

async fn once(
    node: &Node,
    contact: &Contact,
    place: &str,
    turn: &Mutex<()>,
) -> Result<Conn<Wire>, End> {
    let proved = first(node, contact, place).await?;
    // To the home the newest connection is the one that counts, so it must never get another while
    // one is still greeting.
    let _turn = turn.lock().await;
    let conn = proved.greet(&node.roster(), node.about()).await?;
    node.met(conn.key(), conn.peer()).await.map_err(|_| TalkError::WrongMachine)?;
    Ok(conn)
}

/// The first way to `place` on which the home proves its key.
async fn first(node: &Node, contact: &Contact, place: &str) -> Result<Proved<Wire>, End> {
    let roster = node.roster();
    let ways = timeout(OPEN_DEADLINE, node.network().ways(place)).await.unwrap_or_default();
    let mut tries = Several::new();
    for (way, late) in ways.into_iter().take(MAX_WAYS).zip(staggered()) {
        let (keys, fresh) = (roster.keys(), node.fresh()?);
        tries.push((), async move {
            sleep(late).await;
            let stream = timeout(OPEN_DEADLINE, way).await.unwrap_or(Err(End::Unreachable))?;
            prove(stream, keys, contact.key(), fresh).await
        });
    }
    let mut why = End::Unreachable;
    while let Some(tried) = tries.next().await {
        match tried {
            Ok(proved) => return Ok(proved),
            // What somebody answered at one address says more than that nobody was at another.
            Err(end) if why == End::Unreachable => why = end,
            Err(_) => {}
        }
    }
    Err(why)
}
