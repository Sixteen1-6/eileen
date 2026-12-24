//! What is asked of another computer and not answered yet, and how far its agents were told, across
//! every connection to it.

use std::collections::BTreeMap;

use eileen_contracts::ids::AgentId;
use eileen_contracts::mesh::{AgentList, name};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::oneshot;

use super::MAX_CARRIED;
use super::follow::Follow;
use crate::agents::NO_AGENT;
use crate::backend::{Happened, MeshError};
use crate::conn::ConnError;
use crate::node::{AskError, BAD_REQUEST, Body, Heard, Refusal, TOO_LARGE};

#[cfg(test)]
mod tests;

/// How a request ends.
pub(super) type Answer = Result<Body, MeshError>;

/// A request somebody waits for.
#[derive(Debug)]
struct Order {
    name: String,
    with: Body,
    asker: oneshot::Sender<Answer>,
    /// Whether it is on its way over this connection.
    open: bool,
    /// Whether it ever was, over any: the computer may have done it.
    made: bool,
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
pub(super) struct State {
    follow: Follow,
    /// In the order they were asked.
    orders: BTreeMap<u64, Order>,
    number: u64,
    /// By the ids of this connection.
    open: BTreeMap<u64, Asked>,
    list: Listing,
}

impl State {
    /// A new connection is there. What was on its way over the last one is to be made again, in its
    /// order and before anything newer.
    pub(super) fn up(&mut self) {
        self.open.clear();
        self.list = Listing::Wanted;
        self.follow.again();
        for order in self.orders.values_mut() {
            order.open = false;
        }
    }

    /// Takes a request, and gives its number. `None` when [`MAX_CARRIED`] wait already.
    pub(super) fn ask(
        &mut self,
        name: &str,
        with: Body,
        asker: oneshot::Sender<Answer>,
    ) -> Option<u64> {
        self.drop_unwanted();
        if self.orders.len() >= MAX_CARRIED {
            return None;
        }
        self.number = self.number.wrapping_add(1);
        let order = Order { name: name.to_owned(), with, asker, open: false, made: false };
        self.orders.insert(self.number, order);
        Some(self.number)
    }

    /// Forgets request `number`, and says whether it was ever made. `None` when it has ended.
    pub(super) fn give_up(&mut self, number: u64) -> Option<bool> {
        self.orders.remove(&number).map(|order| order.made)
    }

    /// Makes what is wanted and not on its way, for as long as `ask` takes it: the list first, then
    /// the pages that are missing, then what people asked.
    pub(super) fn make(&mut self, mut ask: impl FnMut(&str, &Body) -> Result<u64, ConnError>) {
        if self.list == Listing::Wanted {
            let Ok(id) = ask(name::LIST, &Body::new()) else { return };
            self.open.insert(id, Asked::List);
            self.list = Listing::Asked;
        }
        while let Some(read) = self.follow.next() {
            let Ok(id) = ask(name::READ, &body(&read)) else { return };
            self.open.insert(id, Asked::Page(read.agent));
            self.follow.reads(read);
        }
        // The first list says from where on its agents are followed. One started before it was
        // answered would be taken for one that was there.
        if !self.follow.listed() && self.list != Listing::Done {
            return;
        }
        self.drop_unwanted();
        while let Some((&number, order)) = self.orders.iter_mut().find(|(_, order)| !order.open) {
            match ask(&order.name, &order.with) {
                Ok(id) => {
                    (order.open, order.made) = (true, true);
                    self.open.insert(id, Asked::Order(number));
                }
                Err(ConnError::Ask(error @ (AskError::TooLarge(_) | AskError::Name))) => {
                    // It never can be made.
                    let code =
                        if error == AskError::Name { BAD_REQUEST } else { TOO_LARGE };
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

    /// Takes what the connection brought, and gives what is to be told of it.
    pub(super) fn heard(&mut self, heard: Heard) -> Vec<Happened> {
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
                self.settle(number, answer.map_err(MeshError::from));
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
