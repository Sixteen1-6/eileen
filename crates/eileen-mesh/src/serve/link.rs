//! What goes over one connection, whichever computer dialled it and whichever gives the orders.

#[cfg(test)]
mod tests;

use std::future::pending;
use std::time::Duration;

use eileen_contracts::mesh::{AgentNews, ModeEnded, ModeNow, name};
use serde::Serialize;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::broadcast::{Receiver, error::RecvError};
use tokio::time::timeout;

use super::{LAST_NEWS_DEADLINE, NOT_ALLOWED};
use crate::conn::{Conn, End};
use crate::host::Host;
use crate::node::{Body, Heard, MachineId, Refusal};
use crate::remote::Remote;

/// What this computer's home may ask of it, and what it hears.
struct Orders {
    host: Host,
    /// The home, by the id of its greeting.
    home: MachineId,
    news: Receiver<AgentNews>,
    /// What it said last of the bypass mode, by the request's id. The answer waits until whoever
    /// sits here can read all of it.
    mode: Option<u64>,
}

/// What a home hears without asking for it now.
#[derive(Debug, PartialEq)]
enum Told {
    /// Something happened.
    Event(&'static str, Body),
    /// The answer that waited.
    Answer(u64, Body),
}

/// A connection, and what goes over it. Only one to a computer runs at a time ([`super::keep`]),
/// since an answer over another would be taken for an answer over this one.
pub(super) struct Link<S> {
    conn: Conn<S>,
    /// If the other computer gives this one orders.
    orders: Option<Orders>,
    /// The other computer, if it takes this one's.
    remote: Option<Remote>,
}

impl<S: AsyncRead + AsyncWrite> Link<S> {
    /// `host` settles what the other computer asks, if that one is this one's home; `remote` is
    /// that computer, if it takes this one's orders. Tell it with [`Remote::away`] when this
    /// connection is gone and no other took its place: until then requests wait for it.
    pub(super) fn new(conn: Conn<S>, host: Option<&Host>, remote: Option<Remote>) -> Self {
        let peer = conn.peer();
        let orders = host.zip(peer).map(|(host, peer)| {
            host.greeted(peer);
            let (host, home) = (host.clone(), peer.machine.clone());
            // From before the first request is settled, so that no entry falls between the two.
            let news = host.news();
            Orders { host, home, news, mode: None }
        });
        if let (Some(remote), Some(peer)) = (&remote, peer) {
            remote.up(&peer.run);
        }
        Self { conn, orders, remote }
    }

    /// How long the other computer has not been heard, also while this one slept.
    pub(super) fn quiet(&mut self) -> Duration {
        self.conn.quiet()
    }

    /// Runs the connection until it ends, or until the host has closed ([`End::HostClosed`]): then
    /// call [`Link::close`]. Dropping the future loses nothing: call it again.
    pub(super) async fn run(&mut self) -> End {
        let Self { conn, orders, remote } = self;
        loop {
            if let Some(remote) = remote {
                remote.make(conn);
            }
            let quick = conn.is_quick();
            let listen = async {
                // What waits for its turn must hear when it has come.
                if quick { conn.next().await.map(Some) } else { conn.next_or_quick().await }
            };
            let heard = tokio::select! {
                biased;
                heard = listen => heard,
                told = tells(orders.as_mut(), quick) => match told {
                    Ok(Told::Event(name, told)) if conn.tell(name, &told).is_ok() => continue,
                    Ok(Told::Event(..)) => return End::Cut,
                    Ok(Told::Answer(id, answer)) => {
                        // A connection that has ended says so when it is next listened to.
                        _ = conn.answer(id, Ok(answer));
                        continue;
                    }
                    Err(end) => return end,
                },
                () = asked(remote.as_ref()), if quick => continue,
            };
            match heard {
                Ok(Some(Heard::Ask { id, name, with })) => {
                    let answer = if let Some(Orders { host, home, .. }) = orders {
                        host.ask_by(Some(home), &name, with)
                    } else {
                        Err(Refusal::new(NOT_ALLOWED, "this computer takes no orders from yours"))
                    };
                    let waits = orders.as_mut().filter(|_| name == name::MODE && answer.is_ok());
                    // The one before it is answered now. Its home has given it up, and counts it as
                    // open until then.
                    let id = waits.map_or(Some(id), |orders| orders.mode.replace(id));
                    if let Some(id) = id {
                        // A connection that has ended says so when it is next listened to.
                        _ = conn.answer(id, answer);
                    }
                }
                Ok(Some(
                    heard @ (Heard::Greeted(_)
                    | Heard::Answer { .. }
                    | Heard::Expired(_)
                    | Heard::Event { .. }),
                )) => {
                    if let Some(remote) = remote {
                        remote.heard(heard);
                    }
                }
                Ok(None) => {}
                Err(end) => return end,
            }
        }
    }

