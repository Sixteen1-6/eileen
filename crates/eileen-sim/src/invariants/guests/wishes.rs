//! What an outside agent asked for, and how far that is: section 2.19, "Each call" and "No call
//! outlasts its client".

use eileen_contracts::ids::CallId;
use eileen_contracts::jobs::Route;
use eileen_core::guest::{
    Act, Call, Connection, Facts, Need, NotYet, Question, Refusal, Reply, Request,
};

use super::{Limits, Owed};

/// One thing an agent asked for, from the call that first did until nothing more can come of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Wish {
    pub(super) agent: Route,
    pub(super) request: Request,
    /// What Eileen found out about it: for the last call for it, up to when it started.
    pub(super) facts: Option<Facts>,
    /// What it needs of the user.
    pub(super) need: Option<Need>,
    pub(super) stage: Stage,
    /// The call that waits for it.
    pub(super) call: Option<Waiting>,
}

/// A call without an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Waiting {
    pub(super) id: CallId,
    pub(super) connection: Connection,
    /// How long ago it came.
    pub(super) age: u64,
}

/// How far a wish is. Every age is how long it has been so, ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Stage {
    /// Its call came, and Eileen is finding out what it is about.
    Arrived,
    /// That is known, and nothing has come of it yet.
    New,
    /// The user is asked: the call `raised` the question.
    Card { raised: CallId, age: u64 },
    /// The user said yes: to this once, unless there is no `age`.
    Yes { age: Option<u64> },
    /// It waits for the input lock, unless it has `got` that, with the yes it had.
    Queued { yes: Option<u64>, got: bool },
    /// It runs, by the id of the call it ran for.
    Runs { id: CallId, age: u64 },
    /// It is over, and the agent was not told. If it `ran`, that was by this id.
    Over { reply: Reply, ran: Option<CallId>, age: u64 },
}

impl Wish {
    /// `agent` called for it just now.
    pub(super) fn new(agent: Route, call: &Call) -> Self {
        let waits = Waiting { id: call.id, connection: call.connection, age: 0 };
        Self {
            agent,
            request: call.request.clone(),
            facts: None,
            need: None,
            stage: Stage::Arrived,
            call: Some(waits),
        }
    }

    /// The question about it that is open.
    pub(super) fn question(&self) -> Option<Question> {
        let (Stage::Card { raised, .. }, Some(need)) = (self.stage, self.need.clone()) else {
            return None;
        };
        Some(Question::Call { agent: self.agent, call: raised, need })
    }

    /// Whether the call `id` waits for it.
    pub(super) fn waits_as(&self, id: CallId) -> bool {
        self.call.as_ref().is_some_and(|call| call.id == id)
    }

    /// Whether Eileen is finding out what it is about.
    pub(super) const fn has_arrived(&self) -> bool {
        matches!(self.stage, Stage::Arrived)
    }

    /// The id it runs by, if it does.
    pub(super) const fn runs_by(&self) -> Option<CallId> {
        if let Stage::Runs { id, .. } = self.stage { Some(id) } else { None }
    }

    /// Whether it runs.
    pub(super) const fn runs(&self) -> bool {
        self.runs_by().is_some()
    }

    /// Whether it takes the input lock.
    pub(super) fn takes_the_input(&self) -> bool {
        self.facts.as_ref().is_some_and(|facts| facts.input)
    }

    /// The id by which it ran until Eileen stopped it, which nobody was told of yet.
    pub(super) const fn was_stopped_as(&self) -> Option<CallId> {
        if let Stage::Over { reply: Reply::Refused(_), ran, .. } = self.stage { ran } else { None }
    }

    /// Whether anything about it goes by the id of this call.
    pub(super) fn goes_by(&self, id: CallId) -> bool {
        let stage = match self.stage {
            Stage::Card { raised: id, .. } | Stage::Runs { id, .. } => Some(id),
            Stage::Over { ran, .. } => ran,
            Stage::Arrived | Stage::New | Stage::Yes { .. } | Stage::Queued { .. } => None,
        };
        stage == Some(id) || self.waits_as(id)
    }

