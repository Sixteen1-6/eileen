//! What the oracle knows of the bypass mode, by what was said and done alone: where it is on in a
//! book, and what a home may count as shown by another computer. It never forgets one that was on,
//! also when either computer has forgotten the other.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId, WallTime};
use eileen_contracts::mesh::{Bypass, BypassCovers, BypassEnds, MAX_BYPASSES, ModeNow, name};

use super::{Book, Broken, ELSE, HOME, Home, machine, read};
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

    /// As it goes on once it is named again as `said`: with no more time than it had. Nothing is left
    /// of one that is for other agents then, or that has an end where it had none.
    fn again(&self, said: &Bypass, now: Duration) -> Option<Self> {
        let was = self.say(now).filter(|was| was.covers == said.covers)?;
        let ends = match (was.ends, said.ends) {
            (BypassEnds::TurnedOff, BypassEnds::TurnedOff) => BypassEnds::TurnedOff,
            (BypassEnds::After { seconds: had }, BypassEnds::After { seconds }) => {
                BypassEnds::After { seconds: seconds.min(had) }
            }
            _ => return None,
        };
        Some(Self(Bypass { ends, ..was }, now))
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
    /// Those that whoever sits there can read.
    read: BTreeSet<BypassId>,
    /// All that were ever named while something showed them. One that is not on now never is again.
    taken: BTreeSet<BypassId>,
    /// Those that ended there without their home's hearing so.
    unheard: BTreeSet<(u8, BypassId)>,
    /// Those that each home named last.
    named: BTreeSet<(u8, BypassId)>,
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

    fn at_place(&self, at: usize) -> Option<BypassId> {
        self.on.keys().nth(at).map(|(_, id)| *id)
    }

    /// Whoever sits there can read this one.
    pub(super) fn stands(&mut self, id: BypassId) {
        self.read.insert(id);
    }

    /// Whoever sits there ends this one.
    pub(super) fn off(&mut self, id: BypassId) {
        self.ends(|one, _| one == id);
    }

    /// The book forgets this home. Gives how many it had on.
    pub(super) fn forgets(&mut self, from: u8) -> usize {
        self.unheard.retain(|(home, _)| *home != from);
        self.named.retain(|(home, _)| *home != from);
        self.on.extract_if(.., |(home, _), _| *home == from).count()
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
        let ended = self.on.extract_if(.., |(_, id), on| which(*id, on));
        self.unheard.extend(ended.map(|(key, _)| key));
    }

    /// What `from` must be told at once of what it says; `None` for a no. `has` knows its agents.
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
        self.on.retain(|(home, id), _| *home != from || ids.contains(id));
        // The answer says what became of the rest.
        self.unheard.retain(|(home, _)| *home != from);
        self.named.retain(|(home, _)| *home != from);
        self.named.extend(ids.iter().map(|id| (from, *id)));
        let mut shown = Vec::new();
        for one in said {
            let key = (from, one.id);
            let gone = matches!(one.covers, BypassCovers::One { agent } if !has(agent));
            let was = self.on.remove(&key);
            let on = if self.taken.insert(one.id) {
                Some(On(*one, now))
            } else {
                was.and_then(|was| was.again(one, now))
            };
            let on = on.filter(|_| !gone).and_then(|on| Some((on, on.say(now)?)));
            if let Some((on, said)) = on {
                self.on.insert(key, on);
                shown.extend(self.read.contains(&one.id).then_some(said));
            }
        }
        Some(shown)
    }

    /// What `from` is to be answered: all that it has on, or `None` while one cannot be read yet.
    pub(super) fn answer(&self, from: u8, now: Duration) -> Option<BTreeMap<BypassId, Bypass>> {
        let its = self.on.iter().filter(|((home, _), _)| *home == from);
        its.map(|((_, id), on)| Some((*id, on.say(now).filter(|_| self.read.contains(id))?)))
            .collect()
    }

    /// Whether `from` has it on for this agent, which it started, and that can be read there.
    pub(super) fn covers(&self, from: u8, agent: AgentId) -> bool {
        let its = self.on.iter().filter(|((home, id), _)| *home == from && self.read.contains(id));
        its.into_iter().any(|(_, on)| on.is_for(agent))
    }

    /// Those that are on, by home and id.
    pub(super) fn shown(&self, now: Duration) -> BTreeMap<(u8, BypassId), Bypass> {
        self.on.iter().filter_map(|(key, on)| Some((*key, on.say(now)?))).collect()
    }

    /// `from` hears that this one has ended there. Gives whether that is true, and news.
    pub(super) fn hears(&mut self, from: u8, id: BypassId) -> bool {
        self.unheard.remove(&(from, id))
    }

    /// Whether `from` has heard of all that ended there.
    pub(super) fn has_heard(&self, from: u8) -> bool {
        self.unheard.iter().all(|(home, _)| *home != from)
    }

    /// How many of these were on before `from` names them now: it had left them out or was
    /// forgotten, or the other home has them.
    fn again(&self, from: u8, said: &[Bypass]) -> usize {
        let ids = said.iter().map(|one| one.id);
        ids.filter(|id| self.taken.contains(id) && !self.named.contains(&(from, *id))).count()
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
            self.seen.again += u32::try_from(self.modes.again(from, &bypass)).unwrap_or(0);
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
            "reads" => {
                if let Some(id) = self.modes.at_place(at) {
                    self.modes.stands(id);
                    self.agents.modes.stands(id);
                }
            }
            "off" => {
                if let Some(id) = self.modes.at_place(at) {
                    self.modes.off(id);
                    if !self.agents.modes.end(|mode| mode.id == id) {
                        return Err("one could not be ended");
                    }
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

    /// This home is not paired with the book's computer any more, and may be again.
    pub(super) fn forgets(&mut self, from: u8) -> Result<(), Broken> {
        self.agents.modes.keep(|home| *home != machine(from));
        self.seen.forgot += u32::try_from(self.modes.forgets(from)).unwrap_or(0);
        self.shows()
    }

    /// Whether what is on is what is shown, and covers the agents that it is for once that can be
    /// read. Its home is answered then too, and not before.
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
        let answered = |from: &u8| {
            let answer = self.agents.modes.answer(&machine(*from));
            let answer = answer.map(|now| now.into_iter().map(|one| (one.id, one)).collect());
            answer == self.modes.answer(*from, self.now)
        };
        if ![HOME, ELSE].iter().all(answered) {
            return Err("a home is answered something else than what can be read there");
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
    /// Every one that was ever on, and those that it never will show: they were on before, or it
    /// left them out.
    taken: BTreeSet<BypassId>,
    over: BTreeSet<BypassId>,
    /// Those that this run of it may have heard of.
    told: BTreeSet<BypassId>,
    /// Whether it surely has none on. A home that has just been paired with it cannot know.
    none_there: bool,
    /// Whether what is on now is to be said, and what was said last over this connection.
    owed: bool,
    said: Vec<BypassId>,
    /// The requests on their way, and the newest of all, whose answer alone counts.
    asked: BTreeSet<u64>,
    newest: Option<u64>,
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
        let (before, over) = (std::mem::take(&mut self.on), self.over.clone());
        for one in on.iter().take(MAX_BYPASSES) {
            let on = match before.get(&one.id) {
                Some(was) => was.again(one, now).filter(|_| !over.contains(&one.id)),
                None => self.taken.insert(one.id).then_some(On(*one, now)),
            };
            // Of one that is named twice, what comes last counts.
            if on.is_none() {
                self.over.insert(one.id)
            } else {
                self.over.remove(&one.id)
            };
            self.on.insert(one.id, on.unwrap_or(On(*one, now)));
        }
        self.over.extend(before.into_keys().filter(|id| !self.on.contains_key(id)));
        self.shown.retain(|id| !self.over.contains(id));
        self.owed = true;
    }

    /// Another connection is there, perhaps to another run.
    pub(super) fn up(&mut self, other_run: bool, now: Duration) {
        (self.shown, self.said) = (BTreeSet::new(), Vec::new());
        (self.asked, self.newest) = (BTreeSet::new(), None);
        if other_run {
            self.over.append(&mut self.told);
            self.none_there = true;
        }
        self.owed = !self.none_there || !self.on(now).is_empty();
    }

    /// All that is on, as far as the home knows, with the seconds that are left.
    fn on(&self, now: Duration) -> Vec<Bypass> {
        let on = self.on.iter().filter(|(id, _)| !self.over.contains(id));
        on.filter_map(|(_, on)| on.say(now)).collect()
    }

    /// It is said: all that is on. Only one more may be on its way.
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
        if !self.has_place() || more || !on.iter().all(is_right) {
            return Err("a home said something else of the bypass mode than what is on");
        }
        self.said = said.iter().map(|one| one.id).collect();
        self.told.extend(&self.said);
        self.none_there &= said.is_empty();
        self.owed = false;
        self.asked.insert(id);
        self.newest = Some(id);
        Ok(())
    }

    /// Whether what is on may be said at once.
    fn has_place(&self) -> bool {
        self.asked.len() < 2
    }

    /// Whether something is to be said of what is on before anything else.
    pub(super) fn goes_first(
        &self,
        now: Duration,
        knows: impl Fn(AgentId) -> Option<bool>,
    ) -> bool {
        let unsaid =
            |one: &Bypass| !self.said.contains(&one.id) && must_name(one, &knows) == Some(true);
        self.has_place() && (self.owed || self.on(now).iter().any(unsaid))
    }

    /// That request has an answer, or `None` in time. Gives whether a newer one was on its way.
    pub(super) fn answered(
        &mut self,
        id: u64,
        answer: Option<&Result<Body, Refusal>>,
        now: Duration,
    ) -> bool {
        let asked = self.asked.remove(&id);
        if self.newest.take_if(|newest| *newest == id).is_none() {
            return asked;
        }
        let (shows, old) = match answer {
            Some(Ok(answer)) => {
                self.none_there = self.said.is_empty();
                (read::<ModeNow>(answer).map(|shows| shows.bypass), false)
            }
            Some(Err(refusal)) => {
                let old = refusal.code == NOT_SUPPORTED;
                // It may still show those that it was told before.
                self.owed |= !old && !self.said.is_empty();
                self.none_there |= old;
                (None, old)
            }
            None => {
                self.owed = true;
                return false;
            }
        };
        let shows = shows.unwrap_or_default();
        for id in &self.said {
            let Some(on) = self.on.get(id).filter(|_| !self.over.contains(id)) else { continue };
            let is = |one: &Bypass| (one.id, one.covers) == (*id, on.0.covers);
            if shows.iter().any(|one| is(one) && On(*one, now).lasts(now)) {
                self.shown.insert(*id);
            } else {
                self.shown.remove(id);
                if old {
                    self.told.remove(id)
                } else {
                    self.over.insert(*id)
                };
            }
        }
        false
    }

    /// The other computer says that one has ended there.
    pub(super) fn ended(&mut self, id: BypassId) {
        if self.on.contains_key(&id) {
            self.shown.remove(&id);
            self.over.insert(id);
        }
    }

    /// Whether a yes by the mode may have to wait, since the answer to what is on now is missing.
    pub(super) const fn waits(&self) -> bool {
        self.owed || self.newest.is_some()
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
        let is_asked = |id| self.newest.is_some() && self.said.contains(id);
        for (id, on) in &self.on {
            let must = must_name(&on.0, &knows);
            let is_right = match state.shows(*id) {
                Shows::Yes => self.is_shown(*id, now),
                Shows::No => self.over.contains(id) || !on.lasts(now),
                Shows::NotYet if can && self.has_place() && must == Some(true) && !is_asked(id) => {
                    false
                }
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

impl Home {
    /// This home forgets the other computer, and is paired with it again. It remembers which modes
    /// were on, and nothing else of what was said and asked.
    pub(super) fn forgets(&mut self) {
        let Self { now, taken, seen, modes, .. } = std::mem::take(self);
        (self.now, self.taken, self.seen) = (now, taken, seen);
        self.modes.taken = modes.taken;
        self.seen.anew += u32::from(!modes.none_there);
    }
}
