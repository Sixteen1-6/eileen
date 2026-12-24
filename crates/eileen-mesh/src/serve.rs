//! What runs over the connections between a person's computers (decision D96, BUILD.md section
//! 6.13, stage S2). [`talk`] is the one loop of a connection, whichever computer dialled it and
//! whichever gives the orders.
//!
//! - **Only a home gives orders.** A computer that is not this one's home is given no [`Host`], and
//!   is refused ([`NOT_ALLOWED`]) whatever it asks.
//! - **Orders come first.** What the other computer asks is settled before it is told more news, so
//!   an agent that never stops writing can still be stopped.
//! - A home that reads too slowly for what happens is cut off ([`End::Cut`]), since it would not
//!   see the last entries missing. It dials again and reads on from the last it has.
//! - A home that has read all it missed hears how each agent ended, and then goodbye, before a
//!   computer that closes lets it go ([`End::HostClosed`]), if it takes that in within
//!   [`LAST_NEWS_DEADLINE`]. One that is still reading is refused the rest ([`Host::close`]).

#[cfg(test)]
mod tests;

use std::future::pending;
use std::time::Duration;

use eileen_contracts::mesh::{AgentNews, name};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::sleep;

use crate::conn::{Conn, End};
use crate::host::Host;
use crate::node::{Body, Heard, Refusal};
use crate::remote::Remote;

/// Refused: the asking computer is not one this computer takes orders from.
pub const NOT_ALLOWED: &str = "not_allowed";
/// How long a home has to take in what it was not told yet, once this computer's host has closed.
pub const LAST_NEWS_DEADLINE: Duration = Duration::from_secs(5);

/// Runs a connection until it ends, or until `host` has closed and the other computer was told how
/// each agent ended. `host` settles what the other computer asks, if that one is this one's home;
/// `remote` is that computer, if it takes this one's orders. Without a `host` it does not end when
/// this computer closes.
///
/// Run one connection to a computer at a time, and run it to its end: only there does `remote` hear
/// that the computer is away. If this is dropped before, whoever asks something of the computer
/// waits for all of [`crate::remote::CARRY_DEADLINE`].
pub async fn talk<S: AsyncRead + AsyncWrite>(
    conn: &mut Conn<S>,
    host: Option<&Host>,
    remote: Option<&Remote>,
) -> End {
    if let (Some(remote), Some(peer)) = (remote, conn.peer()) {
        remote.up(&peer.run);
    }
    let late = async {
        match host {
            Some(host) => host.closed().await,
            None => pending().await,
        }
        sleep(LAST_NEWS_DEADLINE).await;
    };
    let end = tokio::select! {
        end = run(conn, host, remote) => end,
        () = late => End::HostClosed,
    };
    if let Some(remote) = remote {
        remote.away(&end.to_string());
    }
    end
}

async fn run<S: AsyncRead + AsyncWrite>(
    conn: &mut Conn<S>,
    host: Option<&Host>,
    remote: Option<&Remote>,
) -> End {
    // From before the first request is settled, so that no entry falls between the two.
    let mut news = host.map(Host::news);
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
            told = entry(news.as_mut()), if quick => match told {
                Ok(told) if conn.tell(name::ENTRY, &told).is_ok() => continue,
                Err(End::HostClosed) => {
                    // The last of it has to arrive, for which `talk` gives it time.
                    conn.leave().await;
                    return End::HostClosed;
                }
                Ok(_) => return End::Cut,
                Err(end) => return end,
            },
            () = asked(remote), if quick => continue,
        };
        match heard {
            Ok(Some(Heard::Ask { id, name, with })) => {
                let answer = match host {
                    Some(host) => host.ask(&name, with),
                    None => {
                        Err(Refusal::new(NOT_ALLOWED, "this computer takes no orders from yours"))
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

/// The next entry to tell, as the event's fields.
async fn entry(news: Option<&mut broadcast::Receiver<AgentNews>>) -> Result<Body, End> {
    let Some(news) = news else { return pending().await };
    match news.recv().await.map(serde_json::to_value) {
        Ok(Ok(Value::Object(entry))) => Ok(entry),
        Err(RecvError::Closed) => Err(End::HostClosed),
        // Some were missed.
        Ok(_) | Err(RecvError::Lagged(_)) => Err(End::Cut),
    }
}

async fn asked(remote: Option<&Remote>) {
    match remote {
        Some(remote) => remote.asked().await,
        None => pending().await,
    }
}
