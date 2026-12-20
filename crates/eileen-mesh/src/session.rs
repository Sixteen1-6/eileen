//! One line to a Mesh daemon, without IO: the `machine_select` handshake, Eileen's open
//! requests with their deadlines, the replies that settle them, the events a watch pushes, and
//! how the line ends.
//!
//! The caller owns the socket and the clock. It sends what [`Session::open`] and
//! [`Session::send`] return, hands each text frame to [`Session::receive`] and the close code to
//! [`Session::closed`], and calls [`Session::tick`] with the time so deadlines pass without a
//! frame. Time is a [`Duration`] since any fixed start, never read here (rule 9).

use std::collections::BTreeMap;
use std::time::Duration;

use crate::ops::{self, RequestError};
use crate::wire::{self, Code, Frame, Kind, MachineId, Outcome, ParseError, RequestId, RequestIds};

/// The most requests one line keeps open at once; one more is refused, not queued.
pub const MAX_OPEN_REQUESTS: usize = 32;
/// How long the daemon has to answer `machine_select`: upstream's own client waits 20 s
/// (`remoteCommand.ts`), which covers its relay's 15 s dial to another machine.
pub const HANDSHAKE_DEADLINE: Duration = Duration::from_secs(20);
/// How long a request waits for its reply: upstream's own `DEFAULT_TIMEOUT_MS`.
pub const REQUEST_DEADLINE: Duration = Duration::from_secs(20);
/// How long a close waits: it saves the agent's screen first (upstream asks 60 s).
pub const CLOSE_DEADLINE: Duration = Duration::from_secs(60);
/// What an input's deadline adds to its own two waits, as upstream's `harness tell` does.
const INPUT_SLACK: Duration = Duration::from_secs(10);

/// Why a line ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// `machine_select_error`: the machine named is not reachable now.
    MachineUnavailable(Code),
    /// The daemon refused a request past its limit and closes the line.
    TooLarge {
        /// The request's size.
        bytes: u64,
        /// The daemon's limit.
        limit: u64,
    },
    /// The daemon speaks another local protocol version.
    Version,
    /// No `connected` came within [`HANDSHAKE_DEADLINE`].
    HandshakeTimeout,
    /// The socket closed with this code.
    Closed(Close),
    /// The connection under the line failed on Eileen's side: the daemon broke the WebSocket
    /// protocol, or a read or write failed or was cut off.
    Broken,
}

/// A WebSocket close code, as the daemon's local server uses them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Close {
    /// 4404: the machine named is not linked to this one.
    NoPeerLink,
    /// 4403: the select was refused: the machine named is not this daemon's and it cannot relay
    /// to it, the select was malformed or at another protocol version, or a share ended.
    MachineMismatch,
    /// 4400: the daemon could not read a frame Eileen sent.
    BadFrame,
    /// 4401: the daemon refused a service's link, which Eileen never asks for.
    Refused,
    /// 1009: a frame past the transport's own ceiling.
    TooLarge,
    /// 1001: the daemon is shutting down.
    ShuttingDown,
    /// 1011, 1012 or 1013: the daemon failed, the other machine left its relay, or it could not
    /// be reached; trying again may work.
    Unavailable,
    /// Any other code, or none.
    Other(u16),
}

impl Close {
    /// The close a code means.
    #[must_use]
    pub const fn from_code(code: u16) -> Self {
        match code {
            4404 => Self::NoPeerLink,
            4403 => Self::MachineMismatch,
            4400 => Self::BadFrame,
            4401 => Self::Refused,
            1009 => Self::TooLarge,
            1001 => Self::ShuttingDown,
            1011..=1013 => Self::Unavailable,
            other => Self::Other(other),
        }
    }
}

/// Why a request was not sent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SendError {
    /// The line is not connected: still selecting, or ended.
    #[error("the line to the daemon is not connected")]
    NotConnected,
    /// [`MAX_OPEN_REQUESTS`] are open.
    #[error("{MAX_OPEN_REQUESTS} requests are already open on this line")]
    Full,
    /// A request with this id is open, as an answer to a question already being answered.
    #[error("a request with this id is already open")]
    AlreadyOpen,
    /// The request could not be built.
    #[error(transparent)]
    Request(#[from] RequestError),
}

