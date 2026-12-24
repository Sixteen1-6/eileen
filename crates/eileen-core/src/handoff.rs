//! Handoffs to screen drivers (BUILD.md section 2.18, decision D97): one machine per handoff, from
//! opening the driver to the proof that it is over.
//!
//! [`Handoffs`] is pure, cloneable and hashable, as [`crate::turn::Turns`] is. It is given the
//! time, the user's stop and [`Look`]s at each driver, and what it wants done comes out as
//! [`Act`]s. `Core::step` does not use it yet: slice S1 comes first (section 6.16).
//!
//! A driver is someone else's program. Nothing tells Eileen what it is doing, so the machine
//! goes by what looks at it find, and is slow to believe good news:
//!
//! - A driver is taken for idle, or its processes for gone, once looks have said so for half a
//!   second ([`Waits::settle`]). It can look idle between two steps, and something can start it
//!   again. A look that says otherwise starts the time over, and so does half a second without a
//!   look: the driver may have gone on meanwhile, or the computer slept.
//! - A driver that has yet to begin its task is idle too. Idle means that the task is over only
//!   once the driver was seen acting on it, or has had 30 s to begin ([`Waits::begin`]). Ending
//!   its processes undoes both, because whatever starts it again may set it going again: idle
//!   then means nothing until `NotStopped`, and after that until it was seen acting or 30 s have
//!   passed.
//! - Good news has to be new: a look that began before the last command, or before the last bad
//!   news came, proves no end. Looks may overlap, but are reported in the order they began. A
//!   newer one that found the driver idle could otherwise end the handoff while an older one that
//!   found it acting is still out.
//! - An unknown answer counts as acting: it proves neither that the driver began nor that it is
//!   over.
//! - No deadline ends the handoff of a driver that has the task. Only a look does.
//!
//! A stop asks first and ends the processes after 2 s ([`Waits::ask`]). A second stop moves no
//! deadline. A driver first seen acting after it was asked may have had nothing to stop, so it is
//! asked once more. `NotStopped` is not an end: the handoff keeps its desktop and its looks go on.
//! It ends when the driver is seen to have stopped, and another stop tries the processes again.
//!
//! Whoever carries out the acts of a handoff does so in order, but [`Act::Kill`] waits for nothing:
//! an act still under way is given up. [`Act::GiveTask`] is given up after a second, and dropped if
//! [`Act::AskStop`] or [`Act::Ended`] comes before it began. [`Handoffs::undelivered`] says that the
//! task will never arrive; one that still may counts as handed over. Whoever looks reports a look
//! that failed or took too long as unknown, so the looks never dry up.

use std::fmt;

use eileen_contracts::ids::{JobId, MonoTime};

/// How long the machine waits, ns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Waits {
    /// For a driver to stop once it was asked, before its processes are ended.
    pub ask: u64,
    /// For its processes to go, before Eileen says that the driver did not stop.
    pub kill: u64,
    /// For a driver to be ready for its task, and again to begin it.
    pub begin: u64,
    /// For looks to agree that a driver is idle or gone, before that is believed. Two looks
    /// further apart are not taken together.
    pub settle: u64,
}

impl Waits {
    /// The plan's. A desktop app's cold start on a busy PC fits in `begin`. With a look every
    /// quarter of a second, each a tenth of a second long, a driver that stops within 0.9 s of
    /// being asked is seen to have stopped before `ask` is over.
    pub const PLAN: Self = Self {
        ask: 2_000_000_000,
        kill: 3_000_000_000,
        begin: 30_000_000_000,
        settle: 500_000_000,
    };
}

impl Default for Waits {
    fn default() -> Self {
        Self::PLAN
    }
}

/// The most handoffs open at once.
pub const MAX_OPEN: usize = 8;

/// A desktop a driver can control, numbered by the core: this computer's, or another's that
/// Mesh reaches. One driver at a time has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Desktop(pub u32);

