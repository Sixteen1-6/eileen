//! What is asked of another computer and not answered yet, and how far its agents were told, across
//! every connection to it.

use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use blake3::Hash;
use eileen_contracts::ids::{AgentId, BypassId};
use eileen_contracts::mesh::{
    Agent, AgentList, Bypass, ModeEnded, PermitAgent, PermitAnswer, PermitBy, ReadAgent, name,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize as _, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::MAX_CARRIED;
use super::follow::Follow;
use super::modes::{Modes, Shows};
use super::pages::{Limit, MAX_READS};
use super::wants::{Wanted, Who};
use crate::agents::{NO_AGENT, NO_MODE};
use crate::backend::{Happened, MeshError};
use crate::conn::ConnError;
use crate::mode::Taken;
use crate::node::{AskError, BAD_REQUEST, BUSY, Body, Heard, Refusal, RunId, TOO_LARGE};

#[cfg(test)]
mod tests;

/// How many of the latest requests are remembered, of this run of the computer and of those before.
const REMEMBERED: usize = 1024;

/// Why a request that was never made ends after a sleep.
pub(super) const SLEPT: &str = "this computer was asleep meanwhile";

/// How a request ends.
pub(crate) type Answer = Result<Body, MeshError>;

/// A request somebody waits for.
#[derive(Debug)]
struct Order {
    name: String,
    with: Body,
    asker: oneshot::Sender<Answer>,
    /// When it was asked.
    asked: Duration,
    /// Whether it is on its way over this connection.
    open: bool,
    /// How often it was, over any. Once it was, the computer may have done it.
    made: u32,
    /// The agent, if it is a yes by the bypass mode.
    by_mode: Option<AgentId>,
}

impl Order {
    /// Whether nothing comes of it, so that it can be made of any run.
    fn reads(&self) -> bool {
        matches!(self.name.as_str(), name::LIST | name::READ)
    }

    /// Whether it reads entries, which take their time to come. One for an agent alone does not.
    fn is_page(&self) -> bool {
        let after = self.with.get("after").and_then(Value::as_u64);
        self.name == name::READ && after != Some(u64::MAX)
    }

    /// Whether it may go out now, as far as the bypass mode goes ([`Modes::lets`]).
    fn is_let(&self, modes: &Modes, now: Duration) -> Option<bool> {
        self.by_mode.map_or(Some(true), |agent| modes.lets(agent, self.made > 0, now))
    }

    /// Tells it from every other.
    fn hash(&self) -> Hash {
        // Quoted, so that no two read the same.
        blake3::hash(json!([self.name, self.with]).to_string().as_bytes())
    }
}

/// What a request on its way is for.
#[derive(Debug, Clone, Copy)]
enum Asked {
    List,
    Mode,
    /// What is missing here of an agent.
    Page(AgentId),
    Order(u64),
}

/// A request on its way.
#[derive(Debug)]
struct Open {
    what: Asked,
    /// When it was made, if it is for a page.
    page: Option<Duration>,
}

/// The list of agents, which is asked for over each connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Listing {
    #[default]
    Wanted,
    Asked,
    Done,
}

#[derive(Debug, Default)]
pub(crate) struct State {
    follow: Follow,
    modes: Modes,
    /// In the order they were asked.
    orders: BTreeMap<u64, Order>,
    number: u64,
    /// By the ids of this connection.
    open: BTreeMap<u64, Open>,
    list: Listing,
    limit: Limit,
    now: Duration,
    /// The computer's run that the last connection was to.
    run: Option<RunId>,
    /// The latest it was asked to do.
    asked: VecDeque<Hash>,
    /// The latest that runs before it were, of which it knows nothing.
    asked_before: VecDeque<Hash>,
}

impl State {
    /// Says what time it is, for whatever comes next.
    pub(crate) const fn at(&mut self, now: Duration) {
        self.now = now;
    }

