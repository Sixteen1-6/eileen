//! What there is at a moment, for those who decide what happens next.

use std::collections::BTreeMap;

use eileen_contracts::ids::CallId;
use eileen_contracts::jobs::Route;
use eileen_core::guest::{Connection, KeyDigest, Question};

use super::GuestWatch;
use super::wishes::{Stage, Wish};

impl GuestWatch {
    /// The open questions.
    pub(crate) fn questions(&self) -> Vec<Question> {
        let asking = self.asking.iter().map(|(question, _)| question.clone());
        asking.chain(self.wishes.iter().filter_map(Wish::question)).collect()
    }

    /// The calls without an answer.
    pub(crate) fn waiting(&self) -> Vec<CallId> {
        let calls = self.wishes.iter().filter_map(|wish| wish.call.as_ref());
        calls.map(|call| call.id).collect()
    }

    /// The calls that Eileen is finding out about.
    pub(crate) fn arrived(&self) -> Vec<CallId> {
        let arrived = self.wishes.iter().filter(|wish| wish.has_arrived());
        arrived.filter_map(|wish| wish.call.as_ref()).map(|call| call.id).collect()
    }

    /// The calls that the input lock can go to, the oldest first: none while one has it.
    pub(crate) fn lock_goes_to(&self) -> Vec<CallId> {
        if self.wishes.iter().any(|wish| wish.runs() && wish.takes_the_input()) {
            return Vec::new();
        }
        let queued = |wish: &&Wish| matches!(wish.stage, Stage::Queued { .. });
        let calls = self.wishes.iter().filter(queued).filter_map(|wish| wish.call.as_ref());
        calls.map(|call| call.id).collect()
    }

    /// What runs.
    pub(crate) fn running(&self) -> Vec<CallId> {
        self.wishes.iter().filter_map(Wish::runs_by).collect()
    }

    /// Whether something is kept only for this call, which came in time for it.
    pub(crate) fn is_held_for(&self, id: CallId) -> bool {
        let call = self.wishes.iter().find(|wish| wish.has_arrived() && wish.waits_as(id));
        let held = |call: &Wish| {
            self.wishes.iter().any(|wish| wish.is_like(call) && wish.is_overdue(&self.limits))
        };
        call.is_some_and(held)
    }

    /// What Eileen stopped with no call waiting for it. It may have been done by then.
    pub(crate) fn stopped(&self) -> Vec<CallId> {
        self.wishes.iter().filter_map(Wish::was_stopped_as).collect()
    }

    /// Whether anything goes by this call's id.
    pub(crate) fn knows(&self, id: CallId) -> bool {
        self.wishes.iter().any(|wish| wish.goes_by(id))
    }

    /// The open connections and their agents.
    pub(crate) const fn connections(&self) -> &BTreeMap<Connection, Route> {
        &self.connections
    }

    /// The connections through which an agent was told to stop, while Eileen waits for what comes
    /// of it, and whether nothing was heard of each yet.
    pub(crate) fn being_told(&self) -> BTreeMap<Connection, bool> {
        let all = self.tellings.iter().flat_map(|telling| {
            telling.through.iter().map(|by| (*by, telling.waiting.contains(by)))
        });
        all.collect()
    }

    /// The agents, with their keys.
    pub(crate) fn agents(&self) -> impl Iterator<Item = (Route, Option<KeyDigest>)> {
        self.seats.iter().map(|(agent, seat)| (*agent, seat.key))
    }

    /// The keys that ended.
    pub(crate) fn ended(&self) -> &[KeyDigest] {
        &self.ended
    }
}
