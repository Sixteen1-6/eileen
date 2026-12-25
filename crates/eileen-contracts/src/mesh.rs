//! What two computers ask each other about agents (BUILD.md section 3.3.18, decision D96): list
//! them, start one, give it words, answer its question, permit what it wants, read what it did,
//! interrupt and stop it.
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
//! - **An answer names its question.** One for a question that is no longer open is refused.
//! - **A permission has an answer of its own.** What an agent [`Want`]s is settled by
//!   [`PermitAgent`] alone, which no tool can send. It comes from the computer that started the
//!   agent, and carries a digest of what that one showed. So a yes never counts for something that
//!   an older Eileen could not read and left out.
//! - **The bypass mode counts on a node only while the node shows it.** Whoever holds one says so
//!   first ([`ModeNow`]), and the node answers with what it shows from then on. Somebody there can
//!   end it.
//! - No field is one vendor's own. A [`Route`] is an open name.
//!
//! What a node reports is another computer's word: every text is [`Untrusted`], and the reader
//! bounds it ([`MAX_ENTRIES`], [`MAX_TEXT_BYTES`]).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::{AgentId, AgentInputId, BypassId, Untrusted, WallTime};
use crate::jobs::Route;
use crate::schema::Registry;

/// The most entries in one [`AgentPage`].
pub const MAX_ENTRIES: u16 = 256;
/// The longest text in one entry, in bytes. A longer one is sent in parts or cut by the node.
pub const MAX_TEXT_BYTES: usize = 16 * 1024;
/// The most bytes of all texts of a [`Want`] together. It is what a person can be asked to read, so
/// a call with more is not cut but refused.
pub const MAX_WANT_BYTES: usize = 16 * 1024;
/// The most items in each list of a [`Want`].
pub const MAX_WANT_ITEMS: usize = 16;
/// The most items in a [`ModeNow`].
pub const MAX_BYPASSES: usize = 16;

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
    /// [`super::PermitAgent`], answered with [`super::Agent`]. Only what asked the person, or holds
    /// the bypass mode, sends it (BUILD.md sections 2.5 and 2.20).
    pub const PERMIT: &str = "agent.permit";
    /// [`super::ReadAgent`], answered with [`super::AgentPage`].
    pub const READ: &str = "agent.read";
    /// [`super::InterruptAgent`], answered with [`super::Agent`]. Ends the turn, not the agent.
    pub const INTERRUPT: &str = "agent.interrupt";
    /// [`super::OneAgent`], answered with [`super::Agent`]. Ends the agent.
    pub const STOP: &str = "agent.stop";
    /// [`super::ModeNow`], answered with those of it that the node shows from then on.
    pub const MODE: &str = "agent.mode";
    /// The event that carries a new [`super::AgentNews`].
    pub const ENTRY: &str = "agent.entry";
    /// The event that carries [`super::ModeEnded`].
    pub const MODE_ENDED: &str = "agent.mode_ended";
}

/// What a computer says in its greeting that it can do, beside the requests it serves.
pub mod can {
    /// It answers what the agents that it started [`super::Want`]. Without this they hear a no at
    /// once.
    pub const PERMITS: &str = "agent.permits";
    /// It knows the bypass mode, so what only that allows ([`super::WantNeed::Bypass`]) can be
    /// asked of it too.
    pub const BYPASS: &str = "agent.bypass";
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

/// Allows or denies what an agent wants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PermitAgent {
    /// The agent.
    pub agent: AgentId,
    /// The [`AgentEntry::seq`] of the [`AgentEvent::Wants`] it settles.
    pub request: u64,
    /// The digest of the [`Want`] as the sender read it: BLAKE3, in hex, of its JSON as RFC 8785
    /// writes that, without what is null and without [`Want::why`] and [`Want::waits_s`].
    pub shown: String,
    /// The answer.
    pub answer: PermitAnswer,
    /// Who gave it.
    pub by: PermitBy,
    /// What the agent hears beside the answer; `None` for the node's own words.
    pub words: Option<String>,
}

