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
//!   its home, and who comes and goes (`news`). The rest is in the logs.
//! - **It asks the person** what the agents that this computer started elsewhere want a permission
//!   for (`asks`), where somebody is at its terminal and the system can tell that it is them. Where
//!   that is missing it does not offer to ask, so the other computers say no by themselves. Whoever
//!   is asked can also allow everything for a while (section 2.20).
//! - **What that let through stays on record** for 30 days in Mesh's folder (`Record`). Each start
//!   and each day removes what is older, also where nobody can be asked.
//! - **It shows the bypass mode** that the computer it joined has turned on for the agents here, and
//!   whoever sits here ends it with a line (`mode::node`). Where its output goes to no terminal,
//!   nobody would see it, and it allows nothing here.
//! - **It reads its terminal in the foreground alone.** In the background it would be stopped for
//!   that.
//! - **A terminal that stands still holds up nothing.** It has a thread of its own
//!   (`asks::terminal`), and the end does not wait for that one for long. A fault of that thread
//!   ends the rest, since nobody would read or answer anything any more.

mod news;

use std::convert::Infallible;
use std::fmt;
use std::future::{Future, pending};
use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::ids::SessionId;
use eileen_contracts::ports::ShutdownSignal as _;
use eileen_mesh::backend::{Carried, Carry as _};
use eileen_mesh::host::Host;
use eileen_mesh::roster::Paired;
use eileen_mesh::serve::{Listener, Node, Parts, Permits, Service, Tcp};
use eileen_mesh::tools::{self, MeshTools};
use eileen_platform::PlatformError;
use eileen_rt::channel::{self, Receiver};
use eileen_rt::task::spawn_blocking;
use eileen_runtime::cli::{CliError, Process, Root};
use eileen_runtime::driver::Shutdown;
use eileen_stdx::clock::Clock;
use eileen_stdx::ids::OsIds;
use eileen_supervisor::ipc::refuses_what_other_runs_started;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

use self::news::News;
use super::asks::name;
use super::asks::terminal::{self, Keeps, Record, Side};
use super::door::{self, MAX_WAITING};
use super::folder::{Folder, Held, draw};
use super::hub::{Hub, HubError, OwnersCall};
use super::mode::node::halves;
use super::pairing::{listen, reached_at};
use super::starter::{self, Door, owner_pipe};
use super::talk::{Talk, is_somebody_there, may_read};
use super::{MeshError, RELEASE};
use crate::wiring::core_config;
use crate::wiring::person::{Person, person};
use crate::wiring::routes::stub::Stub;

/// How long the end waits for the terminal, which closes the system's window first. One that stands
/// still is left behind, and that window goes with this process.
const TERMINAL_ENDS: Duration = Duration::from_secs(4);
/// How often what is too old goes from the record.
const DAY: Duration = Duration::from_hours(24);

