//! `desktop_volume`: how loud the computer is.
//!
//! - **The answer is read back.** An output can have a fixed level, or move in steps of its own.
//! - **A muted computer sounds again only when the user has asked for that,** themselves or in a
//!   recipe: by unmuting it, or with a step up, as with the key for it. A level that is set leaves it
//!   silent, and the answer says that it is muted. So what a change did can be taken back without a
//!   sound, too.
//! - **One change after the other.** Two steps at the same time would start from the same level, and
//!   one of them would be lost. So a change waits for the one before it, but only while that is busy
//!   with the volume itself.

use std::time::Duration;

use eileen_contracts::tools::desktop::{
    DesktopVolume, VolumeAction, VolumeGetOutput, VolumeMuteOutput, VolumeSetOutput,
    VolumeStepOutput,
};
use eileen_platform::VolumeState;
use serde_json::json;
use tokio::runtime::Handle;
use tokio::time::timeout;

use super::consent::Asker;
use super::{Failure, NOTHING, Reply, Shared, unsure, words};

/// The loudest there is, in percent.
const LOUDEST: u8 = 100;

/// How long a change waits for the one before it. Each takes moments, unless the system hangs, and
/// then waiting longer helps nobody.
const TURN: Duration = Duration::from_millis(400);

impl Shared {
    pub(super) fn volume(&self, call: DesktopVolume, by: &Asker) -> Result<Reply, Failure> {
        let DesktopVolume { action } = call;
        if action == VolumeAction::Get {
            let now = told(self.volume.get()?);
            return Reply::new(words::volume(now, false), &now, NOTHING);
        }
        // The system can take a while to answer this, so it comes before the turn and the look.
        self.may_change_the_volume(by)?;
        let turn = timeout(TURN, self.volume_turn.lock());
        let _turn = Handle::current().block_on(turn).map_err(|_elapsed| Failure::Slow)?;
        let before = self.volume.get()?;
        let wanted = wanted(action, before, by.may_unmute())?;
        let mut now = before;
        if wanted != before {
            by.begin()?;
            self.volume.set(&wanted).map_err(unsure)?;
            let after = self.volume.get();
            now = after.map_err(|error| Failure::Unsure(error.to_string()))?;
            if now == before {
                return Err(Failure::SameVolume);
            }
        }
        let (previous, current) = (told(before), told(now));
        let text = words::volume(current, now == before);
        let reply = match action {
            VolumeAction::Step { .. } => {
                Reply::new(text, &VolumeStepOutput { current, previous }, NOTHING)
            }
            VolumeAction::Mute(_) => {
                Reply::new(text, &VolumeMuteOutput { current, previous }, NOTHING)
            }
            VolumeAction::Set { .. } | VolumeAction::Get => {
                Reply::new(text, &VolumeSetOutput { current, previous }, NOTHING)
            }
        };
        Ok(reply?.checked("volume_read_back", json!(current)))
    }
}

/// What the volume is to be after this.
fn wanted(
    action: VolumeAction,
    before: VolumeState,
    may_unmute: bool,
) -> Result<VolumeState, Failure> {
    Ok(match action {
        VolumeAction::Get => before,
        VolumeAction::Set { pct } if pct > LOUDEST => return Err(Failure::TooLoud(pct)),
        VolumeAction::Set { pct } => VolumeState { percent: pct, ..before },
        VolumeAction::Step { delta_pct } => {
            let percent = before.percent.saturating_add_signed(delta_pct).min(LOUDEST);
            VolumeState { percent, muted: before.muted && !(may_unmute && delta_pct > 0) }
        }
        VolumeAction::Mute(false) if before.muted && !may_unmute => return Err(Failure::Muted),
        VolumeAction::Mute(muted) => VolumeState { muted, ..before },
    })
}

const fn told(state: VolumeState) -> VolumeGetOutput {
    VolumeGetOutput { percent: state.percent, muted: state.muted }
}