    /// A new connection to `run` of the computer is there. What was on its way over the last one is
    /// to be made again, in its order and before anything newer.
    ///
    /// What was asked before `since` ends instead. Only a sleep of this computer leaves any of it
    /// here, and by now nobody may want it done.
    pub(crate) fn up(&mut self, run: &RunId, since: Duration) -> Vec<Happened> {
        for (_, order) in self.orders.extract_if(.., |_, order| order.asked < since) {
            let away = || MeshError::Away(SLEPT.to_owned());
            // Nobody may wait for it any more.
            drop(order.asker.send(Err(if order.made > 0 { MeshError::NoAnswer } else { away() })));
        }
        self.open.clear();
        self.list = Listing::Wanted;
        self.follow.again();
        for order in self.orders.values_mut() {
            order.open = false;
        }
        let other_run = self.run.replace(run.clone()).is_some_and(|before| before != *run);
        self.modes.lost(other_run);
        if !other_run {
            return Vec::new();
        }
        self.asked_before.append(&mut self.asked);
        keep_latest(&mut self.asked_before);
        self.follow.start_over()
    }

    /// The connection is lost.
    pub(super) fn away(&mut self) {
        self.modes.lost(false);
    }

    /// The bypass mode is on for these agents there, and for no others. `taken` has those that were
    /// ever on here.
    pub(crate) fn mode(&mut self, modes: Vec<Bypass>, taken: &mut Taken) {
        self.modes.set(modes, taken, self.now);
    }

    /// Whether the computer shows this bypass mode.
    pub(crate) fn shows(&self, id: BypassId) -> Shows {
        self.modes.shown(id, self.now)
    }

    /// Whether that may have changed since this was asked last.
    pub(super) const fn turned(&mut self) -> bool {
        self.modes.turned()
    }

    /// Takes a request that is asked `now`, and gives its number. `None` when [`MAX_CARRIED`] wait
    /// already.
    pub(crate) fn ask(
        &mut self,
        name: &str,
        with: Body,
        asker: oneshot::Sender<Answer>,
        now: Duration,
    ) -> Option<u64> {
        self.drop_unwanted();
        if self.orders.len() >= MAX_CARRIED {
            return None;
        }
        self.number = self.number.wrapping_add(1);
        let permit = (name == name::PERMIT).then(|| read::<PermitAgent>(with.clone())).flatten();
        let by_mode = |permit: &PermitAgent| {
            permit.by == PermitBy::Bypass && permit.answer != PermitAnswer::Deny
        };
        let by_mode = permit.filter(by_mode).map(|permit| permit.agent);
        let name = name.to_owned();
        let order = Order { name, with, asker, asked: now, open: false, made: 0, by_mode };
        self.orders.insert(self.number, order);
        Some(self.number)
    }

    /// Forgets request `number`, and says whether it was ever made. `None` when it has ended.
    pub(crate) fn give_up(&mut self, number: u64) -> Option<bool> {
        self.orders.remove(&number).map(|order| order.made > 0)
    }

    /// Whether nothing can be asked yet, since the first list is not there. It says from where on
    /// the agents are followed, and one started before it would be taken for one that was there.
    pub(super) fn waits_for_list(&self) -> bool {
        !self.follow.listed() && self.list != Listing::Done
    }

