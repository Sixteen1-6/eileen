//! How a node reaches other computers and is reached: a small seam, so that another way of carrying
//! bytes (Eileen's relay, stage S4) or a network made up for a test takes the place of TCP.

use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs as _};
use std::pin::Pin;
use std::sync::Arc;

use eileen_rt::task::spawn_blocking;
use eileen_supervisor::ipc::accept_uninherited;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

use crate::conn::{End, tcp};

/// The most names looked up at once, each on a thread that others wait for too. While the network
/// is gone one lookup can take a minute, which nothing here can end earlier.
const MAX_LOOKUPS: usize = 8;

/// A connection, whatever carries its bytes.
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// A node's connection.
pub type Wire = Box<dyn Stream>;

/// What gives a `T` once it is polled for long enough.
pub type Later<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One way to a computer. Nothing is opened before it is polled.
pub type Way = Later<'static, Result<Wire, End>>;

/// How other computers are reached.
pub trait Network: Send + Sync {
    /// The ways to `place`, one of [`crate::roster::Paired::reach`], the best first. There can be
    /// several, since a name can stand for several addresses. The caller sets the deadlines.
    fn ways<'a>(&'a self, place: &'a str) -> Later<'a, Vec<Way>>;
}

/// Where other computers reach this one.
pub trait Listener: Send {
    /// The next connection, and the address it comes from. Dropping the future loses none.
    fn accept(&mut self) -> Later<'_, io::Result<(Wire, IpAddr)>>;
}

/// TCP, over whatever networks this computer is on.
#[derive(Debug)]
pub struct Tcp {
    lookups: Arc<Semaphore>,
}

impl Default for Tcp {
    fn default() -> Self {
        Self { lookups: Arc::new(Semaphore::new(MAX_LOOKUPS)) }
    }
}

impl Tcp {
    /// The addresses of the name in `place`, or none when nobody knows it. Names wait in turn, so
    /// the next one that can be looked up is the one that has waited longest.
    async fn look_up(&self, place: &str) -> Vec<SocketAddr> {
        let Ok(permit) = Arc::clone(&self.lookups).acquire_owned().await else { return Vec::new() };
        let place = place.to_owned();
        let found = spawn_blocking("mesh.lookup", move || {
            // Held until the system is done, however early the caller gave up.
            let _permit = permit;
            place.to_socket_addrs().map(Iterator::collect)
        });
        found.await.ok().and_then(Result::ok).unwrap_or_default()
    }
}

impl Network for Tcp {
    fn ways<'a>(&'a self, place: &'a str) -> Later<'a, Vec<Way>> {
        Box::pin(async move {
            let found = match place.parse() {
                Ok(address) => vec![address],
                Err(_) => self.look_up(place).await,
            };
            let way = |address| -> Way {
                Box::pin(async move {
                    let stream: Wire = Box::new(tcp(address).await?);
                    Ok(stream)
                })
            };
            found.into_iter().map(way).collect()
        })
    }
}

impl Listener for TcpListener {
    fn accept(&mut self) -> Later<'_, io::Result<(Wire, IpAddr)>> {
        Box::pin(async {
            // An agent that this computer starts meanwhile would else hold the connection open.
            let (stream, from) = accept_uninherited(|context| self.poll_accept(context)).await?;
            // As for a connection this computer opens. One that is gone already says so later.
            drop(stream.set_nodelay(true));
            let stream: Wire = Box::new(stream);
            Ok((stream, from.ip()))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use super::*;

    #[tokio::test]
    async fn names_wait_in_turn_to_be_looked_up() {
        let network = Tcp { lookups: Arc::new(Semaphore::new(1)) };
        assert_ne!(network.ways("localhost:1").await.len(), 0);
        let held = Arc::clone(&network.lookups).try_acquire_owned().unwrap();
        let mut waits = network.ways("localhost:1");
        let looks = timeout(Duration::ZERO, &mut waits).await;
        assert!(looks.is_err(), "another one is looked up");
        assert_eq!(network.ways("127.0.0.1:1").await.len(), 1, "there is nothing to look up");
        drop(held);
        assert_ne!(waits.await.len(), 0);
    }
}
