//! Pairing: one computer shows a code, a person types it on the other, and on both a person says
//! yes to the computer at the other end (decision D96). [`crate::link`] does the proving.
//!
//! - **Both people are asked**, since the code tells neither of them who came with it. Somebody who
//!   saw it could join in the other computer's place, answer in the home's, or sit between the two
//!   and do both. So both computers show one value of both keys ([`Candidate::comparison`]). It is
//!   the same on both only if they met each other, and a person says yes only if it is.
//! - **A code is good for one computer and one minute**, and only until a newer one is shown or its
//!   [`Invite`] is dropped. It is taken back also from the connections that try it at that moment.
//! - **All addresses of the home are tried side by side**, so that somebody who takes connections
//!   at one of them and says nothing holds up nobody. The home answers the right code on only one
//!   of them ([`crate::link::Line::accept_pairing`]).
//! - **The last yes cannot be taken back.** From then on the other computer may count this one as
//!   paired. So the rest is done also when nobody waits for it any more, for as long as this
//!   program runs ([`Node::settled`]). What it needs here is made sure of before: a computer that
//!   cannot be paired is told no.
//! - **One of the two can still end up paired alone**, if the connection breaks at that moment
//!   ([`crate::conn::Agreed`] says which). If they were not paired before, they cannot talk then.
//!   If they were, and wanted to change their roles, neither can give the other orders any more.
//!   Pairing again puts either right.
//!
//! # Prior art
//!
//! Read on 2026-12-24: Paseo `server/access` and `pairing-offer.ts` (bc15df2), KDE Connect
//! `core/backends/pairinghandler.cpp` (45e8557), magic-wormhole `_dilation/connector.py` (fbe1a35)
//! and Matter `src/app/server/CommissioningWindowManager.cpp` (5a205d1).
//!
//! - Taken: an invitation is good for one computer and can be taken back (Paseo); both people
//!   compare one value of both keys (KDE Connect); one end picks the connection, and the other
//!   learns which one it is by what is sent on it (magic-wormhole).
//! - Better here: whoever has the code still needs a person's yes, where Paseo lets them in. That
//!   value has 125 bits ([`Comparison`]), where KDE Connect's has 32. The end that says yes last
//!   waits to hear that it arrived, where KDE Connect counts itself as paired once it is sent. A
//!   wrong code costs nothing, where Matter closes the window after 20, and so any stranger can
//!   close it.

use std::fmt;
use std::future::Future;
use std::num::NonZeroUsize;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_rt::channel::{self, Receiver, Sender};
use eileen_rt::task::spawn;
use tokio::sync::Notify;
use tokio::time::timeout;

use super::dial::{first_of, ways};
use super::net::Wire;
use super::node::{Node, NodeError};
use super::several::Several;
use crate::conn::{End, Meeting, dial_pairing};
use crate::elapsed::Elapsed;
use crate::link::{
    CODE_LIFETIME, Comparison, Desk, Fingerprint, HANDSHAKE_DEADLINE, Offer, PairingCode, PublicKey,
};
use crate::roster::{Paired, RosterError, is_place};

/// How often a wait for a guest looks at the time. Its timers stand still while this computer
/// sleeps, and the code's minute does not.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// Takes the computer that comes with a code to whoever showed that code.
type Guests = Sender<Box<Meeting<Wire>>>;

/// Where this computer pairs.
pub(super) struct Front {
    show: Mutex<Show>,
    /// The computers that are being paired now, each of which has a place kept in the roster.
    seats: Mutex<Vec<PublicKey>>,
    /// Told whenever one of them is done.
    done: Notify,
}

/// The code on show, if there is one.
struct Show {
    desk: Desk,
    /// By which the desk tells the time.
    clock: Elapsed,
    guests: Option<Guests>,
}

impl Default for Front {
    fn default() -> Self {
        let show = Show { desk: Desk::default(), clock: Elapsed::start(), guests: None };
        Self { show: Mutex::new(show), seats: Mutex::default(), done: Notify::new() }
    }
}

impl Front {
    fn show(&self) -> MutexGuard<'_, Show> {
        self.show.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// For a connection that asks to pair: the code it has to know, and where it goes then.
    pub(super) fn offer(&self) -> Option<(Offer, Guests)> {
        let mut show = self.show();
        let now = show.clock.now();
        show.desk.offer(now).zip(show.guests.clone())
    }

    fn now(&self) -> Duration {
        self.show().clock.now()
    }