    /// Makes what is wanted and not on its way, for as long as `ask` takes it: what is to be said
    /// of the bypass mode first, so that nothing comes to a computer that does not know it, then the
    /// list, then the pages that are missing, then what people asked. Orders go ahead of a page that
    /// has to wait for its place ([`MAX_READS`]).
    ///
    /// What an earlier run may have done is not asked of this one, neither when it was on its way
    /// nor when somebody asks the same again.
    pub(crate) fn make(&mut self, mut ask: impl FnMut(&str, &Body) -> Result<u64, ConnError>) {
        // The answer to one waits until it can be read there, but no longer once a newer one came.
        if self.open.values().filter(|open| matches!(open.what, Asked::Mode)).count() < 2
            && let Some(now) = self.modes.next(self.now, |agent| self.follow.knows(agent))
        {
            let Ok(id) = ask(name::MODE, &body(&now)) else { return };
            self.open.insert(id, Open { what: Asked::Mode, page: None });
            self.modes.says(&now);
        }
        if self.list == Listing::Wanted {
            let Ok(id) = ask(name::LIST, &Body::new()) else { return };
            self.open.insert(id, Open { what: Asked::List, page: None });
            self.list = Listing::Asked;
        }
        self.drop_unwanted();
        while let Some(read) = self.next_page() {
            let mut with = body(&read);
            self.limit.cut(&mut with);
            let Ok(id) = ask(name::READ, &with) else { return };
            self.open.insert(id, Open { what: Asked::Page(read.agent), page: Some(self.now) });
            self.follow.reads(read);
        }
        if self.waits_for_list() {
            return;
        }
        self.refuse_uncovered();
        loop {
            let place = self.pages() < MAX_READS;
            let lets = |order: &Order| order.is_let(&self.modes, self.now) == Some(true);
            let waits = |order: &Order| !order.open && (place || !order.is_page()) && lets(order);
            let next = self.orders.iter_mut().find(|(_, order)| waits(order));
            let Some((&number, order)) = next else { return };
            let hash = order.hash();
            if self.asked_before.contains(&hash) {
                self.settle(number, Err(MeshError::Restarted));
                continue;
            }
            let page = order.is_page().then_some(self.now);
            let mut with = Cow::Borrowed(&order.with);
            if page.is_some() {
                self.limit.cut(with.to_mut());
            }
            match ask(&order.name, &with) {
                Ok(id) => {
                    if order.made == 0 && !order.reads() {
                        self.asked.push_back(hash);
                        keep_latest(&mut self.asked);
                    }
                    (order.open, order.made) = (true, order.made.saturating_add(1));
                    self.open.insert(id, Open { what: Asked::Order(number), page });
                }
                Err(ConnError::Ask(error @ (AskError::TooLarge(_) | AskError::Name))) => {
                    // It never can be made.
                    let code = if error == AskError::Name { BAD_REQUEST } else { TOO_LARGE };
                    self.settle(number, Err(Refusal::new(code, &error.to_string()).into()));
                }
                Err(
                    ConnError::Busy
                    | ConnError::Ended
                    | ConnError::Ask(AskError::Full | AskError::NotGreeted),
                ) => return,
            }
        }
    }

    /// Ends the yeses by the bypass mode which that computer would not take: nothing it shows covers
    /// their agent, and they were never made.
    fn refuse_uncovered(&mut self) {
        let uncovered = |order: &Order| order.is_let(&self.modes, self.now) == Some(false);
        for (_, order) in self.orders.extract_if(.., |_, order| uncovered(order)) {
            let why = "that computer does not show the bypass mode for that agent";
            // Nobody may wait for it any more.
            drop(order.asker.send(Err(Refusal::new(NO_MODE, why).into())));
        }
    }

    /// The agents that have not ended, and who each is.
    pub(crate) fn running(&self) -> Vec<(AgentId, Who)> {
        self.follow.running()
    }

    /// What the agents want and nobody has settled.
    pub(crate) fn wants(&self) -> Vec<Wanted> {
        self.follow.wants()
    }

    /// The computer says that this want is settled.
    pub(crate) fn settled(&mut self, agent: AgentId, request: u64) {
        self.follow.settled(agent, request);
    }

    /// How many pages are on their way, those that nobody waits for any more among them.
    fn pages(&self) -> usize {
        self.open.values().filter(|open| open.page.is_some()).count()
    }

    /// The next page that is missing here, if there is a place for it beside those of people.
    fn next_page(&self) -> Option<ReadAgent> {
        let wait = self.orders.values().any(|order| order.is_page() && !order.open);
        let ours = self.open.values().filter(|open| matches!(open.what, Asked::Page(_))).count();
        let full = self.pages() >= MAX_READS || (wait && ours + 1 >= MAX_READS);
        if full { None } else { self.follow.next() }
    }

