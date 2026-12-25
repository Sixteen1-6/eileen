//! An outside agent's job (BUILD.md section 2.19, "One agent, one job" and "No call outlasts its
//! client"): what becomes of each of its calls, from its arrival to its answer.
//!
//! A call is the job's from the moment it comes, before the core knows what it acts on, so that its
//! time runs. An agent's client waits only so long for an answer and then often calls again, so a
//! call and what it asked for are two things. An [`Errand`] is one thing the agent asked for. It
//! outlives the call that brought it: when a call has to be answered before its errand is done, the
//! same call made again finds the errand and goes on from there. Nothing starts without a call
//! waiting for it, so an agent that went away sets nothing off.
//!
//! The core needs a moment to find out what a call acts on, and that moment takes nothing from the
//! agent: a result that is kept for a call that came in time waits for it.

use eileen_contracts::ids::{CallId, MonoTime};
use eileen_contracts::jobs::Tier;

use super::call::{Call, Facts, MAX_CALLS, NotYet, Refusal, Reply, Request};
use super::{Act, Connection, Waits, after};

/// A call that waits for its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Waiter {
    call: CallId,
    connection: Connection,
    /// When it is answered, however far its errand is.
    due: MonoTime,
}

/// A call whose facts the core is still finding out.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Arrival {
    request: Request,
    waiter: Waiter,
}

/// A call with all that is known of it.
#[derive(Debug)]
struct Found {
    request: Request,
    facts: Facts,
    waiter: Waiter,
}

/// How far an errand is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Stage {
    /// It waits for the input lock.
    Queued { waiter: Waiter },
    /// The call `run` started it, and it may run until `due`. With no call waiting, the agent was
    /// told that it is running.
    Running { run: CallId, due: MonoTime, waiter: Option<Waiter> },
    /// It is over with no call waiting: the next one like it gets the reply, once, until `until`.
    Over { run: CallId, reply: Reply, until: MonoTime },
}

impl Stage {
    /// The call that waits, if one does.
    const fn waiter(self) -> Option<Waiter> {
        match self {
            Self::Running { waiter, .. } => waiter,
            Self::Queued { waiter } => Some(waiter),
            Self::Over { .. } => None,
        }
    }

    /// When it has lasted as long as it may.
    const fn due(self) -> MonoTime {
        match self {
            Self::Running { due, .. } => due,
            Self::Over { until, .. } => until,
            Self::Queued { waiter } => waiter.due,
        }
    }
}

/// One thing the agent asked for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Errand {
    request: Request,
    facts: Facts,
    stage: Stage,
}

impl Errand {
    /// Whether a new call like it goes on with it. An errand that a call is waiting for is that
    /// call's own, so that asking twice for the next track moves two tracks.
    fn takes(&self, call: &Found) -> bool {
        self.stage.waiter().is_none() && self.request == call.request && self.is_there(call)
    }

    /// Whether `call` acts on the same target.
    fn is_there(&self, call: &Found) -> bool {
        self.facts.target == call.facts.target
    }

    /// When it has been at its stage for as long as it may. What is kept lasts until the core knows
    /// what each call like it is about that came in time, however long that takes.
    fn due(&self, arrivals: &[Arrival], waits: &Waits) -> MonoTime {
        let due = self.stage.due();
        let kept = matches!(self.stage, Stage::Over { .. });
        let like_it = |arrival: &&Arrival| kept && arrival.request == self.request;
        let calls = arrivals.iter().filter(like_it).map(|arrival| arrival.waiter.due);
        calls.filter(|call| *call < after(due, waits.answer)).fold(due, MonoTime::max)
    }
}

/// What an input works with: the time, the waits, and where its acts go.
#[derive(Debug)]
pub(super) struct Cx<'a> {
    pub(super) now: MonoTime,
    pub(super) waits: &'a Waits,
    pub(super) out: &'a mut Vec<Act>,
}