    fn seats(&self) -> MutexGuard<'_, Vec<PublicKey>> {
        self.seats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// This computer sleeps for `time`.
    #[cfg(test)]
    pub(super) fn sleep(&self, time: Duration) {
        self.show().clock.sleep(time);
    }
}

/// A code on show, for one computer. Dropping it takes the code back.
#[derive(Debug)]
pub struct Invite {
    node: Node,
    code: PairingCode,
    offer: Offer,
    /// When nobody can come with it any more, by the clock of the [`Front`].
    until: Duration,
    guests: Receiver<Box<Meeting<Wire>>>,
}

impl Drop for Invite {
    fn drop(&mut self) {
        // A connection may have it already, and not have proved yet that it knows the code.
        _ = self.offer.claim();
    }
}

impl Invite {
    /// What to type on the other computer.
    #[must_use]
    pub const fn code(&self) -> &PairingCode {
        &self.code
    }

    /// Waits for the computer that the code is typed on. `None` once nobody can come with it any
    /// more: when a newer code is shown, and otherwise after [`CODE_LIFETIME`] and the few seconds
    /// more that a computer needs which came at the last moment.
    pub async fn guest(mut self) -> Option<Guest> {
        loop {
            let left = self.until.saturating_sub(self.node.front().now());
            match timeout(left.min(LOOK_EVERY), self.guests.recv()).await {
                Ok(meeting) => return Some(Guest { node: self.node.clone(), meeting: meeting? }),
                Err(_) if left.is_zero() => return None,
                Err(_) => {}
            }
        }
    }
}

/// The computer at the other end, which has the same code. This one's person has not said yes to
/// it yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    key: PublicKey,
    comparison: Comparison,
}

impl Candidate {
    const fn by(meeting: &Meeting<Wire>) -> Self {
        Self { key: meeting.machine(), comparison: meeting.comparison() }
    }

    /// What to show this computer's person, who says yes only if the other computer shows the same
    /// at that moment. That one shows another value, or none, if this one met somebody else.
    #[must_use]
    pub const fn comparison(&self) -> Comparison {
        self.comparison
    }

    /// Its key, to see whether it is paired already. Its fingerprint is not what to show: somebody
    /// between the two computers has the same one shown on both.
    #[must_use]
    pub const fn key(&self) -> PublicKey {
        self.key
    }
}

/// A computer that has the code, and waits for this one's person. Dropping it turns it away.
pub struct Guest {
    node: Node,
    meeting: Box<Meeting<Wire>>,
}

impl fmt::Debug for Guest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Guest").field("candidate", &self.candidate()).finish_non_exhaustive()
    }
}

impl Guest {
    /// Who came, and what to show this computer's person.
    #[must_use]
    pub const fn candidate(&self) -> Candidate {
        Candidate::by(&self.meeting)
    }

    /// Pairs with it once both people have said yes, and from then on gives it orders. `answer` is
    /// what to call it, or `None` to refuse it.
    ///
    /// It ends early if that computer leaves, or its person says no. A yes that comes later than
    /// [`APPROVAL_DEADLINE`](crate::link::APPROVAL_DEADLINE), as after a sleep, does not count.
    /// Dropping this turns the other computer away, but only until both have said yes. From then on
    /// it is finished without this ([`Node::settled`]).
    ///
    /// [`End::Silent`], and [`End::Cut`] after this person's yes, do not say what became of it at
    /// the other computer. It may count this one as paired ([`crate::conn::Agreed`]).
    pub async fn settle(
        self,
        answer: impl Future<Output = Option<String>> + Send,
    ) -> Result<Paired, NodeError> {
        self.node.settle(*self.meeting, None, answer).await
    }
}

/// A place in the roster, kept for a computer until it is paired. Two that pair at the same time
/// would else both be promised the last one.
struct Seat {
    node: Node,
    key: PublicKey,
    label: String,
    /// Where it is dialled, if it is to give this computer orders.
    home: Option<String>,
}

impl Seat {
    /// Keeps a place, if the computer can be paired.
    fn keep(
        node: &Node,
        key: PublicKey,
        label: String,
        home: Option<&str>,
    ) -> Result<Self, RosterError> {
        let mut seats = node.front().seats();
        let mut roster = node.copy()?;
        seats.iter().try_for_each(|other| roster.pair(*other, "", None))?;
        roster.pair(key, &label, home)?;
        seats.push(key);
        drop(seats);
        Ok(Self { node: node.clone(), key, label, home: home.map(str::to_owned) })
    }

