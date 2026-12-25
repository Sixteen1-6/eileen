//! [`Node`], and its book of the paired computers.

use std::collections::BTreeMap;
use std::fmt;
use std::future::{Future, pending};
use std::io;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use eileen_contracts::ids::WallTime;
use eileen_contracts::mesh::{can, name};
use eileen_rt::channel::{self, Sender, TrySendError};
use eileen_rt::task::{spawn, spawn_blocking};
use eileen_stdx::clock::Clock;
use thiserror::Error;
use tokio::sync::{Notify, broadcast};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use super::keep::{Contact, keep};
use super::listen::listen;
use super::modes::Modes;
use super::net::{Listener, Network, Wire};
use super::pair::Front;
use super::permits::Permits;
use super::{LAST_STORE_DEADLINE, NOT_ALLOWED};
use crate::agents::SERVES;
use crate::backend::{Carry, Machine, MeshError, MeshEvent, Pending, Reach};
use crate::conn::{Conn, End};
use crate::host::Host;
use crate::link::{Fingerprint, Fresh, KEY_BYTES, LinkError, PublicKey};
use crate::node::{About, Body, MachineId, Peer, Refusal, RunId};
use crate::remote::Remote;
use crate::roster::{Paired, Roster, RosterError};

/// The most events that wait for a slow reader.
const MAX_EVENTS: NonZeroUsize = NonZeroUsize::new(1024).unwrap();
/// The most connections of one computer that wait to be taken.
const MAX_NEWER: NonZeroUsize = NonZeroUsize::new(4).unwrap();

/// Stores bytes, whole or not at all.
pub type Keep = Box<dyn Fn(&[u8]) -> io::Result<()> + Send + Sync>;
/// Fills a buffer with random bytes.
pub type Random = Box<dyn Fn(&mut [u8]) -> io::Result<()> + Send + Sync>;

/// What a [`Node`] is made of.
pub struct Parts {
    /// This computer, and those it is paired with, as it is stored.
    pub roster: Roster,
    /// Stores the bytes of [`Roster::write`] where the next start reads them. It is called on a
    /// thread that may wait.
    pub keep: Keep,
    /// The agents of this computer, which its homes give orders. It belongs to this node alone: to
    /// a home another node is another run, whose agents before are gone.
    pub host: Host,
    /// Eileen's release, for people to read.
    pub release: String,
    /// The OS's generator.
    pub random: Random,
    /// For the times people read.
    pub clock: Arc<dyn Clock>,
    /// How other computers are reached.
    pub network: Box<dyn Network>,
}

impl fmt::Debug for Parts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Parts").field("host", &self.host).finish_non_exhaustive()
    }
}

