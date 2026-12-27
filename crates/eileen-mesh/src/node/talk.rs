//! One conversation: the greetings, the requests open each way and their deadlines.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use thiserror::Error;

use super::envelope::{self, Hello, Message};
use super::{
    About, BAD_REQUEST, BUSY, Body, NOT_SUPPORTED, Peer, Refusal, TOO_LARGE, VERSIONS, is_name,
};
use crate::link::MAX_MESSAGE_BYTES;

/// The most requests open at once, each way.
pub const MAX_OPEN: usize = 64;
/// How long the other node has to greet.
pub const GREETING_DEADLINE: Duration = Duration::from_secs(10);
/// How long a request waits for its answer. One that takes longer answers at once and tells the
/// rest with events.
pub const ASK_DEADLINE: Duration = Duration::from_secs(20);

/// What a message or the clock meant.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// The other node greeted, and both speak one version. Requests may flow.
    Greeted(Peer),
    /// A request this node serves. Settle it with [`Talk::answer`].
    Ask {
        /// The other node's id for it.
        id: u64,
        /// One of [`About::serves`].
        name: String,
        /// Its fields, from another machine: untrusted.
        with: Body,
    },
    /// The answer to a request this node made.
    Answer {
        /// What [`Talk::ask`] gave.
        id: u64,
        /// The answer, or why there is none.
        answer: Result<Body, Refusal>,
    },
    /// No answer came in time. One that still comes is passed over.
    Expired(u64),
    /// Something happened there. Pass over a name this build does not know.
    Event {
        /// What happened.
        name: String,
        /// Its fields, untrusted.
        with: Body,
    },
}

/// Why a conversation ended. Close the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TalkError {
    /// The two nodes share no version of this layer.
    #[error("the two computers share no node version; update Eileen on the older one")]
    NoCommonVersion,
    /// The first message was no greeting, or it named no machine or no run of it.
    #[error("the other computer did not say which machine it is")]
    NoGreeting,
    /// The pinned key belongs to another machine than the one the greeting names.
    #[error("the other computer says it is a different machine")]
    WrongMachine,
    /// A message was not a JSON object.
    #[error("the other computer sent something unreadable")]
    Unreadable,
    /// No greeting came in time.
    #[error("the other computer did not greet in time")]
    Late,
    /// The conversation had ended before.
    #[error("the conversation has ended")]
    Ended,
}

/// Why a request or an event was not sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AskError {
    /// The other node has not greeted, or the conversation ended.
    #[error("the other computer is not there yet")]
    NotGreeted,
    /// [`MAX_OPEN`] requests wait for their answers, those that [expired](Heard::Expired) among
    /// them: the other node still owes these, and one that is owed more ends the connection.
    #[error("{MAX_OPEN} requests are already open")]
    Full,
    /// The name is not one.
    #[error("that is no name for a request or an event")]
    Name,
    /// The message is past [`MAX_MESSAGE_BYTES`].
    #[error("a message of {0} bytes is past the limit")]
    TooLarge(usize),
}

/// One end of a conversation, on a link that is up.
#[derive(Debug)]
pub struct Talk {
    about: About,
    state: State,
    next: u64,
    /// This node's open requests, with when each expires.
    asked: BTreeMap<u64, Duration>,
    /// Those that expired and were not answered yet. The other node counts them as open.
    late: BTreeSet<u64>,
    /// The other node's open requests.
    owed: BTreeSet<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Until when the greeting may come.
    Waiting(Duration),
    Greeted,
    Ended,
}

impl Talk {
    /// Starts to talk. The bytes are the first message to send, at both ends alike.
    #[must_use]
    pub fn new(about: About, now: Duration) -> (Self, Vec<u8>) {
        let hello = envelope::hello(&about);
        let state = State::Waiting(now.saturating_add(GREETING_DEADLINE));
        let (asked, late, owed) = (BTreeMap::new(), BTreeSet::new(), BTreeSet::new());
        (Self { about, state, next: 1, asked, late, owed }, hello)
    }

    /// Takes one message, and appends to `out` the messages to send back. An error ends the
    /// conversation.
    pub fn receive(
        &mut self,
        message: &[u8],
        out: &mut Vec<Vec<u8>>,
    ) -> Result<Option<Heard>, TalkError> {
        let heard = match self.state {
            State::Ended => return Err(TalkError::Ended),
            State::Waiting(_) => self.greeted(message).map(Some),
            State::Greeted => envelope::read(message)
                .map(|message| self.heard(message, out))
                .ok_or(TalkError::Unreadable),
        };
        if heard.is_err() {
            self.state = State::Ended;
        }
        heard
    }

