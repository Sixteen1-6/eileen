//! What goes over one connection, whichever computer dialled it and whichever gives the orders.

#[cfg(test)]
mod tests;

use std::future::pending;

use eileen_contracts::mesh::{AgentNews, name};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::broadcast::{Receiver, error::RecvError};
use tokio::time::Instant;

use super::NOT_ALLOWED;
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
        if let Some(remote) = &remote {
            remote.up();
        }
        Self { conn, orders, remote }
    }

    /// When the other computer was last heard.
    pub(super) fn heard_at(&self) -> Instant {
        self.conn.heard_at()
    }

    /// Runs the connection until it ends, or until the host has closed and the other computer was
    /// told how each agent ended. Dropping the future loses nothing: call it again.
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
                told = entry(orders.as_mut()), if room => match told {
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

    /// Tells the other computer what happened here last, and says goodbye.
    pub(super) async fn close(mut self) {
        if let Some(Orders { news, .. }) = &mut self.orders {
            while let Ok(news) = news.try_recv() {
                if fields(&news).is_none_or(|news| self.conn.tell(name::ENTRY, &news).is_err()) {
                    break;
                }
            }
        }
        self.conn.close().await;
    }
}

/// An entry as the event's fields.
fn fields(news: &AgentNews) -> Option<Body> {
    match serde_json::to_value(news) {
        Ok(Value::Object(fields)) => Some(fields),
        Ok(_) | Err(_) => None,
    }
}

/// The next entry to tell.
async fn entry(orders: Option<&mut Orders>) -> Result<Body, End> {
    let Some(Orders { news, .. }) = orders else { return pending().await };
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
