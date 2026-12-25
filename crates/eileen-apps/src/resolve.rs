//! Reaching Resolve (BUILD.md sections 2.3 and 2.7, and story E7): whether it runs, waiting until
//! it answers, and what to tell the user when it does not. [`project`] decides which project and
//! timeline a request means, [`timecode`] where on that timeline a time is, and [`settings`] reads
//! the one preference that lets Eileen in.
//!
//! A script that asks for Resolve gets nothing, and no reason, while Resolve starts, while
//! External scripting is off in its preferences, while one of its windows waits for the user, and
//! always in the free edition. So a silent answer alone blames nothing. [`ResolveGate`] waits,
//! and tells the cases apart by what else is known: how long this Resolve has been open, whether
//! it has answered before, and what its settings file says.
//!
//! The gate is sans-IO. Each call to Resolve is a [`Call`] of its own, which does what
//! [`ResolveGate::step`] says until that sends it or ends it. Its time counts from its own first
//! step, so no call that came before it can end it, whether that one went through, was lost or
//! was cancelled. What the calls find out they share: one `hello` at a time asks for all of them.

use eileen_contracts::ids::MonoTime;

pub mod bridge;
pub mod project;
pub mod settings;
pub mod timecode;

use settings::Scripting;

/// How often a waiting call takes a step, and the least time between two `hello`s.
pub const POLL_NS: u64 = 500_000_000;
/// The deadline of a `hello`. One that Resolve does not answer can take the bridge about 4 s.
pub const HELLO_NS: u64 = 5_000_000_000;
/// After how long the user hears what a call waits for. Where one `hello` is about to end the
/// call with a sentence of its own, they hear it only after [`HELLO_NS`].
pub const SAY_AFTER_NS: u64 = 3_000_000_000;
/// How long a call waits for Resolve to answer.
pub const WAIT_NS: u64 = 60_000_000_000;
/// How long after it was opened a silent Resolve may still be starting, on a slow computer.
pub const STARTING_NS: u64 = 180_000_000_000;
/// After how long a `hello` that nobody reported is given up.
const LOST_HELLO_NS: u64 = 2 * HELLO_NS;
/// How much younger than expected a process may look and still be the same one: a check may round
/// its age, and a clock may be set back.
const AGE_SLACK_NS: u64 = 5_000_000_000;

/// Said while a call waits for a Resolve that was opened a moment ago.
pub const STARTING: &str = "Resolve is starting.";
/// Said when nothing tells whether it is starting.
pub const NOT_YET: &str = "Resolve is not answering yet.";
/// Said when it should answer: it has before, or it has been open for long.
pub const LOOK_AT_IT: &str = "Resolve is not answering. A window in it may be waiting for you.";

/// What the process check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Process {
    /// No Resolve runs.
    Closed,
    /// One runs.
    Running {
        /// Its process id.
        pid: u32,
        /// How long it has run, when the check can tell.
        age_ns: Option<u64>,
    },
    /// The check failed, so one may be running: nothing says it is closed, and nothing starts
    /// another.
    Unknown,
}

/// What the bridge's `hello` gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hello {
    /// Resolve answered, with its version.
    Ready {
        /// `GetVersionString`.
        version: String,
    },
    /// Resolve gave the bridge nothing.
    Nothing,
    /// The bridge did not answer within [`HELLO_NS`], as while it starts, which says nothing of
    /// Resolve.
    NoReply,
}

/// One `hello`: when it was sent, and which Resolve there was then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asked {
    era: u64,
    at: MonoTime,
}

/// A call to Resolve on its way through the gate. It is made once for each call, and its time
/// starts with its first step.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Call {
    since: Option<MonoTime>,
    quiet: bool,
}

impl Call {
    /// A call that nobody waits for, such as the poll for a running render. Nothing is said while
    /// it waits, and it ends with the first `hello` that comes back without an answer.
    #[must_use]
    pub const fn quiet() -> Self {
        Self { since: None, quiet: true }
    }
}

/// What a call does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The end: Resolve answers, so the call goes to the bridge.
    Send,
    /// The end: Resolve is not running, and the answer offers to launch it. The bridge would
    /// stall for about 4 s.
    NotRunning,
    /// The end: Resolve is silent, and the answer says why.
    Silent(Silence),
    /// Send `hello` and report what it gives to [`ResolveGate::on_hello`], in a task of its own:
    /// the call takes its next step at once, and the report comes even if the call is cancelled.
    /// An answer that comes after [`Hello::NoReply`] was reported is reported too.
    Hello(Asked),
    /// Read Resolve's settings file, as with `hello` in a task of its own, and report what it
    /// says to [`ResolveGate::on_settings`].
    ReadSettings,
    /// Have the core say this, and take the next step.
    Say(&'static str),
    /// Take the next step once a `hello` was reported, or after [`POLL_NS`].
    Wait,
}