    /// Says goodbye, and hears nothing more. If the host has closed, the other computer is told
    /// first how each agent ended, and all of it takes at most [`LAST_NEWS_DEADLINE`].
    pub(super) async fn close(self) {
        let Self { mut conn, orders, .. } = self;
        let Some(Orders { mut news, .. }) = orders.filter(|orders| orders.news.is_closed()) else {
            return conn.close().await;
        };
        let last = async {
            if tell_rest(&mut conn, &mut news).await.is_ok() {
                conn.leave().await;
            }
        };
        drop(timeout(LAST_NEWS_DEADLINE, last).await);
    }
}

/// Tells all that waits. What the other computer says meanwhile counts for nothing.
async fn tell_rest<S: AsyncRead + AsyncWrite>(
    conn: &mut Conn<S>,
    news: &mut Receiver<AgentNews>,
) -> Result<(), End> {
    while let Ok(news) = news.try_recv() {
        let news = fields(&news).ok_or(End::Cut)?;
        while conn.next_or_room().await?.is_some() {}
        conn.tell(name::ENTRY, &news).map_err(|_| End::Cut)?;
    }
    Ok(())
}

/// What is told, as the event's fields.
fn fields(told: &impl Serialize) -> Option<Body> {
    match serde_json::to_value(told) {
        Ok(Value::Object(fields)) => Some(fields),
        Ok(_) | Err(_) => None,
    }
}

/// The next thing to tell. What there is of the bypass mode goes ahead of what the agents do, over
/// a slow connection too.
async fn tells(orders: Option<&mut Orders>, quick: bool) -> Result<Told, End> {
    let Some(Orders { host, home, news, mode }) = orders else { return pending().await };
    let asked = *mode;
    let shown = async {
        match asked {
            Some(id) => (id, host.mode_shown(home).await),
            None => pending().await,
        }
    };
    tokio::select! {
        biased;
        bypass = host.mode_ended(home) => {
            let ended = fields(&ModeEnded { bypass }).ok_or(End::Cut)?;
            Ok(Told::Event(name::MODE_ENDED, ended))
        }
        (id, bypass) = shown => {
            *mode = None;
            Ok(Told::Answer(id, fields(&ModeNow { bypass }).ok_or(End::Cut)?))
        }
        entry = entry(host, news, quick) => Ok(Told::Event(name::ENTRY, entry?)),
    }
}

/// The next entry to tell, if the connection is `quick` enough for one.
async fn entry(host: &Host, news: &mut Receiver<AgentNews>, quick: bool) -> Result<Body, End> {
    if !quick {
        // A home that does not read must not keep this computer from closing.
        host.closed().await;
        return Err(End::HostClosed);
    }
    match news.recv().await {
        Ok(news) => fields(&news).ok_or(End::Cut),
        Err(RecvError::Closed) => Err(End::HostClosed),
        // The home reads too slowly, and would not see that some are missing.
        Err(RecvError::Lagged(_)) => Err(End::Cut),
    }
}

async fn asked(remote: Option<&Remote>) {
    match remote {
        Some(remote) => remote.asked().await,
        None => pending().await,
    }
}
