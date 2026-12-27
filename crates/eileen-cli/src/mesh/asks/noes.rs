//! What is known here of each agent that asked: how often it heard no since the person's last yes to
//! it, and what the person calls it. After a few noes in a row its questions stop, until the person
//! types `ask again`. They hear that in any case, if not at once then after the next line that they
//! type. Two agents of one computer can have the same name, and then a piece of its id tells each
//! from the other.

use std::cmp::Reverse;
use std::mem;
use std::time::Duration;

use eileen_contracts::ids::AgentId;
use eileen_mesh::agents::MAX_AGENTS;
use eileen_mesh::serve::Request;

use super::answer::Rule;
use super::visible::name;
use super::{AgentKey, Ask, Asks, Key, Out, words};

/// After so many noes in a row an agent's questions stop.
pub(super) const MAX_NOES: u32 = 3;
/// The most agents of one computer that are known here. It keeps no more of them itself.
const MAX_KNOWN: usize = MAX_AGENTS;
/// The most names in one line.
const MAX_NAMES: usize = 8;
/// How many of the last characters of its id tell an agent from another one of its name.
const PIECE: usize = 5;

/// What is known of an agent.
#[derive(Debug)]
pub(super) struct Noes {
    /// How many it heard since its last yes.
    count: u32,
    /// How often the person was told since then that Eileen answered it by itself.
    told: u32,
    /// Whether its questions stopped and there was no room for a line about it.
    unsaid: bool,
    /// When it last asked or heard one.
    last: Duration,
    /// What the person called it, or its computer where they called it nothing.
    label: String,
    /// `Claude on studio (fix-login)`, as another one may be called too.
    called: String,
    /// The same, with a piece of its id where another one is called so.
    who: String,
}

impl Noes {
    pub(super) const fn stop(&self) -> bool {
        self.count >= MAX_NOES
    }

    const fn forgets(&mut self) {
        (self.count, self.told, self.unsaid) = (0, 0, false);
    }
}

/// The last characters of an agent's id, which are drawn at random.
pub(super) fn piece(agent: AgentId) -> String {
    let id = agent.to_string();
    id.get(id.len().saturating_sub(PIECE)..).unwrap_or(&id).to_owned()
}

/// Whether the person means this agent of this `label` when they type `named`, by the piece of its id
/// that they read.
pub(super) fn is_by_piece(named: &str, label: &str, agent: AgentId) -> bool {
    let (label, piece) = (name(label), piece(agent));
    let all = [format!("{label} #{piece}"), format!("#{piece}"), piece];
    all.iter().any(|one| one.eq_ignore_ascii_case(named))
}

impl Asks {
    /// What the person calls the agent of this `request`, which just came.
    pub(super) fn meets(&mut self, request: &Request, now: Duration) -> String {
        let (agent, called) = (Key::of(request).agent, words::who(request, None));
        let is_another =
            |(other, noes): (&AgentKey, &Noes)| *other != agent && noes.called == called;
        let piece = self.noes.iter().any(is_another).then(|| piece(request.agent));
        let who = words::who(request, piece.as_deref());
        self.noes_of(request, &who, now);
        who
    }

    /// Counts a no that the agent of `ask` heard. After a few in a row its questions stop.
    pub(super) fn counts_no(&mut self, ask: &Ask, now: Duration, out: &mut impl Out) {
        let noes = self.noes_of(&ask.request, &ask.who, now);
        noes.count = noes.count.saturating_add(1);
        if noes.count == MAX_NOES {
            let line = format!(
                "That was the third no in a row for {}, so from now on it is told no without \
                 asking you. Type `ask again` to be asked.",
                ask.who
            );
            let is_said = self.remarks(&ask.request, &line, out);
            if let Some(noes) = self.noes.get_mut(&ask.key.agent) {
                noes.unsaid = !is_said;
            }
        }
    }

    /// Names the agents whose questions stopped without a line about it. Somebody typed just now.
    pub(super) fn tells_of_stopped(&mut self, out: &mut impl Out) {
        let unsaid = self.noes.values_mut().filter_map(|noes| {
            mem::take(&mut noes.unsaid).then(|| (Reverse(noes.last), noes.who.clone()))
        });
        // The one that heard its last no last comes first, as wherever they are named.
        let mut unsaid: Vec<_> = unsaid.collect();
        unsaid.sort_unstable();
        let who: Vec<_> = unsaid.into_iter().map(|(_, who)| who).collect();
        let are = match who.len() {
            0 => return,
            1 => "it is",
            _ => "they are",
        };
        let line = format!(
            "{} heard a third no in a row while nobody typed here, so {are} told no without asking \
             you. Type `ask again` to be asked.",
            listed(&who)
        );
        self.say(&line, out);
    }