    /// Whether it is about what the user is asked, or said.
    pub(super) const fn is_the_users(&self) -> bool {
        match self.stage {
            Stage::Card { .. } | Stage::Yes { .. } => true,
            Stage::Over { reply, .. } => {
                matches!(reply, Reply::Refused(Refusal::Denied | Refusal::NoAnswer))
            }
            Stage::Arrived | Stage::New | Stage::Queued { .. } | Stage::Runs { .. } => false,
        }
    }

    /// How long ago it was put by for the next call like it, if it was and none has come.
    const fn put_by(&self) -> Option<u64> {
        match self.stage {
            _ if self.call.is_some() => None,
            Stage::Yes { age } => age,
            Stage::Over { age, .. } => Some(age),
            Stage::Arrived
            | Stage::New
            | Stage::Card { .. }
            | Stage::Queued { .. }
            | Stage::Runs { .. } => None,
        }
    }

    /// Whether it was put by for as long as that takes.
    pub(super) fn is_overdue(&self, limits: &Limits) -> bool {
        self.put_by().is_some_and(|age| age >= limits.keep)
    }

    /// How much longer it is there for the next call like it, if it was put by: for as long as
    /// that takes, and until Eileen knows what each of `calls` is about that came for it in time.
    pub(super) fn is_kept_for(&self, calls: &[Self], limits: &Limits) -> Option<u64> {
        let age = self.put_by()?;
        let coming = calls.iter().filter(|call| call.has_arrived() && self.is_like(call));
        let ages = coming.filter_map(|wish| wish.call.as_ref()).map(|call| call.age);
        let in_time = ages.filter(|call| age.saturating_sub(*call) < limits.keep);
        let longest = in_time.map(|call| limits.answer - call).max();
        Some(limits.keep.saturating_sub(age).max(longest.unwrap_or(0)))
    }

    /// Whether the user has left its question open for too long.
    pub(super) const fn unanswered(&self, limits: &Limits) -> bool {
        matches!(self.stage, Stage::Card { age, .. } if age >= limits.question)
    }

    /// Whether a step left it where none may end: with nothing done for its call, or with its
    /// place in the queue for the lock and no call.
    pub(super) const fn is_stuck(&self) -> bool {
        match self.stage {
            Stage::New | Stage::Queued { got: true, .. } => true,
            Stage::Arrived | Stage::Queued { got: false, .. } => self.call.is_none(),
            Stage::Yes { .. } | Stage::Over { .. } => self.call.is_some(),
            Stage::Card { .. } | Stage::Runs { .. } => false,
        }
    }

    /// Time passes: `older` adds it to an age, up to its limit.
    pub(super) fn pass(&mut self, limits: &Limits, older: impl Fn(&mut u64, u64)) {
        if let Some(call) = &mut self.call {
            older(&mut call.age, limits.answer);
        }
        match &mut self.stage {
            Stage::Card { age, .. } => older(age, limits.question),
            Stage::Runs { age, .. } => older(age, limits.run),
            Stage::Queued { yes: Some(age), .. } => older(age, limits.keep),
            Stage::Yes { age: Some(age) } | Stage::Over { age, .. } => {
                older(age, limits.keep.saturating_add(limits.answer));
            }
            Stage::Arrived
            | Stage::New
            | Stage::Yes { age: None }
            | Stage::Queued { yes: None, .. } => {}
        }
    }

    /// How long until something about it is due, among `all`.
    pub(super) fn due_in(&self, all: &[Self], limits: &Limits) -> Option<u64> {
        let stage = match self.stage {
            Stage::Card { age, .. } => Some(limits.question - age),
            Stage::Runs { age, .. } => Some(limits.run - age),
            Stage::Yes { .. } | Stage::Over { .. } => self.is_kept_for(all, limits),
            Stage::Queued { .. } | Stage::Arrived | Stage::New => None,
        };
        let call = self.call.as_ref().map(|call| limits.answer - call.age);
        stage.into_iter().chain(call).min()
    }

