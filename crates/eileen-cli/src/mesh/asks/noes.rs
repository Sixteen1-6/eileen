//! How often an agent heard no since the person's last yes to it, and what follows from that: after
//! a few in a row its questions stop, until the person types `ask again`.

use std::time::Duration;

use eileen_mesh::serve::Request;

use super::answer::Rule;
use super::visible::name;
use super::words::who;
use super::{Asks, Key, Out};

/// After so many noes in a row an agent's questions stop.
pub(super) const MAX_NOES: u32 = 3;
/// The most agents whose noes are counted. The one that heard its last the longest ago goes first.
pub(super) const MAX_COUNTED: usize = 512;

/// What an agent heard since its last yes.
#[derive(Debug)]
pub(super) struct Noes {
    count: u32,
    /// How often the person was told that Eileen answered by itself.
    told: u32,
    last: Duration,
    /// What the person calls it.
    label: String,
    who: String,
}

impl Noes {
    pub(super) const fn stop(&self) -> bool {
        self.count >= MAX_NOES
    }
}

impl Asks {
    /// Counts a no that the agent of `request` heard. After a few in a row its questions stop.
    pub(super) fn counts_no(&mut self, request: &Request, now: Duration, out: &mut impl Out) {
        let noes = self.noes_of(request, now);
        noes.count = noes.count.saturating_add(1);
        if noes.count == MAX_NOES {
            let line = format!(
                "That was the third no in a row for {}, so from now on it is told no without \
                 asking you. Type `ask again` to be asked.",
                noes.who
            );
            self.say(&line, out);
        }
    }

    /// Tells the person that Eileen says no by itself. An agent that never stops wanting the same
    /// must not push what stands off the screen, so this is told of only a few times.
    pub(super) fn tells_of(
        &mut self,
        rule: Rule,
        request: &Request,
        now: Duration,
        out: &mut impl Out,
    ) {
        let noes = self.noes_of(request, now);
        noes.told = noes.told.saturating_add(1);
        if noes.told <= MAX_NOES {
            let why = if rule == Rule::Blocked {
                "that Eileen blocks unless you allow everything, so it is told no."
            } else {
                "that this Eileen cannot show you, so it is told no. Update Eileen here."
            };
            let line = format!("{} wants something {why}", noes.who);
            self.say(&line, out);
        }
    }

    fn noes_of(&mut self, request: &Request, now: Duration) -> &mut Noes {
        let agent = Key::of(request).agent;
        if self.noes.len() >= MAX_COUNTED && !self.noes.contains_key(&agent) {
            let oldest = self.noes.iter().min_by_key(|(_, noes)| noes.last);
            if let Some(oldest) = oldest.map(|(agent, _)| agent.clone()) {
                self.noes.remove(&oldest);
            }
        }
        let noes = self.noes.entry(agent).or_insert_with(|| {
            let label = request.label.get();
            let label = if label.is_empty() { &request.computer } else { label };
            Noes { count: 0, told: 0, last: now, label: label.clone(), who: who(request) }
        });
        noes.last = now;
        noes
    }

    /// Lets the agent of this name ask again, or the only one that was stopped, and says so.
    pub(super) fn lets_ask_again(&mut self, called: &str) -> String {
        let stopped: Vec<_> = self.noes.iter().filter(|(_, noes)| noes.stop()).collect();
        let is_called = |label: &str| called.is_empty() || label == called || name(label) == called;
        let meant = stopped.iter().filter(|(_, noes)| is_called(&noes.label));
        let meant: Vec<_> =
            meant.map(|(agent, noes)| ((*agent).clone(), noes.who.clone())).collect();
        if stopped.is_empty() {
            return "You are asked about every agent already.".to_owned();
        }
        if meant.is_empty() || (called.is_empty() && meant.len() > 1) {
            let names: Vec<_> = stopped.iter().map(|(_, noes)| name(&noes.label)).collect();
            return format!("Type `ask again` and one of these names: {}.", names.join(", "));
        }
        for (agent, _) in &meant {
            self.noes.remove(agent);
        }
        let who: Vec<_> = meant.into_iter().map(|(_, who)| who).collect();
        format!("You are asked again about {}.", who.join(" and "))
    }
}