/// Why a node did not do what it was told.
#[derive(Debug, Error)]
pub enum NodeError {
    /// The OS gave no random bytes.
    #[error("this computer has no random bytes to give: {0}")]
    NoRandom(#[source] io::Error),
    /// The change cannot be made.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// The change counts now, and is lost when this Eileen ends, unless it can be stored then.
    #[error("this computer's Mesh file could not be written: {0}")]
    NotKept(#[source] io::Error),
    /// The two computers are not paired.
    #[error("the computers were not paired: {0}")]
    NotPaired(#[from] End),
}

struct Shared {
    /// This run, the same on every connection.
    run: RunId,
    keep: Keep,
    host: Host,
    release: String,
    random: Random,
    clock: Arc<dyn Clock>,
    network: Box<dyn Network>,
    events: broadcast::Sender<MeshEvent>,
    /// The roster that was stored last. Held while one is stored, so that the newest comes last.
    stores: tokio::sync::Mutex<Arc<Roster>>,
    front: Front,
    /// Once something here answers what agents want: whether it knows the bypass mode.
    answers: OnceLock<bool>,
    /// Told when what another computer shows of the bypass mode may have changed.
    turned: Arc<Notify>,
    book: Mutex<Book>,
}

struct Book {
    roster: Arc<Roster>,
    /// The paired computers that can be reached with a key of theirs, by that key.
    known: BTreeMap<PublicKey, Known>,
    /// Whether connections are kept.
    running: bool,
}

struct Known {
    contact: Arc<Contact>,
    keeper: Option<Keeper>,
}

/// The task that keeps the connection to a computer. It ends once `newer` is dropped.
struct Keeper {
    /// Takes the connections that the computer opens.
    newer: Sender<Conn<Wire>>,
    task: JoinHandle<()>,
}

/// This computer among the person's others. A clone is the same.
#[derive(Clone)]
pub struct Node(Arc<Shared>);

impl fmt::Debug for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Node").field("machine", self.roster().machine()).finish_non_exhaustive()
    }
}

impl Node {
    /// The node, and its half that runs once. Neither does anything yet.
    pub fn new(parts: Parts) -> Result<(Self, Service), NodeError> {
        let Parts { roster, keep, host, release, random, clock, network } = parts;
        let run = draw(&random).map_err(NodeError::NoRandom)?;
        let roster = Arc::new(roster);
        let stores = tokio::sync::Mutex::new(Arc::clone(&roster));
        let book = Book { roster, known: BTreeMap::new(), running: false };
        let node = Self(Arc::new(Shared {
            run: RunId::from_random(run),
            keep,
            host,
            release,
            random,
            clock,
            network,
            events: channel::broadcast(MAX_EVENTS).0,
            stores,
            front: Front::default(),
            answers: OnceLock::new(),
            turned: Arc::default(),
            book: Mutex::new(book),
        }));
        drop(node.follow(&mut node.book()));
        Ok((node.clone(), Service(node)))
    }

    /// The fingerprint of this computer's own key. Another one can be told to expect it
    /// ([`Node::invite`], [`Node::join`]), and a list of paired computers shows it. Two people who
    /// pair their computers compare [`Candidate::comparison`](super::Candidate::comparison).
    #[must_use]
    pub fn fingerprint(&self) -> Fingerprint {
        self.roster().keys().public().fingerprint()
    }

    /// The paired computers in the order they paired, this one's homes among them, and whether each
    /// can be reached.
    #[must_use]
    pub fn paired(&self) -> Vec<(Paired, Reach)> {
        let book = self.book();
        let reach = |paired: &Paired| match paired.key().and_then(|key| book.known.get(&key)) {
            Some(known) => known.contact.reach().clone(),
            None => Reach::Away { since: None, why: Some(NO_KEY.to_owned()) },
        };
        let all = book.roster.paired().iter().map(|one| (one.clone(), reach(one))).collect();
        drop(book);
        all
    }

    /// What answers the agents that this computer started elsewhere, given once. From then on this
    /// node says in its greeting that such agents can ask here, and with `bypass` that the bypass
    /// mode is known here too (BUILD.md section 2.20). So take it before the [`Service`] runs, and
    /// answer all of it from then on: with a no by [`PermitBy::Rule`] when nobody can be asked.
    ///
    /// [`PermitBy::Rule`]: eileen_contracts::mesh::PermitBy::Rule
    #[must_use]
    pub fn permits(&self, bypass: bool) -> Option<Permits> {
        self.0.answers.set(bypass).ok()?;
        Some(Permits::new(self.clone()))
    }

    /// What shows the person here where a home has turned on the bypass mode for its agents on this
    /// computer (BUILD.md section 2.20), given once. Without it that mode allows nothing here, nor
    /// before the person can read it ([`Modes::stands`]) or once this was dropped. So take it before
    /// the [`Service`] runs, and only where somebody sees what it shows.
    #[must_use]
    pub fn modes(&self) -> Option<Modes> {
        Modes::new(self.clone())
    }

    /// Forgets the computer that `key` is pinned for, and leaves it at once. Agents it started here
    /// go on until somebody stops them.
    pub async fn forget(&self, key: PublicKey) -> Result<Paired, NodeError> {
        let (forgotten, kept) = self.change(|roster| roster.forget(key)).await?;
        kept.map(|()| forgotten).map_err(NodeError::NotKept)
    }