/// What a look at the driver itself found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Acting {
    /// It has a task in hand, whether it moves the pointer, thinks between two steps or is
    /// paused: a paused driver may go on by itself.
    Busy,
    /// It has no task in hand.
    Idle,
    /// The look could not tell.
    Unknown,
}

/// What a look at the driver's processes found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Processes {
    /// At least one is there.
    There,
    /// None is there.
    Gone,
    /// The look could not tell.
    Unknown,
}

/// One look at a driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Look {
    /// When the look began. What it found may be from any instant between then and its arrival.
    pub began: MonoTime,
    /// What the driver is doing.
    pub acting: Acting,
    /// Whether its processes are there.
    pub processes: Processes,
}

impl Look {
    /// The two answers taken together.
    const fn sight(self) -> Sight {
        match (self.acting, self.processes) {
            (Acting::Busy, _) => Sight::Busy,
            (Acting::Idle | Acting::Unknown, Processes::Gone) => Sight::Gone,
            (Acting::Idle, Processes::There | Processes::Unknown) => Sight::Idle,
            (Acting::Unknown, Processes::There | Processes::Unknown) => Sight::Unknown,
        }
    }
}

/// What one look says of a driver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sight {
    Busy,
    Idle,
    Gone,
    Unknown,
}

/// Where an open handoff stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Phase {
    /// The driver is being opened, or has its task and was not seen acting on it.
    Starting,
    /// The driver was seen acting on the task.
    Running,
    /// The driver was asked to stop.
    StopAsked,
    /// Its processes are being ended.
    Killing,
    /// It was not seen to stop in time, and Eileen has said so.
    NotStopped,
}

/// How a handoff ended: what was seen of the driver, never what it says about its work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum End {
    /// The driver never got the task: it was not ready in time, or could not be given it.
    NotReady,
    /// The user stopped the handoff before the driver got the task.
    Withdrawn,
    /// The driver had the task for [`Waits::begin`], was never seen acting on it and is idle: it
    /// never began, or was done between two looks or while none could tell. The user knows from
    /// [`Act::NotBegun`].
    NotBegun,
    /// The driver went idle by itself: it finished, gave up, or was stopped by hand.
    Idle,
    /// Its processes went away by themselves.
    Gone,
    /// It stopped after it was asked to.
    Stopped,
    /// Its processes went away after Eileen ended them.
    Killed,
}

/// What the machine asks the core to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Act {
    /// Open the driver, and look at it again and again until the handoff has ended.
    Open,
    /// Give it the task.
    GiveTask,
    /// Tell the user that it has the task and was not seen to begin. If it is idle, the handoff
    /// ends next; if Eileen cannot tell, it stays open.
    NotBegun,
    /// Ask it to stop, in its own way.
    AskStop,
    /// End its processes.
    Kill,
    /// Tell the user, aloud and on the phone, that it did not stop.
    NotStopped,
    /// The handoff is over, and its desktop is free.
    Ended(End),
}

/// An [`Act`] and the handoff it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Out {
    /// The handoff's job.
    pub job: JobId,
    /// What to do.
    pub act: Act,
}

/// Why a handoff was not started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// This job's handoff is open already.
    Open,
    /// This job's handoff has the desktop: two drivers never share one.
    Taken(JobId),
    /// [`MAX_OPEN`] handoffs are open.
    Full,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open => write!(f, "this job is handed off already"),
            Self::Taken(job) => write!(f, "{job} has the desktop"),
            Self::Full => write!(f, "{MAX_OPEN} handoffs are open"),
        }
    }
}

impl std::error::Error for Refused {}

/// The open handoffs, in the order they were started.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Handoffs {
    waits: Waits,
    open: Vec<Handoff>,
}

impl Handoffs {
    /// No handoffs, with other waits than the plan's: the simulator shortens the longest, to
    /// search through a whole handoff.
    #[must_use]
    pub const fn with_waits(waits: Waits) -> Self {
        Self { waits, open: Vec::new() }
    }

