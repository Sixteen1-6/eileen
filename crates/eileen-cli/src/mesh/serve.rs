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
//! - **It asks the person** what the agents that this computer started elsewhere want a permission
//!   for (`asks`), where somebody is at its terminal and the system can tell that it is them. Where
//!   that is missing it does not offer to ask, so the other computers say no by themselves.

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
use eileen_mesh::backend::{Carried, Carry as _, Happened, MeshEvent};
use eileen_mesh::host::Host;
use eileen_mesh::roster::Paired;
use eileen_mesh::serve::{Listener, Node, Parts, Permits, Service, Tcp};
use eileen_mesh::tools::{self, MeshTools};
use eileen_rt::channel::{self, Receiver};
use eileen_runtime::cli::{CliError, Process, Root};
use eileen_runtime::driver::Shutdown;
use eileen_stdx::ids::OsIds;
use eileen_supervisor::ipc::refuses_what_other_runs_started;
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::asks::{name, terminal};
use super::door::{self, MAX_WAITING};
use super::folder::{Folder, Held, draw};
use super::hub::{Hub, HubError, OwnersCall};
use super::pairing::{listen, reached_at};
use super::starter::{self, Door, owner_pipe};
use super::talk::{Talk, is_somebody_there};
use super::{MeshError, RELEASE};
use crate::wiring::core_config;
use crate::wiring::person::{Person, person};
use crate::wiring::routes::stub::Stub;

/// How long the end waits for the terminal, which closes the system's window first.
const TERMINAL_ENDS: Duration = Duration::from_secs(4);

/// What a person reads about the agents that need their yes.
const ASKED_HERE: &str = "When an agent there needs your yes, you are asked here.";
const NOBODY_TYPES: &str =
    "An agent there that needs your yes is told no, since nobody can type here.";
const NO_CHECK: &str = "An agent there that needs your yes is told no, since Eileen cannot check \
                        on this system yet that it is you.";