/// What a person reads about the agents that need their yes.
const ASKED_HERE: &str = "When an agent there needs your yes, you are asked here. Type `allow \
                          everything` to let them work for an hour without asking.";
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
        let person = if made.listener.is_some() { person() } else { None };
        let reads = is_somebody_there() && may_read();
        let talk = if reads { Talk::here()? } else { Talk::output() };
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
    /// What this computer keeps for Mesh.
    folder: PathBuf,
    clock: Arc<dyn Clock>,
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
        let eileens = held.folder().eileens();
        let (hub, starter) =
            starter::make(root, eileens, &core_config().config.routing, pipe, door, stub)?;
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
        let tools = || MeshTools::new(backend, Arc::clone(&clock), Arc::new(OsIds));
        let door = opens.then(|| (taken, tools()));
        let (data_dir, session) = (root.data_dir.to_path_buf(), root.session);
        let folder = held.folder().path().to_path_buf();
        Ok(Self { hub, data_dir, folder, clock, session, node, service, listener, door, at })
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
        talk: Talk<W>,
        person: Option<Person>,
    ) -> Result<(), MeshError> {
        let Self { hub, data_dir, folder, clock, session, node, service, listener, door, at } =
            self;
        let (lines, opens) = (hub.lines(), door.is_some());
        // Both before the service runs, which tells the other computers whether anybody is asked
        // here, and whether anybody would see that everything is allowed.
        let gives_orders = listener.is_some();
        let (ways, told) = asker(&node, gives_orders && talk.hears(), person).await;
        let asks = ways.map(|(permits, person)| {
            let (record, clock) = (Record::new(&folder), Arc::clone(&clock));
            let keeps = Keeps { record, clock, ids: Arc::new(OsIds) };
            terminal::asks(node.clone(), permits, person, keeps)
        });
        let modes = if talk.is_seen() { node.modes() } else { None };
        let (link, board) = modes.map(halves).unzip();
        let board = board.map(|board| -> Box<dyn Side<W>> { Box::new(board) });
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
        let mut news = News::new(&node, greeting(&paired(&node), &reached_at(at), opens, &told));
        let says = async move || news.next().await;
        let sides = asks.into_iter().chain(board).collect();
        let mut terminal = terminal::starts(talk, sides, node.events(), says, over);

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
        let shows = async {
            if let Some(link) = link {
                link.runs().await;
            }
            pending::<Infallible>().await
        };
        let hub = hub.run(&data_dir, session, parts.clone());
        let (hub, service) = (pin!(hub), pin!(service.run(listener, stop)));
        let ends = in_order(hub, service, &failed, &parts);
        let ends = with_terminal(ends, &mut terminal, &failed);
        let ended = tokio::select! {
            biased;
            ended = ends => ended,
            never = answers => match never {},
            never = shows => match never {},
            never = forgets(Record::new(&folder), clock) => match never {},
        };
        drop(goes_on);
        // It may stand still for as long as somebody holds it.
        if !terminal.is_finished() {
            drop(timeout(TERMINAL_ENDS, terminal).await);
        }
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

/// Removes what is too old from the record, now and each day.
async fn forgets(record: Record, clock: Arc<dyn Clock>) -> Infallible {
    let record = Arc::new(record);
    let removes = || {
        let (record, now) = (Arc::clone(&record), clock.wall());
        spawn_blocking("mesh.forgets", move || record.forgets(now))
    };
    // That fails only once this program ends.
    while removes().await.is_ok() {
        sleep(DAY).await;
    }
    pending().await
}

/// Waits for the `ends` of the others, which a fault of the `terminal` brings about.
async fn with_terminal(
    ends: impl Future<Output = Result<(), HubError>>,
    terminal: &mut JoinHandle<()>,
    failed: &Shutdown,
) -> Result<(), HubError> {
    let mut ends = pin!(ends);
    tokio::select! {
        biased;
        ended = &mut ends => ended,
        broke = terminal => {
            if broke.is_ok() {
                // It was told to end as they were.
                return ends.await;
            }
            failed.trigger();
            // They end in order now, and whatever they say then came after this.
            let (Ok(()) | Err(_)) = ends.await;
            Err(HubError::Ended("terminal"))
        }
    }
}

/// What asks the person here for the agents elsewhere, if somebody can type and the system has a
/// check of them, and what they read about it.
async fn asker(
    node: &Node,
    can_type: bool,
    person: Option<Person>,
) -> (Option<(Permits, Person)>, String) {
    let nobody = |why: &str| (None, why.to_owned());
    // Before all else, since where there is no check it does not help to type.
    let Some(person) = person else { return nobody(NO_CHECK) };
    let can_ask = person.can_ask().await;
    if matches!(can_ask, Err(PlatformError::Unavailable { .. })) {
        return nobody(NO_CHECK);
    }
    let permits = if can_type { node.permits(true) } else { None };
    let Some(permits) = permits else { return nobody(NOBODY_TYPES) };
    // It may be able to by the time that an agent wants something, and is looked at again then.
    let why_not = match can_ask {
        Ok(()) => return (Some((permits, person)), ASKED_HERE.to_owned()),
        Err(PlatformError::Refused { reason, .. }) => {
            format!("{reason}. Until that has changed, such an agent is told no")
        }
        Err(error) => error.to_string(),
    };
    let now = format!("Right now this computer cannot check that it is you: {why_not}.");
    (Some((permits, person)), format!("{ASKED_HERE}\n{now}"))
}

fn paired(node: &Node) -> Vec<Paired> {
    node.paired().into_iter().map(|(paired, _)| paired).collect()
}

/// Where this computer looks for a home.
fn places(home: &Paired) -> String {
    home.reach().join(" or ")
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
        for home in paired.iter().filter(|one| one.home()) {
            let (home, places) = (name(home.label()), places(home));
            lines.push(format!("This computer looks for {home} at {places}."));
        }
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

#[cfg(test)]
mod tests {
    mod nodes;

    use std::cell::RefCell;
    use std::fs;

    use eileen_mesh::host::SessionStarter;
    use eileen_mesh::roster::Roster;
    use eileen_mesh::serve::Network;
    use eileen_stdx::clock::{Clock, ManualClock, SystemClock};

    use super::super::asks::terminal::tests::{Folder as Temp, NOW};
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

    #[tokio::test(start_paused = true)]
    async fn what_is_too_old_leaves_the_record_at_the_start_and_each_day() {
        let (folder, clock) = (Temp::new(), Arc::new(ManualClock::new(NOW)));
        let days = ["2026-11-24", "2026-11-25", "2026-12-25"];
        let names = days.map(|day| format!("allowed.{day}.jsonl"));
        for name in &names {
            fs::write(folder.0.join(name), "").unwrap();
        }
        let mut forgets = pin!(forgets(Record::new(&folder.0), Arc::<ManualClock>::clone(&clock)));
        assert!(timeout(DAY / 2, &mut forgets).await.is_err());
        assert_eq!(folder.names(), names[1..]);
        clock.advance(DAY);
        assert!(timeout(DAY, &mut forgets).await.is_err());
        assert_eq!(folder.names(), names[2..]);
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

    #[tokio::test]
    async fn the_other_computers_hear_of_somebody_to_ask_only_where_there_is() {
        let reason = "this account has no password";
        let refused = PlatformError::Refused { what: "the check", reason };
        let hangs = PlatformError::DeadlineExceeded { call: "the check of the person" };
        let missing = PlatformError::Unavailable { what: "the check" };
        let not_now = |why: &str| {
            format!("{ASKED_HERE}\nRight now this computer cannot check that it is you: {why}.")
        };
        let until = format!("{reason}. Until that has changed, such an agent is told no");
        let (does_not_ask, does_not_say) = (not_now(&until), not_now(&hangs.to_string()));
        for (can_type, has_person, cannot, is_asked, says) in [
            (true, true, None, true, ASKED_HERE),
            (false, true, None, false, NOBODY_TYPES),
            (true, false, None, false, NO_CHECK),
            (true, true, Some(&missing), false, NO_CHECK),
            // It would not help to type there.
            (false, false, None, false, NO_CHECK),
            (false, true, Some(&missing), false, NO_CHECK),
            // Whatever may be over by the time that an agent asks.
            (true, true, Some(&refused), true, &does_not_ask),
            (true, true, Some(&hangs), true, &does_not_say),
            (false, true, Some(&refused), false, NOBODY_TYPES),
        ] {
            let system = Asked::new();
            system.check.set_cannot_ask(cannot.cloned());
            let (node, _) = node(Roster::new([0; 16], [200; 32]).unwrap(), Nobody, Nobody);
            let person = has_person.then(|| system.person());
            let (given, told) = asker(&node, can_type, person).await;
            assert_eq!((given.is_some(), told.as_str()), (is_asked, says));
            // Whoever takes it has the node say so at each greeting, and it can be taken once.
            assert_eq!(node.permits(false).is_none(), is_asked, "{says}");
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
             Agents started from desk run here, with your own access.\n\
             This computer looks for desk at 192.0.2.7:46370."
        );
        roster.pair(key(2), "laptop", None).unwrap();
        roster.pair(key(3), "Kim's tower", None).unwrap();
        let both = greeting(roster.paired(), place, true, ASKED_HERE);
        let more = format!(
            "\nThis computer is reached at {place} by laptop, “Kim's tower”.\n\
             Claude Code gets the tools for it from the MCP server `eileen mesh mcp`.\n\
             {ASKED_HERE}"
        );
        assert_eq!(both, joined + &more);
        let shut = greeting(roster.paired(), place, false, NO_CHECK);
        let ends = format!("Claude Code gets no tools for it on this system yet.\n{NO_CHECK}");
        assert!(shut.ends_with(&ends), "{shut}");
    }
}