    /// Changes who is paired, which counts at once, and stores it. Then it waits until the
    /// computers that are no longer paired as they were are left. Also gives whether the change
    /// could be stored.
    pub(super) async fn change<T>(
        &self,
        change: impl FnOnce(&mut Roster) -> Result<T, RosterError>,
    ) -> Result<(T, io::Result<()>), RosterError> {
        let (made, left) = self.change_now(change)?;
        // A task of its own, since it is to be stored also when nobody waits for it any more.
        let kept = spawn("mesh.keep", self.clone().store()).await;
        for keeper in left {
            drop(keeper.await);
        }
        Ok((made, kept.unwrap_or_else(|panicked| Err(panicked.into()))))
    }

    /// Changes who is paired, which counts at once. Also gives the tasks that now leave a computer.
    /// Whoever calls it has to store the change.
    fn change_now<T>(
        &self,
        change: impl FnOnce(&mut Roster) -> Result<T, RosterError>,
    ) -> Result<(T, Vec<JoinHandle<()>>), RosterError> {
        let mut book = self.book();
        let mut roster = copy(&book.roster)?;
        let made = change(&mut roster)?;
        book.roster = Arc::new(roster);
        let left = self.follow(&mut book);
        drop(book);
        Ok((made, left))
    }

    /// Stores the roster as it is when its turn comes, unless that one is stored already. Nobody may
    /// wait for it any more, so the log says too when it could not be stored.
    async fn store(self) -> io::Result<()> {
        let mut stored = self.0.stores.lock().await;
        let roster = self.roster();
        if Arc::ptr_eq(&roster, &stored) {
            return Ok(());
        }
        let (node, bytes) = (self.clone(), roster.write());
        let keeps = spawn_blocking("mesh.keep", move || (node.0.keep)(&bytes));
        let kept = keeps.await.unwrap_or_else(|panicked| Err(panicked.into()));
        match &kept {
            Ok(()) => *stored = roster,
            Err(error) => tracing::warn!(%error, "this computer's Mesh file could not be written"),
        }
        drop(stored);
        kept
    }

    /// Makes the book follow the roster. Gives the tasks that now leave a computer.
    fn follow(&self, book: &mut Book) -> Vec<JoinHandle<()>> {
        let Book { roster, known, running } = book;
        let paired: BTreeMap<_, _> =
            roster.paired().iter().filter_map(|one| Some((one.key()?, one))).collect();
        let stays = |key: &PublicKey, known: &mut Known| {
            paired.get(key).is_some_and(|paired| known.contact.fits(paired))
        };
        let mut left = Vec::new();
        for (_, Known { contact, keeper }) in known.extract_if(.., |key, known| !stays(key, known))
        {
            contact.forget(self.now());
            left.extend(keeper.map(|keeper| keeper.task));
        }
        let homes = || paired.values().filter(|one| one.home()).filter_map(|one| one.machine());
        self.0.host.keep_homes(|home| homes().any(|one| one == home));
        for (key, paired) in paired {
            let known = known.entry(key).or_insert_with(|| {
                let (events, turned) = (self.0.events.clone(), Arc::clone(&self.0.turned));
                let contact = Arc::new(Contact::new(key, paired, events, turned));
                Known { contact, keeper: None }
            });
            if let Some(machine) = paired.machine() {
                known.contact.is(machine);
            }
            if *running && known.keeper.is_none() {
                let (newer, taken) = channel::bounded("mesh.newer", MAX_NEWER);
                let keeps = keep(self.clone(), Arc::clone(&known.contact), taken);
                known.keeper = Some(Keeper { newer, task: spawn("mesh.keeper", keeps) });
            }
        }
        left
    }

    /// Begins to keep connections.
    fn start(&self) {
        let mut book = self.book();
        book.running = true;
        drop(self.follow(&mut book));
        drop(book);
    }

    /// Leaves every computer. Gives the tasks that do it.
    fn leave(&self) -> Vec<JoinHandle<()>> {
        let mut book = self.book();
        book.running = false;
        let keepers = book.known.values_mut().filter_map(|known| known.keeper.take());
        let tasks = keepers.map(|keeper| keeper.task).collect();
        drop(book);
        tasks
    }