    /// Takes what the connection brought, and gives what is to be told of it.
    pub(crate) fn heard(&mut self, heard: Heard) -> Vec<Happened> {
        let (id, answer) = match heard {
            Heard::Answer { id, answer } => (id, Some(answer)),
            Heard::Expired(id) => (id, None),
            Heard::Event { name, with } if name == name::ENTRY => {
                let news = read(with).and_then(|news| self.follow.news(news));
                return news.into_iter().collect();
            }
            Heard::Event { name, with } if name == name::MODE_ENDED => {
                if let Some(ModeEnded { bypass }) = read(with) {
                    self.modes.ended(bypass);
                }
                return Vec::new();
            }
            Heard::Event { .. } | Heard::Greeted(_) | Heard::Ask { .. } => return Vec::new(),
        };
        let Some(Open { what, page }) = self.open.remove(&id) else { return Vec::new() };
        if let Some(asked) = page {
            self.limit.learn(answer.as_ref(), self.now.saturating_sub(asked));
        }
        match (what, answer) {
            (Asked::Order(number), Some(answer)) => {
                // Also when nobody waits for it any more: the agent is there all the same.
                if let Some(agent) =
                    answer.as_ref().ok().and_then(|with| Agent::deserialize(with).ok())
                {
                    self.follow.is(&agent);
                }
                let answer = answer.map_err(|refusal| self.refused(number, refusal));
                self.settle(number, answer);
                Vec::new()
            }
            (Asked::Order(number), None) => {
                // On a connection that has gone silent that says nothing about the computer.
                if let Some(order) = self.orders.get_mut(&number) {
                    order.open = false;
                }
                Vec::new()
            }
            (Asked::List, Some(answer)) => {
                self.list = Listing::Done;
                let list = answer.ok().and_then(read::<AgentList>);
                list.map_or_else(Vec::new, |list| self.follow.list(&list.agents))
            }
            (Asked::List, None) => {
                self.list = Listing::Wanted;
                Vec::new()
            }
            (Asked::Mode, answer) => {
                // If a newer one is on its way, that one's counts.
                if !self.open.range(id..).any(|(_, open)| matches!(open.what, Asked::Mode)) {
                    self.modes.answered(answer, self.now);
                }
                Vec::new()
            }
            (Asked::Page(agent), Some(Ok(page))) => self.follow.page(agent, read(page)),
            (Asked::Page(agent), Some(Err(refusal))) => {
                self.follow.refused(agent, refusal.code == NO_AGENT).into_iter().collect()
            }
            (Asked::Page(agent), None) => {
                self.follow.missed(agent);
                Vec::new()
            }
        }
    }

    /// The computer refused order `number`, so a later run may be asked for it. Not when the same
    /// was made before: that time it may have been done.
    ///
    /// Gives what whoever asked is told. One that is too busy may not have looked whether it did
    /// this before, and who takes it for not done asks for it anew, under another id. Any other no
    /// would come to a new request too, so it is told as it is.
    fn refused(&mut self, number: u64, refusal: Refusal) -> MeshError {
        let Some(order) = self.orders.get(&number).filter(|order| !order.reads()) else {
            return refusal.into();
        };
        let (hash, mut before) = (order.hash(), order.made > 1);
        if !before && let Some(at) = self.asked.iter().rposition(|asked| *asked == hash) {
            self.asked.remove(at);
            before = self.asked.contains(&hash);
        }
        if before && refusal.code == BUSY { MeshError::NoAnswer } else { refusal.into() }
    }

    fn settle(&mut self, number: u64, answer: Answer) {
        if let Some(order) = self.orders.remove(&number) {
            // Nobody may wait for it any more.
            drop(order.asker.send(answer));
        }
    }

    /// Forgets the requests that nobody waits for, except those the computer may be doing.
    fn drop_unwanted(&mut self) {
        self.orders.retain(|_, order| order.open || !order.asker.is_closed());
    }
}

fn keep_latest(requests: &mut VecDeque<Hash>) {
    requests.drain(..requests.len().saturating_sub(REMEMBERED));
}

pub(super) fn read<T: DeserializeOwned>(body: Body) -> Option<T> {
    serde_json::from_value(Value::Object(body)).ok()
}

/// A request's fields. It is a struct of plain ones, so it always is an object.
fn body(request: &impl Serialize) -> Body {
    match serde_json::to_value(request) {
        Ok(Value::Object(body)) => body,
        Ok(_) | Err(_) => Body::new(),
    }
}