/// What one frame, tick or close meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The daemon took the `machine_select`.
    Connected {
        /// The machine the line reaches.
        machine: MachineId,
    },
    /// A reply settled an open request.
    Settled {
        /// The request's id.
        id: RequestId,
        /// The request's type.
        kind: &'static str,
        /// The answer or the refusal.
        outcome: Outcome,
    },
    /// An open request passed its deadline with no reply; a reply that comes later is ignored.
    Expired {
        /// The request's id.
        id: RequestId,
        /// The request's type.
        kind: &'static str,
    },
    /// A frame a watch pushed, or the questions still open.
    Pushed(Frame),
    /// The line ended; every request open on it failed.
    Ended {
        /// Why.
        end: End,
        /// The requests that were open, by id and type, ordered by id as text.
        failed: Vec<(RequestId, &'static str)>,
    },
    /// A frame the daemon sent that could not be read; the line goes on.
    Malformed(ParseError),
    /// A frame with nothing for Eileen: a reply to no open request, another type, or anything
    /// after the line ended.
    Ignored,
}

/// The line's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// `machine_select` sent, no answer yet.
    Selecting {
        /// When the handshake gives up.
        deadline: Duration,
    },
    /// Connected to this machine.
    Connected {
        /// The machine.
        machine: MachineId,
        /// What a tool may ask of this daemon that an older one would ignore.
        features: Vec<Kind>,
    },
    /// Ended, for this reason.
    Ended(End),
}

/// One line to a daemon.
#[derive(Debug)]
pub struct Session {
    state: State,
    ids: RequestIds,
    /// Each open request's deadline, by id and type: an answer's id is the question's, which the
    /// daemon chose, so only the two together are unique.
    open: BTreeMap<(RequestId, &'static str), Duration>,
}

impl Session {
    /// A line that selects `machine` at `now`, with the frame to send first.
    #[must_use]
    pub fn open(machine: &MachineId, now: Duration) -> (Self, String) {
        let state = State::Selecting { deadline: now.saturating_add(HANDSHAKE_DEADLINE) };
        let session = Self { state, ids: RequestIds::default(), open: BTreeMap::new() };
        (session, wire::machine_select(machine))
    }

    /// The line's state.
    #[must_use]
    pub const fn state(&self) -> &State {
        &self.state
    }

    /// How many requests are open.
    #[must_use]
    pub fn open_requests(&self) -> usize {
        self.open.len()
    }

    /// The next deadline a [`Session::tick`] must be called by, if any.
    #[must_use]
    pub fn next_deadline(&self) -> Option<Duration> {
        let requests = self.open.values().min().copied();
        match &self.state {
            State::Selecting { deadline } => Some(*deadline),
            State::Connected { .. } => requests,
            State::Ended(_) => None,
        }
    }

    /// Opens `request` at `now`, with the frame to send.
    pub fn send(
        &mut self,
        request: &ops::Request,
        now: Duration,
    ) -> Result<(RequestId, String), SendError> {
        if !matches!(self.state, State::Connected { .. }) {
            return Err(SendError::NotConnected);
        }
        if self.open.len() >= MAX_OPEN_REQUESTS {
            return Err(SendError::Full);
        }
        let kind = request.kind();
        if let ops::Request::Answer { question, .. } = request
            && self.open.contains_key(&(question.clone(), kind))
        {
            return Err(SendError::AlreadyOpen);
        }
        let (id, text) = request.encode(&mut self.ids)?;
        let deadline = now.saturating_add(deadline_of(request));
        self.open.insert((id.clone(), kind), deadline);
        Ok((id, text))
    }