    /// Starts a handoff: opens the driver, which gets the task once it is seen idle.
    pub fn start(
        &mut self,
        job: JobId,
        desktop: Desktop,
        now: MonoTime,
        out: &mut Vec<Out>,
    ) -> Result<(), Refused> {
        if self.phase(job).is_some() {
            return Err(Refused::Open);
        }
        if let Some(other) = self.on(desktop) {
            return Err(Refused::Taken(other));
        }
        if self.open.len() >= MAX_OPEN {
            return Err(Refused::Full);
        }
        let mut handoff = Handoff {
            job,
            desktop,
            waits: self.waits,
            phase: Phase::Starting,
            idle: IdleMeans::Ready,
            changed: now,
            quiet: Quiet::After(now),
            due: Some(after(now, self.waits.begin)),
        };
        handoff.command(Act::Open, now, out);
        self.open.push(handoff);
        Ok(())
    }

    /// The task of `job` did not reach the driver, and never will: the driver could not be opened,
    /// there was nowhere to put the task, or a stop came first.
    pub fn undelivered(&mut self, job: JobId, now: MonoTime, out: &mut Vec<Out>) {
        self.input(Some(job), now, out, Handoff::undelivered);
    }

    /// A look at the driver of `job` arrived. They come in the order they began.
    pub fn look(&mut self, job: JobId, look: Look, now: MonoTime, out: &mut Vec<Out>) {
        self.input(Some(job), now, out, |handoff, out| handoff.look(look, now, out));
    }

    /// The user's stop: for the handoff of `job`, or for every open one at once if they named
    /// none.
    pub fn stop(&mut self, job: Option<JobId>, now: MonoTime, out: &mut Vec<Out>) {
        self.input(job, now, out, |handoff, out| handoff.stop(now, out));
    }

    /// Acts on every deadline that has come. The other inputs do so too.
    pub fn tick(&mut self, now: MonoTime, out: &mut Vec<Out>) {
        self.input(None, now, out, |_, _| true);
    }

    /// The next instant [`Handoffs::tick`] has something to do, if no other input comes first.
    #[must_use]
    pub fn next_deadline(&self) -> Option<MonoTime> {
        self.open.iter().filter_map(|handoff| handoff.due).min()
    }

    /// Where the handoff of `job` stands, while it is open.
    #[must_use]
    pub fn phase(&self, job: JobId) -> Option<Phase> {
        self.open.iter().find(|handoff| handoff.job == job).map(|handoff| handoff.phase)
    }

    /// The job whose handoff has `desktop`, from its start to its end: section 2.6's input lock.
    #[must_use]
    pub fn on(&self, desktop: Desktop) -> Option<JobId> {
        self.open.iter().find(|handoff| handoff.desktop == desktop).map(|handoff| handoff.job)
    }

    /// The same handoffs with every instant `ns` earlier. What they do next depends only on how
    /// long ago things were, so a search moves two states to one instant to tell whether they
    /// are the same.
    #[must_use]
    pub fn earlier_by(&self, ns: u64) -> Self {
        let back = |at: MonoTime| MonoTime(at.0.saturating_sub(ns));
        let open = self.open.iter().map(|handoff| Handoff {
            changed: back(handoff.changed),
            quiet: match handoff.quiet {
                Quiet::After(at) => Quiet::After(back(at)),
                Quiet::Since { first, last } => {
                    Quiet::Since { first: back(first), last: back(last) }
                }
            },
            due: handoff.due.map(back),
            ..handoff.clone()
        });
        Self { waits: self.waits, open: open.collect() }
    }

