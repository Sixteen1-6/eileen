//! One of the person's other computers, for the one that gives it orders (decision D96, BUILD.md
//! section 6.13, stage S2). A [`Remote`] outlives every connection to it: [`crate::serve`] runs one
//! connection at a time, and what the last one lost is made good on the next.
//!
//! - **A request ends once.** It waits while the computer is away, and is made again when a
//!   connection is lost before the answer or the answer is late, in its order and unchanged; each
//!   is safe to repeat ([`crate::agents`]). It ends with an answer or an error: at once when the
//!   computer has been away for [`AWAY_DEADLINE`], and in [`CARRY_DEADLINE`] at the latest. What
//!   was asked before this computer slept for longer than that is not made after it.
//! - **Nothing is done twice.** A node remembers what it was asked only while it runs, so what one
//!   run may have done is never asked of a later one. It ends as [`MeshError::Restarted`], also when
//!   somebody asks the same again: the last 1,024 requests are remembered for that. What was refused
//!   was not done, and may be asked of any run. The agents of the earlier run are gone
//!   ([`Happened::Gone`]).
//! - **Nobody hears "too busy" of what may have been done.** They would give the order anew, under
//!   another id. When the same was asked before, it ends as [`MeshError::NoAnswer`].
//! - **Following has no gaps.** Every entry of an agent is told once, in the order of its number.
//!   What a cut or a slow connection swallowed is read from the last number that is here, and what
//!   the computer no longer has is told as [`Happened::Lost`].
//! - **Pages leave room for orders.** At most two are on their way at once, those that people read
//!   among them. The rest wait, and orders go ahead of them. After a page that took long the next
//!   ones ask for less, so a connection too slow for whole pages brings everything all the same.
//! - **It starts with a list.** Agents that are there when this computer first asks are followed
//!   from now on, and any it finds later from their first entry. No request is made before, so one
//!   to a computer that never lists its agents ends as [`MeshError::Away`].
//! - **An interrupt ends one turn.** It has an id, as a message has, so one that is made again ends
//!   nothing that the agent was given after it.
//! - **The bypass mode is no request that waits**, but what is on now. It is said when it changes,
//!   and ahead of all else on each connection. It counts once the computer has answered ([`Shows`]).
//!
//! # Prior art
//!
//! Read on 2026-12-24: Syncthing `lib/protocol/protocol.go` (3875bc4), Tailscale
//! `derp/derphttp/mesh_client.go` (71dd0c84df), rust-libp2p `swarm/src/connection` and
//! `protocols/request-response` (d1d9a59), and Paseo `docs/timeline-sync.md`,
//! `packages/client/src/daemon-client-core.ts` and `packages/client/src/creation` (bc15df2).
//!
//! - Taken: a gap is read page by page until nothing newer is left, and a request that comes to
//!   nothing says whether it may have been carried out (Paseo).
//! - Better here: every request outlives its connection. In Syncthing and libp2p none does, and in
//!   Paseo only one that creates an agent or a workspace. And a computer that returns tells only
//!   what is new, where Tailscale's watcher takes back all it knew and is told it again.

mod follow;
mod modes;
mod pages;
mod state;
#[cfg(test)]
mod tests;
mod wants;

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId};
use eileen_contracts::mesh::{Agent, Bypass, PermitAgent, name};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Notify, broadcast, oneshot, watch};
use tokio::time::{Instant, sleep_until};

pub(crate) use self::follow::MAX_LEFT;
pub use self::modes::Shows;
pub(crate) use self::pages::MAX_READS;
pub(crate) use self::state::{Answer, State};
pub(crate) use self::wants::{MAX_WANTS, Wanted, Who};
use crate::agents::{ENDED, NO_AGENT, NOT_OPEN, NOT_YOURS};
use crate::backend::{Happened, MeshError, MeshEvent};
use crate::conn::{Conn, ConnError};
use crate::elapsed::Elapsed;
use crate::mode::Taken;
use crate::node::{BUSY, Body, Heard, MachineId, Refusal, RunId};