    /// Reads one text frame from the daemon.
    pub fn receive(&mut self, bytes: &[u8]) -> Event {
        let parsed = wire::parse(bytes);
        match &self.state {
            State::Ended(_) => Event::Ignored,
            State::Selecting { .. } => match parsed {
                Ok(Frame::Connected { machine, features }) => {
                    self.state = State::Connected { machine: machine.clone(), features };
                    Event::Connected { machine }
                }
                Ok(Frame::MachineUnavailable { code }) => self.end(End::MachineUnavailable(code)),
                Ok(Frame::TooLarge { bytes, limit }) => self.end(End::TooLarge { bytes, limit }),
                Err(ParseError::Version) => self.end(End::Version),
                // Upstream's own client ignores everything else before `connected`.
                Ok(_) | Err(_) => Event::Ignored,
            },
            State::Connected { .. } => match parsed {
                Ok(Frame::Reply(reply)) => {
                    let open = self
                        .open
                        .keys()
                        .find(|(id, kind)| *id == reply.id && *kind == reply.request.as_str());
                    match open.cloned() {
                        Some(key) => {
                            self.open.remove(&key);
                            let (id, kind) = key;
                            Event::Settled { id, kind, outcome: reply.outcome }
                        }
                        None => Event::Ignored,
                    }
                }
                Ok(Frame::TooLarge { bytes, limit }) => self.end(End::TooLarge { bytes, limit }),
                Ok(
                    frame @ (Frame::Activity { .. }
                    | Frame::TurnEnded { .. }
                    | Frame::QuestionOpened { .. }
                    | Frame::QuestionClosed { .. }
                    | Frame::QuestionsOpen { .. }
                    | Frame::Synced { .. }
                    | Frame::Deleted { .. }),
                ) => Event::Pushed(frame),
                Ok(
                    Frame::Connected { .. }
                    | Frame::MachineUnavailable { .. }
                    | Frame::Other { .. },
                ) => Event::Ignored,
                Err(error) => Event::Malformed(error),
            },
        }
    }

    /// Passes every deadline due at `now`: the handshake's, or each open request's.
    pub fn tick(&mut self, now: Duration) -> Vec<Event> {
        match &self.state {
            State::Selecting { deadline } if now >= *deadline => {
                vec![self.end(End::HandshakeTimeout)]
            }
            State::Selecting { .. } | State::Ended(_) => Vec::new(),
            State::Connected { .. } => self
                .open
                .extract_if(.., |_, deadline| now >= *deadline)
                .map(|((id, kind), _)| Event::Expired { id, kind })
                .collect(),
        }
    }

    /// The socket closed with `code`, or with none.
    pub fn closed(&mut self, code: Option<u16>) -> Event {
        if matches!(self.state, State::Ended(_)) {
            return Event::Ignored;
        }
        self.end(End::Closed(code.map_or(Close::Other(1005), Close::from_code)))
    }

    /// The connection under the line failed on Eileen's side ([`End::Broken`]).
    pub fn broken(&mut self) -> Event {
        if matches!(self.state, State::Ended(_)) {
            return Event::Ignored;
        }
        self.end(End::Broken)
    }

    fn end(&mut self, end: End) -> Event {
        let failed = std::mem::take(&mut self.open).into_keys().collect();
        self.state = State::Ended(end.clone());
        Event::Ended { end, failed }
    }
}

/// How long `request` waits for its reply.
fn deadline_of(request: &ops::Request) -> Duration {
    match request {
        ops::Request::Close { .. } => CLOSE_DEADLINE,
        ops::Request::Tell { ack_ms, taken_ms, .. } => Duration::from_millis(u64::from(*ack_ms))
            .saturating_add(Duration::from_millis(u64::from(*taken_ms)))
            .saturating_add(INPUT_SLACK),
        ops::Request::ListAgents { .. }
        | ops::Request::Create { .. }
        | ops::Request::CreateStatus { .. }
        | ops::Request::Answer { .. }
        | ops::Request::Recent { .. }
        | ops::Request::Watch { .. } => REQUEST_DEADLINE,
    }
}

#[cfg(test)]
mod tests;
