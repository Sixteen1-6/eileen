//! `eileen mesh pair` and `eileen mesh join`: a person pairs two of their computers with a code and
//! a yes (decision D96). The one that shows the code is the other's home, and gives it orders from
//! then on.
//!
//! - **The code is typed, never passed on.** A shell keeps what was typed and other programs read a
//!   program's arguments, so the command to run on the other computer is shown without the code,
//!   and that one asks for it.
//! - **Only the word `yes` is a yes.** Both computers show one value made of both keys
//!   ([`Candidate::comparison`]), and ask whether both show the same. An empty line, `no` and the
//!   end of the input are a no, and anything else is asked again. The person gives the other
//!   computer a name after that. A name alone was the yes once, so a stray letter was one too, and
//!   so was `no`.
//! - **Whoever joins is told what that allows** before the code is asked for (BUILD.md section
//!   6.13).
//! - **Being told to stop is a no**, unless both people have said yes by then. The other computer
//!   may count the two as paired from there on, so this one finishes the pairing first
//!   ([`Node::settled`]).
//! - Nobody else is dialled meanwhile, and no agent runs: that is `eileen mesh serve`'s.
//!
//! # Prior art
//!
//! Read on 2026-12-24: magic-wormhole (fbe1a35, `cli/cmd_send.py`) and croc (2008063,
//! `src/cli/cli.go`). Read on 2026-12-25: OpenSSH (fd66e88554, `confirm` in `sshconnect.c`).
//!
//! - Taken: the whole command for the other computer is shown, ready to type (magic-wormhole and
//!   croc). `yes` goes on, an empty line, `no` and the end of the input stop, and all else is asked
//!   again (OpenSSH, where the pasted fingerprint goes on too).
//! - Better here: magic-wormhole and croc put the code into that command (croc calls it insecure and
//!   offers a variable in its place), and compare the two computers only when asked to. OpenSSH
//!   reads the first word alone, so `yes but` is a yes there.

mod words;

use std::future::{Future, ready};
use std::io::{self, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex, PoisonError};

use eileen_contracts::mesh::{AgentEnd, RouteOffer, StartAgent};
use eileen_contracts::ports::ShutdownSignal as _;
use eileen_mesh::conn::End;
use eileen_mesh::host::{Host, Running, Session, SessionStarter};
use eileen_mesh::link::{PairingCode, PublicKey};
use eileen_mesh::roster::{Paired, Roster, RosterError};
use eileen_mesh::serve::{
    Candidate, Later, Listener, Network, Node, NodeError, Parts, Service, Tcp, Way,
};
use eileen_runtime::cli::Process;
use eileen_stdx::clock::Clock;
use eileen_supervisor::ipc::refuses_what_other_runs_started;
use tokio::net::TcpListener;
use tokio::sync::Notify;

use self::words::{
    ALLOWS, CODE, FINISHES, NAME, NO_NAME, NO_PLACE, NOTHING, ONLY_YES, OTHER_TOO, PLACE, SAME,
    Side, Stage, TAKEN, TAKEN_BACK, WRONG_CODE, invites,
};
use super::folder::{Folder, Held, draw};
use super::talk::{Talk, is_somebody_there};
use super::{MeshError, RELEASE, cannot, place};

/// `eileen mesh pair`.
pub(super) fn pair(at: SocketAddr) -> Result<(), MeshError> {
    if !refuses_what_other_runs_started() {
        // Its node would open no door to the person's own Claude, and nothing else gives orders.
        return Err(MeshError::OnlyJoins);
    }
    somebody("eileen mesh pair")?;
    let held = Folder::usual()?.hold()?;
    Process::scope(held.folder().path(), |process| {
        let (pairing, service, listener) = process.enter(|root| {
            let (pairing, service) = Pairing::new(&held, root.clock, Box::new(Nobody))?;
            Ok::<_, MeshError>((pairing, service, listen(at, MeshError::PortTaken)?))
        })?;
        process.run("pairing", |shutdown| async move {
            let mut talk = Talk::here()?;
            pairing.shows_a_code(service, (listener, at), &mut talk, shutdown.wait()).await
        })
    })
}

