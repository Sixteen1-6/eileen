//! The `mesh` toolset: the person's other computers, and the agents on them (BUILD.md section
//! 6.13).
//!
//! Provisional: WP12 pins this module (BUILD.md section 3.3).
//!
//! A result is written for a model. The shim shows it no comment on a result's fields, so a value
//! says by itself what it means ([`MeshState`]). A model has no clock, so an age is given in
//! seconds, by this computer's clock less the other's. Each result names what to pass next, so
//! nobody has to remember what a caller saw. The one exception is a permission that an agent waits
//! for: a wait tells it once and then not for a while, since only the person can end it. Whatever
//! an agent or its computer wrote is [`Untrusted`].
//!
//! The tools make the ids of [`crate::mesh`]'s requests, so the caller never sees one it could
//! repeat. When the other computer did not answer a `mesh_start` or `mesh_tell` in time, the same
//! call within five minutes picks up where the first was: nothing starts or is told twice. The
//! error of the first says so. A caller that gave up a call which is still under way picks it up by
//! the same call too. After its answer was given a call is over, also when nobody heard that: made
//! again it is a new one. So whoever gave a call up looks first: in `mesh_list` for a start, in
//! `mesh_recap` for a message.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{ToolInput, input, tool_schema};
use crate::ids::{AgentId, Untrusted};
use crate::jobs::Route;
use crate::mesh::{AgentEnd, AgentEvent, QuestionPart, RouteOffer};
use crate::schema::Registry;

const MODULE: &str = "tools/mesh";

/// How long `mesh_wait` waits when it is not told, in seconds: less than the shortest limit an
/// MCP client is known to have (60 s).
pub const WAIT_USUAL_S: u32 = 45;
/// The longest `mesh_wait` waits, in seconds: less than the 30 minutes after which Claude Code
/// [gives up a call](https://code.claude.com/docs/en/mcp#time-limits-on-mcp-tool-calls) that says
/// nothing.
pub const WAIT_MOST_S: u32 = 1500;
/// The most agents one `mesh_wait` waits for.
pub const WAIT_MOST_AGENTS: usize = 16;

/// `mesh_list`: each computer, what it can start, and its agents. Tier 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshList {
    /// One computer, by its name or id. Leave it out for all of them.
    pub machine: Option<String>,
}

/// `mesh_start`: starts an agent and returns at once. Tier 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshStart {
    /// The computer, by its name or id.
    pub machine: String,
    /// Which AI to start: one of that computer's routes. Leave it out for its first.
    pub route: Option<Route>,
    /// A short name for the agent, by what it is to do.
    pub name: String,
    /// The folder on that computer it works in, by its whole path. Leave it out for a new, empty
    /// one.
    pub folder: Option<String>,
    /// A model of that route, by name or id. Leave it out for the route's own default.
    pub model: Option<String>,
    /// The whole task. The agent knows only what stands here, so say what it needs to know and
    /// what to report.
    pub task: String,
}

/// `mesh_tell`: gives an agent its next message. Tier 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshTell {
    /// The agent's id.
    pub agent: AgentId,
    /// The message. One sent while the agent works waits until its turn is over.
    pub text: String,
}

/// `mesh_answer`: answers what an agent asks; never a permission request. Tier 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshAnswer {
    /// The agent's id.
    pub agent: AgentId,
    /// The question's number.
    pub question: u64,
    /// One answer to each of its parts, in order: the words of a choice, or your own.
    pub answers: Vec<String>,
}

/// `mesh_wait`: waits until one of the agents needs somebody. Tier 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshWait {
    /// The agents' ids, 1 to 16. Leave out those you are done with, or it ends at once. One that
    /// waits for the person's permission ends it once, so that you can tell them.
    pub agents: Vec<AgentId>,
    /// How long to wait, in seconds: 45 when left out, 1,500 at most. Give it as long as the work
    /// may take if you can go on meanwhile, and less than your client allows a call if not.
    pub within_s: Option<u32>,
}

/// `mesh_recap`: what an agent did, in short. Tier 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshRecapArgs {
    /// The agent's id.
    pub agent: AgentId,
    /// Only what came after this entry: the `until` of the recap before. Leave it out for
    /// everything.
    pub after: Option<u64>,
}

/// `mesh_read`: an agent's entries, whole. Tier 0.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshRead {
    /// The agent's id.
    pub agent: AgentId,
    /// Reads on after this entry. Leave it out for the newest ones.
    pub after: Option<u64>,
    /// At most this many entries. Leave it out for as many as fit.
    pub limit: Option<u16>,
}

/// `mesh_interrupt` (ends the turn, not the agent) and `mesh_stop` (ends the agent). Tier 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshOne {
    /// The agent's id.
    pub agent: AgentId,
}

