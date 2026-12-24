//! A link over a real connection (decision D96, BUILD.md section 6.13, stage S1): the only part
//! of the crate that reads a socket. The stream is any `AsyncRead + AsyncWrite`: TCP today
//! ([`tcp`]), Eileen's relay later, and an in-memory pipe in tests.
//!
//! - [`dial`] and [`accept`] bring a line up and greet, and give a [`Conn`], on which nodes talk.
//!   Whoever dials at several places at once takes the two steps apart: [`prove`] at each, and
//!   [`Proved::greet`] at the first that succeeds.
//! - [`dial_pairing`] and [`accept`] give a [`Meeting`], which waits for this side's person.
//!
//! Everything waits with a limit. A connection has [`crate::link::HANDSHAKE_DEADLINE`] to link and
//! [`crate::node::GREETING_DEADLINE`] to greet. After that a node with nothing to say sends
//! `{"event": "alive"}` every [`ALIVE_EVERY`], and one that is not heard for [`SILENT_AFTER`] is
//! gone ([`End::Silent`]): a computer that sleeps or loses its network sends no goodbye, and TCP
//! alone can take many minutes to notice. What waits to be sent is bounded too: requests and
//! events by [`MAX_UNSENT`], and answers by how many the other node may wait for ([`MAX_OPEN`]).
//!
//! After the greeting all sending happens inside [`Conn::next`], so call it in a loop. Dropping its future loses
//! nothing, so it can sit in a `select!`.
//!
//! # Prior art
//!
//! Read on 2026-12-23: Tailscale `control/controlbase/conn.go` (71dd0c8) and rust-libp2p
//! `transports/noise/src/io` (d1d9a59). Taken: the protocol under the stream is kept free of IO
//! (libp2p). Better here: silence ends a connection at this layer, so no caller can forget it, and
//! a goodbye is told apart from a cut, so that only a cut is dialled again soon
//! ([`crate::redial`]).

mod pipe;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout};

use self::pipe::Pipe;
use crate::link::{
    Event, Fingerprint, Fresh, Line, LinkError, MachineKeys, Offer, PairingCode, PublicKey,
    Purpose, SendError,
};
use crate::node::{About, AskError, Body, Heard, MAX_OPEN, Peer, Refusal, Talk, TalkError};
use crate::roster::{Paired, Roster};

/// How long a node may say nothing before it says that it is there.
pub const ALIVE_EVERY: Duration = Duration::from_secs(10);
/// How long a node is waited for: two of its signs may be lost or late.
pub const SILENT_AFTER: Duration = Duration::from_secs(30);
/// How long a TCP connection may take to open.
pub const OPEN_DEADLINE: Duration = Duration::from_secs(5);
/// How long a goodbye may take to leave.
pub const CLOSE_DEADLINE: Duration = Duration::from_secs(1);
/// The most bytes that wait to be sent: a few of the largest messages.
pub const MAX_UNSENT: usize = 4 * 1024 * 1024;

/// The event a node sends when it has nothing else to say.
const ALIVE: &str = "alive";

