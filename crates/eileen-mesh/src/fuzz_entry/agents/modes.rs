//! What the oracle knows of the bypass mode, by what was said and done alone: where it is on in a
//! book, and what a home may count as shown by another computer.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId, WallTime};
use eileen_contracts::mesh::{Bypass, BypassCovers, BypassEnds, MAX_BYPASSES, ModeNow, name};

use super::{Book, Broken, ELSE, HOME, machine, read};
use crate::mode::Covered;
use crate::node::{Body, MachineId, NOT_SUPPORTED, Refusal};
use crate::remote::{Shows, State};

/// One that is on: what was said of it, and when.
#[derive(Clone, Copy)]
struct On(Bypass, Duration);

impl On {
    /// As it is `now`, and nothing once it is over. One that says something unknown never is on.
    /// Here all times are whole seconds.
    fn say(&self, now: Duration) -> Option<Bypass> {
        let Self(said, at) = *self;
        let ends = match said.ends {
            BypassEnds::TurnedOff => BypassEnds::TurnedOff,
            BypassEnds::After { seconds } => {
                let gone = u32::try_from(now.saturating_sub(at).as_secs()).unwrap_or(u32::MAX);
                BypassEnds::After { seconds: seconds.checked_sub(gone).filter(|left| *left > 0)? }
            }
            BypassEnds::Other => return None,
        };
        (said.covers != BypassCovers::Other).then_some(Bypass { ends, ..said })
    }

    fn lasts(&self, now: Duration) -> bool {
        self.say(now).is_some()
    }

    fn is_for(&self, agent: AgentId) -> bool {
        [BypassCovers::All, BypassCovers::One { agent }].contains(&self.0.covers)
    }
}

/// Where homes have it on for their agents in a book.
#[derive(Default)]
pub(super) struct There {
    /// Whether something shows it; `None` before anything did.
    shows: Option<bool>,
    on: BTreeMap<(u8, BypassId), On>,
    /// What has ended there and its home still names, and whether that one has heard so.
    over: BTreeMap<(u8, BypassId), bool>,
}

impl There {
    /// Something shows it from now on, or nothing does any more. Gives whether that can be.
    pub(super) fn shows(&mut self, shows: bool) -> bool {
        let first = self.shows.is_none();
        if first || !shows {
            self.shows = Some(shows);
        }
        if !shows {
            self.ends(|_, _| true);
        }
        first
    }

    /// Ends the one in this place.
    pub(super) fn off(&mut self, at: usize) -> Option<BypassId> {
        let id = self.on.keys().nth(at)?.1;
        self.ends(|one, _| one == id);
        Some(id)
    }

    /// The time is `now`.
    pub(super) fn at(&mut self, now: Duration) {
        self.ends(|_, on| !on.lasts(now));
    }

    /// Ends those that are for this agent alone.
    pub(super) fn gone(&mut self, agent: AgentId) {
        self.ends(|_, on| on.0.covers == BypassCovers::One { agent });
    }

    fn ends(&mut self, which: impl Fn(BypassId, &On) -> bool) {
        for (key, _) in self.on.extract_if(.., |(_, id), on| which(*id, on)) {
            self.over.insert(key, false);
        }
    }

    /// What `from` must be answered to this; `None` for a no. `has` knows its agents.
    pub(super) fn says(
        &mut self,
        from: u8,
        said: &[Bypass],
        has: impl Fn(AgentId) -> bool,
        now: Duration,
    ) -> Option<Vec<Bypass>> {
        let ids: BTreeSet<_> = said.iter().map(|one| one.id).collect();
        if said.len() > MAX_BYPASSES || ids.len() < said.len() {
            return None;
        }
        if self.shows != Some(true) {
            return Some(Vec::new());
        }
        self.on.retain(|(home, _), _| *home != from);
        self.over.retain(|(home, id), _| *home != from || ids.contains(id));
        let mut shown = Vec::new();
        for one in said {
            let (key, on) = ((from, one.id), On(*one, now));
            let gone = matches!(one.covers, BypassCovers::One { agent } if !has(agent));
            if gone || self.over.contains_key(&key) || !on.lasts(now) {
                // The answer says so.
                self.over.insert(key, true);
            } else {
                self.on.insert(key, on);
                shown.push(*one);
            }
        }
        Some(shown)
    }

    /// Whether `from` has it on for this agent, which it started.
    pub(super) fn covers(&self, from: u8, agent: AgentId) -> bool {
        self.on.iter().any(|((home, _), on)| *home == from && on.is_for(agent))
    }

    /// Those that are shown, by home and id.
    pub(super) fn shown(&self, now: Duration) -> BTreeMap<(u8, BypassId), Bypass> {
        self.on.iter().filter_map(|(key, on)| Some((*key, on.say(now)?))).collect()
    }

