//! What goes over one connection, whichever computer dialled it and whichever gives the orders.

#[cfg(test)]
mod tests;

use std::future::pending;
use std::time::Duration;

use eileen_contracts::mesh::{AgentNews, ModeEnded, name};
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
    home: Option<MachineId>,
    news: Receiver<AgentNews>,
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
        let orders = host.map(|host| {
            if let Some(peer) = peer {
                host.greeted(peer);
            }
            let home = peer.map(|peer| peer.machine.clone());
            // From before the first request is settled, so that no entry falls between the two.
            Orders { host: host.clone(), home, news: host.news() }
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
                told = event(orders.as_mut(), quick) => match told {
                    Ok((name, told)) if conn.tell(name, &told).is_ok() => continue,
                    Ok(_) => return End::Cut,
                    Err(end) => return end,
                },
                () = asked(remote.as_ref()), if quick => continue,
            };
            match heard {
                Ok(Some(Heard::Ask { id, name, with })) => {
                    let answer = if let Some(Orders { host, home, .. }) = orders {
                        host.ask_by(home.as_ref(), &name, with)
                    } else {
                        Err(Refusal::new(NOT_ALLOWED, "this computer takes no orders from yours"))
                    };
                    // A connection that has ended says so when it is next listened to.
                    _ = conn.answer(id, answer);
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

/// The next event to tell, and its name. That a bypass mode has ended here goes ahead of what the
/// agents do, over a slow connection too.
async fn event(orders: Option<&mut Orders>, quick: bool) -> Result<(&'static str, Body), End> {
    let Some(Orders { host, home, news }) = orders else { return pending().await };
    let ended = async {
        match home {
            Some(home) => host.mode_ended(home).await,
            None => pending().await,
        }
    };
    tokio::select! {
        biased;
        bypass = ended => Ok((name::MODE_ENDED, fields(&ModeEnded { bypass }).ok_or(End::Cut)?)),
        entry = entry(host, news, quick) => Ok((name::ENTRY, entry?)),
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
