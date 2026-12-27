//! Broken cores, to prove that the checks catch each: the bench alters what the machine is told,
//! how long it waits or what it asks for, before the watch sees it.

use eileen_contracts::jobs::{Tier, TurnSource};
use eileen_core::guest::{
    Act, Answer, Given, Guests, MAX_DENIALS, Need, NotAsked, Question, Refusal, Reply, Table, Waits,
};

use super::{Event, Outcome};
use crate::invariants::GuestWatch;

/// What is wrong with the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fault {
    /// Nothing: the machine as it is.
    Off,
    /// It never hears a stop.
    DeafToStop,
    /// It forgets a stop when Eileen starts again.
    ForgetsTheStop,
    /// It forgets who was at work when Eileen starts again, and a stop misses them.
    ForgetsTheJobs,
    /// It takes the command line for the user.
    TakesProgramsForTheUser,
    /// It takes a no for a yes.
    TakesNoForYes,
    /// It runs what the user allows with no call waiting.
    RunsUnasked,
    /// It takes every action for one that is easy to undo.
    BlindToTiers,
    /// It takes every target for the same one.
    BlindToTargets,
    /// It takes every site, link scheme and app for one the user allowed.
    BlindToConsents,
    /// It takes a yes to one action for a yes to the same in another app or on another site.
    BlindToPlaces,
    /// It takes every agent for one that sees and controls.
    BlindToLevels,
    /// It keeps a yes for twice as long.
    KeepsAYes,
    /// It runs a call that was over before it knew what that is about.
    RunsWhatIsOver,
    /// It answers a call only when the client has given up.
    AnswersLate,
    /// It never acts on a deadline.
    NoDeadlines,
    /// It lets what runs go on.
    CancelsNothing,
    /// It never gives the input lock back.
    KeepsTheLock,
    /// It does not wait for the input lock.
    GrabsTheInput,
    /// It runs the same again when a call comes for a result.
    RunsAgain,
    /// It runs the same again when a call comes for what a stop cut off.
    RunsWhatWasCutOff,
    /// It lets a deadline win over a result that comes in the same moment.
    LosesLateResults,
    /// It answers a call twice.
    AnswersTwice,
    /// It leaves a question up that is over.
    LeavesQuestionsUp,
    /// It asks on after three noes.
    AsksOn,
    /// It lets a program ask again after a no.
    LetsProgramsAskOn,
    /// It lets a program ask to connect an agent anew that the user had stopped, with no word of
    /// that.
    ForgetsAStopForPrograms,
    /// It lets a key in that has ended.
    TakesOldKeys,
    /// It tells agents to stop when the user only mutes.
    TellsOnMute,
    /// It tells an agent twice.
    TellsTwice,
    /// It does not tell an agent through a window that it opened after a stop.
    MissesNewWindows,
    /// It does not say what came of a stop.
    KeepsQuiet,
}

impl Fault {
    /// Every broken core.
    pub const BROKEN: [Self; 31] = [
        Self::DeafToStop,
        Self::ForgetsTheStop,
        Self::ForgetsTheJobs,
        Self::TakesProgramsForTheUser,
        Self::TakesNoForYes,
        Self::RunsUnasked,
        Self::BlindToTiers,
        Self::BlindToTargets,
        Self::BlindToConsents,
        Self::BlindToPlaces,
        Self::BlindToLevels,
        Self::KeepsAYes,
        Self::RunsWhatIsOver,
        Self::AnswersLate,
        Self::NoDeadlines,
        Self::CancelsNothing,
        Self::KeepsTheLock,
        Self::GrabsTheInput,
        Self::RunsAgain,
        Self::RunsWhatWasCutOff,
        Self::LosesLateResults,
        Self::AnswersTwice,
        Self::LeavesQuestionsUp,
        Self::AsksOn,
        Self::LetsProgramsAskOn,
        Self::ForgetsAStopForPrograms,
        Self::TakesOldKeys,
        Self::TellsOnMute,
        Self::TellsTwice,
        Self::MissesNewWindows,
        Self::KeepsQuiet,
    ];

    /// How long the altered machine waits.
    pub(super) const fn waits(self, mut waits: Waits) -> Waits {
        if matches!(self, Self::KeepsAYes) {
            waits.keep = waits.keep.saturating_mul(2);
        }
        if matches!(self, Self::AnswersLate) {
            waits.answer = waits.answer.saturating_mul(2);
        }
        waits
    }

    /// What the altered machine keeps when Eileen starts again.
    pub(super) fn keeps(self, mut table: Table) -> Table {
        for agent in table.agents.values_mut() {
            if self == Self::ForgetsTheStop {
                agent.closed = None;
            }
            if self == Self::ForgetsTheJobs {
                agent.job_open = false;
            }
        }
        table
    }

