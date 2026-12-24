//! What goes over one connection, whichever computer dialled it and whichever gives the orders.

#[cfg(test)]
mod tests;

use std::future::pending;

use eileen_contracts::mesh::{AgentNews, name};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::broadcast::{Receiver, error::RecvError};
use tokio::time::{Instant, timeout};

use super::{LAST_NEWS_DEADLINE, NOT_ALLOWED};
use crate::conn::{Conn, End};
use crate::host::Host;
use crate::node::{Body, Heard, Refusal};
use crate::remote::Remote;

/// What this computer's home may ask of it, and what it hears.
struct Orders {
    host: Host,
    news: Receiver<AgentNews>,
}

/// A connection, and what goes over it.
pub(super) struct Link<S> {
    conn: Conn<S>,
    /// If the other computer gives this one orders.
    orders: Option<Orders>,
    /// The other computer, if it takes this one's.
    remote: Option<Remote>,
}

impl<S: AsyncRead + AsyncWrite> Link<S> {
    /// `host` settles what the other computer asks, if that one is this one's home; `remote` is
    /// that computer, if it takes this one's orders.
    pub(super) fn new(conn: Conn<S>, host: Option<&Host>, remote: Option<Remote>) -> Self {
        // From before the first request is settled, so that no entry falls between the two.
        let orders = host.map(|host| Orders { host: host.clone(), news: host.news() });
        if let (Some(remote), Some(peer)) = (&remote, conn.peer()) {
            remote.up(&peer.run);
        }
        Self { conn, orders, remote }
    }

    /// When the other computer was last heard.
    pub(super) fn heard_at(&self) -> Instant {
        self.conn.heard_at()
    }

    /// Runs the connection until it ends, or until the host has closed ([`End::HostClosed`]): then
    /// call [`Link::close`]. Dropping the future loses nothing: call it again.
    pub(super) async fn run(&mut self) -> End {
        let Self { conn, orders, remote } = self;
        loop {
            if let Some(remote) = remote {
                remote.make(conn);
            }
            let room = conn.has_room();
            let listen = async {
                // What waits for room must hear when there is some.
                if room { conn.next().await.map(Some) } else { conn.next_or_room().await }
            };
            let heard = tokio::select! {
                biased;
                heard = listen => heard,
                told = entry(orders.as_mut(), room) => match told {
                    Ok(told) if conn.tell(name::ENTRY, &told).is_ok() => continue,
                    Ok(_) => return End::Cut,
                    Err(end) => return end,
                },
                () = asked(remote.as_ref()), if room => continue,
            };
            match heard {
                Ok(Some(Heard::Ask { id, name, with })) => {
                    let answer = match orders {
                        Some(Orders { host, .. }) => host.ask(&name, with),
                        None => {
                            let why = "this computer takes no orders from yours";
                            Err(Refusal::new(NOT_ALLOWED, why))
                        }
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

/// An entry as the event's fields.
fn fields(news: &AgentNews) -> Option<Body> {
    match serde_json::to_value(news) {
        Ok(Value::Object(fields)) => Some(fields),
        Ok(_) | Err(_) => None,
    }
}

/// The next entry to tell, if there is `room` for it.
async fn entry(orders: Option<&mut Orders>, room: bool) -> Result<Body, End> {
    let Some(Orders { host, news }) = orders else { return pending().await };
    if !room {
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
