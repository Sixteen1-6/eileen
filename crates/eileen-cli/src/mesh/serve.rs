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
//! - **What a person sees** is who is paired, where this computer is reached and where it looks for
//!   its home, and who comes and goes ([`News`]). The rest is in the logs.
//! - **A terminal that stands still holds up nothing.** Whoever writes to one waits for as long as
//!   somebody selects text in it or has stopped it with Ctrl+S. So a thread of its own writes, and
//!   the end does not wait for that one for long.

mod news;

use std::fmt;
use std::future::{Future, pending};
use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::ids::SessionId;
use eileen_contracts::ports::ShutdownSignal as _;
use eileen_mesh::backend::Carried;
use eileen_mesh::host::Host;
use eileen_mesh::roster::Paired;
use eileen_mesh::serve::{Listener, Node, Parts, Service, Tcp};
use eileen_mesh::tools::{self, MeshTools};
use eileen_rt::channel::{self, Receiver};
use eileen_rt::task::spawn_blocking;
use eileen_runtime::cli::{CliError, Process, Root};
use eileen_runtime::driver::Shutdown;
use eileen_stdx::ids::OsIds;
use eileen_supervisor::ipc::refuses_what_other_runs_started;
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::time::timeout;

use self::news::News;
use super::door::{self, MAX_WAITING};
use super::folder::{Folder, Held, draw};
use super::hub::{Hub, HubError, OwnersCall};
use super::pairing::{listen, reached_at};
use super::starter::{self, Door, owner_pipe};
use super::{MeshError, RELEASE};
use crate::wiring::core_config;
use crate::wiring::routes::stub::Stub;

/// How long the end waits for the terminal. One that stands still is left behind.
const TERMINAL_ENDS: Duration = Duration::from_secs(2);

/// `eileen mesh serve`.
pub(super) fn serve(at: SocketAddr) -> Result<(), MeshError> {
    let held = Folder::usual()?.hold()?;
    Process::scope(held.folder().path(), |process| {
        let made = process.enter(|root| {
            let pipe = owner_pipe(root.session);
            Served::make(root, Setup { held: &held, at, pipe, stub: None })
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
    /// The name of its owner's pipe: [`owner_pipe`], or a test's own.
    pub pipe: String,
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
        let Setup { held, at, pipe, stub } = setup;
        let roster = held.roster()?;
        if roster.paired().is_empty() {
            return Err(MeshError::Alone);
        }
        let gives_orders = roster.paired().iter().any(|one| !one.home());
        // First, since a port is what most often is taken.
        let listener =
            if gives_orders { Some(listen(at, MeshError::TheirPortTaken)?) } else { None };
        let opens = gives_orders && refuses_what_other_runs_started();
        let (calls, taken) = channel::bounded("mesh.calls", MAX_WAITING);
        let tools = tools::specs().map_err(|error| CliError::Wiring(error.to_string()))?;
        let session_file = Some(held.folder().session_file());
        let door = opens.then(|| Door { session_file, tools, calls });
        let (hub, starter) = starter::make(root, &core_config().config.routing, pipe, door, stub)?;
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
        let door = opens.then(|| (taken, MeshTools::new(backend, clock, Arc::new(OsIds))));
        let (data_dir, session) = (root.data_dir.to_path_buf(), root.session);
        Ok(Self { hub, data_dir, session, node, service, listener, door, at })
    }

    /// Runs the node until `shutdown`, and says in `shown` what a person wants to know of it.
    ///
    /// # Errors
    ///
    /// When a part of it ended by itself.
    pub async fn run<W: Write + Send + 'static>(
        self,
        shutdown: Shutdown,
        shown: W,
    ) -> Result<(), MeshError> {
        let Self { hub, data_dir, session, node, service, listener, door, at } = self;
        let (lines, opens) = (hub.lines(), door.is_some());
        let (goes_on, ended) = oneshot::channel::<()>();
        let over = {
            let shutdown = shutdown.clone();
            async move {
                tokio::select! {
                    () = shutdown.wait() => {}
                    // However this ends.
                    _ = ended => {}
                }
            }
        };
        // From here on, so that whoever comes first is told too.
        let news = News::new(&node, greeting(&paired(&node), &reached_at(at), opens));
        let terminal = spawn_blocking("mesh.terminal", move || {
            Handle::current().block_on(news.show(shown, over));
        });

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
        };
        drop(goes_on);
        // It may stand still for as long as somebody holds it.
        drop(timeout(TERMINAL_ENDS, terminal).await);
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

/// Where this computer looks for a home.
fn places(home: &Paired) -> String {
    home.reach().join(" or ")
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
        for home in paired.iter().filter(|one| one.home()) {
            lines.push(format!("This computer looks for {} at {}.", home.label(), places(home)));
        }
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

#[cfg(test)]
mod tests {
    mod nodes;

    use std::cell::RefCell;

    use eileen_mesh::host::SessionStarter;
    use eileen_mesh::roster::Roster;
    use eileen_mesh::serve::Network;
    use eileen_stdx::clock::{Clock, SystemClock};

    use super::super::pairing::Nobody;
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

    pub(super) fn node(
        roster: Roster,
        starter: impl SessionStarter + 'static,
        network: impl Network + 'static,
    ) -> (Node, Service) {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let parts = Parts {
            roster,
            keep: Box::new(|_| Ok(())),
            host: Host::new(Box::new(starter), Arc::clone(&clock)),
            release: RELEASE.to_owned(),
            random: Box::new(draw),
            clock,
            network: Box::new(network),
        };
        Node::new(parts).unwrap()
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
             Agents started from desk run here, with your own access.\n\
             This computer looks for desk at 192.0.2.7:46370."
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