    /// `from` hears that this one has ended there. Gives whether that is true, and news.
    pub(super) fn hears(&mut self, from: u8, id: BypassId) -> bool {
        self.over.insert((from, id), true) == Some(false)
    }

    /// Whether `from` has heard of all that ended there.
    pub(super) fn has_heard(&self, from: u8) -> bool {
        self.over.iter().all(|((home, _), heard)| *home != from || *heard)
    }
}

impl Book {
    /// A home says where it has the bypass mode on, twice in a row too.
    pub(super) fn said(&mut self, from: u8, with: &Body) -> Result<(), Broken> {
        let runs = |agent| {
            let ended = self.last.get(&agent).is_none_or(|(_, ended)| *ended);
            !ended && self.started.get(&agent) == Some(&from)
        };
        let shown = read(with).and_then(|ModeNow { bypass }| {
            self.modes.says(from, &bypass, runs, self.now).map(|bypass| ModeNow { bypass })
        });
        for _ in 0..2 {
            let asker = Some(&machine(from));
            let is = self.agents.ask(asker, name::MODE, with.clone(), &[], WallTime(0));
            let is = is.ok().map(|settled| (settled.order, settled.news, read(&settled.answer)));
            if is != shown.clone().map(|shown| (None, Vec::new(), Some(shown))) {
                return Err("a home was told something else of the bypass mode than what is on");
            }
        }
        self.shows()
    }

    /// Something happens there with the bypass mode.
    pub(super) fn mode(&mut self, word: &str, at: usize) -> Result<(), Broken> {
        self.agents.modes.at(self.now);
        self.modes.at(self.now);
        match word {
            "shows" if self.modes.shows(true) != self.agents.modes.show() => {
                return Err("two things show the bypass mode, or none can");
            }
            "hides" => {
                self.modes.shows(false);
                self.agents.modes.hide();
            }
            "off" => {
                let ended = self.modes.off(at);
                if ended.is_some_and(|id| !self.agents.modes.end(|mode| mode.id == id)) {
                    return Err("one could not be ended");
                }
            }
            "hears" => {
                for home in [HOME, ELSE] {
                    while let Some(id) = self.agents.modes.unheard(&machine(home)) {
                        if !self.modes.hears(home, id) {
                            return Err("a home heard twice that one has ended, or a lie");
                        }
                    }
                    if !self.modes.has_heard(home) {
                        return Err("a home did not hear that one has ended");
                    }
                }
            }
            _ => {}
        }
        self.shows()
    }

    /// Whether what is on is what is shown, and covers the agents that it is for.
    fn shows(&self) -> Result<(), Broken> {
        let home = |machine_id: &MachineId| if *machine_id == machine(HOME) { HOME } else { ELSE };
        let shown = self.agents.shown().into_iter();
        let shown: BTreeMap<_, _> =
            shown.map(|(from, mode, _)| ((home(&from), mode.id), mode)).collect();
        let covered = |(agent, from): (&AgentId, &u8)| {
            let runs = self.last.get(agent).is_some_and(|(_, ended)| !ended);
            let covered = self.agents.covered(*agent) != Covered::No;
            covered == (runs && self.modes.covers(*from, *agent))
        };
        if shown != self.modes.shown(self.now) || !self.started.iter().all(covered) {
            return Err("something else is shown of the bypass mode than what is on");
        }
        Ok(())
    }
}

/// What a home has on for its agents on another computer, and what that one says of it.
#[derive(Default)]
pub(super) struct Here {
    on: BTreeMap<BypassId, On>,
    /// Those that the other computer shows, by its last answer over this connection.
    shown: BTreeSet<BypassId>,
    /// Those that it never will.
    over: BTreeSet<BypassId>,
    /// Those that this run of it may have heard of, and those that were said over this connection.
    told: BTreeSet<BypassId>,
    said: BTreeSet<BypassId>,
    /// The request on its way, and which it names.
    asked: Option<(u64, Vec<BypassId>)>,
}

/// Whether the home must name one that is on, or must not; `None` where it may do either. `knows`
/// says the same of the agents that it has heard of.
fn must_name(one: &Bypass, knows: impl Fn(AgentId) -> Option<bool>) -> Option<bool> {
    match one.covers {
        BypassCovers::One { agent } => knows(agent),
        BypassCovers::All | BypassCovers::Other => Some(true),
    }
}

impl Here {
    pub(super) fn set(&mut self, on: &[Bypass], now: Duration) {
        let on = on.iter().take(MAX_BYPASSES).map(|one| (one.id, On(*one, now))).collect();
        let before = std::mem::replace(&mut self.on, on);
        let on = &self.on;
        let covers = |on: &On| on.0.covers;
        self.shown.retain(|id| on.get(id).map(covers) == before.get(id).map(covers));
        self.over.retain(|id| on.contains_key(id));
        self.told.retain(|id| on.contains_key(id));
        self.said.clear();
    }

