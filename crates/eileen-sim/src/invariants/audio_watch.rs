//! Invariants 2, 3 and 9's mute and microphone parts as the world checks them after every
//! step: the watches of [`super::audio`] and [`super::heard`] fed each record as it comes, with no
//! trace kept.

use super::Violation;
use super::audio::{AudioEvent, BargeInWatch, MuteWatch};
use super::heard::HeardWatch;

/// Invariants 2, 3 and 9's mute and microphone parts as the world follows the running core's
/// audio path: every input, effect and playback callback, one record at a time, so a seeded run
/// keeps no trace. The first record that breaks one is kept for the step that reports it.
#[derive(Debug, Default)]
pub(crate) struct AudioWatch {
    barge: BargeInWatch,
    heard: HeardWatch,
    mute: MuteWatch,
    broken: Option<Violation>,
}

impl AudioWatch {
    /// Follows one record at `at_ms`, in invariant order; after a break it follows no more.
    pub(crate) fn follow(&mut self, at_ms: u64, event: &AudioEvent) {
        if self.broken.is_some() {
            return;
        }
        let result = self
            .barge
            .see(at_ms, event)
            .and_then(|()| self.heard.see(event))
            .and_then(|()| self.mute.see(at_ms, event));
        self.broken = result.err();
    }

    /// The first record that broke one of the invariants `numbers` names.
    pub(crate) fn broke(&self, numbers: &[u8]) -> Result<(), Violation> {
        match &self.broken {
            Some(broken) if numbers.contains(&broken.number) => Err(broken.clone()),
            Some(_) | None => Ok(()),
        }
    }

    /// The first record that broke one, whichever.
    pub(crate) const fn broken(&self) -> Option<&Violation> {
        self.broken.as_ref()
    }

    /// The core restarted at `now_ms` from a snapshot that holds `muted` and the mute's number
    /// `epoch`. The utterance on the floor and what the old core owed its next brain turn went
    /// with it.
    pub(crate) fn core_restarted(&mut self, now_ms: u64, muted: bool, epoch: u64) {
        self.barge = BargeInWatch::default();
        self.heard = HeardWatch::default();
        self.mute.core_restarted(now_ms, muted, epoch);
    }
}
