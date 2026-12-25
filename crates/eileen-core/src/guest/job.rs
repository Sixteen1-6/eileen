//! An outside agent's job (BUILD.md section 2.19, "One agent, one job" and "No call outlasts its
//! client"): what becomes of each of its calls, from its arrival to its answer.
//!
//! A call is the job's from the moment it comes, before the core knows what it acts on, so that a
//! stop finds it and its time runs. An agent's client waits only so long for an answer and then
//! often calls again, so a call and what it asked for are two things. An [`Errand`] is one thing
//! the agent asked for. It outlives the call that brought it: when a call has to be answered
//! before its errand is done, the same call made again finds the errand and goes on from there.
//! Nothing starts without a call waiting for it, so an agent that went away sets nothing off,
//! whatever the user answers later.
//!
//! The core needs a moment to find out what a call acts on, and that moment takes nothing from the
//! agent and asks nothing more of the user: what is kept for a call that came in time waits for
//! it, and of several same calls the last one waits for the user, whichever is found out about
//! first.

use eileen_contracts::ids::{CallId, MonoTime};
use eileen_contracts::jobs::{Route, Tier};

use super::call::{Call, Facts, MAX_CALLS, Need, NotYet, Refusal, Reply, Request};
use super::table::Agent;
use super::{Act, Connection, Question, Waits, after};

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
    /// What it needs of the user.
    need: Option<Need>,
    waiter: Waiter,
}

/// How far an errand is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Stage {
    /// The user is asked until `due`. The call `raised` the question.
    Asking { raised: CallId, due: MonoTime, waiter: Option<Waiter> },
    /// They said yes with no call waiting: the next one like it runs, once, until `until`.
    Allowed { until: MonoTime },
    /// It will not run, and no call was waiting to be told: the next one like it is told, once,
    /// until `until`.
    Declined { why: Refusal, until: MonoTime },
    /// It waits for the input lock. If it needed a yes, that is good for its own call, and for a
    /// later one until `yes`.
    Queued { waiter: Waiter, yes: Option<MonoTime> },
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
            Self::Asking { waiter, .. } | Self::Running { waiter, .. } => waiter,
            Self::Queued { waiter, .. } => Some(waiter),
            Self::Allowed { .. } | Self::Declined { .. } | Self::Over { .. } => None,
        }
    }

    /// When it has lasted as long as it may.
    const fn due(self) -> MonoTime {
        match self {
            Self::Asking { due, .. } | Self::Running { due, .. } => due,
            Self::Allowed { until } | Self::Declined { until, .. } | Self::Over { until, .. } => {
                until
            }
            Self::Queued { waiter, .. } => waiter.due,
        }
    }

    /// Whether it is about what the user was asked, or said.
    const fn is_the_users(self) -> bool {
        matches!(self, Self::Asking { .. } | Self::Allowed { .. } | Self::Declined { .. })
    }

    /// Whether it is kept for the next call like the last.
    const fn is_kept(self) -> bool {
        matches!(self, Self::Allowed { .. } | Self::Declined { .. } | Self::Over { .. })
    }

    /// Every instant it holds.
    fn instants(&mut self) -> impl Iterator<Item = &mut MonoTime> {
        let (due, waiter) = match self {
            Self::Asking { due, waiter, .. } | Self::Running { due, waiter, .. } => {
                (Some(due), waiter.as_mut())
            }
            Self::Allowed { until } | Self::Declined { until, .. } | Self::Over { until, .. } => {
                (Some(until), None)
            }
            Self::Queued { waiter, yes } => (yes.as_mut(), Some(waiter)),
        };
        due.into_iter().chain(waiter.map(|waiter| &mut waiter.due))
    }
}

/// One thing the agent asked for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Errand {
    request: Request,
    facts: Facts,
    /// What it needed of the user when it came.
    need: Option<Need>,
    stage: Stage,
}

impl Errand {
    /// The question that is open about it.
    fn question(&self, agent: Route) -> Option<Question> {
        let (Stage::Asking { raised, .. }, Some(need)) = (self.stage, self.need.clone()) else {
            return None;
        };
        Some(Question::Call { agent, call: raised, need })
    }

    /// Whether a new call like it goes on with it. An errand that a call is waiting for is that
    /// call's own, so that asking twice for the next track moves two tracks.
    fn takes(&self, call: &Found) -> bool {
        self.stage.waiter().is_none() && self.request == call.request && self.is_there(call)
    }