/// `eileen mesh serve`.
pub(super) fn serve(at: SocketAddr) -> Result<(), MeshError> {
    let held = Folder::usual()?.hold()?;
    Process::scope(held.folder().path(), |process| {
        let made = process.enter(|root| {
            let pipe = owner_pipe(root.session);
            Served::make(root, Setup { held: &held, at, pipe, stub: None })
        })?;
        // A computer that gives no orders asks nobody anything.
        let asks = made.listener.is_some() && is_somebody_there();
        let talk = if asks { Talk::here()? } else { Talk::nobody(io::stdout()) };
        let person = if asks { person() } else { None };
        process.run("Mesh", |shutdown| made.run(shutdown, talk, person))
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
        let listener = if gives_orders { Some(listen(at)?) } else { None };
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

    /// Runs the node until `shutdown`, and says in `talk` what a person wants to know of it. Where
    /// this computer gives orders and somebody can type there, `person` is asked what its agents
    /// elsewhere want a permission for.
    ///
    /// # Errors
    ///
    /// When a part of it ended by itself.
    pub async fn run<W: Write + Send + 'static>(
        self,
        shutdown: Shutdown,
        mut talk: Talk<W>,
        person: Option<Person>,
    ) -> Result<(), MeshError> {
        let Self { hub, data_dir, session, node, service, listener, door, at } = self;
        let (lines, opens) = (hub.lines(), door.is_some());
        // Before the service runs, which tells the other computers whether anybody is asked here.
        let asker = asker(&node, listener.is_some() && talk.hears(), person).await;
        let asks = asker.as_ref().err().copied().unwrap_or(ASKED_HERE);
        // Nobody can read it when it cannot be written.
        drop(talk.say(&greeting(&paired(&node), &reached_at(at), opens, asks)));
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
        let (events, comes) = (node.events(), node.clone());
        let says = move |event: &MeshEvent| who_comes(&comes, event);
        let terminal = terminal::starts(talk, asker.ok(), events, says, over);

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

/// What asks the person here for the agents elsewhere, if `may_ask`, or what they read where nothing
/// does.
async fn asker(
    node: &Node,
    may_ask: bool,
    person: Option<Person>,
) -> Result<(Permits, Person), &'static str> {
    if !may_ask {
        return Err(NOBODY_TYPES);
    }
    match person {
        Some(person) if person.has_check().await => {
            node.permits(false).map(|permits| (permits, person)).ok_or(NO_CHECK)
        }
        Some(_) | None => Err(NO_CHECK),
    }
}

fn paired(node: &Node) -> Vec<Paired> {
    node.paired().into_iter().map(|(paired, _)| paired).collect()
}

/// What a person reads first. `asks` says what comes of an agent that needs their yes.
fn greeting(paired: &[Paired], place: &str, opens: bool, asks: &str) -> String {
    let called = |home: bool| {
        let which = paired.iter().filter(|one| one.home() == home);
        which.map(|one| name(one.label())).collect::<Vec<_>>().join(", ")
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
        lines.push(asks.to_owned());
    }
    lines.join("\n")
}

/// Who came or went, if `event` is that.
fn who_comes(node: &Node, event: &MeshEvent) -> Option<String> {
    let how = match event.what {
        Happened::Up => "is connected",
        Happened::Away => "is away",
        Happened::News(_) | Happened::Lost { .. } | Happened::Gone { .. } => return None,
    };
    let paired = paired(node);
    let one = paired.iter().find(|one| one.machine() == Some(&event.machine))?;
    Some(format!("{} {how}.", name(one.label())))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use eileen_mesh::roster::Roster;
    use eileen_platform::PlatformError;
    use eileen_stdx::clock::{Clock, SystemClock};

    use super::super::pairing::Nobody;
    use super::*;
    use crate::wiring::person::tests::Asked;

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

    /// A node with no agents, which reaches nobody.
    fn node() -> Node {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let parts = Parts {
            roster: Roster::new([0; 16], [200; 32]).unwrap(),
            keep: Box::new(|_| Ok(())),
            host: Host::new(Box::new(Nobody), Arc::clone(&clock)),
            release: RELEASE.to_owned(),
            random: Box::new(draw),
            clock,
            network: Box::new(Nobody),
        };
        Node::new(parts).unwrap().0
    }

    #[tokio::test]
    async fn the_other_computers_hear_of_somebody_to_ask_only_where_there_is() {
        let system = Asked::new();
        for (may_ask, person, has_check, why) in [
            (true, Some(system.person()), true, None),
            (false, Some(system.person()), true, Some(NOBODY_TYPES)),
            (true, Some(system.person()), false, Some(NO_CHECK)),
            (true, None, true, Some(NO_CHECK)),
        ] {
            let missing = PlatformError::Unavailable { what: "the check" };
            system.check.set_cannot_ask((!has_check).then_some(missing));
            let node = node();
            let given = asker(&node, may_ask, person).await;
            // Whoever takes it has the node say so at each greeting, and it can be taken once.
            assert_eq!(node.permits(false).is_some(), why.is_some(), "{why:?}");
            assert_eq!(given.err(), why);
        }
    }

    #[test]
    fn a_person_reads_who_may_do_what() {
        let mut roster = Roster::new([0; 16], [200; 32]).unwrap();
        let key = |number| Roster::new([number; 16], [number; 32]).unwrap().keys().public();
        roster.pair(key(1), "desk", Some("192.0.2.7:46370")).unwrap();
        let place = "192.0.2.9:46370";
        let joined = greeting(roster.paired(), place, false, ASKED_HERE);
        assert_eq!(
            joined,
            "Mesh runs until you press Ctrl+C or close this window.\n\
             Agents started from desk run here, with your own access."
        );
        roster.pair(key(2), "laptop", None).unwrap();
        roster.pair(key(3), "Kim's tower", None).unwrap();
        let both = greeting(roster.paired(), place, true, ASKED_HERE);
        let more = format!(
            "\nThis computer is reached at {place} by laptop, “Kim's tower”.\n\
             Claude Code gets the tools for it from the MCP server `eileen mesh mcp`.\n\
             When an agent there needs your yes, you are asked here."
        );
        assert_eq!(both, joined + &more);
        let shut = greeting(roster.paired(), place, false, NO_CHECK);
        let ends = format!("Claude Code gets no tools for it on this system yet.\n{NO_CHECK}");
        assert!(shut.ends_with(&ends), "{shut}");
    }
}