    /// Holds the computer that greeted over a link of `key` to its id, which the first greeting
    /// gives.
    pub(super) fn met(&self, key: PublicKey, peer: Option<&Peer>) -> Result<(), RosterError> {
        let machine = &peer.ok_or(RosterError::Unknown)?.machine;
        if self.roster().find(key).and_then(Paired::machine) != Some(machine) {
            self.change_now(|roster| roster.met(key, machine))?;
            // The connection does not wait for the disk. If the id cannot be stored, the computer
            // gives the same one again after the next start.
            spawn("mesh.keep", self.clone().store());
        }
        Ok(())
    }

    /// Hands a connection that a paired computer opened to the task that keeps it.
    pub(super) async fn connected(&self, conn: Conn<Wire>) {
        let refused = {
            let book = self.book();
            let key = book.roster.find(conn.key()).and_then(Paired::key);
            let known = key.and_then(|key| book.known.get(&key));
            let refused = match known.and_then(|known| known.keeper.as_ref()) {
                Some(keeper) => keeper.newer.try_send(conn).err().map(TrySendError::into_inner),
                // It was forgotten just now, or this node ends.
                None => Some(conn),
            };
            drop(book);
            refused
        };
        if let Some(conn) = refused {
            conn.close().await;
        }
    }

    pub(super) fn roster(&self) -> Arc<Roster> {
        Arc::clone(&self.book().roster)
    }

    /// The roster as it would be read, to try a change on.
    pub(super) fn copy(&self) -> Result<Roster, RosterError> {
        copy(&self.roster())
    }

    /// This node's side of the computer that `key` is pinned for, whichever of its keys that is.
    pub(super) fn contact(&self, key: PublicKey) -> Option<Arc<Contact>> {
        let book = self.book();
        let key = book.roster.find(key).and_then(Paired::key)?;
        book.known.get(&key).map(|known| Arc::clone(&known.contact))
    }

    /// Ends once what another computer shows of the bypass mode may have changed. For one waiter,
    /// which misses nothing that happens while it does not wait.
    pub(super) async fn turned(&self) {
        self.0.turned.notified().await;
    }

    pub(super) fn front(&self) -> &Front {
        &self.0.front
    }

    pub(super) fn host(&self) -> &Host {
        &self.0.host
    }

    pub(super) fn network(&self) -> &dyn Network {
        &*self.0.network
    }

    pub(super) fn now(&self) -> WallTime {
        self.0.clock.wall()
    }

    /// What this node says of itself. Its id is the roster's.
    pub(super) fn about(&self) -> About {
        About {
            machine: self.roster().machine().clone(),
            run: self.0.run.clone(),
            release: self.0.release.clone(),
            can: self.can(),
            serves: SERVES,
            expects: None,
        }
    }

    /// What this computer can do for the agents that it started elsewhere.
    fn can(&self) -> BTreeMap<String, u64> {
        let Some(&bypass) = self.0.answers.get() else { return BTreeMap::new() };
        let names = [Some(can::PERMITS), bypass.then_some(can::BYPASS)];
        names.into_iter().flatten().map(|name| (name.to_owned(), 1)).collect()
    }

    pub(super) fn draw<const N: usize>(&self) -> io::Result<[u8; N]> {
        draw(&self.0.random)
    }

    /// What one connection needs from the generator. Without it there is no connection.
    pub(super) fn fresh(&self) -> Result<Fresh, End> {
        let bytes = self.draw::<{ KEY_BYTES + 1 }>().map_err(|error| {
            tracing::warn!(%error, "no random bytes, so no connection");
            LinkError::Crypto
        })?;
        Ok(Fresh::new(bytes))
    }

    /// Keeps computers that were cut off together from returning together, so any byte will do.
    pub(super) fn jitter(&self) -> u8 {
        let [byte] = self.draw().unwrap_or_default();
        byte
    }

    /// The computers that take this one's orders and have greeted, with what the person calls them.
    pub(super) fn remotes(&self) -> Vec<(MachineId, String, Remote)> {
        let book = self.book();
        let remote = |paired: &Paired| {
            let known = book.known.get(&paired.key()?)?;
            let remote = known.contact.remote()?.clone();
            Some((paired.machine()?.clone(), paired.label().to_owned(), remote))
        };
        book.roster.paired().iter().filter_map(remote).collect()
    }

