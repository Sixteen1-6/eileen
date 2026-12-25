//! What two computers ask each other about agents (BUILD.md section 3.3.18, decision D96): list
//! them, start one, give it words, answer its question, read what it did, interrupt and stop it.
//!
//! Provisional: WP12 pins this module (BUILD.md section 3.3).
//!
//! `eileen_mesh::node` carries each request under its [`name`] with one of these types as its
//! body, and negotiates versions. Computers run different releases, so a type here only grows:
//! a field added later is an `Option` or has a default, an unknown field is passed over, and an
//! event or a state an older release has never heard of reads as `Other`.
//!
//! - **Asking twice is asking once.** The asker makes the ids: [`StartAgent::agent`],
//!   [`TellAgent::input`] and [`InterruptAgent::input`]. After a lost connection it asks again
//!   with the same id, and the node answers as it did the first time without starting, telling or
//!   interrupting twice. A node that started anew remembers nothing, and its greeting names
//!   another run: what got no answer is not asked again there.
//! - **Nothing is missed.** A node numbers each agent's entries from 1. It sends every new one as
//!   the event [`name::ENTRY`]; whoever finds a gap, or comes back after a cut, reads from the
//!   last number it has ([`ReadAgent`]). An agent's id is never used again, so its numbers never
//!   start over.
//! - **An answer names its question.** One for a question that is no longer open is refused, and
//!   no answer here settles a permission request: those have messages of their own, which the
//!   package's stage S2 adds, and go to the owner's core.
//! - No field is one vendor's own. A [`Route`] is an open name.
//!
//! What a node reports is another computer's word: every text is [`Untrusted`], and the reader
//! bounds it ([`MAX_ENTRIES`], [`MAX_TEXT_BYTES`]).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::{AgentId, AgentInputId, Untrusted, WallTime};
use crate::jobs::Route;
use crate::schema::Registry;

/// The most entries in one [`AgentPage`].
pub const MAX_ENTRIES: u16 = 256;
/// The longest text in one entry, in bytes. A longer one is sent in parts or cut by the node.
pub const MAX_TEXT_BYTES: usize = 16 * 1024;

/// The names the requests and events go under.
pub mod name {
    /// Asks for the node's routes and agents, with an empty body. Answered with
    /// [`super::AgentList`].
    pub const LIST: &str = "agent.list";
    /// [`super::StartAgent`], answered with [`super::Agent`].
    pub const START: &str = "agent.start";
    /// [`super::TellAgent`], answered with [`super::Agent`].
    pub const TELL: &str = "agent.tell";
    /// [`super::AnswerAgent`], answered with [`super::Agent`].
    pub const ANSWER: &str = "agent.answer";
    /// [`super::ReadAgent`], answered with [`super::AgentPage`].
    pub const READ: &str = "agent.read";
    /// [`super::InterruptAgent`], answered with [`super::Agent`]. Ends the turn, not the agent.
    pub const INTERRUPT: &str = "agent.interrupt";
    /// [`super::OneAgent`], answered with [`super::Agent`]. Ends the agent.
    pub const STOP: &str = "agent.stop";
    /// The event that carries a new [`super::AgentNews`].
    pub const ENTRY: &str = "agent.entry";
}

/// What a node can start, and what it has started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentList {
    /// The routes it can start an agent on now.
    pub routes: Vec<RouteOffer>,
    /// Its agents, ended ones it still keeps among them.
    pub agents: Vec<Agent>,
}

/// A route a node can start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RouteOffer {
    /// The route.
    pub route: Route,
    /// The version of the program behind it, as that program states it.
    pub version: Option<Untrusted<String>>,
}

/// Starts an agent and gives it its first task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StartAgent {
    /// The new agent's id, made by the asker.
    pub agent: AgentId,
    /// The route to start.
    pub route: Route,
    /// What people call it.
    pub label: String,
    /// The folder it works in, on the node, by its whole path; empty for a new one of its own. A
    /// node refuses a folder that its own `jobs.folder` could not be (BUILD.md section 2.15).
    pub folder: String,
    /// The model name or id; `None` for the route's own default.
    pub model: Option<String>,
    /// Its first task.
    pub task: String,
}