    /// Gives an input to the handoff of `job`, or to all, then acts on the deadlines that have
    /// come. The evidence goes first: a driver just seen to have stopped is not killed.
    fn input(
        &mut self,
        job: Option<JobId>,
        now: MonoTime,
        out: &mut Vec<Out>,
        mut give: impl FnMut(&mut Handoff, &mut Vec<Out>) -> bool,
    ) {
        self.open.retain_mut(|handoff| {
            let meant = job.is_none_or(|job| handoff.job == job);
            (!meant || give(handoff, out)) && handoff.tick(now, out)
        });
    }
}

/// What it means when the driver is idle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum IdleMeans {
    /// It does not have the task yet, and can take it.
    Ready,
    /// Nothing: it has the task, or was ended with it, and may be about to begin or to go on.
    Nothing,
    /// The task is over: the driver has had [`Waits::begin`] to begin it, or to go on, and was not
    /// seen to.
    NeverBegan,
    /// The task is over: the driver was seen acting on it.
    Over,
}

/// Whether looks agree that the driver is idle or gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Quiet {
    /// None does. One that began no later than this starts nothing: what it saw may be older than
    /// what spoke against it.
    After(MonoTime),
    /// All do that came since the first.
    Since {
        /// When the first came.
        first: MonoTime,
        /// When the latest came.
        last: MonoTime,
    },
}

/// One handoff's machine. Each input returns whether the handoff is still open.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Handoff {
    job: JobId,
    desktop: Desktop,
    waits: Waits,
    phase: Phase,
    idle: IdleMeans,
    /// When the driver was opened, got the task or had its processes ended, whichever came last. A
    /// look that began no later does not show what came of it.
    changed: MonoTime,
    quiet: Quiet,
    /// When the phase's wait is over.
    due: Option<MonoTime>,
}

impl Handoff {
    fn stop(&mut self, now: MonoTime, out: &mut Vec<Out>) -> bool {
        match self.phase {
            Phase::Starting if self.idle == IdleMeans::Ready => {
                return self.end(End::Withdrawn, out);
            }
            Phase::Starting | Phase::Running => {
                self.phase = Phase::StopAsked;
                self.due = Some(after(now, self.waits.ask));
                self.command(Act::AskStop, now, out);
            }
            // A stop is under way, and its deadlines stay.
            Phase::StopAsked | Phase::Killing => {}
            Phase::NotStopped => self.kill(now, out),
        }
        true
    }

    fn undelivered(&mut self, out: &mut Vec<Out>) -> bool {
        match self.phase {
            Phase::Starting => self.end(End::NotReady, out),
            Phase::StopAsked if self.idle != IdleMeans::Over => self.end(End::Withdrawn, out),
            // It was seen acting on the task, or is being ended: the looks decide.
            Phase::Running | Phase::StopAsked | Phase::Killing | Phase::NotStopped => true,
        }
    }

    fn look(&mut self, look: Look, now: MonoTime, out: &mut Vec<Out>) -> bool {
        let sight = look.sight();
        let quiet = match sight {
            Sight::Busy | Sight::Unknown => false,
            Sight::Idle => self.idle != IdleMeans::Nothing,
            Sight::Gone => self.idle != IdleMeans::Ready,
        };
        if !quiet {
            self.quiet = Quiet::After(now);
            if look.began > self.changed {
                self.unquiet(sight, now, out);
            }
            return true;
        }
        let first = match self.quiet {
            Quiet::After(at) if look.began <= at => return true,
            Quiet::Since { first, last } if look.began <= after(last, self.waits.settle) => first,
            Quiet::After(_) | Quiet::Since { .. } => now,
        };
        if look.began >= after(first, self.waits.settle) {
            return self.believed(sight, now, out);
        }
        self.quiet = Quiet::Since { first, last: now };
        true
    }

    /// A look at the driver as it is since the last change found it neither idle nor gone.
    fn unquiet(&mut self, sight: Sight, now: MonoTime, out: &mut Vec<Out>) {
        if sight == Sight::Busy {
            self.busy(now, out);
        }
        if self.phase == Phase::Killing {
            // It is still there, or something started it again.
            self.idle = IdleMeans::Nothing;
            self.command(Act::Kill, now, out);
        }
    }

