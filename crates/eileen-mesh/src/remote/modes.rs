//! For which agents on another computer the user has the bypass mode on, and whether that computer
//! shows it. [`crate::mode`] says how the two sides agree.
//!
//! - **It is said as it is when it is said**, ahead of all else: each time it changes and after each
//!   greeting. After the first greeting too when none is on: that computer may still have one of
//!   before this one had forgotten it and paired with it again.
//! - **A newer word waits for no screen.** The answer to the one before it may, so the newer one
//!   goes out all the same, and its answer alone counts. At most two are on their way at a time, and
//!   what changes then waits here.
//! - **One for a single agent waits for that agent.** Before it is known to be there that computer
//!   would leave it out, and that counts for good.
//! - **A yes counts for the connection it came over.** It is asked for again on the next one.
//! - **What was left out once is not named again.** Nor is, to another run of that computer, what
//!   was said to the one before: somebody may have ended it there, and it has forgotten that.
//! - **An id is on once here too.** Turned off, over by its time or named as something else than
//!   before (for other agents, or with an end where it had none or the other way round), it never is
//!   again, also not once that computer was forgotten here and paired again.
//! - **No yes by the mode overtakes it.** One that waits goes out once an answer has it covered.

use std::collections::BTreeMap;
use std::time::Duration;

use eileen_contracts::ids::{AgentId, BypassId};
use eileen_contracts::mesh::{Bypass, BypassCovers, MAX_BYPASSES, ModeNow};

use super::state::read;
use crate::mode::{Mode, Taken};
use crate::node::{Body, NOT_SUPPORTED, Refusal};

#[cfg(test)]
mod tests;

/// Whether another computer shows a bypass mode that is on here for agents there. Only while it
/// does may anything there be allowed by it (BUILD.md section 3.3.18, rule 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shows {
    /// It does.
    Yes,
    /// It does not, and never will: it was ended there, nothing there shows it, its agent has
    /// ended, its time is over, or it says something that is unknown there. Turned on once more it
    /// has another id.
    No,
    /// It has not said so over the connection that is there now, there is none, or the only agent
    /// that this one is for is not known to be there yet. It says so once whoever sits there can
    /// read it.
    NotYet,
    /// Its Eileen does not know the bypass mode.
    TooOld,
}

/// One that is on here.
#[derive(Debug)]
struct On {
    mode: Mode,
    shows: Shows,
    /// Whether this run of that computer may have heard of it.
    said: bool,
}

/// Those that are on here for one other computer.
#[derive(Debug, Default)]
pub(super) struct Modes {
    /// At most [`MAX_BYPASSES`].
    on: BTreeMap<BypassId, On>,
    /// They are to be said, to that computer as it is connected now.
    due: bool,
    /// The ids in the newest request on its way.
    asked: Option<Vec<BypassId>>,
    /// Whether that computer surely has nothing any more that it was told.
    clear: bool,
    /// Whether [`Modes::shown`] may say something else than at the last [`Modes::turned`].
    turned: bool,
}

impl Modes {
    /// These are on from `now` on, and no others. An id that was there keeps what is known of it and
    /// gets no more time, and each other one must be new to `taken`, which has all that were ever on
    /// here.
    pub(super) fn set(&mut self, modes: Vec<Bypass>, taken: &mut Taken, now: Duration) {
        let before = std::mem::take(&mut self.on);
        for mode in modes.into_iter().take(MAX_BYPASSES) {
            let mode = Mode::begin(mode, now);
            let on = if let Some(on) = before.get(&mode.id) {
                let again = on.mode.again(mode).filter(|_| !on.mode.is_over(now));
                let shows = if again.is_some() { on.shows } else { Shows::No };
                On { mode: again.unwrap_or(mode), shows, said: on.said }
            } else {
                let shows = if taken.take(mode.id) { Shows::NotYet } else { Shows::No };
                On { mode, shows, said: false }
            };
            self.on.insert(mode.id, on);
        }
        self.due = true;
    }

    /// The connection was lost, or another is there, to the same run of that computer or not.
    pub(super) fn lost(&mut self, other_run: bool) {
        for on in self.on.values_mut() {
            let gone = on.shows == Shows::No || (other_run && on.said);
            on.turn(if gone { Shows::No } else { Shows::NotYet }, &mut self.turned);
        }
        self.asked = None;
        self.clear |= other_run;
        self.due = !self.clear || self.on.values().any(|on| on.shows != Shows::No);
    }

