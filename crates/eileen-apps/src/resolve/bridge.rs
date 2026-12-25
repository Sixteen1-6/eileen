//! The line protocol of the Resolve bridge (BUILD.md section 2.7): what the apps sidecar and
//! Eileen's Lua script under Resolve's own `fuscript` write to each other, and when.
//!
//! The bridge first writes `{"ready":1}`, before it asks for Resolve. A request is
//! `<id>\t<method>\t<arg>...`, and its answer is one line of JSON, `{"id":7,"result":{...}}` or
//! `{"id":7,"error":{"code":"no_project","message":"..."}}`. Any other line is noise, as
//! `fuscript` may print some of its own. [`methods`] has each method, with what it takes and
//! what its result holds.
//!
//! [`Bridge`] has one request on its way at a time, and the others wait here. The bridge works
//! through them one by one anyway, and Resolve may still do what a request asks long after its
//! time is up. So a request that ends while it waits here was never sent, and can be made again
//! without a second thought. One that ends on its way may still be carried out: it is not sent
//! again, and its late answer is passed on for the journal, which has to undo it.

use std::collections::VecDeque;

use eileen_contracts::ids::MonoTime;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::Hello;

pub mod methods;

use methods::{BadArgument, Method, Version};

/// The version of the protocol, which the bridge's first line gives.
pub const PROTOCOL: u64 = 1;
/// How long a new bridge has for its first line, which took up to 9 s on a busy computer.
pub const START_NS: u64 = 20_000_000_000;
/// How long after its time was up a request may keep the bridge, before the bridge is stopped.
pub const STUCK_NS: u64 = 30_000_000_000;
/// The most requests that wait for their turn.
pub const MAX_WAITING: usize = 8;
/// The longest line read, in bytes.
pub const MAX_LINE_BYTES: usize = 1024 * 1024;
/// The longest argument, in characters.
pub const MAX_ARG_CHARS: usize = 1_024;
/// How much of a message that came with a failure is kept, in characters.
pub const MAX_MESSAGE_CHARS: usize = 300;

/// The number of a request. None is used twice, so an answer is never taken for another one's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RequestId(u64);

/// What the sidecar does next.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Write this line to the bridge.
    Write(String),
    /// A request has ended, because its time is up.
    Ended(Answer),
    /// Stop the bridge process, which no longer answers, and report that to [`Bridge::stopped`].
    Stop,
    /// Take the next step at this time, and whenever something else has happened before.
    Wait(Option<MonoTime>),
}

/// The end of a request.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    /// Which one.
    pub id: RequestId,
    /// Whether it had ended before, as [`Failure::TimedOut`] or [`Failure::Cancelled`], and this
    /// is what came of it.
    pub late: bool,
    /// Its result, for its [`Method::read`].
    pub outcome: Result<Value, Failure>,
}

/// Why a request gave nothing that can be used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Failure {
    /// It was not sent: the bridge was not free in time, or the request was cancelled before.
    #[error("the Resolve bridge was not free in time, so nothing was sent")]
    NotSent,
    /// It was sent, and its time was up before it was answered.
    #[error("the Resolve bridge did not answer in time")]
    TimedOut,
    /// It was cancelled after it was sent.
    #[error("the request was cancelled after the Resolve bridge had it")]
    Cancelled,
    /// The bridge process ended before it answered.
    #[error("the Resolve bridge stopped before it answered")]
    BridgeStopped,
    /// The bridge says what went wrong.
    #[error("the Resolve bridge says {code:?}: {message}")]
    Refused {
        /// What it was.
        code: Code,
        /// In the bridge's words or Resolve's, for the log: untrusted.
        message: String,
    },
    /// The answer is not what the method gives.
    #[error("the Resolve bridge's answer cannot be read: {0}")]
    Unreadable(String),
    /// Resolve took the request, and then showed something else than it asked for.
    #[error("Resolve does not show what it was asked for")]
    Unconfirmed,
}

/// What went wrong in the bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// Resolve did not let the bridge in, and gives no reason (see [`super::ResolveGate`]).
    NoResolve,
    /// No project is open.
    NoProject,
    /// The project has no current timeline.
    NoTimeline,
    /// There is no clip under the playhead, or the project's timelines no longer have the one asked
    /// for.
    NoItem,
    /// The render job has gone from Resolve's list.
    NoJob,
    /// The open project could not be saved, so no other was opened in its place.
    Unsaved,
    /// Resolve is playing. A change of page can then hang it until the user stops it.
    Playing,
    /// Resolve is rendering. Another project or timeline can then hang the render for good.
    Rendering,
    /// The file that a render would write is there already, so nothing was rendered.
    Exists,
    /// Resolve said no, and nothing has changed.
    Refused,
    /// Resolve gave nothing at all, as while one of its windows waits for the user.
    NoAnswer,
    /// The bridge could not read an argument.
    BadArgument,
    /// The bridge does not know the method.
    UnknownMethod,
    /// Something else, such as an error in the script, or a change that was left half done.
    #[serde(other)]
    Other,
}