impl Cx<'_> {
    const fn after(&self, ns: u64) -> MonoTime {
        after(self.now, ns)
    }

    fn answer(&mut self, waiter: Waiter, reply: Reply) {
        self.out.push(Act::Answer(waiter.call, reply));
    }

    /// Starts an errand that may run, once it has the input lock if it needs that.
    fn start(&mut self, facts: &Facts, waiter: Waiter) -> Stage {
        if !facts.input {
            return self.run(waiter);
        }
        self.out.push(Act::Lock(waiter.call));
        Stage::Queued { waiter }
    }

    fn run(&mut self, waiter: Waiter) -> Stage {
        self.out.push(Act::Run(waiter.call));
        let due = self.after(self.waits.run);
        Stage::Running { run: waiter.call, due, waiter: Some(waiter) }
    }

    /// The errand that `run` started is over, however it went, and gives back the input lock.
    fn release(&mut self, facts: &Facts, run: CallId) {
        if facts.input {
            self.out.push(Act::Unlock(run));
        }
    }

    fn cancel(&mut self, facts: &Facts, run: CallId) {
        self.out.push(Act::Cancel(run));
        self.release(facts, run);
    }

    /// What came of the errand that `run` started, for the call that waits or for the next.
    fn over(&mut self, run: CallId, reply: Reply, waiter: Option<Waiter>) -> Option<Stage> {
        if let Some(waiter) = waiter {
            self.answer(waiter, reply);
            return None;
        }
        Some(Stage::Over { run, reply, until: self.after(self.waits.keep) })
    }

    /// What is left of an errand once no call waits for it. What runs goes on. It gives up its
    /// place in the queue for the input lock, because nothing starts without a call waiting for it.
    fn alone(&mut self, stage: Stage) -> Option<Stage> {
        match stage {
            Stage::Running { run, due, .. } => Some(Stage::Running { run, due, waiter: None }),
            Stage::Queued { waiter } => {
                self.out.push(Act::Unlock(waiter.call));
                None
            }
            Stage::Over { .. } => Some(stage),
        }
    }

    /// A new call goes on with the errand.
    fn resume(&mut self, errand: &Errand, waiter: Waiter) -> Option<Stage> {
        match errand.stage {
            Stage::Running { run, due, .. } => {
                Some(Stage::Running { run, due, waiter: Some(waiter) })
            }
            Stage::Over { run, reply, .. } => self.over(run, reply, Some(waiter)),
            Stage::Queued { .. } => Some(errand.stage),
        }
    }

    /// Acts on what is due of the errand, which is over at `due`. A call that waits is told of the
    /// end, if the errand has come to it, and not to come back.
    fn tick(&mut self, errand: &Errand, due: MonoTime) -> Option<Stage> {
        let stage = errand.stage;
        if due <= self.now {
            return self.expire(errand);
        }
        let Some(waiter) = stage.waiter().filter(|waiter| waiter.due <= self.now) else {
            return Some(stage);
        };
        self.answer(waiter, Reply::StillRunning);
        self.alone(stage)
    }

    /// The errand has been at its stage for as long as it may.
    fn expire(&mut self, errand: &Errand) -> Option<Stage> {
        match errand.stage {
            Stage::Queued { waiter } => {
                self.answer(waiter, Reply::NotYet(NotYet::Input));
                self.alone(errand.stage)
            }
            Stage::Running { run, waiter, .. } => {
                self.cancel(&errand.facts, run);
                self.over(run, Reply::Refused(Refusal::TookTooLong), waiter)
            }
            Stage::Over { run, reply, .. } => {
                self.out.extend(forget(run, reply));
                None
            }
        }
    }

    /// The agent's key ended before the errand was over. What was done already stays, so that the
    /// agent can still be told, and so does the end of what ran with no call waiting: who comes for
    /// the result would otherwise start it anew.
    fn close(&mut self, errand: &Errand, why: Refusal) -> Option<Stage> {
        let waiter = errand.stage.waiter();
        if let Some(waiter) = waiter {
            self.answer(waiter, Reply::Refused(why));
        }
        match errand.stage {
            Stage::Queued { waiter } => self.out.push(Act::Unlock(waiter.call)),
            Stage::Running { run, .. } => {
                self.cancel(&errand.facts, run);
                if waiter.is_none() {
                    return self.over(run, Reply::Refused(Refusal::CutOff), None);
                }
            }
            Stage::Over { .. } => return Some(errand.stage),
        }
        None
    }
}

