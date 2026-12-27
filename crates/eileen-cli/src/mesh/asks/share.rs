//! How much of the terminal one computer can fill while nobody types. A computer can want more and
//! more, take each of it back, and invent an agent for each. Without a bound that would push the
//! request that stands off the screen, take the place of the other computers' requests, and ring
//! all night.
//!
//! Each computer has its own share, so none of them loses anything by what another one does. Any
//! line that somebody types gives each of them a new one, since that person has seen the rest. What
//! goes on afterwards is not lost with a line that had no room: that an agent's questions stopped is
//! told then ([`Asks::tells_of_stopped`]), and what waits rings once before.

use std::mem;

use eileen_mesh::agents::MAX_RUNNING;
use eileen_mesh::node::MachineId;
use eileen_mesh::serve::Request;

use super::visible::name;
use super::{Ask, Asks, Gone, Out, Stage};

/// The most requests of one computer that wait for the person at once. Its agents can have as many
/// where each of those that can run there waits for one.
pub(super) const MAX_WAITING: usize = MAX_RUNNING;
/// The most lines about what one computer wants and the person is not asked about.
pub(super) const MAX_REMARKS: u32 = 8;
/// After so many requests of one computer that stood here and left without anybody typing, its next
/// one waits until somebody does.
pub(super) const MAX_LEFT: u32 = 8;

/// What one computer had of the terminal since somebody typed.
#[derive(Debug, Default)]
pub(super) struct Share {
    /// The lines about what the person is not asked about.
    remarks: u32,
    /// How many of its requests stood here and left by themselves.
    left: u32,
    /// Whether the person was told that it wants more than they are asked about at once.
    crowd: bool,
    /// Whether the bell rang for one that waits until somebody types.
    rang: bool,
}

impl Asks {
    /// Whether the requests of this computer wait until somebody types.
    pub(super) fn rests(&self, machine: &MachineId) -> bool {
        self.shares.get(machine).is_some_and(|share| share.left >= MAX_LEFT)
    }

    /// Whether so many requests of this computer wait for the person that one more is too many.
    pub(super) fn is_crowded(&self, machine: &MachineId) -> bool {
        let waits = |ask: &&Ask| {
            ask.request.machine == *machine && (ask.stage == Stage::Waits || ask.stands())
        };
        self.open.iter().filter(waits).count() >= MAX_WAITING
    }

    /// Rings once for each computer whose requests wait until somebody types, where nothing else is
    /// to be shown. A line says already what to do.
    pub(super) fn rings_at_rest(&mut self, out: &mut impl Out) {
        let mut rings = false;
        for ask in self.open.iter().filter(|ask| ask.stage == Stage::Waits) {
            let share = self.shares.get_mut(&ask.request.machine);
            rings |= share.is_some_and(|share| !mem::replace(&mut share.rang, true));
        }
        if rings {
            out.ring();
        }
    }

    /// Says `line`, which is about something that the agent of `request` did by itself, if its
    /// computer has room for one more, and gives whether it has.
    pub(super) fn remarks(&mut self, request: &Request, line: &str, out: &mut impl Out) -> bool {
        let share = self.shares.entry(request.machine.clone()).or_default();
        share.remarks = share.remarks.saturating_add(1);
        if share.remarks > MAX_REMARKS {
            return false;
        }
        let is_last = share.remarks == MAX_REMARKS;
        self.say(line, out);
        if is_last {
            let computer = name(&request.computer);
            let line = format!(
                "Eileen says no more of this kind about {computer} until you press Enter, so that \
                 it cannot fill this window."
            );
            self.say(&line, out);
        }
        true
    }

    /// Tells the person once that a computer wants more than they are asked about at once.
    pub(super) fn tells_of_crowd(&mut self, request: &Request, out: &mut impl Out) {
        let share = self.shares.entry(request.machine.clone()).or_default();
        if !mem::replace(&mut share.crowd, true) {
            let line = format!(
                "{MAX_WAITING} requests from {} wait for you, so any more of them are told no.",
                name(&request.computer)
            );
            self.say(&line, out);
        }
    }

    /// `ask` left without an answer. Where the person could have given it one, their next answer may
    /// have been meant for it.
    pub(super) fn leaves(&mut self, ask: &Ask, out: &mut impl Out) {
        if !ask.stands() && !self.mode.hides(&ask.key) {
            return;
        }
        self.gone = Some(Gone::Request);
        let share = self.shares.entry(ask.request.machine.clone()).or_default();
        share.left = share.left.saturating_add(1);
        if share.left == MAX_LEFT {
            let line = format!(
                "{MAX_LEFT} requests from {} have come and gone while nobody typed here. Press \
                 Enter to be shown its next ones.",
                name(&ask.request.computer)
            );
            self.say(&line, out);
        }
    }
}
