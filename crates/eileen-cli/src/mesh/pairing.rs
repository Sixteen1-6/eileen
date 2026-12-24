//! `eileen mesh pair` and `eileen mesh join`: a person pairs two of their computers with a code and
//! a yes (decision D96). The one that shows the code is the other's home, and gives it orders from
//! then on.
//!
//! - **The code is typed, never passed on.** A shell keeps what was typed and other programs read a
//!   program's arguments, so the command to run on the other computer is shown without the code,
//!   and that one asks for it.
//! - **Each yes is a name.** On both computers the person sees the fingerprint of the other one,
//!   to compare with what that one shows as its own, and goes on by calling it something, which
//!   nobody does without reading the question.
//! - **Whoever joins is told what that allows** before the code is asked for (BUILD.md section
//!   6.13).
//! - Nobody else is dialled meanwhile, and no agent runs: that is `eileen mesh serve`'s.
//!
//! # Prior art
//!
//! Read on 2026-12-24: magic-wormhole (fbe1a35, `cli/cmd_send.py`) and croc (2008063,
//! `src/cli/cli.go`).
//!
//! - Taken: the whole command for the other computer is shown, ready to type (both).
//! - Better here: both put the code into that command (croc calls it insecure and offers a variable
//!   in its place). And both compare the two computers only when asked to, by a yes or no.

use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::Arc;

use eileen_contracts::mesh::{AgentEnd, RouteOffer, StartAgent};
use eileen_contracts::ports::ShutdownSignal as _;
use eileen_mesh::conn::End;
use eileen_mesh::host::{Host, Running, Session, SessionStarter};
use eileen_mesh::link::{PairingCode, PublicKey};
use eileen_mesh::roster::Paired;
use eileen_mesh::serve::{Later, Listener, Network, Node, NodeError, Parts, Service, Tcp, Way};
use eileen_runtime::cli::Process;
use eileen_stdx::clock::Clock;
use eileen_supervisor::ipc::refuses_what_other_runs_started;
use tokio::net::TcpListener;
use tokio::sync::Notify;

use super::folder::{Folder, Held, draw};
use super::talk::{Talk, is_somebody_there};
use super::{MeshError, RELEASE, USUAL, cannot};

/// `eileen mesh pair`.
pub(super) fn pair(at: SocketAddr) -> Result<(), MeshError> {
    if !refuses_what_other_runs_started() {
        // Its node would open no door to the person's own Claude, and nothing else gives orders.
        return Err(MeshError::OnlyJoins);
    }
    somebody("eileen mesh pair")?;
    let held = Folder::usual()?.hold()?;
    Process::scope(held.folder().path(), |process| {
        let (node, listener) = process.enter(|root| {
            let node = only_pairs(&held, root.clock, Box::new(Nobody))?;
            Ok::<_, MeshError>((node, listen(at)?))
        })?;
        process.run("pairing", |shutdown| async move {
            let mut talk = Talk::here()?;
            tokio::select! {
                paired = shows_a_code(node, listener, at, &mut talk) => paired,
                () = shutdown.wait() => Ok(()),
            }
        })
    })
}

/// `eileen mesh join`.
pub(super) fn join(place: Option<String>) -> Result<(), MeshError> {
    somebody("eileen mesh join")?;
    let held = Folder::usual()?.hold()?;
    Process::scope(held.folder().path(), |process| {
        let (node, _) = process.enter(|root| {
            let tcp = Box::new(Tcp::default());
            only_pairs(&held, root.clock, tcp)
        })?;
        process.run("pairing", |shutdown| async move {
            let mut talk = Talk::here()?;
            tokio::select! {
                joined = asks_for_a_code(&node, place, &mut talk) => joined,
                () = shutdown.wait() => Ok(()),
            }
        })
    })
}

fn somebody(command: &'static str) -> Result<(), MeshError> {
    if is_somebody_there() { Ok(()) } else { Err(MeshError::NobodyThere(command)) }
}