/// The job of one agent, from its first call until it is idle.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Job {
    /// When the agent last called, whatever came of it.
    last_call: MonoTime,
    /// The calls the core is still finding out about.
    arrivals: Vec<Arrival>,
    /// In the order they came, at most [`MAX_CALLS`].
    errands: Vec<Errand>,
}

impl Job {
    pub(super) const fn new(now: MonoTime) -> Self {
        Self { last_call: now, arrivals: Vec::new(), errands: Vec::new() }
    }

    /// The agent called. Unless the call is refused, the core finds out what it acts on.
    pub(super) fn called(&mut self, call: Call, refused: Option<Refusal>, cx: &mut Cx<'_>) {
        self.last_call = cx.now;
        let due = cx.after(cx.waits.answer);
        let waiter = Waiter { call: call.id, connection: call.connection, due };
        let refused = refused.or_else(|| self.full(&call.request).then_some(Refusal::Full));
        if let Some(why) = refused {
            return cx.answer(waiter, Reply::Refused(why));
        }
        cx.out.push(Act::LookUp(call.id));
        self.arrivals.push(Arrival { request: call.request, waiter });
    }

    /// Whether the agent has too many calls open for another. One that is made again does not add
    /// to them, and is the only way to get at a result.
    fn full(&self, request: &Request) -> bool {
        let another = !self.has(request) && self.open() >= MAX_CALLS;
        another || self.arrivals.len() >= MAX_CALLS
    }

    /// How many calls the agent has open. One that the core is still finding out about counts,
    /// unless an errand is for the same.
    fn open(&self) -> usize {
        let new = self.arrivals.iter().filter(|arrival| !self.has(&arrival.request));
        self.errands.len() + new.count()
    }

    fn has(&self, request: &Request) -> bool {
        self.errands.iter().any(|errand| errand.request == *request)
    }

    /// Takes this call from those the core is finding out about, if it is one of them.
    fn arrived(&mut self, call: CallId) -> Option<Arrival> {
        let at = self.arrivals.iter().position(|arrival| arrival.waiter.call == call)?;
        Some(self.arrivals.remove(at))
    }

    /// The core has the facts of this call: whether that was one the agent still waits for.
    pub(super) fn found(&mut self, call: CallId, facts: &Facts, cx: &mut Cx<'_>) -> bool {
        let Some(Arrival { request, waiter }) = self.arrived(call) else { return false };
        let call = Found { request, facts: facts.clone(), waiter };
        if let Some(why) = self.refuses(&call) {
            cx.answer(waiter, Reply::Refused(why));
        } else if !self.resume(&call, cx) {
            let stage = cx.start(&call.facts, waiter);
            self.errands.push(Errand { request: call.request, facts: call.facts, stage });
        }
        true
    }

    /// Why this call gets nothing now.
    fn refuses(&self, call: &Found) -> Option<Refusal> {
        if call.facts.tier == Tier::Blocked {
            return Some(Refusal::Never);
        }
        if call.facts.needs_a_yes() {
            return Some(Refusal::NeedsYes);
        }
        let goes_on = self.errands.iter().any(|errand| errand.takes(call));
        (!goes_on && self.open() >= MAX_CALLS).then_some(Refusal::Full)
    }

    /// Gives the call to the oldest errand that takes it: whether there was one.
    fn resume(&mut self, call: &Found, cx: &mut Cx<'_>) -> bool {
        let mut taken = false;
        each(&mut self.errands, |errand| {
            if taken || !errand.takes(call) {
                return Some(errand.stage);
            }
            taken = true;
            cx.resume(errand, call.waiter)
        });
        taken
    }

    /// This call has the input lock that [`Act::Lock`] queued for.
    pub(super) fn locked(&mut self, call: CallId, cx: &mut Cx<'_>) {
        each(&mut self.errands, |errand| {
            if let Stage::Queued { waiter } = errand.stage
                && waiter.call == call
            {
                return Some(cx.run(waiter));
            }
            Some(errand.stage)
        });
    }

