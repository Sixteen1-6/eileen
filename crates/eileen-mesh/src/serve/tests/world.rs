//! Computers and the network between them, in memory.

use std::collections::BTreeMap;
use std::future::pending;
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex, MutexGuard, OnceLock};
use std::task::{Context, Poll};
use std::time::Duration;

use eileen_contracts::ids::WallTime;
use eileen_contracts::mesh::name;
use eileen_rt::task::spawn;
use eileen_stdx::clock::ManualClock;
use eileen_stdx::rng::CoreRng;
use serde_json::{Value, json};
use tokio::io::{
    AsyncRead, AsyncReadExt as _, AsyncWriteExt as _, DuplexStream, ReadBuf, ReadHalf, WriteHalf,
    duplex, join, sink, split,
};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

use super::SECOND;
use crate::backend::Reach;
use crate::conn::End;
use crate::host::Host;
use crate::host::tests::host;
use crate::link::PublicKey;
use crate::node::{Body, MachineId};
use crate::roster::Roster;
use crate::serve::{Later, Listener, Network, Node, Parts, Way, Wire};

/// Where the home listens in most tests.
pub(super) const HOME: &str = "home:1";

/// What becomes of a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Line {
    Open,
    /// Nothing arrives, and nobody is told.
    Held,
    Cut,
}

/// What becomes of one message on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fault {
    /// It is lost, and both ends see a cut.
    Cut,
    /// It arrives, and then both ends see a cut.
    CutAfter,
    /// It is lost with all that follows it, and nobody is told.
    Silence,
    /// It arrives this much later, and so does all that follows it.
    Late(Duration),
    /// A bit of it changes.
    Damage,
    /// It arrives twice.
    Twice,
}

/// A fault that comes to one message of a connection. Those of both ways are counted, and the end
/// of what comes one way is a message too.
pub(super) struct Strike {
    fault: Fault,
    /// How many messages come before that one.
    before: AtomicUsize,
    when: OnceLock<Instant>,
}

impl Strike {
    /// The fault, if this message is the one that it comes to.
    fn comes(&self) -> Option<Fault> {
        let comes = self.before.fetch_sub(1, Ordering::Relaxed) == 0;
        comes.then(|| {
            self.when.set(Instant::now()).unwrap();
            self.fault
        })
    }

    /// When it came, if it has.
    pub(super) fn when(&self) -> Option<Instant> {
        self.when.get().copied()
    }
}

type Arrival = io::Result<(Wire, IpAddr)>;

#[derive(Default)]
struct Place {
    door: Option<mpsc::Sender<Arrival>>,
    /// Whoever dials it waits for nothing.
    dark: bool,
    /// How long bytes take each way.
    delay: Duration,
    /// What comes to the next connection that is opened to it.
    strike: Option<Arc<Strike>>,
    /// Every connection that was opened to it.
    lines: Vec<watch::Sender<Line>>,
}

/// A network in memory. A clone is the same.
#[derive(Clone, Default)]
pub(super) struct Wires {
    places: Arc<Mutex<BTreeMap<String, Place>>>,
    /// How many nodes were made on it.
    nodes: Arc<AtomicU64>,
}