    /// The computer `machine`, if it takes this one's orders.
    pub(super) fn remote(&self, machine: &MachineId) -> Result<Remote, MeshError> {
        let book = self.book();
        let paired = book.roster.paired().iter().find(|one| one.machine() == Some(machine));
        let paired = paired.ok_or(MeshError::NoMachine)?;
        if paired.home() {
            let why = "this computer takes that one's orders, and gives it none";
            return Err(Refusal::new(NOT_ALLOWED, why).into());
        }
        let known = paired.key().and_then(|key| book.known.get(&key));
        let remote = known.and_then(|known| known.contact.remote()).cloned();
        drop(book);
        remote.ok_or_else(|| MeshError::Away(NO_KEY.to_owned()))
    }

    fn book(&self) -> MutexGuard<'_, Book> {
        self.0.book.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn draw<const N: usize>(random: &Random) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    random(&mut bytes)?;
    Ok(bytes)
}

fn copy(roster: &Roster) -> Result<Roster, RosterError> {
    Roster::read(&roster.write())
}

/// Why a computer cannot be reached that a later Eileen paired in a way of its own.
const NO_KEY: &str = "this Eileen has no key for it that it can use";

impl Carry for Node {
    fn machines(&self) -> Pending<'_, Vec<Machine>> {
        let others = self.paired().into_iter().filter(|(paired, _)| !paired.home());
        let machine = |(paired, reach): (Paired, Reach)| Machine {
            id: paired.machine().cloned(),
            label: paired.label().to_owned(),
            reach,
        };
        let machines = others.map(machine).collect();
        Box::pin(async { Ok(machines) })
    }

    fn carry<'a>(&'a self, machine: &'a MachineId, name: &'a str, with: Body) -> Pending<'a, Body> {
        Box::pin(async move {
            if matches!(name, name::PERMIT | name::MODE) {
                // Whoever holds this, a tool perhaps, is not the person ([`Permits`]).
                let why = "only the person gives a permission, in Eileen on this computer";
                return Err(Refusal::new(NOT_ALLOWED, why).into());
            }
            self.remote(machine)?.carry(name, with).await
        })
    }

    fn events(&self) -> broadcast::Receiver<MeshEvent> {
        self.0.events.subscribe()
    }
}

/// The half of a [`Node`] that runs. Dropping it leaves every computer.
#[derive(Debug)]
pub struct Service(Node);

impl Service {
    /// Keeps the connections to the paired computers, and answers those who come to `listener`,
    /// until `stop` ends. Then it ends the agents here, tells their homes, says goodbye, and stores
    /// what is not stored yet. That takes
    /// [`HOST_CLOSE_DEADLINE`](crate::host::HOST_CLOSE_DEADLINE),
    /// [`LAST_NEWS_DEADLINE`](super::LAST_NEWS_DEADLINE) and [`LAST_STORE_DEADLINE`] at the most.
    ///
    /// Nobody gives this computer an order before this is polled. So end first whatever agents an
    /// earlier run left behind when it crashed.
    pub async fn run(
        self,
        listener: Option<Box<dyn Listener>>,
        stop: impl Future<Output = ()> + Send,
    ) {
        let Self(node) = &self;
        node.start();
        let listens = async {
            match listener {
                Some(listener) => listen(node, listener).await,
                None => pending().await,
            }
        };
        let stops = async {
            stop.await;
            node.host().close().await;
        };
        tokio::select! {
            never = listens => match never {},
            () = stops => {}
        }
        for keeper in node.leave() {
            drop(keeper.await);
        }
        // The process may end after this, and nobody may have waited until the last change was stored.
        // A task of its own, since it must keep its turn for as long as the disk writes.
        let stores = spawn("mesh.keep", node.clone().store());
        if timeout(LAST_STORE_DEADLINE, stores).await.is_err() {
            tracing::warn!("this computer's Mesh file may be an old one: the disk does not answer");
        }
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        drop(self.0.leave());
    }
}