    /// Another connection is there, perhaps to another run.
    pub(super) fn up(&mut self, other_run: bool) {
        (self.shown, self.said, self.asked) = (BTreeSet::new(), BTreeSet::new(), None);
        if other_run {
            self.over.append(&mut self.told);
        }
    }

    /// All that is on, as far as the home knows, with the seconds that are left.
    fn on(&self, now: Duration) -> Vec<Bypass> {
        let on = self.on.iter().filter(|(id, _)| !self.over.contains(id));
        on.filter_map(|(_, on)| on.say(now)).collect()
    }

    /// It is said: all that is on, once at a time.
    pub(super) fn made(
        &mut self,
        id: u64,
        with: &Body,
        now: Duration,
        knows: impl Fn(AgentId) -> Option<bool>,
    ) -> Result<(), Broken> {
        let said = read(with).map_or_else(Vec::new, |ModeNow { bypass }| bypass);
        let on = self.on(now);
        let is_right =
            |one: &Bypass| must_name(one, &knows).is_none_or(|must| must == said.contains(one));
        let twice = !said.is_sorted_by(|one, next| one.id < next.id);
        let more = twice || !said.iter().all(|one| on.contains(one));
        if self.asked.is_some() || more || !on.iter().all(is_right) {
            return Err("a home said something else of the bypass mode than what is on");
        }
        let ids: Vec<_> = said.iter().map(|one| one.id).collect();
        self.told.extend(&ids);
        self.said.extend(&ids);
        self.asked = Some((id, ids));
        Ok(())
    }

    /// Whether something is on that is to be said before anything else.
    pub(super) fn goes_first(
        &self,
        now: Duration,
        knows: impl Fn(AgentId) -> Option<bool>,
    ) -> bool {
        let unsaid =
            |one: &Bypass| !self.said.contains(&one.id) && must_name(one, &knows) == Some(true);
        self.asked.is_none() && self.on(now).iter().any(unsaid)
    }

    /// That request has an answer, or `None` in time.
    pub(super) fn answered(
        &mut self,
        id: u64,
        answer: Option<&Result<Body, Refusal>>,
        now: Duration,
    ) {
        let Some((_, ids)) = self.asked.take_if(|(asked, _)| *asked == id) else { return };
        let (shows, old) = match answer {
            Some(Ok(answer)) => (read::<ModeNow>(answer).map(|shows| shows.bypass), false),
            Some(Err(refusal)) => (None, refusal.code == NOT_SUPPORTED),
            None => return self.said.clear(),
        };
        let shows = shows.unwrap_or_default();
        for id in ids {
            let Some(on) = self.on.get(&id).filter(|_| !self.over.contains(&id)) else { continue };
            let is = |one: &Bypass| (one.id, one.covers) == (id, on.0.covers);
            if shows.iter().any(|one| is(one) && On(*one, now).lasts(now)) {
                self.shown.insert(id);
            } else {
                self.shown.remove(&id);
                if old {
                    self.told.remove(&id)
                } else {
                    self.over.insert(id)
                };
            }
        }
    }

    /// The other computer says that one has ended there.
    pub(super) fn ended(&mut self, id: BypassId) {
        if self.on.contains_key(&id) {
            self.shown.remove(&id);
            self.over.insert(id);
        }
    }

    pub(super) const fn is_asked(&self) -> bool {
        self.asked.is_some()
    }

    fn is_shown(&self, id: BypassId, now: Duration) -> bool {
        self.shown.contains(&id) && self.on.get(&id).is_some_and(|on| on.lasts(now))
    }

    /// Whether the other computer shows one for this agent.
    pub(super) fn covers(&self, agent: AgentId, now: Duration) -> bool {
        self.on.iter().any(|(id, on)| self.is_shown(*id, now) && on.is_for(agent))
    }

    /// Whether the home counts as shown what is, and says what nothing is known of, if it `can`.
    /// Gives how many are shown, and how many wait for their only agent.
    pub(super) fn is_right(
        &self,
        state: &State,
        now: Duration,
        can: bool,
        knows: impl Fn(AgentId) -> Option<bool>,
    ) -> Result<(u32, u32), Broken> {
        let (mut shown, mut wait) = (0, 0);
        for (id, on) in &self.on {
            let must = must_name(&on.0, &knows);
            let is_right = match state.shows(*id) {
                Shows::Yes => self.is_shown(*id, now),
                Shows::No => self.over.contains(id) || !on.lasts(now),
                Shows::NotYet if can && !self.is_asked() && must == Some(true) => false,
                Shows::NotYet | Shows::TooOld => {
                    wait += u32::from(must == Some(false));
                    !self.is_shown(*id, now) && !self.over.contains(id) && on.lasts(now)
                }
            };
            if !is_right {
                return Err("a home is wrong about where the bypass mode is shown");
            }
            shown += u32::from(self.is_shown(*id, now));
        }
        Ok((shown, wait))
    }
}
