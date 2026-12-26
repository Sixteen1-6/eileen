//! A core restart in the world (invariant 12): the core is built again from a snapshot, and
//! every child of the old core goes with it, as the supervisor's kill-on-close Job Objects have
//! them.

use eileen_contracts::connectors::SidecarId;
use eileen_contracts::core_io::{ActivityEvent, Input};
use eileen_contracts::record::CoreSnapshotV1;
use eileen_core::Core;
use eileen_stdx::rng::CoreRng;

use super::{World, ports};
use crate::invariants::ChildEvent;
use crate::parts::{Device, Process};

/// What the PC is doing, as the world last delivered it, which the runtime tells a new core.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Facts {
    /// Other audio is playing.
    pub(super) other_audio: bool,
    /// Another app uses the microphone.
    pub(super) mic_elsewhere: bool,
}

impl World {
    /// The running core's snapshot, as the runtime would checkpoint it now.
    #[must_use]
    pub fn snapshot(&self) -> CoreSnapshotV1 {
        self.core.snapshot()
    }

    /// The core restarts from its snapshot taken now (invariant 12). The next input the core
    /// takes is the new core's first. When the snapshot holds a mute, step the new core at
    /// once: the new device captures until that first step turns capture off, and invariant 9
    /// judges every callback before it.
    pub fn restart_core(&mut self) {
        let snapshot = self.core.snapshot();
        self.restart_core_from(snapshot);
    }

    /// The core restarts from `snapshot`, which a test may have taken earlier. Every child of the
    /// old core goes with it, as its kill-on-close Job Object has them: the speech process, the
    /// HUD's, the brain's processes and every worker session, with everything they had not sent,
    /// the playback device's utterances and the core's timers. The new core's random numbers start
    /// again from the seed, so only the snapshot keeps its IDs apart from the old core's. The
    /// runtime starts a fresh primary brain for it and tells it what the PC is doing now, and the
    /// next input the core takes is its first. Invariant 9's call watch keeps whether the
    /// microphone is taken and forgets the turns the old core heard; its mute watch takes the
    /// snapshot's mute and the new device's capture, the watches of 2 and 3 forget the old core's
    /// utterance, invariant 11's forgets the old core's answers and turns, and invariant 19's the
    /// question it waited for, which goes with its brain. Invariant 20's keeps which turns the brain
    /// must never get.
    pub fn restart_core_from(&mut self, snapshot: CoreSnapshotV1) {
        let muted = snapshot.muted;
        // The core's own counter (`eileen_core`'s `mute` module), absent from older snapshots.
        let epoch = snapshot.counters.get("mute_epoch").copied().unwrap_or(0);
        self.core = Core::new(self.config.clone(), ports(self.resolver.clone()), Some(snapshot));
        // The core's stream from its start, as `build` takes it: the seed's, one jump on.
        let mut core_rng = CoreRng::from_seed(self.seed);
        core_rng.jump();
        self.core_rng = core_rng;
        self.timers.clear();
        self.due.drop_where(|input| !matches!(input, Input::Activity(_)));
        if matches!(self.speech.process(), Process::Loading | Process::Up | Process::Hung) {
            self.child(SidecarId::Speech, ChildEvent::Down);
        }
        self.speech.core_gone(&mut self.due);
        self.hud_gone();
        self.device = Device::new();
        self.speech_queue.clear();
        self.brain.core_gone(self.now_ms, &mut self.due);
        self.brain_life.core_restarted();
        self.sessions.clear();
        self.hud = None;
        self.rows.restart();
        self.core_restarts = self.core_restarts.saturating_add(1);
        self.core_events_from = self.published.len();
        self.sound.core_restarted(self.now_ms, muted, epoch);
        self.calls.core_restarted();
        self.speeds.core_restarted(muted);
        self.questions.core_restarted();
        self.credits.core_restarted(self.wall());
        self.unnamed.core_restarted(muted);
        if self.facts.other_audio {
            let playing = Input::Activity(ActivityEvent::OtherAudio { playing: true });
            self.due.schedule(self.now_ms, playing);
        }
        if self.facts.mic_elsewhere {
            let taken = Input::Activity(ActivityEvent::MicInUseElsewhere(true));
            self.due.schedule(self.now_ms, taken);
        }
    }
}