/// Why a connection ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum End {
    /// The other computer closed it on purpose.
    #[error("the other computer closed the connection")]
    Closed,
    /// It was cut, with no goodbye. Dial again.
    #[error("the connection was cut")]
    Cut,
    /// Nothing was heard for [`SILENT_AFTER`]. Dial again.
    #[error("the other computer went silent")]
    Silent,
    /// No connection opened: the computer is off, away or not listening.
    #[error("the other computer could not be reached")]
    Unreachable,
    /// It answered, then hung up before the link was up. It does not know this computer's key, or
    /// the code did not match; it does not say which.
    #[error("the other computer did not accept this one")]
    TurnedAway,
    /// The link refused it.
    #[error(transparent)]
    Link(#[from] LinkError),
    /// The nodes could not talk.
    #[error(transparent)]
    Talk(#[from] TalkError),
    /// A computer asked to pair, and this one offers no code now.
    #[error("no pairing is open on this computer")]
    NoOffer,
    /// One of the two people did not approve the pairing.
    #[error("the pairing was not approved")]
    Refused,
    /// This computer closes, and the other one was told all there is ([`crate::host::Host::close`]).
    /// Say goodbye with [`Conn::close`].
    #[error("this computer closed")]
    HostClosed,
}

/// Opens a TCP connection to another computer.
pub async fn tcp(address: SocketAddr) -> Result<TcpStream, End> {
    let opened = timeout(OPEN_DEADLINE, TcpStream::connect(address)).await;
    let stream = opened.ok().and_then(Result::ok).ok_or(End::Unreachable)?;
    // Messages are small and answered one by one, so none waits to be sent with the next.
    stream.set_nodelay(true).map_err(|_| End::Unreachable)?;
    Ok(stream)
}

/// Links with the paired computer that `peer` is pinned for, and greets it.
pub async fn dial<S: AsyncRead + AsyncWrite>(
    stream: S,
    roster: &Roster,
    peer: PublicKey,
    about: About,
    fresh: Fresh,
) -> Result<Conn<S>, End> {
    prove(stream, roster.keys(), peer, fresh).await?.greet(roster, about).await
}

/// Links with the paired computer that `peer` is pinned for, up to the proof that it is that one.
pub async fn prove<S: AsyncRead + AsyncWrite>(
    stream: S,
    keys: &MachineKeys,
    peer: PublicKey,
    fresh: Fresh,
) -> Result<Proved<S>, End> {
    let mut pipe = Pipe::new(stream);
    let (line, hello) = Line::dial_link(keys, peer, fresh, pipe.now());
    pipe.queue(&hello);
    up(pipe, line).await
}

/// Dials a computer to pair with it, with the code it shows.
pub async fn dial_pairing<S: AsyncRead + AsyncWrite>(
    stream: S,
    keys: &MachineKeys,
    code: PairingCode,
    expected: Option<Fingerprint>,
    fresh: Fresh,
) -> Result<Meeting<S>, End> {
    let mut pipe = Pipe::new(stream);
    let (line, hello) = Line::dial_pairing(keys, code, expected, fresh, pipe.now());
    pipe.queue(&hello);
    meet(pipe, line).await
}

/// What a computer that connected wants.
#[derive(Debug)]
pub enum Accepted<S> {
    /// A paired computer, linked and greeted.
    Linked(Box<Conn<S>>),
    /// A computer that holds the code. Show its fingerprint.
    Meeting(Box<Meeting<S>>),
}

/// Answers a connection. `offer` is called once, and only when it asks to pair: hand it
/// [`crate::link::Desk::take`].
pub async fn accept<S: AsyncRead + AsyncWrite>(
    stream: S,
    roster: &Roster,
    about: About,
    offer: impl FnOnce() -> Option<Offer>,
    fresh: Fresh,
) -> Result<Accepted<S>, End> {
    let mut pipe = Pipe::new(stream);
    let hello = pipe.hello().await?;
    let line = match hello.purpose() {
        Purpose::Link => {
            Line::accept_link(roster.keys(), &hello, &roster.pinned(), fresh, pipe.now())
        }
        Purpose::Pair => {
            let offer = offer().ok_or(End::NoOffer)?;
            Line::accept_pairing(roster.keys(), &hello, &offer, fresh, pipe.now())
        }
    };
    // Sent even when no version is shared, since it is what tells the dialer so.
    pipe.queue(&hello.answer());
    let line = match line {
        Ok(line) => line,
        Err(error) => {
            pipe.finish().await;
            return Err(error.into());
        }
    };
    match hello.purpose() {
        Purpose::Link => {
            let conn = up(pipe, line).await?.greet(roster, about).await?;
            Ok(Accepted::Linked(Box::new(conn)))
        }
        Purpose::Pair => Ok(Accepted::Meeting(Box::new(meet(pipe, line).await?))),
    }
}

async fn up<S: AsyncRead + AsyncWrite>(
    mut pipe: Pipe<S>,
    mut line: Line,
) -> Result<Proved<S>, End> {
    let mut events = VecDeque::new();
    loop {
        pipe.first(&mut line, &mut events).await?;
        match events.pop_front() {
            Some(Event::Up(key)) => return Ok(Proved { pipe, line, events, key }),
            Some(_) => return Err(LinkError::Protocol("an event before the link was up").into()),
            None => {}
        }
    }
}

/// A computer that proved its key and was not greeted. Whoever drops it was never there: the other
/// computer takes no connection for one before the greeting.
#[derive(Debug)]
pub struct Proved<S> {
    pipe: Pipe<S>,
    line: Line,
    events: VecDeque<Event>,
    key: PublicKey,
}

impl<S: AsyncRead + AsyncWrite> Proved<S> {
    /// Greets it, and waits for its greeting. `about.machine` and `about.expects` are taken from
    /// the roster.
    pub async fn greet(self, roster: &Roster, about: About) -> Result<Conn<S>, End> {
        let Self { mut pipe, mut line, events, key } = self;
        let expects = roster.find(key).and_then(Paired::machine).cloned();
        let about = About { machine: roster.machine().clone(), expects, ..about };
        let (talk, hello) = Talk::new(about, pipe.now());
        line.send(&hello, pipe.out()).map_err(|_| LinkError::Crypto)?;
        let mut conn = Conn { pipe, line, talk, key, peer: None, events, heard: VecDeque::new() };
        loop {
            if let Heard::Greeted(peer) = conn.hear().await? {
                conn.peer = Some(peer);
                // The other node may still wait for this one's greeting, and the caller may not
                // listen at once.
                conn.pipe.flush().await?;
                return Ok(conn);
            }
        }
    }
}

async fn meet<S: AsyncRead + AsyncWrite>(
    mut pipe: Pipe<S>,
    mut line: Line,
) -> Result<Meeting<S>, End> {
    let mut events = VecDeque::new();
    loop {
        pipe.first(&mut line, &mut events).await?;
        match events.pop_front() {
            Some(Event::Found { machine, expected }) => {
                return Ok(Meeting { pipe, line, events, machine, expected });
            }
            Some(_) => return Err(LinkError::Protocol("an event before the code matched").into()),
            None => {}
        }
    }
}

/// Two computers that hold the same code, waiting for their people.
#[derive(Debug)]
pub struct Meeting<S> {
    pipe: Pipe<S>,
    line: Line,
    events: VecDeque<Event>,
    machine: PublicKey,
    expected: bool,
}

impl<S: AsyncRead + AsyncWrite> Meeting<S> {
    /// The other computer's key. Show its fingerprint; pin nothing yet.
    #[must_use]
    pub const fn machine(&self) -> PublicKey {
        self.machine
    }

    /// Whether its fingerprint was the one the QR code named.
    #[must_use]
    pub const fn expected(&self) -> bool {
        self.expected
    }

    /// Waits for this side's person, whose answer is `approved`, and for the other side's. Gives
    /// the key to pin once both approved.
    pub async fn settle(mut self, approved: impl Future<Output = bool>) -> Result<PublicKey, End> {
        let mut approved = std::pin::pin!(approved);
        let mut asked = false;
        loop {
            match self.events.pop_front() {
                Some(Event::Paired(key)) => {
                    // The other end pairs only once this approval reaches it.
                    self.pipe.finish().await;
                    return Ok(key);
                }
                Some(Event::Closed) => return Err(End::Refused),
                Some(_) => return Err(LinkError::Protocol("an event before the pairing").into()),
                None => {}
            }
            let yes = tokio::select! {
                stepped = self.pipe.step(&mut self.line, None, &mut self.events) => {
                    stepped?;
                    continue;
                }
                yes = &mut approved, if !asked => yes,
            };
            asked = true;
            if !yes {
                self.line.close(self.pipe.out());
                self.pipe.finish().await;
                return Err(End::Refused);
            }
            let event = self.line.approve(self.pipe.out()).map_err(|_| LinkError::Crypto)?;
            self.events.extend(event);
        }
    }
}

/// Why nothing was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ConnError {
    /// The message was refused.
    #[error(transparent)]
    Ask(#[from] AskError),
    /// [`MAX_UNSENT`] bytes wait already: the other computer reads too slowly. Try again later.
    #[error("too much is waiting to be sent")]
    Busy,
    /// The connection has ended.
    #[error("the connection has ended")]
    Ended,
}

/// Two nodes that talk.
pub struct Conn<S> {
    pipe: Pipe<S>,
    line: Line,
    talk: Talk,
    key: PublicKey,
    peer: Option<Peer>,
    events: VecDeque<Event>,
    heard: VecDeque<Heard>,
}

/// Shows nothing that was said.
impl<S> fmt::Debug for Conn<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shown = f.debug_struct("Conn");
        shown.field("key", &self.key).field("peer", &self.peer).finish_non_exhaustive()
    }
}