    /// Looks have agreed for long enough that the driver is idle or gone.
    fn believed(&mut self, sight: Sight, now: MonoTime, out: &mut Vec<Out>) -> bool {
        if self.idle == IdleMeans::Ready {
            self.idle = IdleMeans::Nothing;
            self.due = Some(after(now, self.waits.begin));
            self.command(Act::GiveTask, now, out);
            return true;
        }
        let end = match self.phase {
            Phase::Starting | Phase::Running if sight == Sight::Gone => End::Gone,
            Phase::Starting => End::NotBegun,
            Phase::Running => End::Idle,
            Phase::Killing | Phase::NotStopped if sight == Sight::Gone => End::Killed,
            Phase::StopAsked | Phase::Killing | Phase::NotStopped => End::Stopped,
        };
        self.end(end, out)
    }

    /// The driver is seen acting: on the task, or on one of the user's own if it has none yet.
    fn busy(&mut self, now: MonoTime, out: &mut Vec<Out>) {
        if self.idle == IdleMeans::Ready {
            return;
        }
        match self.phase {
            Phase::Starting => {
                self.phase = Phase::Running;
                self.due = None;
            }
            // It had nothing to stop when it was asked.
            Phase::StopAsked if self.idle != IdleMeans::Over => {
                self.command(Act::AskStop, now, out);
            }
            Phase::NotStopped => self.due = None,
            Phase::Running | Phase::StopAsked | Phase::Killing => {}
        }
        self.idle = IdleMeans::Over;
    }

    fn tick(&mut self, now: MonoTime, out: &mut Vec<Out>) -> bool {
        if self.due.is_none_or(|due| now < due) {
            return true;
        }
        self.due = None;
        match self.phase {
            Phase::Starting if self.idle == IdleMeans::Ready => {
                return self.end(End::NotReady, out);
            }
            Phase::Starting => {
                self.never_began(now);
                self.say(Act::NotBegun, out);
            }
            Phase::StopAsked => self.kill(now, out),
            Phase::Killing => {
                self.phase = Phase::NotStopped;
                self.due = Some(after(now, self.waits.begin));
                self.say(Act::NotStopped, out);
            }
            Phase::NotStopped => self.never_began(now),
            // It has no wait: the driver takes as long as it takes.
            Phase::Running => {}
        }
        true
    }

    /// The driver has had its time to begin or to go on. Until now it still could, so its looks
    /// start over.
    const fn never_began(&mut self, now: MonoTime) {
        self.idle = IdleMeans::NeverBegan;
        self.quiet = Quiet::After(now);
    }

    /// Ends the driver's processes, and gives them [`Waits::kill`] to go.
    fn kill(&mut self, now: MonoTime, out: &mut Vec<Out>) {
        self.phase = Phase::Killing;
        self.due = Some(after(now, self.waits.kill));
        self.idle = IdleMeans::Nothing;
        self.command(Act::Kill, now, out);
    }

    fn end(&mut self, end: End, out: &mut Vec<Out>) -> bool {
        self.say(Act::Ended(end), out);
        false
    }

    /// Has something done to the driver, whose looks then start over.
    fn command(&mut self, act: Act, now: MonoTime, out: &mut Vec<Out>) {
        if act != Act::AskStop {
            // A look under way when it was asked may still show that it had begun.
            self.changed = now;
        }
        self.quiet = Quiet::After(now);
        self.say(act, out);
    }

    fn say(&self, act: Act, out: &mut Vec<Out>) {
        out.push(Out { job: self.job, act });
    }
}

/// `ns` after `at`.
const fn after(at: MonoTime, ns: u64) -> MonoTime {
    MonoTime(at.0.saturating_add(ns))
}

#[cfg(test)]
mod tests;
