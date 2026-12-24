//! `eileen mesh serve`: this computer's node (BUILD.md section 6.13, stage S2). It keeps the
//! connections to the paired computers, runs the agents of the one this computer joined, and gives
//! Mesh's tools to the person's own Claude where this computer gives the orders.
//!
//! - **Only what is needed is open.** A computer that only joined another opens no port and no
//!   door. One that gives orders listens for its computers, and opens the door where the system
//!   shows which processes Eileen started (`ipc::refuses_what_other_runs_started`).
//! - **It ends in order.** The agents end first, while what they work through still runs and their
//!   home can still hear how they ended. Then that ends, and last the process
//!   ([`Process`]).
//! - **What a crashed node leaves.** On Windows and Linux its agents end with it. On macOS their
//!   input closes, and Claude ends after the turn it is on.
//! - **What a person sees** is who is paired, where this computer is reached, and who comes and
//!   goes. The rest is in the logs.

use std::convert::Infallible;
use std::fmt;
use std::future::{Future, pending};
use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;

use eileen_contracts::ids::SessionId;
use eileen_contracts::ports::ShutdownSignal as _;
use eileen_mesh::backend::{Carried, Carry as _, Happened, MeshEvent};
use eileen_mesh::host::Host;
use eileen_mesh::roster::Paired;
use eileen_mesh::serve::{Listener, Node, Parts, Service, Tcp};
use eileen_mesh::tools::{self, MeshTools};
use eileen_rt::channel::{self, Receiver};
use eileen_runtime::cli::{CliError, Process, Root};
use eileen_runtime::driver::Shutdown;
use eileen_stdx::rng::CoreRng;
use eileen_supervisor::ipc::refuses_what_other_runs_started;
use tokio::sync::broadcast::{self, error::RecvError};

use super::door::{self, MAX_WAITING};
use super::folder::{Folder, Held, draw};
use super::hub::{Hub, HubError, OwnersCall};
use super::pairing::{listen, reached_at};
use super::starter::{self, Door, owner_pipe};
use super::{MeshError, RELEASE};
use crate::wiring::core_config;
use crate::wiring::routes::stub::Stub;

/// `eileen mesh serve`.
pub(super) fn serve(at: SocketAddr) -> Result<(), MeshError> {
    let held = Folder::usual()?.hold()?;
    Process::scope(held.folder().path(), |process| {
        let random = Process::rng()?;
        let made = process.enter(|root| {
            let pipe = owner_pipe(root.session);
            Served::make(root, Setup { held: &held, at, pipe, random, stub: None })
        })?;
        process.run("Mesh", |shutdown| made.run(shutdown, io::stdout()))
    })
}

/// What a node is told when it starts.
#[derive(Debug)]
pub struct Setup<'a> {
    /// What this computer keeps for Mesh.
    pub held: &'a Held,
    /// Where it listens, if another computer takes its orders.
    pub at: SocketAddr,
    /// The name of its door's pipe: [`owner_pipe`], or a test's own.
    pub pipe: String,
    /// Makes the ids of what is asked of other computers.
    pub random: CoreRng,
    /// Plays the claude CLI, when there is one.
    pub stub: Option<Stub>,
}

/// A node with all it needs, made and not yet running.
pub struct Served {
    hub: Hub,
    data_dir: PathBuf,
    session: SessionId,
    node: Node,
    service: Service,
    listener: Option<Box<dyn Listener>>,
    door: Option<(Receiver<OwnersCall>, MeshTools)>,
    at: SocketAddr,
}