    /// The person said yes to this agent.
    pub(super) fn forgets_noes(&mut self, agent: &AgentKey) {
        if let Some(noes) = self.noes.get_mut(agent) {
            noes.forgets();
        }
    }

    /// Tells the person that Eileen says no to `ask` by itself. An agent that never stops wanting the
    /// same must not push what stands off the screen, so this is told of only a few times.
    pub(super) fn tells_of(&mut self, rule: Rule, ask: &Ask, now: Duration, out: &mut impl Out) {
        let who = &ask.who;
        let line = match rule {
            Rule::Blocked => format!(
                "{who} wants something that Eileen blocks unless you allow everything, so it is \
                 told no."
            ),
            Rule::Unknown => format!(
                "{who} wants something that this Eileen cannot show you, so it is told no. Update \
                 Eileen here."
            ),
            Rule::NoCheck(why) => format!(
                "{who} needs your yes, but this computer cannot check that it is you: {why}. So it \
                 is told no."
            ),
            Rule::Crowd => return self.tells_of_crowd(&ask.request, out),
            // Told of once and for all.
            Rule::Stopped | Rule::Nobody => return,
        };
        let noes = self.noes_of(&ask.request, who, now);
        noes.told = noes.told.saturating_add(1);
        if noes.told <= MAX_NOES {
            self.remarks(&ask.request, &line, out);
        }
    }

    /// What is known of the agent of `request`, which the person knows as `who`.
    fn noes_of(&mut self, request: &Request, who: &str, now: Duration) -> &mut Noes {
        let agent = Key::of(request).agent;
        let is_there = |(other, _): &(&AgentKey, &Noes)| other.0 == agent.0;
        let has_no_room = || self.noes.iter().filter(is_there).count() >= MAX_KNOWN;
        if !self.noes.contains_key(&agent) && has_no_room() {
            // No other computer's, and last one that was stopped.
            let there = self.noes.iter().filter(is_there);
            let oldest = there.min_by_key(|(_, noes)| (noes.stop(), noes.last));
            if let Some(oldest) = oldest.map(|(agent, _)| agent.clone()) {
                self.noes.remove(&oldest);
            }
        }
        let noes = self.noes.entry(agent).or_insert_with(|| {
            let label = request.label.get();
            let label = if label.is_empty() { &request.computer } else { label };
            let (label, called) = (label.clone(), words::who(request, None));
            let (count, told, unsaid) = (0, 0, false);
            Noes { count, told, unsaid, last: now, label, called, who: String::new() }
        });
        noes.last = now;
        who.clone_into(&mut noes.who);
        noes
    }

    /// Lets the agent of this name ask again, or the only one that was stopped, and says so.
    pub(super) fn lets_ask_again(&mut self, named: &str) -> String {
        let stopped: Vec<_> = self.noes.iter().filter(|(_, noes)| noes.stop()).collect();
        if stopped.is_empty() {
            return "You are asked about every agent already.".to_owned();
        }
        let is_named = |agent: &AgentKey, noes: &Noes| {
            named.is_empty()
                || noes.label == named
                || name(&noes.label) == named
                || is_by_piece(named, &noes.label, agent.1)
        };
        let meant = stopped.iter().filter(|(agent, noes)| is_named(agent, noes));
        let (meant, who): (Vec<_>, Vec<_>) =
            meant.map(|(agent, noes)| ((*agent).clone(), noes.who.clone())).unzip();
        if meant.is_empty() || (named.is_empty() && meant.len() > 1) {
            let all = listed(&names(stopped));
            return format!("Type `ask again` and one of these names: {all}.");
        }
        for agent in &meant {
            self.forgets_noes(agent);
        }
        format!("You are asked again about {}.", listed(&who))
    }
}

/// What to type for each of these agents, the one that heard its last no last first.
fn names(mut agents: Vec<(&AgentKey, &Noes)>) -> Vec<String> {
    agents.sort_by_key(|(_, noes)| Reverse(noes.last));
    let is_shared = |label: &str| agents.iter().filter(|(_, noes)| noes.label == label).count() > 1;
    let name_of = |(agent, noes): &(&AgentKey, &Noes)| {
        let label = name(&noes.label);
        if is_shared(&noes.label) { format!("{label} #{}", piece(agent.1)) } else { label }
    };
    agents.iter().map(name_of).collect()
}

/// `a, b and c`: the first of these `names`, and how many more there are. A computer can invent as
/// many agents as it likes, and a list of them all would leave the window.
fn listed(names: &[String]) -> String {
    let (first, more) = names.split_at(names.len().min(MAX_NAMES));
    match (first, more.len()) {
        ([first @ .., last], 0) if !first.is_empty() => format!("{} and {last}", first.join(", ")),
        (first, 0) => first.concat(),
        (first, more) => format!("{} and {more} more", first.join(", ")),
    }
}
