//! The HUD's process in the world: in a run whose core has a HUD it is started with the core,
//! loads, beats, and comes back after a crash or a hang, which a test or a fault makes.

use eileen_contracts::connectors::{SidecarCmd, SidecarEvent, SidecarId};
use eileen_contracts::hud::HudState;

use super::World;
use crate::invariants::ChildEvent;
use crate::parts::{Child, Process};

impl World {
    /// The HUD's process.
    #[must_use]
    pub const fn hud_process(&self) -> &Child {
        &self.hud_process
    }

    /// What the HUD shows the user now: the state the core sent last, while the process is up. A
    /// hung one shows its last picture too, but no click on it comes through.
    #[must_use]
    pub const fn hud_shown(&self) -> Option<&HudState> {
        match self.hud_process.process() {
            Process::Up => self.hud.as_ref(),
            Process::Off | Process::Loading | Process::Hung | Process::Dead => None,
        }
    }

    /// The HUD's process hangs: it sends nothing more until the core has it killed.
    pub fn hang_hud(&mut self) {
        let event = match self.hud_process.process() {
            Process::Up => ChildEvent::Hung,
            Process::Loading => ChildEvent::Stuck,
            Process::Off | Process::Hung | Process::Dead => return,
        };
        self.hud_process.hang(&mut self.due);
        self.child(SidecarId::Hud, event);
    }

    /// The HUD's process crashes: the supervisor reports its exit now.
    pub fn crash_hud(&mut self) {
        self.hud_process.crash(self.now_ms, &mut self.due);
    }

    /// Makes every later load of the HUD's process never send `Ready` (`true`), or finish again
    /// (`false`).
    pub const fn stick_hud_loads(&mut self, stuck: bool) {
        self.hud_process.stick_loads(stuck);
    }

    /// The process sent `event`, which reaches the core in this step; at a heartbeat a fault may
    /// end it.
    pub(super) fn hud_event(&mut self, event: &SidecarEvent) {
        self.hud_process.delivered(self.now_ms, event, &mut self.due);
        if matches!(event, SidecarEvent::Heartbeat) && self.hud_process.process() == Process::Up {
            if fault!(self, "sim.hud.crash") {
                self.crash_hud();
            } else if fault!(self, "sim.hud.hang") {
                self.hang_hud();
            } else if fault!(self, "sim.hud.slow_load") {
                self.hud_process.slow_next_load();
                self.crash_hud();
            }
        }
    }

    /// The supervisor carries out the core's command for the process.
    pub(super) fn hud_command(&mut self, cmd: SidecarCmd) {
        if cmd != SidecarCmd::HangDumpThenKill && self.hud_process.loads_stuck() {
            self.child(SidecarId::Hud, ChildEvent::Stuck);
        }
        self.hud_process.sidecar(self.now_ms, cmd, &mut self.due);
    }

    /// The core that started the process is gone, and the process with it.
    pub(super) fn hud_gone(&mut self) {
        if matches!(self.hud_process.process(), Process::Loading | Process::Up | Process::Hung) {
            self.child(SidecarId::Hud, ChildEvent::Down);
        }
        self.hud_process.core_gone(&mut self.due);
    }
}