/// Why a call to a silent Resolve ended. The messages are the sentences Eileen says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Silence {
    /// External scripting was never switched on in it.
    #[error(
        "Resolve does not let Eileen in yet. In Resolve Studio, open Preferences, then System, then General, and set External scripting using to Local. The free edition lets no other program in."
    )]
    ScriptingOff,
    /// It was opened a moment ago and has not answered yet.
    #[error(
        "Resolve has not finished starting, so Eileen stopped waiting. See whether a window in it is waiting for you, and ask again once it is open."
    )]
    SlowStart,
    /// It is set to Local, and has never answered.
    #[error(
        "Resolve does not answer, although it is set to let Eileen in. If no window in it is waiting for you, close it and open it again. The free edition never answers."
    )]
    Stuck,
    /// It has answered before.
    #[error(
        "Resolve does not answer any more. If no window in it is waiting for you, close it and open it again."
    )]
    Stopped,
    /// Nothing says that it is set to Local, and it has never answered.
    #[error(
        "Resolve does not answer. If no window in it is waiting for you, check that External scripting using is set to Local in Resolve Studio, under Preferences, System, General."
    )]
    Unexplained,
}

/// How long the Resolve that runs has been open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Open {
    /// For less than [`STARTING_NS`].
    Just,
    Long,
    Unknown,
}

/// Whether a Resolve answers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Answers {
    #[default]
    Never,
    /// It did, and then a call got nothing back.
    Before,
    Now {
        version: String,
    },
}

/// How old a process was when a check last said so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Age {
    ns: u64,
    at: MonoTime,
}

/// What is known of the Resolve that runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Running {
    /// Its process id, once a check has shown it.
    pid: Option<u32>,
    age: Option<Age>,
    answers: Answers,
    /// When the last `hello` was sent that it gave nothing to.
    silent: Option<MonoTime>,
    /// Whether it has been silent to a call for a whole [`WAIT_NS`] since it last answered, when
    /// it was not starting.
    waited_out: bool,
}

/// The gate in front of the Resolve bridge of one apps sidecar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResolveGate {
    resolve: Running,
    /// Goes up when what was asked before no longer speaks for the Resolve that runs.
    era: u64,
    /// The `hello` on its way, and when the next one may go out.
    hello: Option<Asked>,
    next_hello: MonoTime,
    /// When the last `hello` was sent that is no longer waited for, whatever came of it.
    back: Option<MonoTime>,
    /// When a call last asked for the settings, and what they said.
    read: Option<MonoTime>,
    scripting: Scripting,
    /// When the user last heard what calls wait for.
    said: Option<MonoTime>,
}

impl ResolveGate {
    /// The version of the Resolve that answers.
    #[must_use]
    pub const fn version(&self) -> Option<&str> {
        match &self.resolve.answers {
            Answers::Now { version } => Some(version.as_str()),
            Answers::Never | Answers::Before => None,
        }
    }

    /// The next step of `call` at `now`, given what the process check has just found.
    ///
    /// A call ends in silence only once a `hello` that was sent after it came is over. One that
    /// gave nothing is enough where waiting longer would not help. Otherwise the call waits for
    /// [`WAIT_NS`].
    pub fn step(&mut self, call: &mut Call, process: Process, now: MonoTime) -> Step {
        let since = *call.since.get_or_insert(now);
        self.see(process, now);
        if process == Process::Closed {
            return Step::NotRunning;
        }
        if self.version().is_some() {
            return Step::Send;
        }
        if let Some(asked) = self.hello
            && elapsed(asked.at, now) >= LOST_HELLO_NS
        {
            self.on_hello(asked, Hello::NoReply);
        }
        if !call.quiet && self.read < Some(since) {
            self.read = Some(now);
            // What they said before may have been changed for this call.
            self.scripting = Scripting::Unknown;
            return Step::ReadSettings;
        }
        let waited = elapsed(since, now);
        let open = self.resolve.open(now);
        let why = self.why(open);
        let one_is_enough = match why {
            Silence::ScriptingOff => true,
            Silence::SlowStart => false,
            Silence::Unexplained if open == Open::Long && self.scripting == Scripting::NotLocal => {
                true
            }
            Silence::Unexplained | Silence::Stuck | Silence::Stopped => self.resolve.waited_out,
        };
        let silent = self.resolve.silent >= Some(since);
        let over = self.back >= Some(since);
        let waited_out = over && waited >= WAIT_NS;
        if waited_out || (silent && one_is_enough) || (over && call.quiet) {
            self.resolve.waited_out |= waited_out && silent && why != Silence::SlowStart;
            return Step::Silent(why);
        }
        if self.hello.is_none() && now >= self.next_hello {
            let asked = Asked { era: self.era, at: now };
            self.hello = Some(asked);
            self.next_hello = MonoTime(now.0.saturating_add(POLL_NS));
            return Step::Hello(asked);
        }
        let say_after = if one_is_enough { HELLO_NS } else { SAY_AFTER_NS };
        if !call.quiet && waited >= say_after && self.said < Some(since) {
            self.said = Some(now);
            return Step::Say(match (why, open) {
                (Silence::SlowStart, _) => STARTING,
                (Silence::Stopped, _) | (Silence::Stuck | Silence::Unexplained, Open::Long) => {
                    LOOK_AT_IT
                }
                (Silence::ScriptingOff, _)
                | (Silence::Stuck | Silence::Unexplained, Open::Just | Open::Unknown) => NOT_YET,
            });
        }
        Step::Wait
    }