/// How long requests wait for a computer that is away, from when it was lost. No job is lost to a
/// drop of up to this long (BUILD.md section 6.13).
pub const AWAY_DEADLINE: Duration = Duration::from_secs(60);
/// The longest a request takes, however often the connection is lost meanwhile.
pub const CARRY_DEADLINE: Duration = Duration::from_secs(120);
/// The most requests that wait for one computer, those on their way among them.
pub const MAX_CARRIED: usize = 256;

/// Why a request ends that was never made, of a computer that does not say what agents it has.
const UNLISTED: &str = "it did not list its agents";

/// The computer is away.
#[derive(Debug, Clone)]
struct Away {
    /// How long requests wait for it.
    until: Instant,
    why: String,
}

struct Shared {
    machine: MachineId,
    events: broadcast::Sender<MeshEvent>,
    state: Mutex<State>,
    clock: Mutex<Elapsed>,
    /// Told of each new request.
    asked: Notify,
    /// Told when another answer may come from [`Remote::shows`].
    turned: Arc<Notify>,
    /// `None` while there is a connection.
    away: watch::Sender<Option<Away>>,
}

/// A computer that takes this one's orders. A clone is the same.
#[derive(Clone)]
pub struct Remote(Arc<Shared>);

impl fmt::Debug for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Remote").field("machine", &self.0.machine).finish_non_exhaustive()
    }
}

impl Remote {
    /// The computer `machine`, which is away until a connection to it is there. What its agents do
    /// is told to `events`.
    #[must_use]
    pub fn new(machine: MachineId, events: broadcast::Sender<MeshEvent>) -> Self {
        Self::turning(machine, events, Arc::default())
    }

    /// The same, which tells `turned` when another answer may come from [`Remote::shows`].
    pub(crate) fn turning(
        machine: MachineId,
        events: broadcast::Sender<MeshEvent>,
        turned: Arc<Notify>,
    ) -> Self {
        let until = Instant::now() + AWAY_DEADLINE;
        let away = Away { until, why: "it was not seen yet".to_owned() };
        Self(Arc::new(Shared {
            machine,
            events,
            state: Mutex::default(),
            clock: Mutex::new(Elapsed::start()),
            asked: Notify::new(),
            turned,
            away: watch::Sender::new(Some(away)),
        }))
    }

    /// Makes the request `name` of the computer, and gives its answer. Dropping the future gives up
    /// the wait: the request is not made any more, and one that is on its way is not taken back.
    pub async fn carry(&self, name: &str, with: Body) -> Result<Body, MeshError> {
        let latest = Instant::now() + CARRY_DEADLINE;
        let mut away = self.0.away.subscribe();
        let (asker, mut answer) = oneshot::channel();
        let now = self.clock().now();
        let number = self.state().ask(name, with, asker, now).ok_or_else(busy)?;
        self.0.asked.notify_one();
        loop {
            // Past already when it has been away for that long.
            let until = match &*away.borrow_and_update() {
                Some(Away { until, .. }) => latest.min(*until),
                None => latest,
            };
            tokio::select! {
                biased;
                answer = &mut answer => return answer.unwrap_or(Err(MeshError::NoAnswer)),
                // `self` holds the other end.
                _ = away.changed() => {}
                () = sleep_until(until) => {
                    let given_up = self.state().give_up(number);
                    match given_up {
                        Some(true) => return Err(MeshError::NoAnswer),
                        Some(false) => {
                            let away = away.borrow().clone();
                            return Err(away.map_or_else(
                                || self.not_made(),
                                |away| MeshError::Away(away.why),
                            ));
                        }
                        // Its answer has just come.
                        None => {}
                    }
                }
            }
        }
    }

    /// The agents there that have not ended, those that another computer started among them.
    pub(crate) fn running(&self) -> Vec<(AgentId, Who)> {
        self.state().running()
    }

    /// What the agents there want and nobody has settled, those that another computer started among
    /// them.
    pub(crate) fn wants(&self) -> Vec<Wanted> {
        self.state().wants()
    }