impl<S: AsyncRead + AsyncWrite> Conn<S> {
    /// The pinned key this connection was made with. Give it with the peer's id to
    /// [`Roster::met`].
    #[must_use]
    pub const fn key(&self) -> PublicKey {
        self.key
    }

    /// What the other node said of itself.
    #[must_use]
    pub const fn peer(&self) -> Option<&Peer> {
        self.peer.as_ref()
    }

    /// When the other node was last heard. Once that is longer ago than its signs of life are apart,
    /// the connection may be dead: a caller that can dial another does so, and keeps this one
    /// until then.
    #[must_use]
    pub fn heard_at(&self) -> Instant {
        self.pipe.heard_at_instant()
    }

    /// Sends what waits and gives the next thing heard. An error ends the connection; then call
    /// [`Conn::unanswered`].
    pub async fn next(&mut self) -> Result<Heard, End> {
        loop {
            let heard = self.hear().await?;
            if !matches!(&heard, Heard::Event { name, .. } if name == ALIVE) {
                return Ok(heard);
            }
        }
    }

    /// Sends what waits until [`Conn::has_room`], and then gives `None`. Whatever is heard
    /// meanwhile comes first, as from [`Conn::next`].
    pub async fn next_or_room(&mut self) -> Result<Option<Heard>, End> {
        loop {
            match self.heard.pop_front() {
                Some(Heard::Event { name, .. }) if name == ALIVE => {}
                Some(heard) => return Ok(Some(heard)),
                None if self.has_room() => return Ok(None),
                None => self.turn().await?,
            }
        }
    }

