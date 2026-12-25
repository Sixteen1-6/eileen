//! For which agents here their homes said that the bypass mode is on. [`crate::mode`] says how the
//! two sides agree.
//!
//! - **It counts only while something here shows it** to whoever sits at this computer. Without
//!   that, nothing a home says of it is kept.
//! - **What has ended here stays ended** for as long as its home names it, whether somebody here
//!   ended it, its time or its agent did, or nothing shows it any more. Its home hears so once.
//!   One that says something this release does not know is over from the start.
//! - **Each home has its own.** What one says changes nothing of another's, and it is gone when
//!   that home comes back as another run or was forgotten.

use std::collections::BTreeMap;
use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId};
use eileen_contracts::mesh::{Bypass, BypassCovers, MAX_BYPASSES};

use crate::mode::{Covered, Mode};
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
    Shown,
    /// It ended here, and its home has not heard so.
    Ended,
    /// It ended here, and its home has heard so.
    Told,
}

/// What this computer's homes said last.
#[derive(Debug, Default)]
pub(crate) struct Modes {
    /// Whether something here shows them; `None` before anything did.
    shows: Option<bool>,
    /// At most [`MAX_BYPASSES`] of each home.
    homes: BTreeMap<MachineId, Vec<Named>>,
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

    /// Says what time it is, for whatever comes next. Gives whether that ended one.
    pub(crate) fn at(&mut self, now: Duration) -> bool {
        self.now = now;
        self.end(|mode| mode.is_over(now))
    }

    /// Ends those that `which` picks. Gives whether one of them was shown.
    pub(crate) fn end(&mut self, which: impl Fn(&Mode) -> bool) -> bool {
        let mut ended = false;
        for named in self.homes.values_mut().flatten() {
            if named.stage == Stage::Shown && which(&named.mode) {
                (named.stage, ended) = (Stage::Ended, true);
            }
        }
        ended
    }

    /// `home` says for which of its agents the mode is on, in the place of all it said before. Gives
    /// those that are shown from now on. `has` knows which agents it has here.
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
        let before = self.homes.remove(home).unwrap_or_default();
        let ended =
            |id| before.iter().any(|named| named.mode.id == id && named.stage != Stage::Shown);
        let named = said.into_iter().map(|one| {
            let mode = Mode::begin(one, self.now);
            let gone = matches!(one.covers, BypassCovers::One { agent } if !has(agent));
            let over = gone || ended(one.id) || mode.is_over(self.now);
            // The answer says that it is over.
            Named { mode, stage: if over { Stage::Told } else { Stage::Shown } }
        });
        self.homes.insert(home.clone(), named.collect());
        Ok(self.of(home).map(|mode| mode.say(self.now)).collect())
    }

    /// Whether one of `home` covers `agent`, which it started here.
    pub(super) fn covers(&self, home: &MachineId, agent: AgentId) -> Covered {
        let left = |mode: &Mode| mode.left(self.now).map_or(Covered::UntilOff, Covered::For);
        let its = self.of(home).filter(|mode| mode.is_for(agent)).map(left);
        its.max().unwrap_or(Covered::No)
    }

    /// Those that are shown, home by home.
    pub(super) fn shown(&self) -> impl Iterator<Item = (&MachineId, Bypass)> {
        let of = move |home| self.of(home).map(move |mode| (home, mode.say(self.now)));
        self.homes.keys().flat_map(of)
    }

    /// Those of `home` that are shown, in the order in which it named them.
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

    /// Keeps what these homes said, and forgets the rest.
    pub(crate) fn keep(&mut self, homes: impl Fn(&MachineId) -> bool) {
        self.homes.retain(|home, _| homes(home));
    }
}