    /// Pairs the computer.
    async fn take(self) -> Result<Paired, NodeError> {
        let before = self.node.contact(self.key);
        let pairs = self.node.change(|roster| {
            roster.pair(self.key, &self.label, self.home.as_deref())?;
            roster.find(self.key).cloned().ok_or(RosterError::Unknown)
        });
        let (paired, kept) = pairs.await?;
        if let Some(contact) = before {
            contact.again();
        }
        kept.map(|()| paired).map_err(NodeError::NotKept)
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let front = self.node.front();
        let mut seats = front.seats();
        if let Some(at) = seats.iter().position(|key| *key == self.key) {
            seats.swap_remove(at);
        }
        drop(seats);
        front.done.notify_waiters();
    }
}

impl Node {
    /// Shows a code, with which one other computer can join this one and take its orders. It is
    /// the only one from now on. `expected` is the other computer's fingerprint, if it is known.
    ///
    /// Somebody can come only while [`Service::run`](super::Service::run) listens.
    pub fn invite(&self, expected: Option<Fingerprint>) -> Result<Invite, NodeError> {
        let code = PairingCode::from_random(self.draw().map_err(NodeError::NoRandom)?);
        let (sender, guests) = channel::bounded("mesh.guest", NonZeroUsize::MIN);
        let mut show = self.front().show();
        let now = show.clock.now();
        let offer = show.desk.open(code.clone(), expected, now);
        show.guests = Some(sender);
        drop(show);
        let until = now.saturating_add(CODE_LIFETIME).saturating_add(HANDSHAKE_DEADLINE);
        Ok(Invite { node: self.clone(), code, offer, until, guests })
    }

    /// Joins the computer at `place` (`host:port`) that shows `code`, and takes its orders from
    /// then on. `expected` is its fingerprint, if it is known.
    ///
    /// `ask` is called with the computer that has the code there, and shows this one's person its
    /// [`Candidate::comparison`]. The answer is what to call it, or `None` to refuse it. The person
    /// is asked within half a minute, or not at all. What [`Guest::settle`] says of the rest holds
    /// here too.
    ///
    /// If this ends with [`End::TurnedAway`], the code is wrong, or another computer has just used
    /// it, or it was taken back just now. [`End::Cut`] before `ask` is called mostly means that no
    /// code is shown there any more.
    pub async fn join<A>(
        &self,
        place: &str,
        code: &PairingCode,
        expected: Option<Fingerprint>,
        ask: impl FnOnce(Candidate) -> A + Send,
    ) -> Result<Paired, NodeError>
    where
        A: Future<Output = Option<String>> + Send,
    {
        if !is_place(place) {
            return Err(RosterError::NoPlace.into());
        }
        let roster = self.roster();
        let mut tries = Several::new();
        for opened in ways(self, place).await {
            let (keys, code, fresh) = (roster.keys(), code.clone(), self.fresh()?);
            tries.push((), async move {
                dial_pairing(opened.await?, keys, code, expected, fresh).await
            });
        }
        let meeting = first_of(tries).await?;
        let answer = ask(Candidate::by(&meeting));
        self.settle(meeting, Some(place), answer).await
    }

    /// Waits until no pairing goes on to which this computer's person said yes. After the last yes
    /// one is finished also if its question is dropped, within [`HANDSHAKE_DEADLINE`] and the time
    /// that storing it takes, but not if the program ends first. So a program that is told to stop
    /// drops its question and waits for this. What was stored then says what became of it:
    /// [`Node::paired`] also has a pairing that could not be stored, and is lost with the program.
    pub async fn settled(&self) {
        loop {
            let done = self.front().done.notified();
            if self.front().seats().is_empty() {
                return;
            }
            done.await;
        }
    }

    /// Pairs with the computer that was met once both people said yes. `home` is where it is
    /// dialled, if it is to give this one orders.
    async fn settle(
        &self,
        mut meeting: Meeting<Wire>,
        home: Option<&str>,
        answer: impl Future<Output = Option<String>> + Send,
    ) -> Result<Paired, NodeError> {
        let Some(label) = meeting.ask(answer).await? else {
            meeting.refuse().await;
            return Err(End::Refused.into());
        };
        let seat = match Seat::keep(self, meeting.machine(), label, home) {
            Ok(seat) => seat,
            // The other computer would else be paired with one that is not paired with it.
            Err(error) => {
                meeting.refuse().await;
                return Err(error.into());
            }
        };
        let agreed = meeting.approve().await?;
        // The other computer may pair from here on, so nothing stops this one any more.
        let pairs = spawn("mesh.pair", async move {
            agreed.key().await?;
            seat.take().await
        });
        pairs.await.unwrap_or_else(|panicked| Err(NodeError::NotKept(panicked.into())))
    }
}
