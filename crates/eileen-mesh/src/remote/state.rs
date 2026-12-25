//! What is asked of another computer and not answered yet, and how far its agents were told, across
//! every connection to it.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use blake3::Hash;
use eileen_contracts::ids::AgentId;
use eileen_contracts::mesh::{AgentList, name};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::MAX_CARRIED;
use super::follow::Follow;
use super::wants::Wanted;
use crate::agents::NO_AGENT;
use crate::backend::{Happened, MeshError};
use crate::conn::ConnError;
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
}

impl Order {
    /// Whether nothing comes of it, so that it can be made of any run.
    fn reads(&self) -> bool {
        matches!(self.name.as_str(), name::LIST | name::READ)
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
    Page(AgentId),
    Order(u64),
}

/// The list of agents, which each connection starts with.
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
    /// In the order they were asked.
    orders: BTreeMap<u64, Order>,
    number: u64,
    /// By the ids of this connection.
    open: BTreeMap<u64, Asked>,
    list: Listing,
    /// The computer's run that the last connection was to.
    run: Option<RunId>,
    /// The latest it was asked to do.
    asked: VecDeque<Hash>,
    /// The latest that runs before it were, of which it knows nothing.
    asked_before: VecDeque<Hash>,
}

impl State {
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
        if self.run.replace(run.clone()).is_none_or(|before| before == *run) {
            return Vec::new();
        }
        self.asked_before.append(&mut self.asked);
        keep_latest(&mut self.asked_before);
        self.follow.start_over()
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
        let name = name.to_owned();
        let order = Order { name, with, asker, asked: now, open: false, made: 0 };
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

    /// Makes what is wanted and not on its way, for as long as `ask` takes it: the list first, then
    /// the pages that are missing, then what people asked.
    ///
    /// What an earlier run may have done is not asked of this one, neither when it was on its way
    /// nor when somebody asks the same again.
    pub(crate) fn make(&mut self, mut ask: impl FnMut(&str, &Body) -> Result<u64, ConnError>) {
        if self.list == Listing::Wanted {
            let Ok(id) = ask(name::LIST, &Body::new()) else { return };
            self.open.insert(id, Asked::List);
            self.list = Listing::Asked;
        }
        while let Some(read) = self.follow.next(self.pages()) {
            let Ok(id) = ask(name::READ, &body(&read)) else { return };
            self.open.insert(id, Asked::Page(read.agent));
            self.follow.reads(read);
        }
        if self.waits_for_list() {
            return;
        }
        self.drop_unwanted();
        while let Some((&number, order)) = self.orders.iter_mut().find(|(_, order)| !order.open) {
            let hash = order.hash();
            if self.asked_before.contains(&hash) {
                self.settle(number, Err(MeshError::Restarted));
                continue;
            }
            match ask(&order.name, &order.with) {
                Ok(id) => {
                    if order.made == 0 && !order.reads() {
                        self.asked.push_back(hash);
                        keep_latest(&mut self.asked);
                    }
                    (order.open, order.made) = (true, order.made.saturating_add(1));
                    self.open.insert(id, Asked::Order(number));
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

    /// What the agents want and nobody has settled.
    pub(crate) fn wants(&self) -> Vec<Wanted> {
        self.follow.wants()
    }

    /// The computer says that this want is settled.
    pub(crate) fn settled(&mut self, agent: AgentId, request: u64) {
        self.follow.settled(agent, request);
    }

    /// How many pages are on their way, those of agents that are gone meanwhile among them.
    fn pages(&self) -> usize {
        self.open.values().filter(|asked| matches!(asked, Asked::Page(_))).count()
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
            Heard::Event { .. } | Heard::Greeted(_) | Heard::Ask { .. } => return Vec::new(),
        };
        match (self.open.remove(&id), answer) {
            (Some(Asked::Order(number)), Some(answer)) => {
                let answer = answer.map_err(|refusal| self.refused(number, refusal));
                self.settle(number, answer);
                Vec::new()
            }
            (Some(Asked::Order(number)), None) => {
                // On a connection that has gone silent that says nothing about the computer.
                if let Some(order) = self.orders.get_mut(&number) {
                    order.open = false;
                }
                Vec::new()
            }
            (Some(Asked::List), Some(answer)) => {
                self.list = Listing::Done;
                let list = answer.ok().and_then(read::<AgentList>);
                list.map_or_else(Vec::new, |list| self.follow.list(&list.agents))
            }
            (Some(Asked::List), None) => {
                self.list = Listing::Wanted;
                Vec::new()
            }
            (Some(Asked::Page(agent)), Some(Ok(page))) => self.follow.page(agent, read(page)),
            (Some(Asked::Page(agent)), Some(Err(refusal))) => {
                self.follow.refused(agent, refusal.code == NO_AGENT).into_iter().collect()
            }
            (Some(Asked::Page(agent)), None) => {
                self.follow.missed(agent);
                Vec::new()
            }
            (None, Some(_) | None) => Vec::new(),
        }
    }

    /// The computer refused order `number`, so a later run may be asked for it. Not when the same
    /// was made before: that time it may have been done.
    ///
    /// Gives what whoever asked is told. One that is too busy may not have looked whether it did
    /// this before, and who takes it for not done asks for it anew, under another id.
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

fn read<T: DeserializeOwned>(body: Body) -> Option<T> {
    serde_json::from_value(Value::Object(body)).ok()
}

/// A request's fields. It is a struct of plain ones, so it always is an object.
fn body(request: &impl Serialize) -> Body {
    match serde_json::to_value(request) {
        Ok(Value::Object(body)) => body,
        Ok(_) | Err(_) => Body::new(),
    }
}