/// What `mesh_list` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshListOutput {
    /// The computers.
    pub machines: Vec<MeshMachine>,
}

/// One of the person's other computers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshMachine {
    /// What the person calls it.
    pub machine: String,
    /// Its id, for when two have one name. `None` until it was linked once.
    pub id: Option<String>,
    /// Whether it can be reached now.
    pub up: bool,
    /// For how many seconds it has been so.
    pub for_s: Option<u64>,
    /// Why it cannot be reached, or why it did not say what is on it.
    pub why: Option<Untrusted<String>>,
    /// What it can start.
    pub routes: Vec<RouteOffer>,
    /// Its agents: those that need somebody first, then those that work, then ended ones.
    pub agents: Vec<MeshAgent>,
    /// How many more agents there was no room for.
    pub left_out: u32,
}

/// An agent on another computer. `mesh_start`, `mesh_tell`, `mesh_answer`, `mesh_interrupt` and
/// `mesh_stop` return it as it is after them; the last two wait some seconds for the turn or the
/// agent to end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshAgent {
    /// Its id, which the other tools take.
    pub agent: AgentId,
    /// Its name.
    pub name: Untrusted<String>,
    /// The computer it is on: its name, or its id when two have that name.
    pub machine: String,
    /// Which AI it is.
    pub route: Route,
    /// The folder it works in; left out until it says which, when a new one was asked for.
    pub folder: Option<Untrusted<String>>,
    /// What it is doing.
    pub state: MeshState,
    /// For how many seconds.
    pub for_s: Option<u64>,
    /// The number of its open question.
    pub asks: Option<u64>,
    /// The number of its newest entry.
    pub last: u64,
}

/// What an agent is doing, in words a model understands without this comment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MeshState {
    /// Its program is starting.
    Starting,
    /// It is working on a turn.
    Working,
    /// It asks something, and `asks` is the question's number.
    AsksYou,
    /// It waits for a permission, which only the person gives, in Eileen.
    NeedsPermission,
    /// Its turn is over, however it ended, and it takes the next message.
    Idle,
    /// It is gone. What it did can still be read for a while.
    Ended,
    /// A state this release does not know.
    Unknown,
}

/// What `mesh_wait` returns. With nothing in `ready`, `needs_permission` or `lost`, the time ran
/// out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshWaitOutput {
    /// Those that need the caller: their turn is over, they ask something, or they are gone. Each
    /// recap covers what the agent did since it was last told something. Many at once share the
    /// room there is, so each is shorter.
    pub ready: Vec<MeshRecap>,
    /// Those that wait for the person's permission. Only the person gives it, in Eileen, so the
    /// caller tells them and waits on. What an agent wants is told once, and again after a while if
    /// it still waits; in between it is among those that work. Of several things one agent wants,
    /// the oldest is told first.
    pub needs_permission: Vec<MeshNeed>,
    /// All others that can be reached: they work, or still wait for the person's permission.
    pub working: Vec<MeshAgent>,
    /// Those whose computer cannot be reached. They may well still work.
    pub away: Vec<MeshAway>,
    /// Those that no computer knows. An agent ends with the Eileen that ran it, and is forgotten.
    pub lost: Vec<AgentId>,
}

/// An agent that waits for the person's permission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshNeed {
    /// The agent.
    pub agent: MeshAgent,
    /// What it wants to do. `None` when that could not be read, and it is told once it can be.
    pub wants: Option<MeshWant>,
}

/// What an agent wants to do and may not without the person's permission, in short. The person
/// reads the whole of it in Eileen before they answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshWant {
    /// The number of the entry that says it whole, for `mesh_read`.
    pub entry: u64,
    /// The tool it wants to use, as its AI names it.
    pub tool: Untrusted<String>,
    /// What it wants to use it on: a command, a file, a page. `⏎` stands where a line of it ends.
    pub on: Option<Untrusted<String>>,
    /// Why that takes a permission.
    pub why: Option<Untrusted<String>>,
    /// For how many more seconds it waits, as far as the two computers' clocks agree. Without an
    /// answer until then it goes on without.
    pub waits_another_s: u64,
}

/// An agent whose computer does not answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshAway {
    /// Its id.
    pub agent: AgentId,
    /// Its computer, when that is known.
    pub machine: Option<String>,
    /// What went wrong.
    pub why: Untrusted<String>,
}

