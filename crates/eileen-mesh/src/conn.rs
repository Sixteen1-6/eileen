//! A link over a real connection (decision D96, BUILD.md section 6.13, stage S1): the only part
//! of the crate that reads a socket. The stream is any `AsyncRead + AsyncWrite`: TCP today
//! ([`tcp`]), Eileen's relay later, and an in-memory pipe in tests.
//!
//! - [`dial`] and [`accept`] bring a line up and greet, and give a [`Conn`], on which nodes talk.
//!   Whoever dials at several places at once takes the two steps apart: [`prove`] at each, and
//!   [`Proved::greet`] at the first that succeeds.
//! - [`dial_pairing`] and [`accept`] give a [`Meeting`], which waits for both people.
//!
//! Everything waits with a limit. A connection has [`crate::link::HANDSHAKE_DEADLINE`] to link and
//! [`crate::node::GREETING_DEADLINE`] to greet. What waits to be sent is bounded too: requests and
//! events by [`MAX_UNSENT`], and answers by how many the other node may wait for ([`MAX_OPEN`]).
//!
//! # Signs of life
//!
//! A computer that sleeps or loses its network sends no goodbye, and TCP alone can take many
//! minutes to notice. So each end gives a sign every [`SIGN_EVERY`], whatever else it says, and
//! one of which nothing is heard for [`SILENT_AFTER`] is gone ([`End::Silent`]). Only a record
//! that opens counts, since anybody on the path can send bytes.
//!
//! Nobody on the path can read or change an order, but whoever carries it could deliver it
//! hours late, when it is wanted no more. So a sign also says which of the other end's signs
//! came, and once one was not confirmed for [`HELD_AFTER`], both ends give up ([`End::Held`]).
//! Records only open in order, so an order is never carried out much later than that after it was
//! sent.
//!
//! After the greeting all sending happens inside [`Conn::next`], so call it in a loop. Dropping
//! its future loses nothing, so it can sit in a `select!`.
//!
//! # Prior art
//!
//! Read on 2026-12-23 and 24: Tailscale `control/controlbase/conn.go` (71dd0c8), rust-libp2p
//! `transports/noise/src/io` (d1d9a59) and rust-lightning `ln/peer_handler.rs` (e1f7f04).
//!
//! - Taken: the protocol under the stream is kept free of IO (libp2p); a peer that does not
//!   answer a ping while it goes on sending is given up all the same (Lightning).
//! - Better here: silence ends a connection at this layer, so no caller can forget it; the end
//!   that listens protects itself from what is held back, where a ping protects only the end
//!   that sends it; and a goodbye is told apart from a cut.

mod pipe;
mod signs;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::task::Poll;
use std::time::Duration;

use eileen_supervisor::ipc::accept_uninherited;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpSocket, TcpStream};
use tokio::time::timeout;

use self::pipe::Pipe;
use self::signs::Signs;
use crate::link::{
    Comparison, Event, Fingerprint, Fresh, HANDSHAKE_DEADLINE, Line, LinkError, MachineKeys, Offer,
    PairingCode, PublicKey, Purpose, SendError,
};
use crate::node::{About, AskError, Body, Heard, MAX_OPEN, Peer, Refusal, Talk, TalkError};
use crate::roster::{Paired, Roster};