impl Served {
    /// Makes a node. Needs the process's tokio runtime entered.
    ///
    /// # Errors
    ///
    /// [`MeshError::Alone`] when no computer is paired with this one, or the part that could not be
    /// made.
    pub fn make(root: &Root<'_>, setup: Setup<'_>) -> Result<Self, MeshError> {
        let Setup { held, at, pipe, random, stub } = setup;
        let roster = held.roster()?;
        if roster.paired().is_empty() {
            return Err(MeshError::Alone);
        }
        let gives_orders = roster.paired().iter().any(|one| !one.home());
        // First, since a port is what most often is taken.
        let listener = if gives_orders { Some(listen(at)?) } else { None };
        let opens = gives_orders && refuses_what_other_runs_started();
        let (calls, taken) = channel::bounded("mesh.calls", MAX_WAITING);
        let tools = tools::specs().map_err(|error| CliError::Wiring(error.to_string()))?;
        let session_file = held.folder().session_file();
        let door = opens.then(|| Door { pipe, session_file, tools, calls });
        let (hub, starter) = starter::make(root, &core_config().config.routing, door, stub)?;
        let clock = Arc::clone(root.clock);
        let (node, service) = Node::new(Parts {
            roster,
            keep: held.keep(),
            host: Host::new(Box::new(starter), Arc::clone(&clock)),
            release: RELEASE.to_owned(),
            random: Box::new(draw),
            clock: Arc::clone(&clock),
            network: Box::new(Tcp::default()),
        })?;
        let backend = Arc::new(Carried(node.clone()));
        let door = opens.then(|| (taken, MeshTools::new(backend, clock, random)));
        let (data_dir, session) = (root.data_dir.to_path_buf(), root.session);
        Ok(Self { hub, data_dir, session, node, service, listener, door, at })
    }

    /// Runs the node until `shutdown`, and says in `shown` what a person wants to know of it.
    ///
    /// # Errors
    ///
    /// When a part of it ended by itself.
    pub async fn run<W: Write>(self, shutdown: Shutdown, mut shown: W) -> Result<(), MeshError> {
        let Self { hub, data_dir, session, node, service, listener, door, at } = self;
        let (lines, opens) = (hub.lines(), door.is_some());
        // Nobody can read it when it cannot be written.
        drop(writeln!(shown, "{}", greeting(&paired(&node), &reached_at(at), opens)));
        // From here on, so that whoever comes first is told too.
        let events = node.events();
        let (failed, parts) = (Shutdown::new(), Shutdown::new());
        let stop = async {
            tokio::select! {
                () = shutdown.wait() => {}
                () = failed.wait() => {}
            }
        };
        let answers = async {
            match door {
                Some((calls, tools)) => door::answer(calls, tools, lines).await,
                None => pending().await,
            }
        };
        let hub = hub.run(&data_dir, session, parts.clone());
        let (hub, service) = (pin!(hub), pin!(service.run(listener, stop)));
        let ends = in_order(hub, service, &failed, &parts);
        let ended = tokio::select! {
            biased;
            ended = ends => ended,
            never = answers => match never {},
            never = tell(&node, events, &mut shown) => match never {},
        };
        ended.map_err(|error| CliError::Stopped(error.to_string()).into())
    }
}

impl fmt::Debug for Served {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Served").field("node", &self.node).finish_non_exhaustive()
    }
}

/// Runs both, and ends the `service` with its agents before the `hub` they work through. When the
/// hub ends by itself, so does the service.
async fn in_order(
    mut hub: impl Future<Output = Result<(), HubError>> + Unpin,
    mut service: impl Future<Output = ()> + Unpin,
    failed: &Shutdown,
    parts: &Shutdown,
) -> Result<(), HubError> {
    tokio::select! {
        biased;
        ended = &mut hub => {
            failed.trigger();
            service.await;
            ended
        }
        () = &mut service => {
            parts.trigger();
            hub.await
        }
    }
}

fn paired(node: &Node) -> Vec<Paired> {
    node.paired().into_iter().map(|(paired, _)| paired).collect()
}

