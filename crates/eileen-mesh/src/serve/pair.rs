//! Pairing: one computer shows a code, a person types it on the other, and the first one's person
//! says yes to the computer that came with it (decision D96). [`crate::link`] does the proving.
//!
//! Read on 2026-12-24: Paseo `server/access` and `pairing-offer.ts` (bc15df2). Taken: an invitation
//! is good for one computer and can be taken back. Better here: it is good for a minute, not a day,
//! and whoever has it still needs a person's yes, where Paseo lets them in.

use std::fmt;
use std::future::{Future, ready};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use eileen_rt::channel::{self, Receiver, Sender};
use tokio::time::timeout;

use super::dial::{telling, ways};
use super::net::Wire;
use super::node::{Node, NodeError};
use super::several::Several;
#[cfg(doc)]
use crate::conn::End;
use crate::conn::{Meeting, dial_pairing};
use crate::elapsed::Elapsed;
use crate::link::{
    CODE_LIFETIME, Desk, Fingerprint, HANDSHAKE_DEADLINE, Offer, PairingCode, PublicKey,
};
use crate::roster::{Paired, RosterError, is_place};

/// How often a wait for a guest looks at the time. Its timers stand still while this computer
/// sleeps, and the code's minute does not.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// The code that this computer shows now, if it shows one.
#[derive(Default)]
pub(super) struct Front(Mutex<Weak<Open>>);

impl Front {
    /// For a connection that asks to pair.
    pub(super) fn open(&self) -> Option<Arc<Open>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).upgrade()
    }

    fn show(&self, open: &Arc<Open>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Arc::downgrade(open);
    }
}

/// An invitation that somebody waits on.
#[derive(Debug)]
pub(super) struct Open {
    desk: Desk,
    /// Since the code was shown.
    clock: Mutex<Elapsed>,
    guest: Sender<Box<Meeting<Wire>>>,
}

impl Open {
    pub(super) fn offer(&self) -> Option<Offer> {
        self.desk.offer(self.shown())
    }

    /// How long the code has been shown, also while this computer slept.
    fn shown(&self) -> Duration {
        self.clock.lock().unwrap_or_else(PoisonError::into_inner).now()
    }

    /// This computer sleeps for `time`.
    #[cfg(test)]
    pub(super) fn sleep(&self, time: Duration) {
        self.clock.lock().unwrap().sleep(time);
    }

    /// Hands on whoever came with the code, which is one computer at the most. If nobody waits for
    /// it any more it is let go.
    pub(super) fn came(&self, guest: Box<Meeting<Wire>>) {
        drop(self.guest.try_send(guest));
    }
}

/// A code on show, for one computer. Dropping it takes the code back.
#[derive(Debug)]
pub struct Invite {
    node: Node,
    code: PairingCode,
    open: Arc<Open>,
    guest: Receiver<Box<Meeting<Wire>>>,
}

impl Invite {
    /// What to type on the other computer.
    #[must_use]
    pub const fn code(&self) -> &PairingCode {
        &self.code
    }

    /// Waits for the computer that the code is typed on. `None` when it does not come within
    /// [`CODE_LIFETIME`], and the few seconds more that one which came at the last moment needs.
    pub async fn guest(mut self) -> Option<Guest> {
        let until = CODE_LIFETIME.saturating_add(HANDSHAKE_DEADLINE);
        loop {
            let left = until.saturating_sub(self.open.shown());
            match timeout(left.min(LOOK_EVERY), self.guest.recv()).await {
                Ok(meeting) => return Some(Guest { node: self.node, meeting: meeting? }),
                Err(_) if left.is_zero() => return None,
                Err(_) => {}
            }
        }
    }
}

/// A computer that has the code, and waits for this one's person. Dropping it turns it away.
pub struct Guest {
    node: Node,
    meeting: Box<Meeting<Wire>>,
}

impl fmt::Debug for Guest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Guest").field("key", &self.key()).finish_non_exhaustive()
    }
}