    /// What the `hello` of a [`Step::Hello`] gave. An answer that comes late still counts, unless
    /// another Resolve runs by now or a call has been lost since.
    pub fn on_hello(&mut self, asked: Asked, hello: Hello) {
        if self.hello == Some(asked) {
            self.hello = None;
        }
        self.back = Some(asked.at);
        if asked.era != self.era {
            return;
        }
        match hello {
            Hello::Ready { version } => {
                self.resolve.answers = Answers::Now { version };
                self.resolve.waited_out = false;
            }
            Hello::Nothing => self.resolve.silent = Some(asked.at),
            Hello::NoReply => {}
        }
    }

    /// What Resolve's settings file says, for a [`Step::ReadSettings`].
    pub const fn on_settings(&mut self, scripting: Scripting) {
        self.scripting = scripting;
    }

    /// A call that was sent got nothing back, so later ones ask `hello` first. The lost call
    /// ends here and is not sent again: Resolve may have done what it asked.
    pub fn on_lost_call(&mut self) {
        if matches!(self.resolve.answers, Answers::Now { .. }) {
            self.resolve.answers = Answers::Before;
            self.era = self.era.saturating_add(1);
        }
    }

    /// Takes in what the process check found. What was known of another Resolve than the one that
    /// runs is forgotten.
    fn see(&mut self, process: Process, now: MonoTime) {
        self.resolve = match process {
            Process::Unknown => return,
            Process::Closed => Running::default(),
            Process::Running { pid, age_ns } => {
                let age = age_ns.map(|ns| Age { ns, at: now });
                if self.resolve.is_still(pid, age) {
                    // One that looks older than expected only has a clock that was set forward.
                    self.resolve.age =
                        age.into_iter().chain(self.resolve.age).min_by_key(|age| age.on(now));
                    return;
                }
                Running { pid: Some(pid), age, ..Running::default() }
            }
        };
        self.era = self.era.saturating_add(1);
    }

    /// The likeliest reason for its silence.
    const fn why(&self, open: Open) -> Silence {
        match (&self.resolve.answers, self.scripting) {
            // Its settings file, whatever it says, let Eileen in before.
            (Answers::Before | Answers::Now { .. }, _) => Silence::Stopped,
            (Answers::Never, Scripting::Off) => Silence::ScriptingOff,
            (Answers::Never, _) if matches!(open, Open::Just) => Silence::SlowStart,
            (Answers::Never, Scripting::Local) => Silence::Stuck,
            (Answers::Never, Scripting::NotLocal | Scripting::Unknown) => Silence::Unexplained,
        }
    }
}

impl Running {
    /// Whether the process that a check shows is still this one. One that is younger than this
    /// one would be has only taken over its id.
    fn is_still(&self, pid: u32, age: Option<Age>) -> bool {
        let younger =
            |(shown, last): (Age, Age)| shown.ns.saturating_add(AGE_SLACK_NS) < last.on(shown.at);
        self.pid == Some(pid) && !age.zip(self.age).is_some_and(younger)
    }

    const fn open(&self, now: MonoTime) -> Open {
        match self.age {
            None => Open::Unknown,
            Some(age) if age.on(now) < STARTING_NS => Open::Just,
            Some(_) => Open::Long,
        }
    }
}

impl Age {
    /// How old it is at `now`.
    const fn on(self, now: MonoTime) -> u64 {
        self.ns.saturating_add(elapsed(self.at, now))
    }
}

/// Nanoseconds from `since` to `now`; zero if the clock reads earlier.
const fn elapsed(since: MonoTime, now: MonoTime) -> u64 {
    now.0.saturating_sub(since.0)
}

#[cfg(test)]
mod tests;