    /// What `run` started is over, or cannot be done, and the core has its result: whether that
    /// was a call of this job.
    pub(super) fn done(&mut self, run: CallId, cx: &mut Cx<'_>) -> bool {
        if let Some(arrival) = self.arrived(run) {
            cx.answer(arrival.waiter, Reply::Result(run));
            return true;
        }
        let mut known = false;
        each(&mut self.errands, |errand| {
            if let Stage::Running { run: this, waiter, .. } = errand.stage
                && this == run
            {
                known = true;
                cx.release(&errand.facts, run);
                return cx.over(run, Reply::Result(run), waiter);
            }
            if let Stage::Over { run: this, until, .. } = errand.stage
                && this == run
            {
                known = true;
                return Some(Stage::Over { run, reply: Reply::Result(run), until });
            }
            Some(errand.stage)
        });
        known
    }

    /// The agent's client took a call back, or a connection closed: the calls that `gone` picks
    /// out get no answer, and what runs for them stops.
    pub(super) fn take_back(&mut self, gone: impl Fn(CallId, Connection) -> bool, cx: &mut Cx<'_>) {
        self.let_go(None, |of| gone(of.waiter.call, of.waiter.connection), cx);
        each(&mut self.errands, |errand| {
            let waiter = errand.stage.waiter();
            if !waiter.is_some_and(|waiter| gone(waiter.call, waiter.connection)) {
                return Some(errand.stage);
            }
            if let Stage::Running { run, .. } = errand.stage {
                cx.cancel(&errand.facts, run);
                return None;
            }
            cx.alone(errand.stage)
        });
    }

    /// Lets go of the calls that `gone` picks out of those the core is still finding out about.
    fn let_go(&mut self, reply: Option<Reply>, gone: impl Fn(&Arrival) -> bool, cx: &mut Cx<'_>) {
        for Arrival { waiter, .. } in self.arrivals.extract_if(.., |of| gone(of)) {
            if let Some(reply) = reply {
                cx.answer(waiter, reply);
            }
            cx.out.push(Act::Cancel(waiter.call));
        }
    }

    /// Closes every call that is not over: the look at what it acts on, its place in the queue,
    /// its run.
    pub(super) fn close(&mut self, why: Refusal, cx: &mut Cx<'_>) {
        self.let_go(Some(Reply::Refused(why)), |_| true, cx);
        each(&mut self.errands, |errand| cx.close(errand, why));
    }

    /// The agent's key ended and the job, which is closed, with it: nobody can come for what is
    /// kept.
    pub(super) fn end(self, out: &mut Vec<Act>) {
        for errand in self.errands {
            if let Stage::Over { run, reply, .. } = errand.stage {
                out.extend(forget(run, reply));
            }
        }
    }

    /// Acts on what is due.
    pub(super) fn tick(&mut self, cx: &mut Cx<'_>) {
        let now = cx.now;
        self.let_go(Some(Reply::NotYet(NotYet::Facts)), |of| of.waiter.due <= now, cx);
        each(&mut self.errands, |errand| cx.tick(errand, errand.due(&self.arrivals, cx.waits)));
    }

    /// When the next thing is due: of a call or an errand, or, with none open, the end of the job.
    pub(super) fn next_deadline(&self, waits: &Waits) -> Option<MonoTime> {
        if self.is_empty() {
            return Some(after(self.last_call, waits.idle));
        }
        let arrivals = self.arrivals.iter().map(|arrival| arrival.waiter.due);
        let errands = self.errands.iter().flat_map(|errand| {
            let waiter = errand.stage.waiter().map(|waiter| waiter.due);
            waiter.into_iter().chain([errand.due(&self.arrivals, waits)])
        });
        arrivals.chain(errands).min()
    }

    /// Whether the job is over: nothing is open, and the agent has not called for a while.
    pub(super) fn idle(&self, now: MonoTime, waits: &Waits) -> bool {
        self.is_empty() && after(self.last_call, waits.idle) <= now
    }

    const fn is_empty(&self) -> bool {
        self.arrivals.is_empty() && self.errands.is_empty()
    }
}

/// Takes every errand to its next stage, and lets go of those that have none.
fn each(errands: &mut Vec<Errand>, mut step: impl FnMut(&mut Errand) -> Option<Stage>) {
    errands.retain_mut(|errand| {
        let next = step(errand);
        if let Some(stage) = next {
            errand.stage = stage;
        }
        next.is_some()
    });
}

/// Lets go of what the core kept for a reply that nobody came for.
fn forget(run: CallId, reply: Reply) -> Option<Act> {
    matches!(reply, Reply::Result(_)).then_some(Act::Forget(run))
}