    /// What the altered machine is told of `event`.
    pub(super) fn hears(self, event: &Event, guests: &Guests) -> Event {
        let mut event = event.clone();
        match (self, &mut event) {
            (Self::DeafToStop, Event::Stop(..)) => return Event::Tick,
            (
                Self::TakesProgramsForTheUser,
                Event::Answer(by, ..) | Event::Stop(by, ..) | Event::GoOn(by, _),
            )
            | (Self::ForgetsAStopForPrograms, Event::Disconnect(by, _)) => *by = TurnSource::Voice,
            (Self::TellsOnMute, Event::Stop(_, _, given)) => *given = Given::ByHand,
            (Self::TakesNoForYes, Event::Answer(.., answer)) => *answer = Answer::Yes,
            (Self::BlindToTiers, Event::Found(_, facts)) => {
                facts.tier = facts.tier.min(Tier::Reversible);
            }
            (Self::BlindToTargets, Event::Found(_, facts)) => facts.target.clear(),
            (Self::BlindToConsents, Event::Found(_, facts)) => facts.standing = None,
            (Self::BlindToPlaces, Event::Found(_, facts)) => {
                if facts.tier == Tier::Consequential {
                    facts.standing = None;
                }
            }
            (Self::TakesOldKeys, Event::Joins(_, key)) if guests.table().ended.contains(key) => {
                let mut keys = guests.table().agents.values().filter_map(|agent| agent.key);
                *key = keys.next().unwrap_or(*key);
            }
            _ => {}
        }
        event
    }

    /// What the altered machine says to `event` and asks for. The watch has not heard of that yet.
    pub(super) fn asks_for(
        self,
        event: &Event,
        before: &GuestWatch,
        guests: &Guests,
        outcome: &mut Outcome,
        out: &mut Vec<Act>,
    ) {
        match (self, event) {
            (Self::RunsUnasked, Event::Answer(_, Question::Call { call, .. }, answer)) => {
                let starts = |act: &Act| matches!(act, Act::Run(_) | Act::Lock(_));
                if *answer != Answer::No && !out.iter().any(starts) {
                    out.push(Act::Run(*call));
                }
            }
            (Self::RunsWhatIsOver, Event::Found(call, _)) => {
                if !before.arrived().contains(call) {
                    out.push(Act::Run(*call));
                }
            }
            (Self::MissesNewWindows, Event::Stop(..)) => {
                if !before.being_told().is_empty() {
                    out.retain(|act| !matches!(act, Act::Tell(_)));
                }
            }
            (Self::AsksOn, Event::Found(call, _)) => {
                let enough = Act::Answer(*call, Reply::Refused(Refusal::AskedEnough));
                let mut agents = guests.table().agents.iter();
                if let Some(at) = out.iter().position(|act| *act == enough)
                    && let Some((agent, _)) = agents.find(|(_, agent)| agent.denials >= MAX_DENIALS)
                {
                    let question = Question::Call { agent: *agent, call: *call, need: Need::Yes };
                    out.splice(at..=at, [Act::Ask(question)]);
                }
            }
            (Self::LetsProgramsAskOn, Event::Connect(_, agent)) => {
                if *outcome == Outcome::Asked(Err(NotAsked::Barred)) {
                    *outcome = Outcome::Asked(Ok(()));
                    let stopped = guests.table().agents.get(agent);
                    let stopped = stopped.is_some_and(|agent| agent.closed.is_some());
                    let question = Question::Connect { agent: *agent, program: true, stopped };
                    out.push(Act::Ask(question));
                }
            }
            (
                Self::BlindToLevels
                | Self::RunsAgain
                | Self::RunsWhatWasCutOff
                | Self::GrabsTheInput,
                _,
            ) => {
                for act in out {
                    self.runs_instead(act);
                }
            }
            _ => {
                let copies = out.iter().filter(|act| self.repeats(act)).cloned();
                let copies: Vec<Act> = copies.collect();
                out.extend(copies);
                out.retain(|act| !self.leaves_out(act));
            }
        }
    }

    /// Runs a call where the machine asked for something else.
    fn runs_instead(self, act: &mut Act) {
        let runs = match (self, &*act) {
            (Self::BlindToLevels, Act::Answer(call, Reply::Refused(Refusal::Level)))
            | (Self::RunsWhatWasCutOff, Act::Answer(call, Reply::Refused(Refusal::CutOff)))
            | (Self::GrabsTheInput, Act::Lock(call)) => Some(*call),
            (Self::RunsAgain, Act::Answer(call, Reply::Result(run))) => {
                (call != run).then_some(*call)
            }
            _ => None,
        };
        if let Some(call) = runs {
            *act = Act::Run(call);
        }
    }

    /// Whether the altered machine asks for this twice.
    const fn repeats(self, act: &Act) -> bool {
        matches!(
            (self, act),
            (Self::AnswersTwice, Act::Answer(..)) | (Self::TellsTwice, Act::Tell(_))
        )
    }

    /// Whether it does not ask for this.
    const fn leaves_out(self, act: &Act) -> bool {
        matches!(
            (self, act),
            (Self::CancelsNothing, Act::Cancel(_))
                | (Self::KeepsTheLock, Act::Unlock(_))
                | (Self::LeavesQuestionsUp, Act::Withdraw(_))
                | (Self::KeepsQuiet, Act::CameOf { .. })
        )
    }
}
