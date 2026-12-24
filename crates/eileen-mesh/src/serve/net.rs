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

/// The most names looked up at once. While the network is gone one lookup can take a minute, which
/// nothing here can end earlier.
const MAX_LOOKUPS: usize = 8;

/// A connection, whatever carries its bytes.
pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}

impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// A node's connection.
pub type Wire = Box<dyn Stream>;

/// One way to a computer. Nothing is opened before it is polled.
pub type Way = Pin<Box<dyn Future<Output = Result<Wire, End>> + Send>>;

/// How other computers are reached.
pub trait Network: Send + Sync {
    /// The ways to `place`, one of [`crate::roster::Paired::reach`], the best first. There can be
    /// several, since a name can stand for several addresses. The caller sets the deadlines.
    fn ways<'a>(&'a self, place: &'a str) -> Pin<Box<dyn Future<Output = Vec<Way>> + Send + 'a>>;
}

/// Where other computers reach this one.
pub trait Listener: Send {
    /// The next connection, and the address it comes from. Dropping the future loses none.
    fn accept(&mut self) -> Pin<Box<dyn Future<Output = io::Result<(Wire, IpAddr)>> + Send + '_>>;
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
    /// The addresses of the name in `place`. None when nobody knows it, or too many are looked up.
    async fn look_up(&self, place: &str) -> Vec<SocketAddr> {
        let Ok(permit) = Arc::clone(&self.lookups).try_acquire_owned() else { return Vec::new() };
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
    fn ways<'a>(&'a self, place: &'a str) -> Pin<Box<dyn Future<Output = Vec<Way>> + Send + 'a>> {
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
    fn accept(&mut self) -> Pin<Box<dyn Future<Output = io::Result<(Wire, IpAddr)>> + Send + '_>> {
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