impl Failure {
    /// Whether Resolve may have done what the request asked, or may still do it.
    #[must_use]
    pub const fn may_have_run(&self) -> bool {
        match self {
            Self::NotSent => false,
            Self::Refused { code, .. } => matches!(code, Code::NoAnswer | Code::Other),
            Self::TimedOut
            | Self::Cancelled
            | Self::BridgeStopped
            | Self::Unreadable(_)
            | Self::Unconfirmed => true,
        }
    }

    /// Whether nothing came back from Resolve, which [`super::ResolveGate::on_lost_call`] is told.
    #[must_use]
    pub const fn is_silence(&self) -> bool {
        match self {
            Self::TimedOut | Self::BridgeStopped => true,
            Self::Refused { code, .. } => matches!(code, Code::NoResolve | Code::NoAnswer),
            Self::NotSent | Self::Cancelled | Self::Unreadable(_) | Self::Unconfirmed => false,
        }
    }
}

/// What the `hello` of a [`super::Step::Hello`] gave. Only when Resolve itself was silent does
/// that say anything of Resolve.
impl From<Result<Version, Failure>> for Hello {
    fn from(outcome: Result<Version, Failure>) -> Self {
        match outcome {
            Ok(Version { version }) => Self::Ready { version },
            Err(Failure::Refused { code: Code::NoResolve | Code::NoAnswer, .. }) => Self::Nothing,
            Err(_) => Self::NoReply,
        }
    }
}

/// Why a request was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotTaken {
    /// [`MAX_WAITING`] others wait already.
    #[error("the Resolve bridge already has {MAX_WAITING} requests waiting")]
    Busy,
    /// An argument cannot be sent.
    #[error(transparent)]
    BadArgument(#[from] BadArgument),
}

/// Why a line was passed over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Noise {
    /// It is not one of the bridge's lines.
    #[error("the line is not one of the Resolve bridge's")]
    NotOurs,
    /// It answers a request that is not on its way.
    #[error("the line answers request {0}, which is not on its way")]
    NotAsked(u64),
    /// The script speaks another version of the protocol than [`PROTOCOL`].
    #[error("the Resolve bridge speaks version {0} of its protocol, not {PROTOCOL}")]
    OtherProtocol(u64),
}

/// Where the bridge process is in its life.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Process {
    /// None runs, or the one that does is to be stopped and may still answer.
    #[default]
    Stopped,
    Starting {
        since: MonoTime,
    },
    Ready,
}

/// A request that waits for its turn.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Waiting {
    id: RequestId,
    line: String,
    send_before: MonoTime,
    time_ns: u64,
}

/// The request on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Sent {
    id: RequestId,
    until: MonoTime,
    /// Whether it has ended, although the bridge still has it.
    ended: bool,
}

/// The requests of one apps sidecar to its Resolve bridge. Sans-IO: the sidecar starts and stops
/// the process, does what [`Bridge::step`] says, and hands over each line it reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bridge {
    process: Process,
    last_id: u64,
    waiting: VecDeque<Waiting>,
    sent: Option<Sent>,
}

impl Bridge {
    /// A bridge process was started. What waits is sent once it says that it is ready. If one was
    /// running before, this ends it as [`Self::stopped`] does.
    pub fn started(&mut self, now: MonoTime) -> Option<Answer> {
        let answer = self.stopped();
        self.process = Process::Starting { since: now };
        answer
    }

    /// The bridge process has ended, and [`Self::on_line`] was given every line that it wrote.
    /// The request on its way ends with it, and the others wait for the next process.
    pub fn stopped(&mut self) -> Option<Answer> {
        self.process = Process::Stopped;
        self.answered(Err(Failure::BridgeStopped))
    }

    /// Takes a request, which is sent once those before it have ended. When that is not before
    /// `send_before`, it ends as [`Failure::NotSent`]. Once it is sent, it has the
    /// [`Method::TIME_NS`] of its method.
    pub fn send<M: Method>(
        &mut self,
        request: &M,
        send_before: MonoTime,
    ) -> Result<RequestId, NotTaken> {
        if self.waiting.len() >= MAX_WAITING {
            return Err(NotTaken::Busy);
        }
        let rest = methods::line(request)?;
        self.last_id = self.last_id.saturating_add(1);
        let id = RequestId(self.last_id);
        let line = format!("{}\t{rest}\n", id.0);
        self.waiting.push_back(Waiting { id, line, send_before, time_ns: M::TIME_NS });
        Ok(id)
    }