/// The answer to what an agent wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PermitAnswer {
    /// It may.
    Allow,
    /// It may not.
    Deny,
    /// An answer this release does not know. It allows nothing.
    #[serde(other)]
    Other,
}

/// Who answered what an agent wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PermitBy {
    /// The person: a yes by the system's check of them, or a no.
    Person,
    /// The bypass mode, with the person's finger too where [`WantNeed::Finger`] asks for that.
    Bypass,
    /// Eileen by itself, which is always a no: nobody can be asked, or nothing opens it.
    Rule,
    /// Somebody this release does not know.
    #[serde(other)]
    Other,
}

/// Where the user has turned on the bypass mode for agents on the node (BUILD.md section 2.20).
/// The computer that started them says so when that changes and after each greeting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModeNow {
    /// Each time it was turned on and is not over; none when it is off. The answer has those that
    /// the node shows to whoever sits there, without any that was ended there. Before that answer
    /// the mode allows nothing.
    pub bypass: Vec<Bypass>,
}

/// One time that the user turned on the bypass mode, for agents on another computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Bypass {
    /// Its id.
    pub id: BypassId,
    /// The only agent it covers; `None` for all that the sender started there, later ones too.
    pub agent: Option<AgentId>,
    /// How many seconds are left; `None` until somebody turns it off. The two clocks may differ,
    /// so it is no time of day.
    pub left_s: Option<u32>,
}

/// Somebody at the node ended the bypass mode there, or nothing shows it there any more. The node
/// takes no yes of it from then on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ModeEnded {
    /// Which one.
    pub bypass: BypassId,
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
    /// wanted next, the entries between them are gone, except for questions and wants that are
    /// still open.
    pub first_kept: u64,
    /// The entries, such open ones first.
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
    /// The number of the entry that says what it wants a permission for, the oldest open one's;
    /// `None` when it waits for none.
    pub wants: Option<u64>,
    /// The computer that started it, by the id in that one's greeting. Only that one can permit
    /// what it wants.
    pub home: Option<String>,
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
    /// It wants a permission for a call, which waits for it. The entry's number names the request.
    Wants(Want),
    /// What it wanted is settled.
    Permitted {
        /// The number of the entry that wanted it.
        request: u64,
        /// How it ended.
        how: PermitEnd,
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

/// A call that an agent may make only with a permission, as a person is to read it. A field that a
/// later release adds here counts in [`PermitAgent::shown`] too, so an Eileen that does not know it
/// cannot say yes to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Want {
    /// The tool, by its vendor's name.
    pub tool: Untrusted<String>,
    /// The folder the call works in.
    pub folder: Untrusted<String>,
    /// The whole call, in the order to read it. Nothing of it is cut.
    pub shows: Vec<WantText>,
    /// What it takes, all of it.
    pub needs: Vec<WantNeed>,
    /// What a yes is for.
    pub covers: WantCovers,
    /// Why it has to ask, the strongest reason first.
    pub why: Vec<WantReason>,
    /// How long the call waits, in seconds from this entry on. The two clocks may differ, so it is
    /// no time of day.
    pub waits_s: u32,
}

/// A part of a call, for a person to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WantText {
    /// What it is, in a word or two of the node's own: "command", "file", "new text".
    pub what: Untrusted<String>,
    /// The part, as the agent wrote it.
    pub text: Untrusted<String>,
}

/// Something a call needs before it may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WantNeed {
    /// The person's yes, or the bypass mode in its place.
    Yes,
    /// The person's finger, each time, in the bypass mode too: it wipes a home folder or a disk.
    Finger,
    /// The bypass mode. No yes stands in for it.
    Bypass,
    /// Something this release does not know, so it cannot be given here.
    #[serde(other)]
    Other,
}

/// What a yes is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WantCovers {
    /// This one call.
    ThisCall,
    /// This call, and the same one again, to the letter and in the same folder, until the agent
    /// ends.
    SameCall,
    /// More than this release knows of, so nobody can say yes to it here.
    #[serde(other)]
    Other,
}