impl Wires {
    fn places(&self) -> MutexGuard<'_, BTreeMap<String, Place>> {
        self.places.lock().unwrap()
    }

    /// Listens at `place`. Whatever is sent to the other half arrives there too.
    pub(super) fn listen(&self, place: &str) -> (mpsc::Sender<Arrival>, Box<dyn Listener>) {
        let (door, arrivals) = mpsc::channel(64);
        self.places().entry(place.to_owned()).or_default().door = Some(door.clone());
        (door, Box::new(Door(arrivals)))
    }

    /// Whoever dials `other` too reaches who listens at `place`.
    pub(super) fn also(&self, other: &str, place: &str) {
        let mut places = self.places();
        let door = places[place].door.clone();
        places.entry(other.to_owned()).or_default().door = door;
    }

    pub(super) fn dark(&self, place: &str, dark: bool) {
        self.places().entry(place.to_owned()).or_default().dark = dark;
    }

    pub(super) fn delay(&self, place: &str, delay: Duration) {
        self.places().entry(place.to_owned()).or_default().delay = delay;
    }

    /// `fault` comes to a message of the next connection to `place`, when `before` others have.
    pub(super) fn strike(&self, place: &str, before: usize, fault: Fault) -> Arc<Strike> {
        let strike = Strike { fault, before: AtomicUsize::new(before), when: OnceLock::new() };
        let strike = Arc::new(strike);
        let mut places = self.places();
        places.entry(place.to_owned()).or_default().strike = Some(Arc::clone(&strike));
        strike
    }

    /// How many connections were opened to `place`.
    pub(super) fn opened(&self, place: &str) -> usize {
        self.places().get(place).map_or(0, |place| place.lines.len())
    }

    /// Does this to every connection that was opened to `place` so far.
    pub(super) fn all(&self, place: &str, line: Line) {
        for one in &self.places()[place].lines {
            one.send_replace(line);
        }
    }

    /// Opens a connection to `place` from the address `from`.
    pub(super) async fn open(&self, place: &str, from: IpAddr) -> Result<DuplexStream, End> {
        let ((near, inner_near), (inner_far, far)) = (duplex(1 << 16), duplex(1 << 16));
        let (dark, arrival) = {
            let mut places = self.places();
            let place = places.entry(place.to_owned()).or_default();
            let door = place.door.clone().filter(|door| !door.is_closed());
            if !place.dark && door.is_some() {
                let (line, strike) = (watch::Sender::new(Line::Open), place.strike.take());
                place.lines.push(line.clone());
                spawn("test.wire", wire(inner_near, inner_far, place.delay, line, strike));
            }
            let dark = place.dark;
            drop(places);
            (dark, door)
        };
        if dark {
            pending::<()>().await;
        }
        let door = arrival.ok_or(End::Unreachable)?;
        let stream: Wire = Box::new(far);
        door.send(Ok((stream, from))).await.map_err(|_| End::Unreachable)?;
        Ok(near)
    }
}

struct Door(mpsc::Receiver<Arrival>);

impl Listener for Door {
    fn accept(&mut self) -> Later<'_, Arrival> {
        Box::pin(async {
            match self.0.recv().await {
                Some(arrival) => arrival,
                None => pending().await,
            }
        })
    }
}

struct Broken;

impl AsyncRead for Broken {
    fn poll_read(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        _: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        panic!("a fault in this program")
    }
}

/// A connection on which this program meets a fault as soon as it reads.
pub(super) fn broken() -> Wire {
    Box::new(join(Broken, sink()))
}

/// How one computer reaches the others.
struct Reaches {
    wires: Wires,
    from: IpAddr,
}

impl Network for Reaches {
    fn ways<'a>(&'a self, place: &'a str) -> Later<'a, Vec<Way>> {
        // A place can stand for several addresses, as a name does: `one:1+two:1`.
        let way = |address: &str| -> Way {
            let (wires, address, from) = (self.wires.clone(), address.to_owned(), self.from);
            Box::pin(async move {
                let stream: Wire = Box::new(wires.open(&address, from).await?);
                Ok(stream)
            })
        };
        let ways = place.split('+').map(way).collect();
        Box::pin(async { ways })
    }
}

/// Carries bytes both ways until the line is cut or both ends closed it. As with TCP, an end that
/// is gone does not keep the other one from sending for a while.
async fn wire(
    near: DuplexStream,
    far: DuplexStream,
    delay: Duration,
    line: watch::Sender<Line>,
    strike: Option<Arc<Strike>>,
) {
    let ((near_read, near_write), (far_read, far_write)) = (split(near), split(far));
    let (mut cut, strike) = (line.subscribe(), strike.as_deref());
    let both = async {
        tokio::join!(
            one_way(near_read, far_write, delay, &line, strike),
            one_way(far_read, near_write, delay, &line, strike),
        )
    };
    tokio::select! {
        ((), ()) = both => {}
        cut = cut.wait_for(|line| *line == Line::Cut) => drop(cut.unwrap()),
    }
}

