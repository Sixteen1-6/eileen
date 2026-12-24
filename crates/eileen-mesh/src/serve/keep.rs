//! One paired computer: what this node knows of it, and the task that keeps the connection to it.

use std::future::pending;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use eileen_contracts::ids::WallTime;
use eileen_rt::channel::Receiver;
use tokio::sync::broadcast;
use tokio::time::{Instant, sleep_until};

use super::Node;
use super::dial::dial;
use super::link::Link;
use super::net::Wire;
use crate::backend::{Happened, MeshEvent, Reach};
use crate::conn::{ALIVE_EVERY, Conn, End};
use crate::link::PublicKey;
use crate::node::{MachineId, Peer};
use crate::plain::one_line;
use crate::redial::Redial;
use crate::remote::{AWAY_DEADLINE, Remote};
use crate::roster::Paired;

/// How long a connection may be quiet until its computer is dialled again beside it. A sign of life
/// is late by then: whoever took the network away may have given it back with another address.
pub(super) const DOUBT_AFTER: Duration = ALIVE_EVERY.saturating_add(Duration::from_secs(2));
/// How often a connection in doubt is looked at, since it may only have been slow.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How long a connection must last until its end counts as a first failure again. Two copies of one
/// computer, which take the connection from each other, would else do so several times a second.
const STEADY_AFTER: Duration = Duration::from_secs(10);

/// This node's side of a paired computer, for as long as that one is paired as it is.
pub(super) struct Contact {
    key: PublicKey,
    /// Whether it gives this computer orders.
    home: bool,
    places: Vec<String>,
    events: broadcast::Sender<MeshEvent>,
    met: OnceLock<Met>,
    reach: Mutex<Reach>,
}

/// What is known of a computer once it has greeted.
struct Met {
    machine: MachineId,
    /// Unless it gives the orders.
    remote: Option<Remote>,
}

impl Contact {
    pub(super) fn new(
        key: PublicKey,
        paired: &Paired,
        events: broadcast::Sender<MeshEvent>,
    ) -> Self {
        Self {
            key,
            home: paired.home(),
            places: paired.reach().to_vec(),
            events,
            met: OnceLock::new(),
            reach: Mutex::new(Reach::Away { since: None, why: None }),
        }
    }

    pub(super) const fn key(&self) -> PublicKey {
        self.key
    }

    pub(super) fn places(&self) -> &[String] {
        &self.places
    }

    /// Whether the computer is still paired as it was.
    pub(super) fn fits(&self, paired: &Paired) -> bool {
        self.home == paired.home() && self.places == paired.reach()
    }

    /// The computer greeted as `machine`, now or at an earlier time.
    pub(super) fn is(&self, machine: &MachineId) {
        self.met.get_or_init(|| Met {
            machine: machine.clone(),
            remote: (!self.home).then(|| Remote::new(machine.clone(), self.events.clone())),
        });
    }

    /// The computer, if it takes this one's orders and has greeted.
    pub(super) fn remote(&self) -> Option<&Remote> {
        self.met.get().and_then(|met| met.remote.as_ref())
    }

    pub(super) fn reach(&self) -> MutexGuard<'_, Reach> {
        self.reach.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A dial came to nothing.
    pub(super) fn failed(&self, end: End) {
        tracing::debug!(why = %end, "a paired computer was dialled and is not there");
        if let Reach::Away { why, .. } = &mut *self.reach() {
            *why = Some(end.to_string());
        }
    }

    /// A connection to it is there, the first or one in the place of another.
    fn up(&self, peer: Option<&Peer>, now: WallTime) {
        let release = peer.map(|peer| one_line(&peer.release)).unwrap_or_default();
        let mut reach = self.reach();
        let before = match &*reach {
            Reach::Up { since, .. } => Some(*since),
            Reach::Away { .. } => None,
        };
        *reach = Reach::Up { since: before.unwrap_or(now), release };
        drop(reach);
        if before.is_none() {
            self.tell(Happened::Up);
        }
    }

    /// There is no connection to it. Whoever asks something of it waits up to `wait` for another.
    fn away(&self, why: &str, wait: Duration, now: WallTime) {
        if let Some(remote) = self.remote() {
            remote.away(why, wait);
        }
        let mut reach = self.reach();
        if matches!(*reach, Reach::Up { .. }) {
            *reach = Reach::Away { since: Some(now), why: Some(why.to_owned()) };
            drop(reach);
            self.tell(Happened::Away);
        }
    }

    /// This computer leaves it for good.
    pub(super) fn leave(&self, now: WallTime) {
        self.away("this computer has left it", Duration::ZERO, now);
    }

    fn tell(&self, what: Happened) {
        let Some(Met { machine, .. }) = self.met.get() else { return };
        tracing::info!(%machine, ?what, "a paired computer");
        // Nobody may listen.
        let _unheard = self.events.send(MeshEvent { machine: machine.clone(), what });
    }
}

enum Next {
    /// A new connection, which has greeted.
    Up(Conn<Wire>),
    Ended(End),
    /// This node ends, or the computer is no longer paired as it was.
    Leave,
}

/// Keeps the connection to a paired computer until `newer` closes, which brings the connections
/// that the computer opened. A home is dialled. The newest connection is the one that counts.
pub(super) async fn keep(node: Node, contact: Arc<Contact>, mut newer: Receiver<Conn<Wire>>) {
    let mut link: Option<Link<Wire>> = None;
    let mut dialled = None;
    let mut redial = Redial::default();
    let mut up_at = Instant::now();
    loop {
        let now = Instant::now();
        let mut look = link.as_ref().map_or(now, |link| link.heard_at() + DOUBT_AFTER);
        if look > now {
            // The connection is well after all, and another would only take its place.
            dialled = None;
        } else {
            look = now + LOOK_EVERY;
            dialled.get_or_insert_with(|| Box::pin(dial(&node, &contact, Duration::ZERO)));
        }
        let next = tokio::select! {
            biased;
            conn = newer.recv() => conn.map_or(Next::Leave, Next::Up),
            conn = async { match &mut dialled {
                Some(dialled) => dialled.await,
                None => pending().await,
            } } => Next::Up(conn),
            end = async { match &mut link {
                Some(link) => link.run().await,
                None => pending().await,
            } } => Next::Ended(end),
            () = sleep_until(look), if link.is_some() => continue,
        };
        match next {
            Next::Up(conn) => {
                dialled = None;
                if link.is_none() {
                    up_at = Instant::now();
                }
                let host = contact.home.then(|| node.host());
                contact.up(conn.peer(), node.now());
                // The one before is cut, not told goodbye: if the other computer knows nothing of
                // this one, it dials again at once.
                link = Some(Link::new(conn, host, contact.remote().cloned()));
            }
            // This computer closes, and its home was told everything.
            Next::Ended(End::HostClosed) | Next::Leave => {
                contact.leave(node.now());
                if let Some(link) = link.take() {
                    link.close().await;
                }
                return;
            }
            Next::Ended(end) => {
                link = None;
                contact.away(&end.to_string(), AWAY_DEADLINE, node.now());
                if up_at.elapsed() >= STEADY_AFTER {
                    redial.up();
                }
                let wait = redial.after(end, node.jitter());
                dialled.get_or_insert_with(|| Box::pin(dial(&node, &contact, wait)));
            }
        }
    }
}