/// How often a node gives a sign of life.
pub const SIGN_EVERY: Duration = Duration::from_secs(5);
/// How long after it was last heard a node is in doubt: its next sign is four seconds late. Whoever
/// can dial it anew does so now, and keeps this connection until the new one is up. A link may take
/// ten seconds to return once the network does (BUILD.md section 6.13), also when the network was
/// gone for only a moment.
pub const DOUBT_AFTER: Duration = Duration::from_secs(9);
/// How long after it was last heard a node is given up.
pub const SILENT_AFTER: Duration = Duration::from_secs(30);
/// How long a node's own signs may go without being confirmed: what a slow network may take for
/// all that waits to be sent. It and [`SIGN_EVERY`] together are the longest that anybody on the
/// path can hold an order back.
pub const HELD_AFTER: Duration = Duration::from_secs(60);
/// How long a TCP connection may take to open, and each further step of a node's dial.
pub const OPEN_DEADLINE: Duration = Duration::from_secs(5);
/// How long a goodbye may take to arrive.
pub const CLOSE_DEADLINE: Duration = Duration::from_secs(1);
/// The most bytes of requests and events that wait to be sent, and one message more. A sign of life
/// waits behind them, so it is what a slow network carries well within [`HELD_AFTER`]. Answers go
/// past it: how much the other node asks for at once is up to that node.
pub const MAX_UNSENT: usize = 1024 * 1024;
/// What of [`MAX_UNSENT`] is kept for what a connection says by itself: that it is there, and
/// that nobody serves a request. The other node may wait for [`MAX_OPEN`] of those answers.
const SPARE: usize = MAX_OPEN * 1024;
/// The most bytes that wait to be sent when a computer says one more thing by itself: an agent's
/// entry, or an order. An order has [`crate::node::ASK_DEADLINE`] to get its answer, and both go out
/// behind all that waits.
///
/// Answers are left out: some always wait while the other computer reads what it missed, and what
/// happens now would be told only once it has read it all. How many it asks for at once is up to it.
///
/// Tried at 20 KiB a second, with entries and pages of them that keep the connection busy. Orders
/// got their answers within 14 s, and within 16 s with 64 KiB here. An agent's question was heard
/// within 13 s while the home read what it missed. What other agents wrote just before it comes
/// first, however much. Less than this gains nothing, since one long text is as much.
const QUICK: u64 = 16 * 1024;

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
    /// It is still heard, and confirmed nothing for [`HELD_AFTER`]: what is said takes too long to
    /// arrive. Dial again.
    #[error("the connection to the other computer carries too slowly")]
    Held,
    /// No connection opened: the computer is off, away or not listening.
    #[error("the other computer could not be reached")]
    Unreachable,
    /// It answered, then hung up before the link was up. It does not know this computer's key, or
    /// the code did not match, or was used up just then; it does not say which.
    #[error("the other computer did not accept this one")]
    TurnedAway,
    /// The link refused it.
    #[error(transparent)]
    Link(#[from] LinkError),
    /// The nodes could not talk.
    #[error(transparent)]
    Talk(#[from] TalkError),
    /// A computer asked to pair, and this one offers no code now, or another used it up.
    #[error("no pairing is open on this computer")]
    NoOffer,
    /// One of the two people did not approve the pairing.
    #[error("the pairing was not approved")]
    Refused,
    /// This computer closes ([`crate::host::Host::close`]). Its [`crate::serve::Service`] still
    /// tells a home how each agent ended, and then goodbye.
    #[error("this computer closed")]
    HostClosed,
}

/// Opens a TCP connection to another computer.
pub async fn tcp(address: SocketAddr) -> Result<TcpStream, End> {
    let opens = async {
        // An agent that this computer starts meanwhile would else hold the connection open too.
        let socket = accept_uninherited(|_| {
            Poll::Ready(if address.is_ipv4() { TcpSocket::new_v4() } else { TcpSocket::new_v6() })
        });
        let stream = socket.await?.connect(address).await?;
        // Messages are small and answered one by one, so none waits to be sent with the next.
        stream.set_nodelay(true)?;
        Ok::<_, io::Error>(stream)
    };
    timeout(OPEN_DEADLINE, opens).await.ok().and_then(Result::ok).ok_or(End::Unreachable)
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
    meet(pipe, line, keys.public()).await
}

/// What a computer that connected wants.
#[derive(Debug)]
pub enum Accepted<S> {
    /// A paired computer, linked and greeted.
    Linked(Box<Conn<S>>),
    /// A computer that holds the code. Show [`Meeting::comparison`].
    Meeting(Box<Meeting<S>>),
}

/// Answers a connection. `offer` is called once, and only when it asks to pair: hand it
/// [`crate::link::Desk::offer`]. It is used up only once the other computer proved that it holds
/// the code.
pub async fn accept<S: AsyncRead + AsyncWrite>(
    stream: S,
    roster: &Roster,
    about: About,
    offer: impl FnOnce() -> Option<Offer>,
    fresh: Fresh,
) -> Result<Accepted<S>, End> {
    let mut pipe = Pipe::new(stream);
    let hello = pipe.hello().await?;
    let mut offered = None;
    // The handshake has what its hello left of the deadline, so a stranger is held no longer.
    let line = match hello.purpose() {
        Purpose::Link => {
            Line::accept_link(roster.keys(), &hello, &roster.pinned(), fresh, Duration::ZERO)
        }
        Purpose::Pair => {
            let offer = offered.insert(offer().ok_or(End::NoOffer)?);
            Line::accept_pairing(roster.keys(), &hello, offer, fresh, Duration::ZERO)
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
    let Some(offer) = offered else {
        let conn = up(pipe, line).await?.greet(roster, about).await?;
        return Ok(Accepted::Linked(Box::new(conn)));
    };
    let mut meeting = meet(pipe, line, roster.keys().public()).await?;
    // Before the other end hears that the code was right.
    if !offer.claim() {
        return Err(End::NoOffer);
    }
    // It still waits for this one's proof, and the caller may not go on at once.
    meeting.pipe.flush().await?;
    Ok(Accepted::Meeting(Box::new(meeting)))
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
        let signs = Signs::new(&line, pipe.now());
        let heard = VecDeque::new();
        let mut conn = Conn { pipe, line, talk, key, peer: None, events, heard, signs };
        loop {
            if let Heard::Greeted(peer) = conn.next().await? {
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
    own: PublicKey,
) -> Result<Meeting<S>, End> {
    let mut events = VecDeque::new();
    loop {
        pipe.first(&mut line, &mut events).await?;
        match events.pop_front() {
            Some(Event::Found { machine, expected }) => {
                let comparison = Comparison::of(own, machine);
                return Ok(Meeting { pipe, line, events, machine, comparison, expected });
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
    comparison: Comparison,
    expected: bool,
}

impl<S: AsyncRead + AsyncWrite> Meeting<S> {
    /// What to show this computer's person. The other computer shows the same, unless somebody sits
    /// between the two.
    #[must_use]
    pub const fn comparison(&self) -> Comparison {
        self.comparison
    }

    /// The other computer's key. Pin nothing yet. Its fingerprint is not what to show: somebody
    /// between the two has the same one shown on both.
    #[must_use]
    pub const fn machine(&self) -> PublicKey {
        self.machine
    }

    /// Whether its fingerprint was the one the QR code named.
    #[must_use]
    pub const fn expected(&self) -> bool {
        self.expected
    }

    /// Waits for `answer`, for as long as the other computer waits too
    /// ([`crate::link::APPROVAL_DEADLINE`]). An error ends the meeting.
    pub async fn ask<T>(&mut self, answer: impl Future<Output = T>) -> Result<T, End> {
        let mut answer = std::pin::pin!(answer);
        loop {
            if let Some(event) = self.events.pop_front() {
                return Err(parted(&event));
            }
            tokio::select! {
                // First whether the other computer is still there, and then the answer.
                biased;
                stepped = self.pipe.step(&mut self.line, None, &mut self.events) => stepped?,
                answer = &mut answer => return Ok(answer),
            }
        }
    }

    /// Says no.
    pub async fn refuse(mut self) {
        self.line.close(self.pipe.out());
        self.pipe.finish().await;
    }

    /// Says yes, unless it is too late for that, and waits for the yes of the other computer.
    /// Dropping the future before that comes takes this one back.
    pub async fn approve(mut self) -> Result<Agreed<S>, End> {
        // This computer may have slept while it asked.
        self.line.tick(self.pipe.now())?;
        let event = self.line.approve(self.pipe.out()).map_err(ended)?;
        self.events.extend(event);
        loop {
            match self.events.pop_front() {
                Some(Event::Paired(key)) => {
                    let since = self.pipe.now();
                    return Ok(Agreed { pipe: self.pipe, key, since });
                }
                Some(event) => return Err(parted(&event)),
                None => self.pipe.step(&mut self.line, None, &mut self.events).await?,
            }
        }
    }

    /// The three of them in one: gives the key to pin if `approved`, this side's answer, and the
    /// other side's are yes.
    pub async fn settle(mut self, approved: impl Future<Output = bool>) -> Result<PublicKey, End> {
        if self.ask(approved).await? {
            return self.approve().await?.key().await;
        }
        self.refuse().await;
        Err(End::Refused)
    }
}

/// Why a meeting that heard `event` is over.
fn parted(event: &Event) -> End {
    if *event == Event::Closed {
        return End::Refused;
    }
    LinkError::Protocol("an event before the pairing").into()
}

/// Two computers whose people both said yes.
///
/// The other one may pair from here on, so see [`Agreed::key`] through, also when nobody waits for
/// it any more.
///
/// If the connection breaks at this very moment, one of the two can still end up paired alone. No
/// exchange of messages rules that out.
///
/// - Mostly it is the one whose person said yes first. It heard the last yes and hung up, and the
///   other one did not learn that in time.
/// - It is the one whose person said yes last if the first hung up without pairing: because it gave
///   up while that yes was on its way, or because nothing came after that yes, not even a goodbye.
///
/// Two that were not paired before cannot talk then. Two that were, and wanted to change their
/// roles, each count the other as their home, or each as the one that takes their orders, and
/// neither can give the other any. Pairing again puts either right.
#[derive(Debug)]
#[must_use]
pub struct Agreed<S> {
    pipe: Pipe<S>,
    key: PublicKey,
    /// When both had said yes, by the clock of the pipe.
    since: Duration,
}

impl<S: AsyncRead + AsyncWrite> Agreed<S> {
    /// The key to pin, once the other computer has hung up, as it does when it has heard the last
    /// yes. [`End::Silent`] if it does not in time, and [`End::Cut`] if the connection broke
    /// instead: it may not have heard it.
    pub async fn key(mut self) -> Result<PublicKey, End> {
        let left = timeout(HANDSHAKE_DEADLINE, self.pipe.leave()).await;
        // The timer stands still while this computer sleeps. By then the other one may have given
        // up, and it hangs up in the same way.
        let took = self.pipe.now().saturating_sub(self.since);
        match left {
            Ok(Ok(())) if took <= HANDSHAKE_DEADLINE => Ok(self.key),
            Ok(Err(_)) => Err(End::Cut),
            Ok(Ok(())) | Err(_) => Err(End::Silent),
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

/// Why nothing more can be sent.
const fn ended(error: SendError) -> End {
    match error {
        SendError::Crypto => End::Link(LinkError::Crypto),
        SendError::NotUp | SendError::NothingToApprove | SendError::TooLarge(_) => {
            End::Link(LinkError::Ended)
        }
    }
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
    signs: Signs,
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

    /// How long the other node has not been heard, also while this computer slept. See
    /// [`DOUBT_AFTER`].
    pub fn quiet(&mut self) -> Duration {
        self.pipe.now().saturating_sub(self.signs.heard_at())
    }

    /// Sends what waits and gives the next thing heard. An error ends the connection; then call
    /// [`Conn::unanswered`]. Whoever holds a connection keeps calling this, since what waits longer
    /// than [`SILENT_AFTER`] to be read counts as silence.
    pub async fn next(&mut self) -> Result<Heard, End> {
        loop {
            if let Some(heard) = self.heard.pop_front() {
                return Ok(heard);
            }
            self.turn().await?;
        }
    }

    /// Sends what waits until [`Conn::has_room`], and then gives `None`. Whatever is heard
    /// meanwhile comes first, as from [`Conn::next`].
    pub async fn next_or_room(&mut self) -> Result<Option<Heard>, End> {
        self.next_or(Self::has_room).await
    }

    /// [`Conn::next_or_room`], for [`Conn::is_quick`].
    pub(crate) async fn next_or_quick(&mut self) -> Result<Option<Heard>, End> {
        self.next_or(Self::is_quick).await
    }

    async fn next_or(&mut self, enough: fn(&Self) -> bool) -> Result<Option<Heard>, End> {
        loop {
            match self.heard.pop_front() {
                Some(heard) => return Ok(Some(heard)),
                None if enough(self) => return Ok(None),
                None => self.turn().await?,
            }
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
                    // One that has said goodbye reads no more, and what it said first still counts.
                    let out = if self.line.ended() { Vec::new() } else { out };
                    for refusal in out {
                        self.reply(&refusal)?;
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
        self.over(now)?;
        if self.signs.due(now) {
            self.line.sign(self.pipe.out()).map_err(ended)?;
            self.signs.given(now);
        }
        let until = self.talk.deadline().unwrap_or(Duration::MAX).min(self.signs.next());
        self.pipe.step(&mut self.line, Some(until), &mut self.events).await?;
        // First whether it came in time, then what it was. This end may have slept meanwhile.
        let now = self.pipe.now();
        self.over(now)?;
        self.signs.count(&self.line, now);
        Ok(())
    }

    fn over(&self, now: Duration) -> Result<(), End> {
        self.signs.over(now).map_or(Ok(()), Err)
    }

    fn send(&mut self, message: &[u8]) -> Result<(), End> {
        self.line.send(message, self.pipe.out()).map_err(ended)
    }

    /// Sends what settles a request of the other node's.
    fn reply(&mut self, message: &[u8]) -> Result<(), End> {
        let from = self.pipe.end();
        self.send(message)?;
        self.pipe.answers(from);
        Ok(())
    }

    /// Whether a request or an event is taken, now and after a wait in [`Conn::next`]. When it is
    /// not, wait for [`Conn::next_or_room`].
    #[must_use]
    pub const fn has_room(&self) -> bool {
        self.room().is_ok() && self.pipe.unsent() < MAX_UNSENT - SPARE
    }

    /// Whether an entry or an order may be said now, and what is said after it still arrives soon
    /// over a slow network ([`QUICK`]). When it may not, wait for [`Conn::next_or_quick`].
    pub(crate) fn is_quick(&self) -> bool {
        self.room().is_ok() && self.pipe.unasked() < QUICK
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
            self.reply(&message).map_err(|_| ConnError::Ended)?;
        }
        Ok(())
    }

    /// Once the connection ended, the requests that got no answer. The other node may still have
    /// carried them out.
    pub fn unanswered(&mut self) -> Vec<u64> {
        self.talk.end()
    }

    /// Says goodbye after what still waits to be sent, and waits for the other computer to take it
    /// all in and hang up. What it says meanwhile is not heard. It may never do so: give this a
    /// limit, and drop the connection afterwards.
    pub async fn leave(&mut self) {
        self.line.close(self.pipe.out());
        // Whatever becomes of it, this end is done.
        drop(self.pipe.leave().await);
    }

    /// [`Conn::leave`], for at most [`CLOSE_DEADLINE`].
    pub async fn close(mut self) {
        drop(timeout(CLOSE_DEADLINE, self.leave()).await);
    }
}
