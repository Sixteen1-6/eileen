//! How loud the Mac is, for `eileen-platform`'s `SystemVolume`.

use std::time::Duration;

use eileen_platform::{PlatformError, SystemVolume, VolumeState};
use eileen_stdx::clock::system;

use crate::ffi::Output;
use crate::patience::Patience;

/// How long an output may take to show what was set. Wireless headphones hear of it by radio.
const SETTLED: Duration = Duration::from_millis(300);

/// The level and the mute of what this Mac's sound goes to.
///
/// They are the ones that the keyboard's keys change. An output can have neither, such as the speakers
/// of many a screen, and says so.
#[derive(Debug, Default)]
pub struct MacSystemVolume(());

impl MacSystemVolume {
    /// The volume of the Mac that this process runs on.
    #[must_use]
    pub const fn system() -> Self {
        Self(())
    }
}

impl SystemVolume for MacSystemVolume {
    fn get(&self) -> Result<VolumeState, PlatformError> {
        now(output()?)
    }

    fn set(&self, state: &VolumeState) -> Result<(), PlatformError> {
        let output = output()?;
        for step in steps(now(output)?, *state).into_iter().flatten() {
            match step {
                Step::Level(percent) => output.set_level(f32::from(percent) / 100.0)?,
                Step::Mute(_) if output.is_muted()?.is_none() => {
                    return Err(PlatformError::Unavailable { what: "a mute for this output" });
                }
                Step::Mute(muted) => output.set_muted(muted)?,
            }
        }
        let patience = Patience::until(system(), SETTLED);
        while now(output)? != *state && patience.rest() {}
        Ok(())
    }
}

fn output() -> Result<Output, PlatformError> {
    Output::current()?.ok_or(PlatformError::Unavailable { what: "an output for sound" })
}

/// How loud it is now. An output that cannot be muted is not.
fn now(output: Output) -> Result<VolumeState, PlatformError> {
    let level = output.level()?;
    let level = level.ok_or(PlatformError::Unavailable { what: "the volume of this output" })?;
    Ok(VolumeState { percent: percent(level), muted: output.is_muted()?.unwrap_or_default() })
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a share of the whole; the cast clamps, and takes a NaN to zero"
)]
fn percent(level: f32) -> u8 {
    (level * 100.0).round().clamp(0.0, 100.0) as u8
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Level(u8),
    Mute(bool),
}

/// What there is to set, in this order: it is silent before it gets louder, and has its level before
/// it sounds again.
fn steps(now: VolumeState, wanted: VolumeState) -> [Option<Step>; 2] {
    let level = (now.percent != wanted.percent).then_some(Step::Level(wanted.percent));
    let mute = (now.muted != wanted.muted).then_some(Step::Mute(wanted.muted));
    if wanted.muted { [mute, level] } else { [level, mute] }
}

#[cfg(test)]
mod tests {
    use eileen_platform::VolumeState;

    use super::Step::{Level, Mute};
    use super::{percent, steps};

    const fn at(percent: u8, muted: bool) -> VolumeState {
        VolumeState { percent, muted }
    }

    #[test]
    fn a_change_never_sounds_louder_on_its_way() {
        assert_eq!(steps(at(20, false), at(80, true)), [Some(Mute(true)), Some(Level(80))]);
        assert_eq!(steps(at(80, true), at(20, false)), [Some(Level(20)), Some(Mute(false))]);
        assert_eq!(steps(at(40, true), at(60, true)), [None, Some(Level(60))]);
        // The level is between two percents as often as not, and a mute leaves it there.
        assert_eq!(steps(at(40, false), at(40, true)), [Some(Mute(true)), None]);
        assert_eq!(steps(at(40, false), at(40, false)), [None, None]);
    }

    #[test]
    fn a_level_is_told_in_whole_percents() {
        let told = [0.0, 0.004, 0.437, 0.999, 1.0, 1.2, -0.5, f32::NAN].map(percent);
        assert_eq!(told, [0, 0, 44, 100, 100, 100, 0, 0]);
        for percents in 0..=100 {
            assert_eq!(percent(f32::from(percents) / 100.0), percents);
        }
    }
}