/// This computer's node while it only pairs.
///
/// # Errors
///
/// When what is kept about this computer cannot be used.
pub fn only_pairs(
    held: &Held,
    clock: &Arc<dyn Clock>,
    network: Box<dyn Network>,
) -> Result<(Node, Service), MeshError> {
    let clock = Arc::clone(clock);
    Ok(Node::new(Parts {
        roster: held.roster()?,
        keep: held.keep(),
        host: Host::new(Box::new(Nobody), Arc::clone(&clock)),
        release: RELEASE.to_owned(),
        random: Box::new(draw),
        clock,
        network,
    })?)
}

/// Runs no agent, and reaches no computer.
#[derive(Debug)]
pub struct Nobody;

impl SessionStarter for Nobody {
    fn offers(&self) -> Vec<RouteOffer> {
        Vec::new()
    }

    fn run(&self, _start: StartAgent, _session: Session) -> Running {
        Box::pin(async { AgentEnd::NotStarted })
    }
}

impl Network for Nobody {
    fn ways<'a>(&'a self, _place: &'a str) -> Later<'a, Vec<Way>> {
        Box::pin(async { Vec::new() })
    }
}

/// Listens for other computers. Needs the tokio runtime entered.
///
/// # Errors
///
/// [`MeshError::PortTaken`] when another program listens there.
pub fn listen(at: SocketAddr) -> Result<Box<dyn Listener>, MeshError> {
    let failed = |error: io::Error| {
        if error.kind() == io::ErrorKind::AddrInUse {
            return MeshError::PortTaken(at.port());
        }
        cannot("listen for your other computers")(error)
    };
    let socket = std::net::TcpListener::bind(at).map_err(failed)?;
    socket.set_nonblocking(true).map_err(failed)?;
    Ok(Box::new(TcpListener::from_std(socket).map_err(failed)?))
}

/// Where other computers reach what listens `at` this one, as far as it can tell by itself.
pub(super) fn reached_at(at: SocketAddr) -> String {
    if !at.ip().is_unspecified() {
        return at.to_string();
    }
    let port = at.port();
    match address() {
        Some(address) => format!("{address}:{port}"),
        None => format!("ADDRESS-OF-THIS-COMPUTER:{port}"),
    }
}

/// This computer's address on the network it reaches others by. Nothing is sent to find it out.
fn address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // An address kept for documents (RFC 5737), so the way there is the way to any other.
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let own = socket.local_addr().ok()?.ip();
    (!own.is_loopback() && !own.is_unspecified()).then_some(own)
}

/// Shows a code, and lets in the computer it is typed on once the person calls it something. The
/// `listener` listens `at` this address.
///
/// # Errors
///
/// When nobody came in time, or the two did not pair.
pub async fn shows_a_code<W: Write + Send>(
    (node, service): (Node, Service),
    listener: Box<dyn Listener>,
    at: SocketAddr,
    talk: &mut Talk<W>,
) -> Result<(), MeshError> {
    let over = Notify::new();
    let lets_in = async {
        let done = lets_in(&node, at, talk).await;
        over.notify_one();
        done
    };
    let (done, ()) = tokio::join!(lets_in, service.run(Some(listener), over.notified()));
    done
}

async fn lets_in<W: Write + Send>(
    node: &Node,
    at: SocketAddr,
    talk: &mut Talk<W>,
) -> Result<(), MeshError> {
    let (invite, place) = (node.invite(None)?, reached_at(at));
    talk.say(&format!(
        "On the other computer, run\n\n    eileen mesh join {place}\n\nand type this code there \
         within a minute. It is good for one computer.\n\n    {}\n\nThis computer's fingerprint \
         is\n\n    {}\n\nIf this computer asks whether eileen may take connections from others, \
         allow it.\n",
        invite.code().text(),
        node.fingerprint()
    ))?;
    let guest = invite.guest().await.ok_or(MeshError::NobodyCame)?;
    talk.say(&format!(
        "A computer has the code. Its fingerprint is\n\n    {}\n\nLet it in only if the other \
         computer shows the same one. Give it a name to let it in, or press only Enter to turn it \
         away.",
        guest.key().fingerprint()
    ))?;
    let others = others(node, guest.key());
    let mut refused = false;
    let answer = async {
        let name = names(&others, talk).await;
        refused = !matches!(name, Ok(Some(_)));
        name.ok().flatten()
    };
    let settled = guest.settle(answer).await;
    if refused {
        return talk.say("It was turned away. Nothing changed.");
    }
    let paired = settled?;
    // The other computer remembers where it reached this one.
    let here = if at == USUAL { String::new() } else { format!(" --listen {at}") };
    talk.say(&format!(
        "{} is paired with this computer. Now run `eileen mesh serve{here}` here and `eileen mesh \
         serve` there, and leave both running.",
        paired.label()
    ))
}

