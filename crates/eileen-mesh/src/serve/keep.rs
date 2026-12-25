//! One paired computer: what this node knows of it, and the task that keeps the connection to it.

use std::future::pending;
use std::sync::{Arc, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use eileen_contracts::ids::{Untrusted, WallTime};
use eileen_rt::channel::Receiver;
use eileen_rt::task::spawn;
use tokio::sync::{Mutex, Notify, OwnedMutexGuard, broadcast};
use tokio::time::{Instant, sleep, sleep_until, timeout};

use super::Node;
use super::dial::dial;
use super::link::Link;
use super::log::{LOG_EVERY, Seldom};
use super::net::Wire;
use crate::backend::{Happened, MeshEvent, Reach};
use crate::conn::{Conn, DOUBT_AFTER, End};
use crate::link::PublicKey;
use crate::node::MachineId;
use crate::plain::one_line;
use crate::redial::Redial;
use crate::remote::{AWAY_DEADLINE, Remote};
use crate::roster::{Paired, RosterError};

/// How often a connection in doubt is looked at, since it may only have been slow.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// How long a computer is left alone after a fault in this program.
const PAUSE: Duration = Duration::from_secs(5);

/// This node's side of a paired computer, for as long as that one is paired as it is.
pub(super) struct Contact {
    key: PublicKey,
    /// Whether it gives this computer orders.
    home: bool,
    places: Vec<String>,
    events: broadcast::Sender<MeshEvent>,
    /// Told when what it shows of the bypass mode may have changed.
    turned: Arc<Notify>,
    met: OnceLock<Met>,
    /// Whether the log says that it is there, and from when on it may say something else.
    logged: std::sync::Mutex<(bool, Instant)>,
    let_go: Seldom,
    reach: std::sync::Mutex<Reach>,
    /// Told when the computer was paired once more.
    again: Notify,
}

/// What is known of a computer once it has greeted.
struct Met {
    machine: MachineId,
    /// Unless it gives the orders.
    remote: Option<Remote>,
}

impl Contact {
    pub(super) fn new(
        key: PublicKey,
        paired: &Paired,
        events: broadcast::Sender<MeshEvent>,
        turned: Arc<Notify>,
    ) -> Self {
        Self {
            key,
            home: paired.home(),
            places: paired.reach().to_vec(),
            events,
            turned,
            met: OnceLock::new(),
            logged: std::sync::Mutex::new((false, Instant::now())),
            let_go: Seldom::default(),
            reach: std::sync::Mutex::new(Reach::Away { since: None, why: None }),
            again: Notify::new(),
        }
    }

    pub(super) const fn key(&self) -> PublicKey {
        self.key
    }

    pub(super) fn places(&self) -> &[String] {
        &self.places
    }

    /// Whether the computer is still paired as it was.
    pub(super) fn fits(&self, paired: &Paired) -> bool {
        self.home == paired.home() && self.places == paired.reach()
    }

    /// The computer was paired once more, as it was. Whatever it answered before counts no more.
    pub(super) fn again(&self) {
        self.again.notify_one();
    }

    /// The computer greeted as `machine`, now or at an earlier time.
    pub(super) fn is(&self, machine: &MachineId) {
        let remote =
            || Remote::turning(machine.clone(), self.events.clone(), Arc::clone(&self.turned));
        self.met
            .get_or_init(|| Met { machine: machine.clone(), remote: (!self.home).then(remote) });
    }

    /// The computer, if it takes this one's orders and has greeted.
    pub(super) fn remote(&self) -> Option<&Remote> {
        self.met.get().and_then(|met| met.remote.as_ref())
    }

    pub(super) fn reach(&self) -> MutexGuard<'_, Reach> {
        self.reach.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A dial came to nothing.
    pub(super) fn failed(&self, end: End) {
        let machine = self.name();
        tracing::debug!(machine, why = %end, "a paired computer was dialled and is not there");
        if let Reach::Away { why, .. } = &mut *self.reach() {
            *why = Some(end.to_string());
        }
    }

    /// A connection to it is there and carries requests, the first or one in the place of another.
    fn up(&self, release: String, now: WallTime) {
        let mut reach = self.reach();
        let before = match &*reach {
            Reach::Up { since, .. } => Some(*since),
            Reach::Away { .. } => None,
        };
        *reach = Reach::Up { since: before.unwrap_or(now), release: Untrusted::new(release) };
        if before.is_none() {
            tracing::debug!(machine = self.name(), "a paired computer came");
            self.tell(Happened::Up);
        }
        drop(reach);
    }

    /// There is no connection to it. Whoever asks something of it waits up to `wait` for another.
    fn away(&self, why: &str, wait: Duration, now: WallTime) {
        if let Some(remote) = self.remote() {
            remote.away(why, wait);
        }
        let mut reach = self.reach();
        if matches!(*reach, Reach::Up { .. }) {
            *reach = Reach::Away { since: Some(now), why: Some(why.to_owned()) };
            tracing::debug!(machine = self.name(), why, "a paired computer went");
            self.tell(Happened::Away);
        }
        drop(reach);
    }

    /// This computer leaves it for good.
    pub(super) fn leave(&self, now: WallTime) {
        self.away("this computer has left it", Duration::ZERO, now);
    }

    /// It is no longer paired as it was. Whoever listens hears that of one that was away too, since
    /// what its agents want is not open here any more.
    pub(super) fn forget(&self, now: WallTime) {
        let there = matches!(*self.reach(), Reach::Up { .. });
        self.leave(now);
        if !there {
            let reach = self.reach();
            self.tell(Happened::Away);
            drop(reach);
        }
    }

    /// Tells whoever listens. The state is held meanwhile, or somebody could hear last that a
    /// computer is there which was forgotten just before.
    fn tell(&self, what: Happened) {
        let Some(Met { machine, .. }) = self.met.get() else { return };
        // Nobody may listen.
        let _unheard = self.events.send(MeshEvent { machine: machine.clone(), what });
    }

    /// Writes into the log whether it is there now.
    fn log(&self) {
        let machine = self.name();
        let there = match &*self.reach() {
            Reach::Up { .. } => {
                tracing::info!(machine, "a paired computer is there");
                true
            }
            Reach::Away { why, .. } => {
                tracing::info!(machine, why, "a paired computer is gone");
                false
            }
        };
        *self.logged() = (there, Instant::now() + LOG_EVERY);
    }

    fn logged(&self) -> MutexGuard<'_, (bool, Instant)> {
        self.logged.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A fault in this program ended the connection to it, or a dial.
    fn faulted(&self, now: WallTime) {
        let fault = "something went wrong on this computer";
        self.away(fault, AWAY_DEADLINE, now);
        if let Reach::Away { why, .. } = &mut *self.reach() {
            *why = Some(fault.to_owned());
        }
        if self.logged().1 <= Instant::now() {
            self.log();
        }
    }

    /// A connection of its key was let go, most often since it says that it is another computer.
    pub(super) fn let_go(&self, why: RosterError) {
        self.let_go.log(|| {
            tracing::warn!(machine = self.name(), %why, "a computer that connected was let go");
        });
    }

    /// What the log calls it: its id, or the fingerprint of its key until it has greeted.
    fn name(&self) -> String {
        let id = self.met.get().map(|met| met.machine.to_string());
        id.unwrap_or_else(|| self.key.fingerprint().to_string())
    }
}

enum Next {
    /// A new connection, which has greeted.
    Up(Box<Conn<Wire>>),
    Ended(End),
    /// The computer was paired once more.
    Again,
    /// This node ends, or the computer is no longer paired as it was.
    Leave,
}

/// Keeps the connection to a paired computer until `newer` closes, which brings the connections
/// that the computer opened. A fault in this program costs a connection and [`PAUSE`], and not the
/// computer: nobody else would begin again. One that returns at once each time is met only every
/// [`LOG_EVERY`], since the log says so each time.
pub(super) async fn keep(node: Node, contact: Arc<Contact>, newer: Receiver<Conn<Wire>>) {
    let newer = Arc::new(Mutex::new(newer));
    loop {
        let began = Instant::now();
        let connections = Arc::clone(&newer).lock_owned();
        let keeps = keep_until(node.clone(), Arc::clone(&contact), connections.await);
        // A task of its own, since that ends alone when it panics, and the log says so.
        if spawn("mesh.connection", keeps).await.is_ok() {
            return;
        }
        contact.faulted(node.now());
        let pause = PAUSE.max(LOG_EVERY.saturating_sub(began.elapsed()));
        // What the computer opens meanwhile is cut, and it dials again.
        let left = async { while newer.lock().await.recv().await.is_some() {} };
        drop(timeout(pause, left).await);
    }
}

/// [`keep`], up to a fault. A home is dialled. The newest connection is the one that counts, and the
/// only one that runs. Whoever waits for an answer is told when it has ended ([`Contact::away`]).
async fn keep_until(
    node: Node,
    contact: Arc<Contact>,
    mut newer: OwnedMutexGuard<Receiver<Conn<Wire>>>,
) {
    let turn = Mutex::new(());
    let dials = |wait| Box::pin(dial(&node, &contact, &turn, wait));
    let mut link: Option<Link<Wire>> = None;
    let mut dialled = None;
    let mut redial = Redial::default();
    let mut up_at = Instant::now();
    loop {
        let there = link.is_some();
        let (logged, logs_at) = *contact.logged();
        let quiet = link.as_mut().map_or(DOUBT_AFTER, Link::quiet);
        let left = DOUBT_AFTER.saturating_sub(quiet);
        if left.is_zero() {
            dialled.get_or_insert_with(|| dials(Duration::ZERO));
        } else if turn.try_lock().is_ok() {
            // The connection is well after all, and another would only take its place.
            dialled = None;
        }
        let look = if dialled.is_some() { LOOK_EVERY } else { left };
        let next = tokio::select! {
            biased;
            conn = newer.recv() => conn.map_or(Next::Leave, |conn| Next::Up(Box::new(conn))),
            conn = async { match &mut dialled {
                Some(dialled) => dialled.await,
                None => pending().await,
            } } => Next::Up(Box::new(conn)),
            end = async { match &mut link {
                Some(link) => link.run().await,
                None => pending().await,
            } } => Next::Ended(end),
            () = contact.again.notified() => Next::Again,
            () = sleep_until(logs_at), if there != logged => {
                contact.log();
                continue;
            }
            () = sleep(look), if there => continue,
        };
        match next {
            Next::Up(conn) => {
                // If it brought this one it is done, and must not be polled again.
                dialled = None;
                up_at = Instant::now();
                let release = conn.peer().map(|peer| one_line(&peer.release)).unwrap_or_default();
                let host = contact.home.then(|| node.host());
                // The one before is cut, not told goodbye: if the other computer knows nothing of
                // this one, it dials again at once.
                link = Some(Link::new(*conn, host, contact.remote().cloned()));
                // Last, since whoever hears it may ask something at once.
                contact.up(release, node.now());
            }
            // The dial that waits by what the home answered before makes room for a new one.
            Next::Again if turn.try_lock().is_ok() => dialled = None,
            Next::Again => {}
            // This computer closes, and its home was told everything.
            Next::Ended(End::HostClosed) | Next::Leave => {
                contact.leave(node.now());
                if logged {
                    contact.log();
                }
                if let Some(link) = link.take() {
                    link.close().await;
                }
                return;
            }
            Next::Ended(end) => {
                link = None;
                contact.away(&end.to_string(), AWAY_DEADLINE, node.now());
                // Two copies of one computer take the connection from each other, and would do so
                // several times a second if each one counted as the first to fail.
                let wait = redial.after(end, up_at.elapsed(), node.jitter());
                dialled.get_or_insert_with(|| dials(wait));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroUsize;
    use std::pin::pin;
    use std::task::{Context, Wake, Waker};

    use eileen_rt::channel;

    use super::*;
    use crate::roster::Roster;

    /// Somebody who hears an event, and sees whether the state could change at that moment.
    struct Looks {
        contact: Contact,
        held: std::sync::Mutex<Vec<bool>>,
    }

    impl Wake for Looks {
        fn wake(self: Arc<Self>) {
            let held = self.contact.reach.try_lock().is_err();
            self.held.lock().unwrap().push(held);
        }
    }

    #[test]
    fn nothing_changes_between_a_change_and_the_event_that_tells_of_it() {
        let mut roster = Roster::new([1; 16], [1; 32]).unwrap();
        let other = Roster::new([2; 16], [2; 32]).unwrap();
        let key = other.keys().public();
        roster.pair(key, "worker", None).unwrap();
        let (events, mut heard) = channel::broadcast(NonZeroUsize::MIN);
        let contact = Contact::new(key, &roster.paired()[0], events, Arc::default());
        contact.is(other.machine());
        let looks = Arc::new(Looks { contact, held: std::sync::Mutex::default() });
        let waker = Waker::from(Arc::clone(&looks));
        let mut told_of = |changes: &dyn Fn(&Contact)| {
            let mut next = pin!(heard.recv());
            assert!(next.as_mut().poll(&mut Context::from_waker(&waker)).is_pending());
            changes(&looks.contact);
            assert!(next.as_mut().poll(&mut Context::from_waker(&waker)).is_ready());
        };
        told_of(&|contact| contact.up("0.1.0".to_owned(), WallTime(1)));
        told_of(&|contact| contact.leave(WallTime(2)));
        told_of(&|contact| contact.forget(WallTime(3)));
        assert_eq!(*looks.held.lock().unwrap(), [true; 3]);
    }
}