    /// What has lasted as long as it may is over, but for what is kept. The call hears the end, if
    /// this is it, and not that it should come back. Whether something is left of the wish.
    pub(super) fn due(&mut self, limits: &Limits, owed: &mut Owed) -> bool {
        if self.unanswered(limits) {
            owed.add(self.agent, self.question().map(Act::Withdraw));
            return self.over(Reply::Refused(Refusal::NoAnswer), owed);
        }
        if let Stage::Runs { id, age } = self.stage
            && age >= limits.run
        {
            self.stops(id, owed);
            return self.over(Reply::Refused(Refusal::TookTooLong), owed);
        }
        let Some(call) = self.call.take_if(|call| call.age >= limits.answer) else { return true };
        let (reply, left) = match self.stage {
            Stage::Arrived => {
                owed.add(self.agent, [Act::Cancel(call.id)]);
                (Reply::NotYet(NotYet::Facts), false)
            }
            Stage::Queued { yes, .. } => {
                owed.add(self.agent, [Act::Unlock(call.id)]);
                (Reply::NotYet(NotYet::Input), self.keeps(yes, limits))
            }
            Stage::Runs { .. } => (Reply::StillRunning, true),
            Stage::New | Stage::Card { .. } | Stage::Yes { .. } | Stage::Over { .. } => {
                (Reply::NotYet(NotYet::Answer), true)
            }
        };
        owed.add(self.agent, [Act::Answer(call.id, reply)]);
        left
    }

    /// Its call has left the queue for the lock: whether the yes it had is still good.
    fn keeps(&mut self, yes: Option<u64>, limits: &Limits) -> bool {
        self.stage = Stage::Yes { age: yes };
        yes.is_some_and(|age| age < limits.keep)
    }

    /// This is what came of it: the call that waits is told, or it is kept for the next. Whether
    /// something is left of the wish, as after everything below.
    pub(super) fn over(&mut self, reply: Reply, owed: &mut Owed) -> bool {
        self.stage = Stage::Over { reply, ran: self.runs_by(), age: 0 };
        let Some(call) = self.call.take() else { return true };
        owed.add(self.agent, [Act::Answer(call.id, reply)]);
        false
    }

    /// The user said yes, from now on or to this once.
    pub(super) const fn allowed(&mut self, from_now_on: bool) -> bool {
        self.stage = Stage::Yes { age: if from_now_on { None } else { Some(0) } };
        !from_now_on || self.call.is_some()
    }

    /// The input lock is its call's.
    pub(super) const fn gets_the_lock(&mut self) {
        if let Stage::Queued { got, .. } = &mut self.stage {
            *got = true;
        }
    }

    /// Whether word that `id` is done is about it: it runs, it was stopped a moment too late, or
    /// there is nothing to be found out.
    pub(super) fn is_done_as(&self, id: CallId) -> bool {
        let ran = matches!(self.stage, Stage::Over { ran: Some(ran), .. } if ran == id);
        ran || self.runs_by() == Some(id) || (self.has_arrived() && self.waits_as(id))
    }

    /// It is done, by this id.
    pub(super) fn done(&mut self, id: CallId, owed: &mut Owed) -> bool {
        if let Stage::Over { reply, .. } = &mut self.stage {
            *reply = Reply::Result(id);
            return true;
        }
        owed.add(self.agent, self.takes_the_input().then_some(Act::Unlock(id)));
        self.over(Reply::Result(id), owed)
    }

    /// What runs by this id has to stop.
    fn stops(&self, id: CallId, owed: &mut Owed) {
        owed.add(self.agent, [Act::Cancel(id)]);
        owed.add(self.agent, self.takes_the_input().then_some(Act::Unlock(id)));
    }