impl Guest {
    /// Its key. Show the fingerprint, for the person to compare with what that computer shows.
    #[must_use]
    pub const fn key(&self) -> PublicKey {
        self.meeting.machine()
    }

    /// Pairs with it once this computer's person has said yes, and from then on gives it orders.
    /// `answer` is what to call it, or `None` to refuse it. Ends early if it leaves, and within
    /// [`APPROVAL_DEADLINE`](crate::link::APPROVAL_DEADLINE): a yes that comes later, as after a
    /// sleep, does not count.
    pub async fn settle(
        self,
        answer: impl Future<Output = Option<String>> + Send,
    ) -> Result<Paired, NodeError> {
        self.node.settle(*self.meeting, None, answer).await
    }
}

impl Node {
    /// Shows a code, with which one other computer can join this one and take its orders. It is
    /// the only one from now on. `expected` is the other computer's fingerprint, if it is known.
    ///
    /// Somebody can come only while [`Service::run`](super::Service::run) listens.
    pub fn invite(&self, expected: Option<Fingerprint>) -> Result<Invite, NodeError> {
        let code = PairingCode::from_random(self.draw().map_err(NodeError::NoRandom)?);
        let (mut desk, mut clock) = (Desk::default(), Elapsed::start());
        desk.open(code.clone(), expected, clock.now());
        let (sender, guest) = channel::bounded("mesh.guest", NonZeroUsize::MIN);
        let open = Arc::new(Open { desk, clock: Mutex::new(clock), guest: sender });
        self.front().show(&open);
        Ok(Invite { node: self.clone(), code, open, guest })
    }

    /// Joins the computer at `place` (`host:port`) that shows `code`, once that one's person has
    /// said yes: this computer takes its orders from then on, and calls it `label`. `expected` is
    /// its fingerprint, if it is known.
    ///
    /// This computer's person says yes with the code. Mostly it is the wrong one if this ends with
    /// [`End::TurnedAway`], and no longer shown there if it ends with [`End::Cut`].
    pub async fn join(
        &self,
        place: &str,
        code: &PairingCode,
        expected: Option<Fingerprint>,
        label: &str,
    ) -> Result<Paired, NodeError> {
        if !is_place(place) {
            return Err(RosterError::NoPlace.into());
        }
        let roster = self.roster();
        let mut opens = Several::new();
        for opened in ways(self, place).await {
            opens.push((), opened);
        }
        let mut ends = Vec::new();
        // One after the other, since the code is good for one connection.
        while let Some(opened) = opens.next().await {
            let met = match opened {
                Ok(stream) => {
                    let (keys, fresh) = (roster.keys(), self.fresh()?);
                    dial_pairing(stream, keys, code.clone(), expected, fresh).await
                }
                Err(end) => Err(end),
            };
            match met {
                Ok(meeting) => {
                    let answer = ready(Some(label.to_owned()));
                    return self.settle(meeting, Some(place), answer).await;
                }
                Err(end) => ends.push(end),
            }
        }
        Err(telling(ends).into())
    }

    /// Pairs with the computer that was met once both people said yes. `home` is where it is
    /// dialled, if it is to give this one orders.
    async fn settle(
        &self,
        meeting: Meeting<Wire>,
        home: Option<&str>,
        answer: impl Future<Output = Option<String>> + Send,
    ) -> Result<Paired, NodeError> {
        let met = meeting.machine();
        let (mut label, mut cannot) = (String::new(), None);
        let says_yes = async {
            let Some(name) = answer.await else { return false };
            // The other computer would else be paired with one that is not paired with it.
            cannot = self.copy().and_then(|mut roster| roster.pair(met, &name, home)).err();
            label = name;
            cannot.is_none()
        };
        let settled = meeting.settle(says_yes).await;
        if let Some(error) = cannot {
            return Err(error.into());
        }
        let key = settled?;
        let pairs = self.change(|roster| {
            roster.pair(key, &label, home)?;
            roster.find(key).cloned().ok_or(RosterError::Unknown)
        });
        let (paired, kept) = pairs.await?;
        kept.map(|()| paired).map_err(NodeError::NotKept)
    }
}