/// Why a call needs a permission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WantReason {
    /// The rule, as an open name.
    pub rule: Untrusted<String>,
    /// The same for a person, in the words of the node's own Eileen.
    pub text: Untrusted<String>,
    /// What it is about, as the agent wrote it or as it was looked up: a path, a program's name.
    pub about: Option<Untrusted<String>>,
}

/// How what an agent wanted ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PermitEnd {
    /// It was allowed.
    Allowed,
    /// It was denied.
    Denied,
    /// Nobody answered in time, which is a no.
    Expired,
    /// The agent waits for it no more: its turn is over, or it was interrupted.
    Withdrawn,
    /// An end this release does not know.
    #[serde(other)]
    Other,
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
    r.add::<PermitAgent>();
    r.add::<PermitAnswer>();
    r.add::<PermitBy>();
    r.add::<ModeNow>();
    r.add::<Bypass>();
    r.add::<ModeEnded>();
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
    r.add::<Want>();
    r.add::<WantText>();
    r.add::<WantNeed>();
    r.add::<WantCovers>();
    r.add::<WantReason>();
    r.add::<PermitEnd>();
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
        assert_eq!((agent.wants, agent.home), (None, None));
    }

    #[test]
    fn an_event_says_its_kind_beside_its_fields() {
        let event = AgentEvent::Settled { question: 4, answered: true };
        let wire = json!({"kind": "settled", "question": 4, "answered": true});
        assert_eq!(to_value(&event).unwrap(), wire);
        assert_eq!(from_value::<AgentEvent>(wire).unwrap(), event);
    }

    #[test]
    fn what_an_agent_wants_is_written_flat_and_read_back() {
        let text = |text: &str| Untrusted::new(text.to_owned());
        let want = Want {
            tool: text("Bash"),
            folder: text("/home/dana/site"),
            shows: vec![WantText { what: text("command"), text: text("cargo test") }],
            needs: vec![WantNeed::Yes],
            covers: WantCovers::SameCall,
            why: vec![WantReason {
                rule: text("runs_project"),
                text: text("It runs code of the project."),
                about: Some(text("cargo")),
            }],
            waits_s: 1800,
        };
        let wire = json!({
            "kind": "wants", "tool": "Bash", "folder": "/home/dana/site",
            "shows": [{"what": "command", "text": "cargo test"}],
            "needs": ["yes"], "covers": "same_call",
            "why": [{
                "rule": "runs_project", "text": "It runs code of the project.", "about": "cargo",
            }],
            "waits_s": 1800,
        });
        assert_eq!(to_value(AgentEvent::Wants(want.clone())).unwrap(), wire);
        assert_eq!(from_value::<AgentEvent>(wire).unwrap(), AgentEvent::Wants(want));
    }

    #[test]
    fn a_mode_that_says_less_covers_every_agent_until_it_is_turned_off() {
        let id = BypassId::from_parts(1, 2);
        let now: ModeNow = from_value(json!({"bypass": [{"id": id}]})).unwrap();
        assert_eq!(now.bypass, [Bypass { id, agent: None, left_s: None }]);
        assert_eq!(to_value(ModeEnded { bypass: id }).unwrap(), json!({"bypass": id}));
    }

    /// Whoever reads one of these must be able to tell that it does not know it. A need passed
    /// over would be a call that looks as if a plain yes were enough for it.
    #[test]
    fn a_need_or_an_answer_of_a_later_release_is_read_as_unknown_and_never_left_out() {
        let needs: Vec<WantNeed> = from_value(json!(["yes", "two_people"])).unwrap();
        assert_eq!(needs, [WantNeed::Yes, WantNeed::Other]);
        assert_eq!(from_value::<WantCovers>(json!("the_day")).unwrap(), WantCovers::Other);
        assert_eq!(from_value::<PermitAnswer>(json!("maybe")).unwrap(), PermitAnswer::Other);
        assert_eq!(from_value::<PermitBy>(json!("a_friend")).unwrap(), PermitBy::Other);
        assert_eq!(from_value::<PermitEnd>(json!("lost")).unwrap(), PermitEnd::Other);
    }
}