/// What a person reads first.
fn greeting(paired: &[Paired], place: &str, opens: bool) -> String {
    let called = |home: bool| {
        let which = paired.iter().filter(|one| one.home() == home);
        which.map(Paired::label).collect::<Vec<_>>().join(", ")
    };
    let (homes, others) = (called(true), called(false));
    let mut lines = vec!["Mesh runs until you press Ctrl+C or close this window.".to_owned()];
    if !homes.is_empty() {
        lines.push(format!("Agents started from {homes} run here, with your own access."));
    }
    if !others.is_empty() {
        lines.push(format!("This computer is reached at {place} by {others}."));
        lines.push(if opens {
            "Claude Code gets the tools for it from the MCP server `eileen mesh mcp`.".to_owned()
        } else {
            "Claude Code gets no tools for it on this system yet.".to_owned()
        });
    }
    lines.join("\n")
}

/// Says who comes and who goes, for as long as it is polled.
async fn tell<W: Write>(
    node: &Node,
    mut events: broadcast::Receiver<MeshEvent>,
    shown: &mut W,
) -> Infallible {
    loop {
        let (machine, how) = match events.recv().await {
            Ok(event) => match event.what {
                Happened::Up => (event.machine, "is connected"),
                Happened::Away => (event.machine, "is away"),
                Happened::News(_) | Happened::Lost { .. } | Happened::Gone { .. } => continue,
            },
            Err(RecvError::Lagged(_)) => continue,
            Err(RecvError::Closed) => return pending().await,
        };
        let paired = paired(node);
        if let Some(one) = paired.iter().find(|one| one.machine() == Some(&machine)) {
            drop(writeln!(shown, "{} {how}.", one.label()));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use eileen_mesh::roster::Roster;

    use super::*;

    #[tokio::test]
    async fn the_agents_end_before_what_they_work_through() {
        let (failed, parts) = (Shutdown::new(), Shutdown::new());
        let ended = RefCell::new(Vec::new());
        let hub = async {
            parts.wait().await;
            ended.borrow_mut().push("hub");
            Ok(())
        };
        let service = async { ended.borrow_mut().push("service") };
        assert_eq!(in_order(pin!(hub), pin!(service), &failed, &parts).await, Ok(()));
        assert_eq!(ended.into_inner(), ["service", "hub"]);
        assert!(!failed.is_triggered());
    }

    #[tokio::test]
    async fn a_hub_that_ends_by_itself_ends_the_agents_and_says_why() {
        let (failed, parts) = (Shutdown::new(), Shutdown::new());
        let ended = RefCell::new(false);
        let hub = async { Err(HubError::Ended("harness")) };
        let service = async {
            failed.wait().await;
            *ended.borrow_mut() = true;
        };
        let why = in_order(pin!(hub), pin!(service), &failed, &parts).await;
        assert_eq!(why, Err(HubError::Ended("harness")));
        assert!(ended.into_inner(), "no agent goes on without it");
    }

    #[test]
    fn a_person_reads_who_may_do_what() {
        let mut roster = Roster::new([0; 16], [200; 32]).unwrap();
        let key = |number| Roster::new([number; 16], [number; 32]).unwrap().keys().public();
        roster.pair(key(1), "desk", Some("192.0.2.7:46370")).unwrap();
        let place = "192.0.2.9:46370";
        let joined = greeting(roster.paired(), place, false);
        assert_eq!(
            joined,
            "Mesh runs until you press Ctrl+C or close this window.\n\
             Agents started from desk run here, with your own access."
        );
        roster.pair(key(2), "laptop", None).unwrap();
        roster.pair(key(3), "tower", None).unwrap();
        let both = greeting(roster.paired(), place, true);
        let more = format!(
            "\nThis computer is reached at {place} by laptop, tower.\n\
             Claude Code gets the tools for it from the MCP server `eileen mesh mcp`."
        );
        assert_eq!(both, joined + &more);
        let shut = greeting(roster.paired(), place, false);
        assert!(shut.ends_with("Claude Code gets no tools for it on this system yet."), "{shut}");
    }
}