/// Gives an agent one more message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TellAgent {
    /// The agent.
    pub agent: AgentId,
    /// This message's id, made by the asker.
    pub input: AgentInputId,
    /// The message.
    pub text: String,
}

/// Answers an agent's open question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AnswerAgent {
    /// The agent.
    pub agent: AgentId,
    /// The [`AgentEntry::seq`] of the [`AgentEvent::Asked`] it answers.
    pub question: u64,
    /// One answer to each of its parts, in order: a choice's words, or the person's own.
    pub answers: Vec<String>,
}

/// Ends what an agent is doing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InterruptAgent {
    /// The agent.
    pub agent: AgentId,
    /// This interrupt's id, made by the asker as for a message. Without one, an interrupt asked
    /// again would end the work that the agent was given after it.
    pub input: AgentInputId,
}

/// Names one agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OneAgent {
    /// The agent.
    pub agent: AgentId,
}

/// Reads what an agent did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReadAgent {
    /// The agent.
    pub agent: AgentId,
    /// The last number the reader has; 0 for none, and [`u64::MAX`] for the agent alone.
    pub after: u64,
    /// The most entries wanted, up to [`MAX_ENTRIES`].
    pub limit: u16,
}

/// Part of what an agent did, oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentPage {
    /// The agent as it is now. There is more to read while its `last` is past this page's.
    pub agent: Agent,
    /// The first number from which on the node has every entry. When it is past the one the reader
    /// wanted next, the entries between them are gone, except for questions that are still open.
    pub first_kept: u64,
    /// The entries, such an open question first.
    pub entries: Vec<AgentEntry>,
}

/// An agent, as its node sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Agent {
    /// Its id.
    pub id: AgentId,
    /// Its route.
    pub route: Route,
    /// What people call it.
    pub label: Untrusted<String>,
    /// The folder it works in: the one asked for, until it says where it really works.
    pub folder: Untrusted<String>,
    /// What it is doing.
    pub state: AgentState,
    /// Since when, by the node's own clock.
    pub since: Option<WallTime>,
    /// The number of the entry that asks its open question, the oldest one's if it has several;
    /// `None` when it asks nothing.
    pub question: Option<u64>,
    /// The number of its newest entry; 0 for none.
    pub last: u64,
}

/// What an agent is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    /// Its program is starting.
    Starting,
    /// It is working on a turn.
    Working,
    /// It waits for a person: a question or a permission is open.
    Waiting,
    /// Its turn is over, and it takes the next message.
    Idle,
    /// It is gone. What it did can still be read for a while.
    Ended,
    /// A state this release does not know.
    #[serde(other)]
    Other,
}

/// A new entry of an agent's, sent as it happens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentNews {
    /// The agent.
    pub agent: AgentId,
    /// The entry.
    pub entry: AgentEntry,
}

/// One thing an agent did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AgentEntry {
    /// Its number: 1 for the agent's first, and one more for each after it.
    pub seq: u64,
    /// When it happened, by the node's own clock.
    pub at: WallTime,
    /// What happened.
    pub event: AgentEvent,
}

/// What an agent did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentEvent {
    /// Its program is ready.
    Started {
        /// The model it resolved to, once known.
        model: Option<Untrusted<String>>,
        /// The whole path of the folder it works in, once known.
        folder: Option<Untrusted<String>>,
    },
    /// It was given a message.
    Told {
        /// The message's id; `None` for the first task.
        input: Option<AgentInputId>,
        /// The message.
        text: Untrusted<String>,
    },
    /// It wrote something.
    Said {
        /// The text.
        text: Untrusted<String>,
    },
    /// It used a tool.
    ToolUsed {
        /// The vendor's id for the use.
        id: Untrusted<String>,
        /// The tool.
        tool: Untrusted<String>,
        /// Its input, cut by the node.
        input: Untrusted<Value>,
    },
    /// A tool finished.
    ToolDone {
        /// The vendor's id for the use.
        id: Untrusted<String>,
        /// Whether it succeeded.
        ok: bool,
    },
    /// It asks a person something. The entry's number names the question.
    Asked {
        /// Its parts, answered together.
        parts: Vec<QuestionPart>,
    },
    /// A question is no longer open.
    Settled {
        /// The number of the entry that asked.
        question: u64,
        /// Whether it was answered, not withdrawn.
        answered: bool,
    },
    /// Its turn is over.
    TurnEnded {
        /// Whether it ended in an error.
        failed: bool,
        /// Its last message.
        summary: Untrusted<String>,
    },
    /// It is gone.
    Ended {
        /// Why.
        reason: AgentEnd,
    },
    /// Something this release does not know. It keeps its number, so nothing looks missing.
    #[serde(other)]
    Other,
}