    fn greeted(&mut self, message: &[u8]) -> Result<Heard, TalkError> {
        let Some(Message::Hello(hello)) = envelope::read(message) else {
            return Err(TalkError::NoGreeting);
        };
        let Hello { speaks, machine, run, release, can } = hello;
        let shared = VERSIONS.into_iter().filter(|version| speaks.contains(version)).max();
        // First, since a version that names its machine another way is a newer one.
        let version = shared.ok_or(TalkError::NoCommonVersion)?;
        let (machine, run) = machine.zip(run).ok_or(TalkError::NoGreeting)?;
        if self.about.expects.as_ref().is_some_and(|expected| *expected != machine) {
            return Err(TalkError::WrongMachine);
        }
        self.state = State::Greeted;
        Ok(Heard::Greeted(Peer { machine, run, release, version, can }))
    }

    fn heard(&mut self, message: Message, out: &mut Vec<Vec<u8>>) -> Option<Heard> {
        let (id, refusal) = match message {
            Message::Hello(_) | Message::Other => return None,
            Message::Event { name, with } => return Some(Heard::Event { name, with }),
            Message::Answer { id, answer } => {
                self.late.remove(&id);
                return self.asked.remove(&id).map(|_| Heard::Answer { id, answer });
            }
            Message::Unusable { id } => (id, Refusal::new(BAD_REQUEST, "the request has no name")),
            Message::Ask { id, name, with } => {
                if !self.about.serves.contains(&name.as_str()) {
                    let text = format!("this computer's Eileen does not serve {name}");
                    (id, Refusal::new(NOT_SUPPORTED, &text))
                } else if self.owed.contains(&id) {
                    // Refusing it would settle the first request of that id at the other end.
                    return None;
                } else if self.owed.len() >= MAX_OPEN {
                    (id, Refusal::new(BUSY, "too many requests are open"))
                } else {
                    self.owed.insert(id);
                    return Some(Heard::Ask { id, name, with });
                }
            }
        };
        if !self.owed.contains(&id) {
            out.push(envelope::answer(id, Err(refusal)));
        }
        None
    }

    /// Makes the request `name`. Ask only what [`Peer::can`] says the other node offers.
    pub fn ask(
        &mut self,
        name: &str,
        with: &Body,
        now: Duration,
    ) -> Result<(u64, Vec<u8>), AskError> {
        self.may_send(name)?;
        if self.asked.len().saturating_add(self.late.len()) >= MAX_OPEN {
            return Err(AskError::Full);
        }
        let id = self.next;
        let message = fits(envelope::ask(id, name, with))?;
        self.next = id.wrapping_add(1);
        self.asked.insert(id, now.saturating_add(ASK_DEADLINE));
        Ok((id, message))
    }

    /// Tells the other node that something happened.
    pub fn tell(&self, name: &str, with: &Body) -> Result<Vec<u8>, AskError> {
        self.may_send(name)?;
        fits(envelope::event(name, with))
    }

    /// Settles the other node's request `id`. `None` when it is not open.
    pub fn answer(&mut self, id: u64, answer: Result<Body, Refusal>) -> Option<Vec<u8>> {
        if self.state != State::Greeted || !self.owed.remove(&id) {
            return None;
        }
        let too_large = |_| {
            let refusal = Refusal::new(TOO_LARGE, "the answer is past what a link carries");
            envelope::answer(id, Err(refusal))
        };
        Some(fits(envelope::answer(id, answer)).unwrap_or_else(too_large))
    }

    /// When [`Talk::tick`] must next be called, if at all.
    #[must_use]
    pub fn deadline(&self) -> Option<Duration> {
        match self.state {
            State::Waiting(until) => Some(until),
            State::Greeted => self.asked.values().min().copied(),
            State::Ended => None,
        }
    }

    /// What passed its deadline by `now`.
    pub fn tick(&mut self, now: Duration) -> Result<Vec<Heard>, TalkError> {
        match self.state {
            State::Waiting(until) if now >= until => {
                self.state = State::Ended;
                Err(TalkError::Late)
            }
            State::Waiting(_) | State::Greeted | State::Ended => {
                let late = self.asked.extract_if(.., |_, until| now >= *until);
                let late: Vec<_> = late.map(|(id, _)| id).collect();
                self.late.extend(&late);
                Ok(late.into_iter().map(Heard::Expired).collect())
            }
        }
    }

    /// The line under the conversation ended. Returns the requests that will get no answer; the
    /// other node may still have carried them out.
    pub fn end(&mut self) -> Vec<u64> {
        self.state = State::Ended;
        self.owed.clear();
        self.late.clear();
        std::mem::take(&mut self.asked).into_keys().collect()
    }

    fn may_send(&self, name: &str) -> Result<(), AskError> {
        if self.state != State::Greeted {
            return Err(AskError::NotGreeted);
        }
        if is_name(name) { Ok(()) } else { Err(AskError::Name) }
    }
}

fn fits(message: Vec<u8>) -> Result<Vec<u8>, AskError> {
    let length = message.len();
    if length > MAX_MESSAGE_BYTES { Err(AskError::TooLarge(length)) } else { Ok(message) }
}