    /// The client of its call waits no more. What goes on for it stops, and a question stays
    /// open.
    pub(super) fn left(&mut self, limits: &Limits, owed: &mut Owed) -> bool {
        let Some(call) = self.call.take() else { return true };
        match self.stage {
            Stage::Queued { yes, .. } => {
                owed.add(self.agent, [Act::Unlock(call.id)]);
                self.keeps(yes, limits)
            }
            Stage::Arrived => {
                owed.add(self.agent, [Act::Cancel(call.id)]);
                false
            }
            Stage::Runs { id, .. } => {
                self.stops(id, owed);
                false
            }
            Stage::New | Stage::Card { .. } | Stage::Yes { .. } | Stage::Over { .. } => true,
        }
    }

    /// The tools are closed to its agent. What was over before is left, and if it ran with no
    /// call to be told, that it was cut off.
    pub(super) fn cut(&mut self, why: Refusal, owed: &mut Owed) -> bool {
        if matches!(self.stage, Stage::Over { .. }) {
            return true;
        }
        owed.add(self.agent, self.question().map(Act::Withdraw));
        if let Stage::Runs { id, .. } = self.stage {
            self.stops(id, owed);
        }
        let Some(call) = self.call.take() else {
            return self.runs() && self.over(Reply::Refused(Refusal::CutOff), owed);
        };
        let gives_back = match self.stage {
            Stage::Arrived => Some(Act::Cancel(call.id)),
            Stage::Queued { .. } => Some(Act::Unlock(call.id)),
            Stage::New
            | Stage::Card { .. }
            | Stage::Yes { .. }
            | Stage::Runs { .. }
            | Stage::Over { .. } => None,
        };
        owed.add(self.agent, gives_back);
        owed.add(self.agent, [Act::Answer(call.id, Reply::Refused(why))]);
        false
    }

    /// Nobody can come for its result any more.
    pub(super) const fn forgets(&self) -> Option<Act> {
        if let Stage::Over { reply: Reply::Result(id), .. } = self.stage {
            return Some(Act::Forget(id));
        }
        None
    }

    /// Whether `other` is a call of the same agent for the same.
    pub(super) fn is_like(&self, other: &Self) -> bool {
        self.agent == other.agent && self.request == other.request
    }

    /// Whether `new` is about the same target in the same place.
    fn is_where(&self, new: &Self) -> bool {
        let place = |wish: &Self| {
            wish.facts.as_ref().map(|facts| (facts.target.clone(), facts.standing.clone()))
        };
        place(self) == place(new)
    }

    /// Whether `new` goes on with it. What a call is waiting for is that call's own.
    pub(super) fn is_for(&self, new: &Self) -> bool {
        self.call.is_none() && self.is_like(new) && self.is_where(new)
    }

    /// Whether `new` asks for the same, but on another target, in another place or with another
    /// need than the user was asked about: what they said, or will say, is void.
    pub(super) fn is_outdated_by(&self, new: &Self) -> bool {
        let same = self.is_where(new) && self.need == new.need;
        self.is_the_users() && self.is_like(new) && !same
    }

    /// The agent called again, and that call takes the place of this one's.
    pub(super) fn made_again(&mut self, owed: &mut Owed) {
        let Some(call) = self.call.take() else { return };
        owed.add(self.agent, self.has_arrived().then_some(Act::Cancel(call.id)));
        owed.add(self.agent, [Act::Answer(call.id, Reply::NotYet(NotYet::MadeAgain))]);
    }

    /// The call of `new` waits for it from now on. What has not started yet is what that one
    /// turned out to be about.
    pub(super) fn is_waited_for_by(&mut self, new: Self, owed: &mut Owed) -> bool {
        self.call = new.call;
        if !self.runs() {
            self.facts = new.facts;
        }
        if let Stage::Over { reply, .. } = self.stage {
            return self.over(reply, owed);
        }
        true
    }
}