/// One part of a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct QuestionPart {
    /// What it asks.
    pub text: Untrusted<String>,
    /// The choices it offers; none when it wants words.
    pub choices: Vec<Untrusted<String>>,
}

/// Why an agent is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AgentEnd {
    /// Somebody stopped it.
    Stopped,
    /// Its program ended by itself.
    Exited,
    /// Its program did not start.
    NotStarted,
    /// The route's own sign-in is missing or has run out on that computer.
    SignIn,
    /// The node shut down.
    NodeClosed,
    /// A reason this release does not know.
    #[serde(other)]
    Other,
}

pub(crate) fn register(r: &mut Registry) {
    r.add::<AgentList>();
    r.add::<RouteOffer>();
    r.add::<StartAgent>();
    r.add::<TellAgent>();
    r.add::<AnswerAgent>();
    r.add::<InterruptAgent>();
    r.add::<OneAgent>();
    r.add::<ReadAgent>();
    r.add::<AgentPage>();
    r.add::<Agent>();
    r.add::<AgentState>();
    r.add::<AgentNews>();
    r.add::<AgentEntry>();
    r.add::<AgentEvent>();
    r.add::<QuestionPart>();
    r.add::<AgentEnd>();
}

#[cfg(test)]
mod tests {
    use serde_json::{from_value, json, to_value};

    use super::*;

    #[test]
    fn what_a_later_release_adds_is_passed_over() {
        let entry: AgentEntry = from_value(json!({
            "seq": 7, "at": 1, "mood": "calm",
            "event": {"kind": "dreamt", "of": ["sheep"]},
        }))
        .unwrap();
        assert_eq!((entry.seq, entry.event), (7, AgentEvent::Other), "it keeps its number");
        assert_eq!(from_value::<AgentState>(json!("dreaming")).unwrap(), AgentState::Other);
        let ended = json!({"kind": "ended", "reason": "eaten"});
        let ended = from_value::<AgentEvent>(ended).unwrap();
        assert_eq!(ended, AgentEvent::Ended { reason: AgentEnd::Other });
    }

    #[test]
    fn a_route_this_release_never_heard_of_is_still_started_by_name() {
        let start = json!({
            "agent": AgentId::from_parts(1, 2), "route": "some-new-ai", "label": "x",
            "folder": "~/work", "task": "hello",
        });
        let start: StartAgent = from_value(start).unwrap();
        assert_eq!((start.route.to_string().as_str(), start.model), ("some-new-ai", None));
    }

    #[test]
    fn an_agent_of_a_node_that_tells_less_is_still_read() {
        let agent = json!({
            "id": AgentId::from_parts(1, 2), "route": "claude", "label": "x", "folder": "",
            "state": "waiting", "last": 9,
        });
        let agent: Agent = from_value(agent).unwrap();
        assert_eq!((agent.since, agent.question, agent.last), (None, None, 9));
    }

    #[test]
    fn an_event_says_its_kind_beside_its_fields() {
        let event = AgentEvent::Settled { question: 4, answered: true };
        let wire = json!({"kind": "settled", "question": 4, "answered": true});
        assert_eq!(to_value(&event).unwrap(), wire);
        assert_eq!(from_value::<AgentEvent>(wire).unwrap(), event);
    }
}