async fn one_way(
    mut from: ReadHalf<DuplexStream>,
    mut to: WriteHalf<DuplexStream>,
    delay: Duration,
    line: &watch::Sender<Line>,
    strike: Option<&Strike>,
) {
    let (mut buffer, mut state) = ([0; 4096], line.subscribe());
    loop {
        let length = from.read(&mut buffer).await.unwrap_or(0);
        sleep(delay).await;
        drop(state.wait_for(|line| *line != Line::Held).await.unwrap());
        let message = &mut buffer[..length];
        match strike.and_then(Strike::comes) {
            None => {}
            Some(Fault::Cut) => {
                line.send_replace(Line::Cut);
                return pending().await;
            }
            Some(Fault::CutAfter) => {
                drop(to.write_all(message).await);
                line.send_replace(Line::Cut);
                return pending().await;
            }
            Some(Fault::Silence) => {
                line.send_replace(Line::Held);
                return pending().await;
            }
            Some(Fault::Late(time)) => {
                line.send_replace(Line::Held);
                sleep(time).await;
                line.send_replace(Line::Open);
            }
            Some(Fault::Damage) => message.iter_mut().rev().take(1).for_each(|byte| *byte ^= 1),
            Some(Fault::Twice) => drop(to.write_all(message).await),
        }
        if message.is_empty() {
            drop(to.shutdown().await);
            return;
        }
        if to.write_all(message).await.is_err() {
            return;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_network_delays_holds_and_cuts_what_is_sent() {
    let wires = Wires::default();
    let (_door, mut listener) = wires.listen(HOME);
    wires.delay(HOME, SECOND);
    let mut near = wires.open(HOME, [10, 0, 0, 2].into()).await.unwrap();
    let (mut far, from) = listener.accept().await.unwrap();
    assert_eq!(from.to_string(), "10.0.0.2");
    let (began, mut read) = (Instant::now(), [0; 3]);
    near.write_all(b"one").await.unwrap();
    far.read_exact(&mut read).await.unwrap();
    assert_eq!((&read, began.elapsed()), (b"one", SECOND));
    wires.all(HOME, Line::Held);
    near.write_all(b"two").await.unwrap();
    assert!(timeout(100 * SECOND, far.read_exact(&mut read)).await.is_err(), "it is held");
    wires.all(HOME, Line::Open);
    far.read_exact(&mut read).await.unwrap();
    assert_eq!(&read, b"two");
    wires.all(HOME, Line::Cut);
    assert_eq!(far.read(&mut read).await.unwrap(), 0, "it is cut");
}

pub(super) fn roster(seed: u8) -> Roster {
    Roster::new([seed; 16], [seed; 32]).unwrap()
}

pub(super) fn key(seed: u8) -> PublicKey {
    roster(seed).keys().public()
}

pub(super) fn id(seed: u8) -> MachineId {
    MachineId::from_random([seed; 16])
}

pub(super) fn copy(roster: &Roster) -> Roster {
    Roster::read(&roster.write()).unwrap()
}

/// The same computer, whose first paired one is reached at `places`.
pub(super) fn reached_at(roster: &Roster, places: &[&str]) -> Roster {
    let mut file: Value = serde_json::from_slice(&roster.write()).unwrap();
    file["paired"][0]["reach"] = json!(places);
    Roster::read(&serde_json::to_vec(&file).unwrap()).unwrap()
}

/// What a computer stored, one after the other.
#[derive(Clone, Default)]
pub(super) struct Disk {
    pub(super) stored: Arc<Mutex<Vec<Vec<u8>>>>,
    pub(super) full: Arc<AtomicBool>,
    slow: Arc<Mutex<Option<Slow>>>,
}

/// A write that takes as long as the test wants.
#[derive(Clone)]
pub(super) struct Slow {
    begun: Arc<Notify>,
    goes_on: Arc<Barrier>,
}

impl Slow {
    /// Returns once the write has seen whether the disk is full. It runs on a thread of its own.
    pub(super) async fn begun(&self) {
        self.begun.notified().await;
    }

    /// Lets the write go on.
    pub(super) fn wait(&self) {
        self.goes_on.wait();
    }
}

impl Disk {
    /// What the next start would read.
    pub(super) fn last(&self) -> Roster {
        Roster::read(self.stored.lock().unwrap().last().unwrap()).unwrap()
    }

    /// The next write takes until the test waits here too.
    pub(super) fn takes_long(&self) -> Slow {
        let written = Slow { begun: Arc::new(Notify::new()), goes_on: Arc::new(Barrier::new(2)) };
        *self.slow.lock().unwrap() = Some(written.clone());
        written
    }

    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        let full = self.full.load(Ordering::Relaxed);
        let slow = self.slow.lock().unwrap().take();
        if let Some(written) = slow {
            written.begun.notify_one();
            written.wait();
        }
        if full {
            return Err(io::ErrorKind::StorageFull.into());
        }
        self.stored.lock().unwrap().push(bytes.to_vec());
        Ok(())
    }
}

/// What the computer `seed` is made of, which has the address 10.0.0.`seed`. Each time it is
/// another run of it.
pub(super) fn parts(roster: Roster, wires: &Wires, seed: u8) -> (Parts, Disk) {
    let disk = Disk::default();
    let run = wires.nodes.fetch_add(1, Ordering::Relaxed);
    let (stores, random) = (disk.clone(), Mutex::new(CoreRng::from_seed(run)));
    let parts = Parts {
        roster,
        keep: Box::new(move |bytes| stores.write(bytes)),
        host: host(),
        release: "0.1.0".to_owned(),
        random: Box::new(move |out| {
            random.lock().unwrap().fill_bytes(out);
            Ok(())
        }),
        clock: Arc::new(ManualClock::new(WallTime(5))),
        network: Box::new(Reaches { wires: wires.clone(), from: [10, 0, 0, seed].into() }),
    };
    (parts, disk)
}

/// A computer whose node runs. Dropping it ends the node.
pub(super) struct Computer {
    pub(super) node: Node,
    pub(super) host: Host,
    pub(super) disk: Disk,
    stop: oneshot::Sender<()>,
    runs: JoinHandle<()>,
}

impl Computer {
    pub(super) fn start((parts, disk): (Parts, Disk), listener: Option<Box<dyn Listener>>) -> Self {
        let host = parts.host.clone();
        let (node, service) = Node::new(parts).unwrap();
        let (stop, stopped) = oneshot::channel();
        let stopped = async {
            drop(stopped.await);
        };
        let runs = spawn("test.node", service.run(listener, stopped));
        Self { node, host, disk, stop, runs }
    }

    /// Closes it, and waits until it has.
    pub(super) async fn close(self) {
        self.stop.send(()).unwrap();
        self.runs.await.unwrap();
    }

    /// Drops what runs its node, and keeps the node.
    pub(super) fn stops_running(&self) {
        self.runs.abort();
    }

    /// Its Eileen crashes: it says no goodbye, and its connections to [`HOME`] are cut.
    pub(super) fn crash(self, wires: &Wires) {
        self.runs.abort();
        wires.all(HOME, Line::Cut);
    }

    /// How many agents were ever started on it.
    pub(super) fn agents(&self) -> usize {
        self.host.ask(name::LIST, Body::new()).unwrap()["agents"].as_array().unwrap().len()
    }

    /// Whether it reaches the first computer it is paired with.
    pub(super) fn other(&self) -> Reach {
        self.node.paired().remove(0).1
    }

    /// Waits until the one it is paired with is there.
    pub(super) async fn is_up(&self) {
        while !matches!(self.other(), Reach::Up { .. }) {
            sleep(Duration::from_millis(1)).await;
        }
    }
}

/// The rosters of two computers, 1 and 2, of which the second joined the first at [`HOME`].
pub(super) fn paired() -> (Roster, Roster) {
    let (mut home, mut node) = (roster(1), roster(2));
    home.pair(key(2), "worker", None).unwrap();
    node.pair(key(1), "desk", Some(HOME)).unwrap();
    (home, node)
}

/// Those two computers, connected.
pub(super) async fn connected(wires: &Wires) -> (Computer, Computer) {
    let (home, node) = paired();
    let home = Computer::start(parts(home, wires, 1), Some(wires.listen(HOME).1));
    let node = Computer::start(parts(node, wires, 2), None);
    home.is_up().await;
    node.is_up().await;
    (home, node)
}