/// What `mesh_recap` returns: what an agent did, in short. No model writes it. It is made of
/// the agent's own entries. A text that is too long keeps its start and its end, and says between
/// them how much is left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshRecap {
    /// The agent as it is now.
    pub agent: MeshAgent,
    /// Its first task; left out when only what is new was asked for.
    pub task: Option<Untrusted<String>>,
    /// The latest message it was told since.
    pub told: Option<Untrusted<String>>,
    /// Its open question.
    pub question: Option<MeshQuestion>,
    /// What it waits for the person's permission for.
    pub wants: Option<MeshWant>,
    /// What it wrote last: its report, once its turn is over.
    pub said: Option<Untrusted<String>>,
    /// Whether its last turn ended in an error, which `said` then tells. `None` when that is not
    /// known, because what it did last could not be read.
    pub failed: Option<bool>,
    /// Why it is gone, once it is.
    pub ended: Option<AgentEnd>,
    /// The tools it used, the latest first.
    pub tools: Vec<MeshToolUse>,
    /// How many more uses of tools there was no room for.
    pub more_tools: u32,
    /// The newest entry this covers. Pass it as `after` to hear only what comes next.
    pub until: u64,
    /// How many entries before its first one this does not cover.
    pub older: u64,
}

/// An agent's open question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshQuestion {
    /// Its number, which `mesh_answer` takes.
    pub question: u64,
    /// Its parts, answered together.
    pub parts: Vec<QuestionPart>,
}

/// A tool an agent used in one way, once or more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MeshToolUse {
    /// The tool, as the agent's AI names it.
    pub tool: Untrusted<String>,
    /// What it was used on: a file, a command, a page.
    pub on: Option<Untrusted<String>>,
    /// How many times.
    pub times: u32,
    /// How many of them failed.
    pub failed: u32,
}

/// What `mesh_read` returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeshReadOutput {
    /// The agent as it is now.
    pub agent: MeshAgent,
    /// Its entries, oldest first.
    pub entries: Vec<MeshEntry>,
    /// How many entries before the first one here its computer no longer has, of those asked for.
    pub gone: u64,
    /// Whether the only entry here was too long and is cut.
    pub cut: bool,
    /// Pass this as `after` to read on; left out when there is nothing newer.
    pub next: Option<u64>,
}

/// One thing an agent did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MeshEntry {
    /// Its number.
    pub entry: u64,
    /// How many seconds ago it happened.
    pub ago_s: u64,
    /// What happened.
    pub event: AgentEvent,
}

/// The result schema of each tool, by its name and the empty op.
#[must_use]
pub fn output_schemas() -> BTreeMap<&'static str, BTreeMap<&'static str, Value>> {
    let one = |schema| BTreeMap::from([("", schema)]);
    let agent = tool_schema::<MeshAgent>;
    BTreeMap::from([
        ("mesh_list", one(tool_schema::<MeshListOutput>())),
        ("mesh_start", one(agent())),
        ("mesh_tell", one(agent())),
        ("mesh_answer", one(agent())),
        ("mesh_wait", one(tool_schema::<MeshWaitOutput>())),
        ("mesh_recap", one(tool_schema::<MeshRecap>())),
        ("mesh_read", one(tool_schema::<MeshReadOutput>())),
        ("mesh_interrupt", one(agent())),
        ("mesh_stop", one(agent())),
    ])
}

pub(super) fn inputs(out: &mut BTreeMap<&'static str, ToolInput>) {
    input::<MeshList>(out, MODULE, "mesh_list");
    input::<MeshStart>(out, MODULE, "mesh_start");
    input::<MeshTell>(out, MODULE, "mesh_tell");
    input::<MeshAnswer>(out, MODULE, "mesh_answer");
    input::<MeshWait>(out, MODULE, "mesh_wait");
    input::<MeshRecapArgs>(out, MODULE, "mesh_recap");
    input::<MeshRead>(out, MODULE, "mesh_read");
    input::<MeshOne>(out, MODULE, "mesh_interrupt");
    input::<MeshOne>(out, MODULE, "mesh_stop");
}

pub(crate) fn register(r: &mut Registry) {
    r.add::<MeshList>();
    r.add::<MeshStart>();
    r.add::<MeshTell>();
    r.add::<MeshAnswer>();
    r.add::<MeshWait>();
    r.add::<MeshRecapArgs>();
    r.add::<MeshRead>();
    r.add::<MeshOne>();
    r.add::<MeshListOutput>();
    r.add::<MeshMachine>();
    r.add::<MeshAgent>();
    r.add::<MeshState>();
    r.add::<MeshWaitOutput>();
    r.add::<MeshNeed>();
    r.add::<MeshWant>();
    r.add::<MeshAway>();
    r.add::<MeshRecap>();
    r.add::<MeshQuestion>();
    r.add::<MeshToolUse>();
    r.add::<MeshReadOutput>();
    r.add::<MeshEntry>();
}