    /// Ends a request, whose answer nobody waits for any more.
    pub fn cancel(&mut self, id: RequestId) -> Option<Answer> {
        if let Some(at) = self.waiting.iter().position(|request| request.id == id) {
            self.waiting.remove(at);
            return Some(Answer { id, late: false, outcome: Err(Failure::NotSent) });
        }
        let sent = self.sent.as_mut().filter(|sent| sent.id == id)?;
        end_early(sent, Failure::Cancelled)
    }

    /// What to do at `now`. It gives one thing at a time, so it is called until it says to wait.
    pub fn step(&mut self, now: MonoTime) -> Step {
        let too_late = self.waiting.iter().position(|request| request.send_before <= now);
        if let Some(request) = too_late.and_then(|at| self.waiting.remove(at)) {
            let outcome = Err(Failure::NotSent);
            return Step::Ended(Answer { id: request.id, late: false, outcome });
        }
        if let Some(sent) = self.sent.as_mut().filter(|sent| sent.until <= now)
            && let Some(answer) = end_early(sent, Failure::TimedOut)
        {
            return Step::Ended(answer);
        }
        let stop_at = self.stop_at();
        if stop_at.is_some_and(|at| at <= now) {
            self.process = Process::Stopped;
            return Step::Stop;
        }
        if self.process == Process::Ready
            && self.sent.is_none()
            && let Some(Waiting { id, line, time_ns, .. }) = self.waiting.pop_front()
        {
            let until = MonoTime(now.0.saturating_add(time_ns));
            self.sent = Some(Sent { id, until, ended: false });
            return Step::Write(line);
        }
        let turns = self.waiting.iter().map(|request| request.send_before);
        let time_up = self.sent.filter(|sent| !sent.ended).map(|sent| sent.until);
        Step::Wait(turns.chain(time_up).chain(stop_at).min())
    }

    /// Takes in one line that the bridge wrote. Of a line over [`MAX_LINE_BYTES`], one byte more
    /// than that is enough.
    pub fn on_line(&mut self, line: &[u8]) -> Result<Option<Answer>, Noise> {
        if line.len() > MAX_LINE_BYTES {
            // Nothing but an answer gets this long.
            return Ok(self.answered(Err(Failure::Unreadable("it is too long".to_owned()))));
        }
        // A name in Resolve may hold bytes that are not UTF-8.
        let mut line: Map<String, Value> =
            serde_json::from_str(&String::from_utf8_lossy(line)).map_err(|_| Noise::NotOurs)?;
        let mut field = |name: &str| line.remove(name).filter(|value| !value.is_null());
        if let Some(protocol) = field("ready") {
            return match protocol.as_u64() {
                Some(PROTOCOL) => {
                    if matches!(self.process, Process::Starting { .. }) {
                        self.process = Process::Ready;
                    }
                    Ok(None)
                }
                Some(other) => Err(Noise::OtherProtocol(other)),
                None => Err(Noise::NotOurs),
            };
        }
        let id = field("id").and_then(|id| id.as_u64()).ok_or(Noise::NotOurs)?;
        if self.sent.is_none_or(|sent| sent.id.0 != id) {
            return Err(Noise::NotAsked(id));
        }
        Ok(self.answered(match (field("error"), field("result")) {
            (Some(error), _) => Err(complaint(&error)),
            (None, Some(result)) => Ok(result),
            (None, None) => Err(Failure::Unreadable("it holds no result".to_owned())),
        }))
    }

    /// Ends the request on its way.
    fn answered(&mut self, outcome: Result<Value, Failure>) -> Option<Answer> {
        let sent = self.sent.take()?;
        Some(Answer { id: sent.id, late: sent.ended, outcome })
    }

    /// When the bridge process has had its time.
    fn stop_at(&self) -> Option<MonoTime> {
        let after = |since: MonoTime, ns: u64| MonoTime(since.0.saturating_add(ns));
        match self.process {
            Process::Starting { since } => Some(after(since, START_NS)),
            Process::Ready => self.sent.map(|sent| after(sent.until, STUCK_NS)),
            Process::Stopped => None,
        }
    }
}

/// Ends a request that the bridge still has, unless it has ended before.
fn end_early(sent: &mut Sent, why: Failure) -> Option<Answer> {
    let ended_before = std::mem::replace(&mut sent.ended, true);
    (!ended_before).then_some(Answer { id: sent.id, late: false, outcome: Err(why) })
}

/// What an answer's error says. Its code counts whatever its message is, and a script that
/// failed by itself may give a text alone.
fn complaint(error: &Value) -> Failure {
    let code = error.get("code").and_then(|code| Code::deserialize(code).ok());
    let message = error.get("message").unwrap_or(error).as_str().unwrap_or_default();
    Failure::Refused { code: code.unwrap_or(Code::Other), message: cut(message) }
}

/// As much of a message as is kept.
fn cut(message: &str) -> String {
    message.chars().take(MAX_MESSAGE_CHARS).collect()
}

#[cfg(test)]
mod tests;