    /// Whether the user was asked about it for another target, place or reason than `call` has,
    /// though it asks for the same: their answer would not be about `call`.
    fn outdated(&self, call: &Found) -> bool {
        let same = self.is_there(call) && self.need == call.need;
        self.stage.is_the_users() && self.request == call.request && !same
    }

    /// Whether `call` acts on the same target in the same place.
    fn is_there(&self, call: &Found) -> bool {
        self.facts.target == call.facts.target && self.facts.standing == call.facts.standing
    }

    const fn asking(&self) -> bool {
        matches!(self.stage, Stage::Asking { .. })
    }

    /// When it has been at its stage for as long as it may. What is kept lasts until the core knows
    /// what each call like it is about that came in time, however long that takes.
    fn due(&self, arrivals: &[Arrival], waits: &Waits) -> MonoTime {
        let due = self.stage.due();
        let like_it = |arrival: &&Arrival| self.stage.is_kept() && arrival.request == self.request;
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
    fn start(&mut self, facts: &Facts, waiter: Waiter, yes: Option<MonoTime>) -> Stage {
        if !facts.input {
            return self.run(waiter);
        }
        self.out.push(Act::Lock(waiter.call));
        Stage::Queued { waiter, yes }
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

    /// The user was asked and there is no yes, for the call that waits or for the next.
    fn decline(&mut self, why: Refusal, waiter: Option<Waiter>) -> Option<Stage> {
        if let Some(waiter) = waiter {
            self.answer(waiter, Reply::Refused(why));
            return None;
        }
        Some(Stage::Declined { why, until: self.after(self.waits.keep) })
    }

    /// What is left of an errand once no call waits for it. Its question stays open, and what
    /// runs goes on. It gives up its place in the queue for the input lock, because nothing
    /// starts without a call waiting for it, and keeps what is left of the yes it had.
    fn alone(&mut self, stage: Stage) -> Option<Stage> {
        match stage {
            Stage::Asking { raised, due, .. } => Some(Stage::Asking { raised, due, waiter: None }),
            Stage::Running { run, due, .. } => Some(Stage::Running { run, due, waiter: None }),
            Stage::Queued { waiter, yes } => {
                self.out.push(Act::Unlock(waiter.call));
                yes.filter(|until| *until > self.now).map(|until| Stage::Allowed { until })
            }
            Stage::Allowed { .. } | Stage::Declined { .. } | Stage::Over { .. } => Some(stage),
        }
    }

    /// A new call goes on with the errand.
    fn resume(&mut self, errand: &Errand, waiter: Waiter) -> Option<Stage> {
        match errand.stage {
            Stage::Asking { raised, due, .. } => {
                Some(Stage::Asking { raised, due, waiter: Some(waiter) })
            }
            Stage::Allowed { until } => Some(self.start(&errand.facts, waiter, Some(until))),
            Stage::Declined { why, .. } => self.decline(why, Some(waiter)),
            Stage::Running { run, due, .. } => {
                Some(Stage::Running { run, due, waiter: Some(waiter) })
            }
            Stage::Over { run, reply, .. } => self.over(run, reply, Some(waiter)),
            Stage::Queued { .. } => Some(errand.stage),
        }
    }

    /// Acts on what is due of the errand, which is over at `due`. A call that waits is told of the
    /// end, if the errand has come to it, and not to come back.
    fn tick(&mut self, errand: &Errand, due: MonoTime, agent: Route) -> Option<Stage> {
        let stage = errand.stage;
        if due <= self.now {
            return self.expire(errand, agent);
        }
        let Some(waiter) = stage.waiter().filter(|waiter| waiter.due <= self.now) else {
            return Some(stage);
        };
        let asking = errand.asking();
        let reply = if asking { Reply::NotYet(NotYet::Answer) } else { Reply::StillRunning };
        self.answer(waiter, reply);
        self.alone(stage)
    }

    /// The errand has been at its stage for as long as it may.
    fn expire(&mut self, errand: &Errand, agent: Route) -> Option<Stage> {
        match errand.stage {
            Stage::Asking { waiter, .. } => {
                self.out.extend(errand.question(agent).map(Act::Withdraw));
                self.decline(Refusal::NoAnswer, waiter)
            }
            Stage::Allowed { .. } | Stage::Declined { .. } => None,
            Stage::Queued { waiter, .. } => {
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

    /// The tools closed, or the agent's key ended, before the errand was over. What was decided
    /// or done already stays, so that the agent can still be told, and so does the end of what ran
    /// with no call waiting: who comes for the result would otherwise start it anew.
    fn close(&mut self, errand: &Errand, agent: Route, why: Refusal) -> Option<Stage> {
        let waiter = errand.stage.waiter();
        if let Some(waiter) = waiter {
            self.answer(waiter, Reply::Refused(why));
        }
        match errand.stage {
            Stage::Asking { .. } => self.out.extend(errand.question(agent).map(Act::Withdraw)),
            Stage::Queued { waiter, .. } => self.out.push(Act::Unlock(waiter.call)),
            Stage::Running { run, .. } => {
                self.cancel(&errand.facts, run);
                if waiter.is_none() {
                    return self.over(run, Reply::Refused(Refusal::CutOff), None);
                }
            }
            Stage::Allowed { .. } => {}
            Stage::Declined { .. } | Stage::Over { .. } => return Some(errand.stage),
        }
        None
    }
}

/// How the user answered a question about an errand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Verdict {
    /// Yes, once.
    Once,
    /// Yes, from now on: the agent has it in the table.
    FromNowOn,
    /// No.
    No,
}

/// The job of one agent, from its first call until it is idle.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Job {
    agent: Route,
    /// When the agent last called, whatever came of it.
    last_call: MonoTime,
    /// The calls the core is still finding out about.
    arrivals: Vec<Arrival>,
    /// In the order they came, at most [`MAX_CALLS`].
    errands: Vec<Errand>,
}

impl Job {
    pub(super) const fn new(agent: Route, now: MonoTime) -> Self {
        Self { agent, last_call: now, arrivals: Vec::new(), errands: Vec::new() }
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
        each(&mut self.errands, |errand| {
            if let Stage::Asking { raised, due, waiter: Some(earlier) } = errand.stage
                && errand.request == call.request
            {
                cx.answer(earlier, Reply::NotYet(NotYet::MadeAgain));
                return Some(Stage::Asking { raised, due, waiter: None });
            }
            Some(errand.stage)
        });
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

    /// Takes this call from those the core is finding out about, if it is one of them, with the
    /// place it had there.
    fn arrived(&mut self, call: CallId) -> Option<(usize, Arrival)> {
        let at = self.arrivals.iter().position(|arrival| arrival.waiter.call == call)?;
        Some((at, self.arrivals.remove(at)))
    }

    /// The core has the facts of this call: whether that was one the agent still waits for.
    pub(super) fn found(
        &mut self,
        call: CallId,
        facts: &Facts,
        entry: &mut Agent,
        cx: &mut Cx<'_>,
    ) -> bool {
        let Some((at, Arrival { request, waiter })) = self.arrived(call) else { return false };
        let call = Found { request, facts: facts.clone(), need: facts.needs(entry), waiter };
        // An agent that asks for one thing after another gets no more questions that way than one
        // that is told no.
        if self.outdate(&call, cx) {
            entry.denied();
        }
        let goes_on = self.errands.iter().find(|errand| errand.takes(&call));
        let refused = match goes_on {
            _ if facts.tier == Tier::Blocked => Some(Refusal::Never),
            Some(_) => None,
            None => self.refuses(&call, entry),
        };
        if let Some(why) = refused {
            cx.answer(waiter, Reply::Refused(why));
            return true;
        }
        let the_users =
            goes_on.map_or_else(|| call.need.is_some(), |errand| errand.stage.is_the_users());
        if the_users && !self.is_last(&call, at, cx) {
            return true;
        }
        if !self.resume(&call, cx) {
            self.begin(call, cx);
        }
        true
    }

    /// Of several same calls, the last to come waits for the user or hears what they said, and the
    /// others are told that they were made again: whether `call`, which was at `at` among those the
    /// core is finding out about, is the last.
    fn is_last(&mut self, call: &Found, at: usize, cx: &mut Cx<'_>) -> bool {
        let made_again = Reply::NotYet(NotYet::MadeAgain);
        if self.arrivals.iter().skip(at).any(|later| later.request == call.request) {
            cx.answer(call.waiter, made_again);
            return false;
        }
        self.let_go(Some(made_again), |earlier| earlier.request == call.request, cx);
        true
    }

    /// Ends the errands like `call` that the user was asked about for another reason or target:
    /// whether one of them had its question open.
    fn outdate(&mut self, call: &Found, cx: &mut Cx<'_>) -> bool {
        let (agent, asked) = (self.agent, self.asking());
        each(&mut self.errands, |errand| {
            if !errand.outdated(call) {
                return Some(errand.stage);
            }
            cx.out.extend(errand.question(agent).map(Act::Withdraw));
            None
        });
        asked && !self.asking()
    }

    /// Gives the call to the oldest errand that takes it: whether there was one. What has not
    /// started will run by this call's facts, which are the newer.
    fn resume(&mut self, call: &Found, cx: &mut Cx<'_>) -> bool {
        let mut taken = false;
        each(&mut self.errands, |errand| {
            if taken || !errand.takes(call) {
                return Some(errand.stage);
            }
            taken = true;
            if !matches!(errand.stage, Stage::Running { .. }) {
                errand.facts.clone_from(&call.facts);
            }
            cx.resume(errand, call.waiter)
        });
        taken
    }

    /// Whether the agent has a question open: one at the most, which [`Job::refuses`] sees to.
    fn asking(&self) -> bool {
        self.errands.iter().any(Errand::asking)
    }

    /// Why no errand can begin for this call now.
    fn refuses(&self, call: &Found, entry: &Agent) -> Option<Refusal> {
        if self.open() >= MAX_CALLS {
            return Some(Refusal::Full);
        }
        call.need.as_ref()?;
        if self.asking() {
            return Some(Refusal::Asking);
        }
        entry.asked_enough().then_some(Refusal::AskedEnough)
    }

    /// Begins an errand for a call: asks the user what it needs of them, or starts it.
    fn begin(&mut self, call: Found, cx: &mut Cx<'_>) {
        let Found { request, facts, need, waiter } = call;
        let stage = if need.is_some() {
            let due = cx.after(cx.waits.question);
            Stage::Asking { raised: waiter.call, due, waiter: Some(waiter) }
        } else {
            cx.start(&facts, waiter, None)
        };
        let errand = Errand { request, facts, need, stage };
        cx.out.extend(errand.question(self.agent).map(Act::Ask));
        self.errands.push(errand);
    }

    /// Whether this question is open.
    pub(super) fn asks(&self, question: &Question) -> bool {
        self.errands.iter().any(|errand| errand.question(self.agent).as_ref() == Some(question))
    }

    /// The user answered the question that is open.
    pub(super) fn answered(&mut self, verdict: Verdict, cx: &mut Cx<'_>) {
        each(&mut self.errands, |errand| {
            let Stage::Asking { waiter, .. } = errand.stage else { return Some(errand.stage) };
            let until = cx.after(cx.waits.keep);
            match (verdict, waiter) {
                (Verdict::Once, Some(waiter)) => Some(cx.start(&errand.facts, waiter, Some(until))),
                (Verdict::Once, None) => Some(Stage::Allowed { until }),
                (Verdict::FromNowOn, Some(waiter)) => Some(cx.start(&errand.facts, waiter, None)),
                (Verdict::FromNowOn, None) => None,
                (Verdict::No, waiter) => cx.decline(Refusal::Denied, waiter),
            }
        });
    }

    /// The input lock is this call's.
    pub(super) fn locked(&mut self, call: CallId, cx: &mut Cx<'_>) {
        each(&mut self.errands, |errand| {
            if let Stage::Queued { waiter, .. } = errand.stage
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
        if let Some((_, arrival)) = self.arrived(run) {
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

    /// Closes every call that is not over: the look at what it acts on, its question, its place
    /// in the queue, its run.
    pub(super) fn close(&mut self, why: Refusal, cx: &mut Cx<'_>) {
        self.let_go(Some(Reply::Refused(why)), |_| true, cx);
        let agent = self.agent;
        each(&mut self.errands, |errand| cx.close(errand, agent, why));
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

    /// Acts on what is due. Whether the user left a question unanswered.
    pub(super) fn tick(&mut self, cx: &mut Cx<'_>) -> bool {
        let now = cx.now;
        self.let_go(Some(Reply::NotYet(NotYet::Facts)), |of| of.waiter.due <= now, cx);
        let (agent, asked) = (self.agent, self.asking());
        each(&mut self.errands, |errand| {
            cx.tick(errand, errand.due(&self.arrivals, cx.waits), agent)
        });
        asked && !self.asking()
    }

    /// Whether the agent has a call running, or called within [`Waits::at_work`].
    pub(super) fn at_work(&self, now: MonoTime, waits: &Waits) -> bool {
        now <= after(self.last_call, waits.at_work)
            || self.errands.iter().any(|e| matches!(e.stage, Stage::Running { .. }))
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

    /// Every instant it holds.
    pub(super) fn instants(&mut self) -> impl Iterator<Item = &mut MonoTime> {
        let arrivals = self.arrivals.iter_mut().map(|arrival| &mut arrival.waiter.due);
        let errands = self.errands.iter_mut().flat_map(|errand| errand.stage.instants());
        std::iter::once(&mut self.last_call).chain(arrivals).chain(errands)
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