    /// Settles what an agent wants. It is open here no more once that computer says so.
    pub(crate) async fn permit(&self, permit: PermitAgent) -> Result<Agent, MeshError> {
        let (agent, request) = (permit.agent, permit.request);
        let Ok(Value::Object(with)) = serde_json::to_value(permit) else {
            return Err(MeshError::Unreadable);
        };
        let answer = self.carry(name::PERMIT, with).await;
        let closed = match &answer {
            Ok(_) => true,
            Err(MeshError::Refused(Refusal { code, .. })) => {
                [ENDED, NO_AGENT, NOT_OPEN, NOT_YOURS].contains(&code.as_str())
            }
            Err(_) => false,
        };
        if closed {
            self.state().settled(agent, request);
        }
        serde_json::from_value(Value::Object(answer?)).map_err(|_| MeshError::Unreadable)
    }

    /// The bypass mode is on for these agents there, and for no others. `taken` has those that were
    /// ever on here.
    pub(crate) fn mode(&self, modes: Vec<Bypass>, taken: &mut Taken) {
        self.state().mode(modes, taken);
        self.0.asked.notify_one();
    }

    /// Whether that computer shows this bypass mode.
    pub(crate) fn shows(&self, id: BypassId) -> Shows {
        self.state().shows(id)
    }

    /// This computer sleeps for `time`.
    #[cfg(test)]
    pub(crate) fn sleep(&self, time: Duration) {
        self.clock().sleep(time);
    }

    /// Why a request was not made in all its time, although there is a connection.
    fn not_made(&self) -> MeshError {
        if self.state().waits_for_list() { MeshError::Away(UNLISTED.to_owned()) } else { busy() }
    }

    /// A connection to `run` of the computer is there, perhaps in the place of another. The task
    /// that keeps the computer ([`crate::serve`]) runs one at a time, since an answer over another
    /// would be taken for an answer over this one. Once none is left, however the last one went,
    /// it must say so with [`Remote::away`]: until then requests wait for it.
    pub(crate) fn up(&self, run: &RunId) {
        let since = self.clock().now().saturating_sub(CARRY_DEADLINE);
        let happened = self.with(|state| state.up(run, since));
        self.0.away.send_replace(None);
        self.tell(happened);
    }

    /// The connection is lost, and requests wait up to `wait` for another: [`AWAY_DEADLINE`], or
    /// nothing if there will be none.
    pub(crate) fn away(&self, why: &str, wait: Duration) {
        self.with(State::away);
        let until = Instant::now() + wait;
        self.0.away.send_replace(Some(Away { until, why: why.to_owned() }));
    }

    /// Makes what is wanted, for as long as `conn` is quick. The rest waits here, where its time to
    /// be answered does not run yet.
    pub(crate) fn make<S: AsyncRead + AsyncWrite>(&self, conn: &mut Conn<S>) {
        self.state().make(|name, with| {
            if conn.is_quick() { conn.ask(name, with) } else { Err(ConnError::Busy) }
        });
    }

    /// Waits for a new request to make.
    pub(crate) async fn asked(&self) {
        self.0.asked.notified().await;
    }

    /// Takes what the connection brought, and tells what happened.
    pub(crate) fn heard(&self, heard: Heard) {
        let happened = self.with(|state| state.heard(heard));
        self.tell(happened);
    }

    /// Does this with the state, and has whoever allows something by the bypass mode look again if
    /// that turned.
    fn with<T>(&self, act: impl FnOnce(&mut State) -> T) -> T {
        let mut state = self.state();
        let (done, turned) = (act(&mut state), state.turned());
        drop(state);
        if turned {
            self.0.turned.notify_one();
        }
        done
    }

    fn tell(&self, happened: Vec<Happened>) {
        for what in happened {
            // Nobody may listen.
            let _unheard = self.0.events.send(MeshEvent { machine: self.0.machine.clone(), what });
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        let now = self.clock().now();
        let mut state = self.0.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.at(now);
        state
    }

    fn clock(&self) -> MutexGuard<'_, Elapsed> {
        self.0.clock.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Nothing was asked: too much waits already.
fn busy() -> MeshError {
    Refusal::new(BUSY, "too many requests wait for that computer").into()
}