    /// What is to be said now, if anything is. Call [`Modes::says`] once it is on its way. `knows`
    /// says whether an agent is known to be there, or to have been.
    pub(super) fn next(&self, now: Duration, knows: impl Fn(AgentId) -> bool) -> Option<ModeNow> {
        let waits =
            |mode: &Mode| matches!(mode.covers, BypassCovers::One { agent } if !knows(agent));
        let named: Vec<_> = self
            .on
            .values()
            .filter(|on| on.shows != Shows::No && !on.mode.is_over(now) && !waits(&on.mode))
            .collect();
        // One that waited for its agent is all that can be left out of what was said since.
        let asked = self.asked.as_deref().unwrap_or_default();
        let is_new = |on: &&On| on.shows == Shows::NotYet && !asked.contains(&on.mode.id);
        let due = self.due || named.iter().any(is_new);
        due.then(|| ModeNow { bypass: named.iter().map(|on| on.mode.say(now)).collect() })
    }

    /// This is on its way.
    pub(super) fn says(&mut self, said: &ModeNow) {
        let ids: Vec<_> = said.bypass.iter().map(|one| one.id).collect();
        for id in &ids {
            if let Some(on) = self.on.get_mut(id) {
                on.said = true;
            }
        }
        self.clear &= ids.is_empty();
        (self.due, self.asked) = (false, Some(ids));
    }

    /// Takes that computer's answer to the newest request, which comes `now`; `None` when it is late.
    pub(super) fn answered(&mut self, answer: Option<Result<Body, Refusal>>, now: Duration) {
        let Some(asked) = self.asked.take() else { return };
        let mut old = false;
        let shown = match answer {
            Some(Ok(answer)) => {
                self.clear = asked.is_empty();
                read::<ModeNow>(answer).map(|shown| shown.bypass).unwrap_or_default()
            }
            Some(Err(refusal)) => {
                old = refusal.code == NOT_SUPPORTED;
                self.clear |= old;
                // It may go on showing what it was told before, which is over here now.
                self.due |= !old && !asked.is_empty();
                Vec::new()
            }
            None => {
                self.due = true;
                return;
            }
        };
        let shown: Vec<_> = shown.into_iter().map(|one| Mode::begin(one, now)).collect();
        for id in asked {
            let Some(on) = self.on.get_mut(&id).filter(|on| on.shows != Shows::No) else {
                continue;
            };
            let is = |one: &Mode| (one.id, one.covers) == (id, on.mode.covers) && !one.is_over(now);
            let yes = shown.iter().any(is);
            let no = if old { Shows::TooOld } else { Shows::No };
            // It cannot have been ended where nobody knew of it.
            on.said &= !old;
            on.turn(if yes { Shows::Yes } else { no }, &mut self.turned);
        }
    }

    /// That computer says that this one has ended there.
    pub(super) fn ended(&mut self, id: BypassId) {
        if let Some(on) = self.on.get_mut(&id) {
            on.turn(Shows::No, &mut self.turned);
        }
    }

    /// Whether that computer shows this one.
    pub(super) fn shown(&self, id: BypassId, now: Duration) -> Shows {
        let on = self.on.get(&id).filter(|on| !on.mode.is_over(now));
        on.map_or(Shows::No, |on| on.shows)
    }

    /// Whether [`Modes::shown`] may say something else than when this was asked last.
    pub(super) const fn turned(&mut self) -> bool {
        std::mem::replace(&mut self.turned, false)
    }

    /// Whether a yes by the mode for `agent` may go out now; `None` when it has to wait. `made` says
    /// that it went out before: then that computer may have taken it, and says what it did.
    pub(super) fn lets(&self, agent: AgentId, made: bool, now: Duration) -> Option<bool> {
        let covers =
            |id: &BypassId, on: &On| self.shown(*id, now) == Shows::Yes && on.mode.is_for(agent);
        if self.due {
            // What is said first may be that it is off.
            None
        } else if made || self.on.iter().any(|(id, on)| covers(id, on)) {
            Some(true)
        } else {
            self.asked.is_none().then_some(false)
        }
    }
}

impl On {
    fn turn(&mut self, shows: Shows, turned: &mut bool) {
        *turned |= self.shows != shows;
        self.shows = shows;
    }
}
