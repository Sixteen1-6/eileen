//! What is asked of another computer and not answered yet, and how far its agents were told, across
//! every connection to it.

use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use blake3::Hash;
use eileen_contracts::ids::AgentId;
use eileen_contracts::mesh::{AgentList, ReadAgent, name};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::MAX_CARRIED;
use super::follow::Follow;
use super::pages::{Limit, MAX_READS};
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

    /// Whether it reads entries, which take their time to come. One for an agent alone does not.
    fn is_page(&self) -> bool {
        let after = self.with.get("after").and_then(Value::as_u64);
        self.name == name::READ && after != Some(u64::MAX)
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
    /// the pages that are missing, then what people asked. Orders go ahead of a page that has to
    /// wait for its place ([`MAX_READS`]).
    ///
    /// What an earlier run may have done is not asked of this one, neither when it was on its way
    /// nor when somebody asks the same again.
    pub(crate) fn make(&mut self, mut ask: impl FnMut(&str, &Body) -> Result<u64, ConnError>) {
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
        loop {
            let place = self.pages() < MAX_READS;
            let waits = |order: &Order| !order.open && (place || !order.is_page());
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
            Heard::Event { .. } | Heard::Greeted(_) | Heard::Ask { .. } => return Vec::new(),
        };
        let Some(Open { what, page }) = self.open.remove(&id) else { return Vec::new() };
        if let Some(asked) = page {
            self.limit.learn(answer.as_ref(), self.now.saturating_sub(asked));
        }
        match (what, answer) {
            (Asked::Order(number), Some(answer)) => {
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