/// The computers this one is paired with, but the one with this `key`.
fn others(node: &Node, key: PublicKey) -> Vec<Paired> {
    let paired = node.paired().into_iter().map(|(paired, _)| paired);
    paired.filter(|one| one.key() != Some(key)).collect()
}

/// What the person calls the computer they were shown, which is none of the `others`. `None` when
/// they refuse it.
async fn names<W: Write + Send>(
    others: &[Paired],
    talk: &mut Talk<W>,
) -> Result<Option<String>, MeshError> {
    loop {
        let Some(name) = talk.ask("Name:").await? else { return Ok(None) };
        if !others.iter().any(|one| one.label().to_lowercase() == name.to_lowercase()) {
            return Ok(Some(name));
        }
        talk.say("Another computer has that name already. Give this one its own.")?;
    }
}

/// Asks for the code that the computer at `place` shows, and joins that one.
///
/// # Errors
///
/// When the two did not pair.
pub async fn asks_for_a_code<W: Write + Send>(
    node: &Node,
    place: Option<String>,
    talk: &mut Talk<W>,
) -> Result<(), MeshError> {
    talk.say(&format!(
        "If you go on, the other computer can start agents on this one. They run programs here, \
         and read and change files, with your own access, until you run `eileen mesh forget`.\n\n\
         This computer's fingerprint is\n\n    {}\n",
        node.fingerprint()
    ))?;
    let place = match place {
        Some(place) => place,
        None => match talk.ask("Where the other computer is, as it shows it (HOST:PORT):").await? {
            Some(typed) => typed,
            None => return talk.say("Nothing changed."),
        },
    };
    let home = loop {
        let Some(typed) = talk.ask("Code (press only Enter to stop):").await? else {
            return talk.say("Nothing changed.");
        };
        let code = match PairingCode::parse(&typed) {
            Ok(code) => code,
            Err(why) => {
                talk.say(&format!("That is no code: {why}."))?;
                continue;
            }
        };
        let mut refused = false;
        let joined = node.join(&place, &code, None, |key| {
            let (refused, talk) = (&mut refused, &mut *talk);
            async move {
                let name = goes_on(node, key, talk).await;
                *refused = !matches!(name, Ok(Some(_)));
                name.ok().flatten()
            }
        });
        match joined.await {
            _ if refused => return talk.say("Nothing changed."),
            Ok(home) => break home,
            Err(NodeError::NotPaired(End::TurnedAway)) => {
                talk.say("The code did not match. Look at it again.")?;
            }
            Err(error) => return Err(error.into()),
        }
    };
    talk.say(&format!(
        "This computer takes orders from {} now. Run `eileen mesh serve` here, and leave it \
         running.",
        home.label()
    ))
}

/// What the person calls the computer that has the code, whose key this is. `None` when it is not
/// the one they meant.
async fn goes_on<W: Write + Send>(
    node: &Node,
    key: PublicKey,
    talk: &mut Talk<W>,
) -> Result<Option<String>, MeshError> {
    talk.say(&format!(
        "The code is right. The other computer's fingerprint is\n\n    {}\n\nGo on only if it \
         shows the same one. Give it a name to take orders from it, or press only Enter to stop.",
        key.fingerprint()
    ))?;
    let name = names(&others(node, key), talk).await?;
    if name.is_some() {
        talk.say("Now answer the question on the other computer, if you have not yet.")?;
    }
    Ok(name)
}
