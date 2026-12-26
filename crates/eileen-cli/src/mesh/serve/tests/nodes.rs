//! `eileen mesh serve` on one node, and another node that this one comes to. Both are as they run,
//! joined in memory, and so is all that `Served` does.

use std::future::pending;
use std::net::{IpAddr, Ipv4Addr};
use std::num::NonZeroUsize;
use std::sync::mpsc;

use eileen_contracts::core_io::EffectFamily;
use eileen_mesh::backend::{Carry as _, Happened};
use eileen_mesh::serve::{Later, Network, Way, Wire};
use eileen_rt::channel::Sender;
use eileen_rt::task::spawn;
use tokio::io::duplex;
use tokio::time::{Instant, advance, pause, sleep};

use super::*;
use crate::mesh::hub::tests::{part, quiet};

/// How long a test waits for what comes at once.
const HANG: Duration = Duration::from_secs(10);
const ROOM: NonZeroUsize = NonZeroUsize::new(16).unwrap();

/// The one way from a computer to its home.
struct Cable(Sender<Wire>);

impl Network for Cable {
    fn ways<'a>(&'a self, _place: &'a str) -> Later<'a, Vec<Way>> {
        let there = self.0.clone();
        let way: Way = Box::pin(async move {
            let (here, end) = duplex(1 << 16);
            if there.send(Box::new(end)).await.is_err() {
                pending::<()>().await;
            }
            let here: Wire = Box::new(here);
            Ok(here)
        });
        Box::pin(async { vec![way] })
    }
}

struct Socket(Receiver<Wire>);

impl Listener for Socket {
    fn accept(&mut self) -> Later<'_, io::Result<(Wire, IpAddr)>> {
        Box::pin(async {
            match self.0.recv().await {
                Some(wire) => Ok((wire, Ipv4Addr::LOCALHOST.into())),
                None => pending().await,
            }
        })
    }
}

/// What every agent of a hub sends, for a hub without any.
const NOTHING: &[EffectFamily] =
    &[EffectFamily::Worker, EffectFamily::Hook, EffectFamily::ToolReply];

/// `eileen mesh serve` over this node, which takes what comes through `socket`.
fn served(node: Node, service: Service, socket: Receiver<Wire>) -> Served {
    let hub = Hub::new(vec![quiet("quiet", NOTHING)], None).unwrap();
    let (data_dir, session) = (PathBuf::new(), SessionId::from_parts(1, 1));
    let at = SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 46370);
    let listener: Box<dyn Listener> = Box::new(Socket(socket));
    Served { hub, data_dir, session, node, service, listener: Some(listener), door: None, at }
}

/// A desk that gives the orders, a studio that takes them, and what goes from one to the other.
fn desk_and_studio() -> ((Node, Service), (Node, Service), Receiver<Wire>) {
    let [mut desk, mut studio] =
        [1, 2].map(|number| Roster::new([number; 16], [number; 32]).unwrap());
    studio.pair(desk.keys().public(), "desk", Some("desk:46370")).unwrap();
    desk.pair(studio.keys().public(), "studio", None).unwrap();
    let (cable, socket) = channel::bounded("test.cable", ROOM);
    (node(desk, Nobody, Nobody), node(studio, Nobody, Cable(cable)), socket)
}

/// A terminal that somebody stopped with Ctrl+S: it takes nothing until the test is over.
struct Stopped(mpsc::Receiver<()>);

impl Write for Stopped {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        // Long after the test would have failed.
        _ = self.0.recv_timeout(3 * HANG);
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_terminal_that_stands_still_holds_up_neither_the_node_nor_its_end() {
    let ((desk, desks), (studio, studios), socket) = desk_and_studio();
    let mut events = studio.events();
    let studios = spawn("test.studio", studios.run(None, pending()));
    let (_holds, stands_still) = mpsc::sync_channel(0);
    let shutdown = Shutdown::new();
    let runs = served(desk, desks, socket).run(shutdown.clone(), Stopped(stands_still));
    let desk = spawn("test.desk", runs);
    let came = timeout(HANG, events.recv()).await.expect("nobody came").unwrap();
    assert_eq!(came.what, Happened::Up);

    // While a thread stands still, a clock that was stopped goes on only by hand.
    pause();
    shutdown.trigger();
    let stops = Instant::now();
    while !desk.is_finished() {
        assert!(stops.elapsed() < 2 * TERMINAL_ENDS, "the end waits for the terminal");
        advance(Duration::from_millis(50)).await;
    }
    assert!(stops.elapsed() >= TERMINAL_ENDS, "a line on its way has time to get there");
    desk.await.unwrap().unwrap();
    studios.abort();
}

/// The clock stands still while the terminal's thread runs, so a wait for that one never ends.
#[tokio::test(start_paused = true)]
async fn a_node_that_fails_does_not_wait_for_a_terminal_that_nobody_told_to_stop() {
    let ((desk, desks), _studio, socket) = desk_and_studio();
    let hub = Hub::new(vec![part("ends", NOTHING, |_| async { Ok(()) })], None).unwrap();
    let starts = Instant::now();
    let fails = Served { hub, ..served(desk, desks, socket) }.run(Shutdown::new(), io::sink());
    assert!(timeout(HANG, fails).await.expect("a hang").is_err());
    assert!(starts.elapsed() < TERMINAL_ENDS);
}

#[tokio::test(start_paused = true)]
async fn a_person_reads_who_comes_and_goes_and_of_no_home_that_was_there() {
    let ((_desk, desks), (studio, studios), socket) = desk_and_studio();
    let news = || News::new(&studio, "Hello.".to_owned());
    let (mut news, mut late) = (news(), news());
    assert_eq!((news.next().await, late.next().await), ("Hello.".to_owned(), "Hello.".to_owned()));
    let stop = Shutdown::new();
    let studios = spawn("test.studio", studios.run(None, pending()));
    let ends = stop.clone();
    let listener: Box<dyn Listener> = Box::new(Socket(socket));
    let desks = spawn("test.desk", async move { desks.run(Some(listener), ends.wait()).await });
    let mut comes = studio.events();
    timeout(HANG, comes.recv()).await.expect("it did not come").unwrap();
    // The terminal stood still until long after the look for the homes was due.
    sleep(Duration::from_mins(1)).await;
    let next = timeout(HANG, news.next()).await;
    assert_eq!(next.as_deref(), Ok("desk is connected."));
    assert!(timeout(HANG, news.next()).await.is_err(), "nothing else happened");
    stop.trigger();
    desks.await.unwrap();
    let next = timeout(HANG, news.next()).await;
    assert_eq!(next.as_deref(), Ok("desk is away."));
    // And who reads only now does not read that it never came.
    assert_eq!(late.next().await, "desk is connected.");
    studios.abort();
}