    async fn hear(&mut self) -> Result<Heard, End> {
        loop {
            if let Some(heard) = self.heard.pop_front() {
                return Ok(heard);
            }
            self.turn().await?;
        }
    }

    /// Takes what has come in, or waits once for more to come, to leave or to be due. Call it
    /// with nothing heard left over.
    async fn turn(&mut self) -> Result<(), End> {
        // A request is open until its answer has left, and no node may have more of them open.
        if self.pipe.owed() > MAX_OPEN {
            let why = "requests from a node that reads no answers";
            return Err(LinkError::Protocol(why).into());
        }
        while let Some(event) = self.events.pop_front() {
            match event {
                Event::Message(message) => {
                    let mut out = Vec::new();
                    self.heard.extend(self.talk.receive(&message, &mut out)?);
                    for refusal in out {
                        self.send(&refusal)?;
                        self.pipe.answers();
                    }
                }
                Event::Closed if self.heard.is_empty() => return Err(End::Closed),
                Event::Closed => {
                    // What came before the goodbye is heard before it.
                    self.events.push_front(Event::Closed);
                    return Ok(());
                }
                Event::Found { .. } | Event::Paired(_) | Event::Up(_) => {
                    return Err(LinkError::Protocol("a link that came up twice").into());
                }
            }
        }
        let now = self.pipe.now();
        if self.heard.is_empty() {
            self.heard.extend(self.talk.tick(now)?);
        }
        if !self.heard.is_empty() {
            return Ok(());
        }
        let silent = self.pipe.heard_at().saturating_add(SILENT_AFTER);
        if now >= silent {
            return Err(End::Silent);
        }
        let alive = self.pipe.queued_at().saturating_add(ALIVE_EVERY);
        // Before the greeting there is nobody to tell.
        let alive = self.peer.is_some().then_some(alive);
        if alive.is_some_and(|at| now >= at)
            && let Ok(message) = self.talk.tell(ALIVE, &Body::new())
        {
            return self.send(&message);
        }
        let until = [Some(silent), alive, self.talk.deadline()].into_iter().flatten().min();
        self.pipe.step(&mut self.line, until, &mut self.events).await
    }

    fn send(&mut self, message: &[u8]) -> Result<(), End> {
        self.line.send(message, self.pipe.out()).map_err(|error| match error {
            SendError::Crypto => LinkError::Crypto.into(),
            SendError::NotUp | SendError::NothingToApprove | SendError::TooLarge(_) => {
                End::Link(LinkError::Ended)
            }
        })
    }

    /// Whether a request or an event would be taken now. When it is not, wait for
    /// [`Conn::next_or_room`].
    #[must_use]
    pub const fn has_room(&self) -> bool {
        self.room().is_ok()
    }

    /// Whether there is room for one more message.
    const fn room(&self) -> Result<(), ConnError> {
        if self.line.ended() {
            return Err(ConnError::Ended);
        }
        if self.pipe.unsent() >= MAX_UNSENT { Err(ConnError::Busy) } else { Ok(()) }
    }

    /// Makes a request, and gives its id. The answer comes from [`Conn::next`].
    pub fn ask(&mut self, name: &str, with: &Body) -> Result<u64, ConnError> {
        self.room()?;
        let (id, message) = self.talk.ask(name, with, self.pipe.now())?;
        self.send(&message).map_err(|_| ConnError::Ended)?;
        Ok(id)
    }

    /// Tells the other node that something happened.
    pub fn tell(&mut self, name: &str, with: &Body) -> Result<(), ConnError> {
        self.room()?;
        let message = self.talk.tell(name, with)?;
        self.send(&message).map_err(|_| ConnError::Ended)
    }

    /// Settles the other node's request `id`. An id that is not open is passed over. It is sent
    /// even past [`MAX_UNSENT`], since the other node waits for it. One that asks on and does not
    /// read its answers is cut off once more than [`MAX_OPEN`] wait.
    pub fn answer(&mut self, id: u64, answer: Result<Body, Refusal>) -> Result<(), ConnError> {
        if let Some(message) = self.talk.answer(id, answer) {
            self.send(&message).map_err(|_| ConnError::Ended)?;
            self.pipe.answers();
        }
        Ok(())
    }

    /// Once the connection ended, the requests that got no answer. The other node may still have
    /// carried them out.
    pub fn unanswered(&mut self) -> Vec<u64> {
        self.talk.end()
    }

    /// Says goodbye, after what still waits to be sent, for at most [`CLOSE_DEADLINE`].
    pub async fn close(mut self) {
        self.line.close(self.pipe.out());
        self.pipe.finish().await;
    }
}
