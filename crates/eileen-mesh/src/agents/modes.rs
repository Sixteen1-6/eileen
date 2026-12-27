//! For which agents here their homes said that the bypass mode is on. [`crate::mode`] says how the
//! two sides agree.
//!
//! - **It counts only while something here shows it** to whoever sits at this computer. Without
//!   that, nothing a home says of it is kept. One that nobody here could read yet covers no agent,
//!   and its home waits for the answer.
//! - **What has ended here stays ended**: when somebody here ended it, its time or its agent did, or
//!   nothing shows it any more, and when its home left it out or named it as something else, for
//!   other agents, or with an end where it had none or the other way round. Its home hears once of
//!   what ended here. One that says something this release does not know is over from the start.
//! - **Each home has its own.** What one says changes nothing of another's, and it is over when
//!   that home comes back as another run or was forgotten. It may be paired again and name them
//!   still, so their ids stay taken, for every home: whoever shows them here goes by the id.

use std::collections::BTreeMap;
use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId};
use eileen_contracts::mesh::{Bypass, BypassCovers, MAX_BYPASSES};

use crate::mode::{Covered, Mode, Taken};
use crate::node::{BAD_REQUEST, MachineId, Refusal};

/// One that a home names.
#[derive(Debug)]
struct Named {
    mode: Mode,
    stage: Stage,
}

/// It only ever goes down this list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// It is on, and nobody here could read so yet.
    New,
    /// It is on, and whoever sits here can read so. Only now it counts.
    Shown,
    /// It ended here, and its home has not heard so.
    Ended,
    /// It ended here, and its home has heard so.
    Told,
}

impl Named {
    const fn is_on(&self) -> bool {
        matches!(self.stage, Stage::New | Stage::Shown)
    }
}

/// What this computer's homes said last.
#[derive(Debug, Default)]
pub(crate) struct Modes {
    /// Whether something here shows them; `None` before anything did.
    shows: Option<bool>,
    /// At most [`MAX_BYPASSES`] of each home, by its id. Only a computer that is paired is one.
    homes: BTreeMap<MachineId, Vec<Named>>,
    /// All that a home ever named while something showed them.
    taken: Taken,
    now: Duration,
}

impl Modes {
    /// Something here shows them from now on. `false` when something did before.
    pub(crate) const fn show(&mut self) -> bool {
        let first = self.shows.is_none();
        if first {
            self.shows = Some(true);
        }
        first
    }

    /// Nothing here shows them any more.
    pub(crate) fn hide(&mut self) {
        self.shows = Some(false);
        self.end(|_| true);
    }

    /// Whoever sits here can read from now on that this one is on.
    pub(crate) fn stands(&mut self, id: BypassId) {
        for named in self.named().filter(|named| named.mode.id == id) {
            if named.stage == Stage::New {
                named.stage = Stage::Shown;
            }
        }
    }

    /// Says what time it is, for whatever comes next. Gives whether that ended one.
    pub(crate) fn at(&mut self, now: Duration) -> bool {
        self.now = now;
        self.end(|mode| mode.is_over(now))
    }

    /// Ends those that `which` picks. Gives whether one of them was on.
    pub(crate) fn end(&mut self, which: impl Fn(&Mode) -> bool) -> bool {
        let mut ended = false;
        for named in self.named().filter(|named| named.is_on() && which(&named.mode)) {
            (named.stage, ended) = (Stage::Ended, true);
        }
        ended
    }

    fn named(&mut self) -> impl Iterator<Item = &mut Named> {
        self.homes.values_mut().flatten()
    }

    /// `home` says for which of its agents the mode is on, in the place of all it said before. Gives
    /// those that are shown now; its [answer](Modes::answer) may have to wait for others. `has`
    /// knows which agents it has here.
    pub(super) fn say(
        &mut self,
        home: &MachineId,
        said: Vec<Bypass>,
        has: impl Fn(AgentId) -> bool,
    ) -> Result<Vec<Bypass>, Refusal> {
        let twice = |id| said.iter().filter(|one| one.id == id).count() > 1;
        if said.len() > MAX_BYPASSES || said.iter().any(|one| twice(one.id)) {
            return Err(Refusal::new(BAD_REQUEST, "that names the bypass mode too often"));
        }
        if self.shows != Some(true) {
            return Ok(Vec::new());
        }
        let its = self.homes.entry(home.clone()).or_default();
        let named = said.into_iter().map(|one| {
            let said = Mode::begin(one, self.now);
            let gone = matches!(one.covers, BypassCovers::One { agent } if !has(agent));
            let goes_on = match its.iter().find(|named| named.mode.id == one.id) {
                // Nobody here was told that it is something else now.
                Some(named) if named.is_on() => {
                    named.mode.again(said).map(|mode| Named { mode, stage: named.stage })
                }
                Some(_) => None,
                None => {
                    let new = self.taken.take(one.id);
                    new.then_some(Named { mode: said, stage: Stage::New })
                }
            };
            // The answer says that it is over.
            goes_on
                .filter(|named| !gone && !named.mode.is_over(self.now))
                .unwrap_or(Named { mode: said, stage: Stage::Told })
        });
        *its = named.collect::<Vec<_>>();
        Ok(self.of(home).map(|mode| mode.say(self.now)).collect())
    }

    /// What `home` is answered: those that are shown. `None` while there is one that nobody here
    /// could read yet.
    pub(crate) fn answer(&self, home: &MachineId) -> Option<Vec<Bypass>> {
        let is_new = |named: &Named| named.stage == Stage::New;
        let waits = self.homes.get(home).is_some_and(|named| named.iter().any(is_new));
        (!waits).then(|| self.of(home).map(|mode| mode.say(self.now)).collect())
    }

    /// Whether one of `home` covers `agent`, which it started here.
    pub(super) fn covers(&self, home: &MachineId, agent: AgentId) -> Covered {
        let left = |mode: &Mode| mode.left(self.now).map_or(Covered::UntilOff, Covered::For);
        let its = self.of(home).filter(|mode| mode.is_for(agent)).map(left);
        its.max().unwrap_or(Covered::No)
    }

    /// Those that are on, home by home: what is to be shown here.
    pub(super) fn shown(&self) -> impl Iterator<Item = (&MachineId, Bypass)> {
        self.homes.iter().flat_map(move |(home, named)| {
            let on = named.iter().filter(|named| named.is_on());
            on.map(move |named| (home, named.mode.say(self.now)))
        })
    }

    /// Those of `home` that are shown and count, in the order in which it named them.
    fn of(&self, home: &MachineId) -> impl Iterator<Item = &Mode> {
        let named = self.homes.get(home).into_iter().flatten();
        named.filter(|named| named.stage == Stage::Shown).map(|named| &named.mode)
    }

    /// One of `home` that ended here without its hearing so. It counts as heard from now on.
    pub(crate) fn unheard(&mut self, home: &MachineId) -> Option<BypassId> {
        let mut named = self.homes.get_mut(home)?.iter_mut();
        let named = named.find(|named| named.stage == Stage::Ended)?;
        named.stage = Stage::Told;
        Some(named.mode.id)
    }

    /// Keeps what these homes said, and ends the rest, of which nobody hears.
    pub(crate) fn keep(&mut self, homes: impl Fn(&MachineId) -> bool) {
        self.homes.retain(|home, _| homes(home));
    }
}