/// `eileen mesh join`.
pub(super) fn join(place: Option<String>) -> Result<(), MeshError> {
    somebody("eileen mesh join")?;
    let held = Folder::usual()?.hold()?;
    Process::scope(held.folder().path(), |process| {
        let (pairing, _) = process.enter(|root| {
            let tcp = Box::new(Tcp::default());
            Pairing::new(&held, root.clock, tcp)
        })?;
        process.run("pairing", |shutdown| async move {
            let mut talk = Talk::here()?;
            pairing.asks_for_a_code(place, &mut talk, shutdown.wait()).await
        })
    })
}

fn somebody(command: &'static str) -> Result<(), MeshError> {
    if is_somebody_there() { Ok(()) } else { Err(MeshError::NobodyThere(command)) }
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
/// `taken` with the port when another program listens there.
pub fn listen(at: SocketAddr, taken: fn(u16) -> MeshError) -> Result<Box<dyn Listener>, MeshError> {
    let failed = |error: io::Error| {
        if error.kind() == io::ErrorKind::AddrInUse {
            return taken(at.port());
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

/// One pairing, from this computer's side.
#[derive(Debug)]
pub struct Pairing<'a> {
    held: &'a Held,
    /// Who was paired before.
    before: Roster,
    /// Does nothing but pair.
    node: Node,
    /// How far the person here came.
    stage: Mutex<Stage>,
}

impl<'a> Pairing<'a> {
    /// One of the computer whose folder is `held`, and what runs while it shows a code.
    ///
    /// # Errors
    ///
    /// When what is kept about this computer cannot be used, or has no room for another one.
    pub fn new(
        held: &'a Held,
        clock: &Arc<dyn Clock>,
        network: Box<dyn Network>,
    ) -> Result<(Self, Service), MeshError> {
        let (clock, before) = (Arc::clone(clock), held.roster()?);
        if before.is_full() {
            return Err(RosterError::Full.into());
        }
        let (node, service) = Node::new(Parts {
            roster: held.roster()?,
            keep: held.keep(),
            host: Host::new(Box::new(Nobody), Arc::clone(&clock)),
            release: RELEASE.to_owned(),
            random: Box::new(draw),
            clock,
            network,
        })?;
        Ok((Self { held, before, node, stage: Mutex::default() }, service))
    }

    /// Shows a code, and lets in the computer it is typed on once the person says yes to it. The
    /// `listener` listens `at` this address. It is over at `stop` too.
    ///
    /// # Errors
    ///
    /// When nobody came in time, or the two did not pair.
    pub async fn shows_a_code<W: Write + Send>(
        &self,
        service: Service,
        (listener, at): (Box<dyn Listener>, SocketAddr),
        talk: &mut Talk<W>,
        stop: impl Future<Output = ()>,
    ) -> Result<(), MeshError> {
        let shows = async {
            let over = Notify::new();
            let lets_in = async {
                let done = self.lets_in(at, talk).await;
                over.notify_one();
                done
            };
            tokio::join!(lets_in, service.run(Some(listener), over.notified())).0
        };
        tokio::select! {
            biased;
            done = shows => return done,
            () = stop => {}
        }
        self.stopped(Side::Home(at), talk).await
    }

    /// Asks for the code that the computer at `place` shows, and joins that one. It is over at
    /// `stop` too.
    ///
    /// # Errors
    ///
    /// When the two did not pair.
    pub async fn asks_for_a_code<W: Write + Send>(
        &self,
        place: Option<String>,
        talk: &mut Talk<W>,
        stop: impl Future<Output = ()>,
    ) -> Result<(), MeshError> {
        tokio::select! {
            biased;
            done = self.joins(place, talk) => return done,
            () = stop => {}
        }
        self.stopped(Side::Other, talk).await
    }

    async fn lets_in<W: Write + Send>(
        &self,
        at: SocketAddr,
        talk: &mut Talk<W>,
    ) -> Result<(), MeshError> {
        let invite = self.node.invite(None)?;
        talk.say(&invites(&reached_at(at), &invite.code().text()))?;
        let guest = invite.guest().await.ok_or(MeshError::NobodyCame)?;
        let answer = self.asks(Side::Home(at), guest.candidate(), talk);
        let ended = guest.settle(answer).await;
        self.over(Side::Home(at), ended, talk)
    }

    async fn joins<W: Write + Send>(
        &self,
        place: Option<String>,
        talk: &mut Talk<W>,
    ) -> Result<(), MeshError> {
        talk.say(ALLOWS)?;
        let place = match place {
            Some(place) => place,
            None => match asks_where(talk).await? {
                Some(place) => place,
                None => return talk.say(NOTHING),
            },
        };
        let ended = loop {
            let typed = talk.ask(CODE).await?.unwrap_or_default();
            if typed.is_empty() {
                return talk.say(NOTHING);
            }
            let code = match PairingCode::parse(&typed) {
                Ok(code) => code,
                Err(why) => {
                    talk.say(&format!("That is no code: {why}."))?;
                    continue;
                }
            };
            let talks = &mut *talk;
            let joined = self.node.join(&place, &code, None, move |candidate| {
                self.asks(Side::Other, candidate, talks)
            });
            match joined.await {
                Err(NodeError::NotPaired(End::TurnedAway)) if self.stage() == Stage::Before => {
                    talk.say(WRONG_CODE)?;
                }
                ended => break ended,
            }
        };
        self.over(Side::Other, ended, talk)
    }

    /// Asks the person here about the computer they met. The name they give it comes with their yes.
    async fn asks<W: Write + Send>(
        &self,
        side: Side,
        candidate: Candidate,
        talk: &mut Talk<W>,
    ) -> Option<String> {
        self.comes_to(Stage::Asked);
        let name = self.names(side, candidate, talk).await;
        // What cannot be shown or read is a no.
        let name = name.ok().flatten();
        self.comes_to(if name.is_some() { Stage::Yes } else { Stage::No });
        name
    }

    /// What the person calls it, which is no other computer's name. `None` when they refuse it.
    async fn names<W: Write + Send>(
        &self,
        side: Side,
        candidate: Candidate,
        talk: &mut Talk<W>,
    ) -> Result<Option<String>, MeshError> {
        talk.say(&side.question(candidate.comparison()))?;
        if !both_show_the_same(talk).await? {
            return Ok(None);
        }
        let others = others(&self.node, candidate.key());
        while let Some(name) = talk.ask(NAME).await?.filter(|name| !is_no(name)) {
            // Whoever saw nothing happen after their yes types it once more.
            if ["", "yes", "y"].iter().any(|no_name| name.eq_ignore_ascii_case(no_name)) {
                talk.say(NO_NAME)?;
            } else if others.iter().any(|one| one.label().to_lowercase() == name.to_lowercase()) {
                talk.say(TAKEN)?;
            } else {
                talk.say(OTHER_TOO)?;
                return Ok(Some(name));
            }
        }
        Ok(None)
    }

    /// Says how it `ended`.
    fn over<W: Write>(
        &self,
        side: Side,
        ended: Result<Paired, NodeError>,
        talk: &mut Talk<W>,
    ) -> Result<(), MeshError> {
        match ended {
            Err(_) if self.stage() == Stage::No => talk.say(side.refused()),
            Ok(paired) => talk.say(&side.paired(paired.label())),
            Err(NodeError::NotPaired(end)) => {
                Err(MeshError::NotPaired { end, said: side.ended(self.stage(), end) })
            }
            Err(error) => Err(error.into()),
        }
    }

    /// The program was told to stop. That took the question away, and with it a yes that the other
    /// person had not met with theirs. One that they had is finished first.
    async fn stopped<W: Write>(&self, side: Side, talk: &mut Talk<W>) -> Result<(), MeshError> {
        let both = tokio::select! {
            biased;
            () = self.node.settled() => false,
            () = ready(()) => true,
        };
        if both {
            // The terminal may be gone, which is a stop too. This is finished all the same.
            drop(talk.say(FINISHES));
            self.node.settled().await;
        }
        // The node also has a pairing that could not be stored, so the file says what came of it.
        let said = match added(&self.before, &self.held.roster()?) {
            Some(label) => format!("You both had said yes. {}", side.paired(&label)),
            None if both => side.broke(),
            None if self.stage() == Stage::Yes => TAKEN_BACK.to_owned(),
            None => NOTHING.to_owned(),
        };
        drop(talk.say(&format!("\n{said}")));
        Ok(())
    }

    fn stage(&self) -> Stage {
        *self.stage.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn comes_to(&self, stage: Stage) {
        *self.stage.lock().unwrap_or_else(PoisonError::into_inner) = stage;
    }
}

/// Where the other computer is, as the person types it. `None` when they stop.
async fn asks_where<W: Write>(talk: &mut Talk<W>) -> Result<Option<String>, MeshError> {
    while let Some(typed) = talk.ask(PLACE).await? {
        // The last word, since the whole command may be pasted.
        let Some(last) = typed.split_whitespace().last() else { break };
        if let Ok(place) = place(last) {
            return Ok(Some(place));
        }
        talk.say(NO_PLACE)?;
    }
    Ok(None)
}

/// Whether the person says that both computers show the same value.
async fn both_show_the_same<W: Write>(talk: &mut Talk<W>) -> Result<bool, MeshError> {
    while let Some(typed) = talk.ask(SAME).await? {
        if typed.eq_ignore_ascii_case("yes") {
            return Ok(true);
        }
        if typed.is_empty() || is_no(&typed) {
            break;
        }
        talk.say(ONLY_YES)?;
    }
    Ok(false)
}

/// Whether somebody who types this says no.
fn is_no(typed: &str) -> bool {
    ["no", "n"].iter().any(|no| typed.eq_ignore_ascii_case(no))
}

/// The computers this one is paired with, but the one with this `key`.
fn others(node: &Node, key: PublicKey) -> Vec<Paired> {
    let paired = node.paired().into_iter().map(|(paired, _)| paired);
    paired.filter(|one| one.key() != Some(key)).collect()
}

/// What the person calls the computer that was paired, or paired anew, since `before`. One that
/// only told its id since then is as it was.
fn added(before: &Roster, now: &Roster) -> Option<String> {
    let is_same = |old: &Paired, one: &Paired| {
        let same = old.key() == one.key() && old.label() == one.label();
        same && old.home() == one.home() && old.reach() == one.reach()
    };
    let is_new = |one: &&Paired| !before.paired().iter().any(|old| is_same(old, one));
    now.paired().iter().find(is_new).map(|one| one.label().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_new_of_a_computer_says_that_it_was_paired() {
        let key = |number| Roster::new([number; 16], [number; 32]).unwrap().keys().public();
        let mut before = Roster::new([0; 16], [200; 32]).unwrap();
        before.pair(key(1), "desk", Some("192.0.2.7:46370")).unwrap();
        before.pair(key(2), "laptop", None).unwrap();
        let copy = |roster: &Roster| Roster::read(&roster.write()).unwrap();
        // What a computer tells of itself later pairs nothing.
        let mut now = copy(&before);
        now.met(key(2), Roster::new([2; 16], [2; 32]).unwrap().machine()).unwrap();
        assert_eq!(added(&before, &now), None);
        for (number, name, place) in [
            (2, "notebook", None),
            (1, "desk", Some("192.0.2.8:46370")),
            (1, "desk", None),
            (3, "tower", None),
        ] {
            let mut now = copy(&before);
            now.pair(key(number), name, place).unwrap();
            assert_eq!(added(&before, &now).as_deref(), Some(name), "{place:?}");
        }
        // Who gives the orders counts by itself too.
        let file = String::from_utf8(before.write()).unwrap();
        let now = Roster::read(file.replace("\"home\": false", "\"home\": true").as_bytes());
        assert_eq!(added(&before, &now.unwrap()).as_deref(), Some("laptop"));
    }
}
