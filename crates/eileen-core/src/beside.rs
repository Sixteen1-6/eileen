//! Other audio that plays beside the user, a video or music (BUILD.md section 2.8, rules 3 and 4):
//! its words can come through the microphone too, so while it plays the conversation window is
//! suspended. A turn is for Eileen then by her name, by what was just said to her by name, or by a
//! command that is small and easy to take back. No voice says yes to anything then.
//!
//! A turn counts as heard beside it when any of it was, though a video may end before the turn does,
//! and when the speech ring may replay the video.

use eileen_contracts::ids::TurnId;
use eileen_contracts::intent::{CoreCommand, Resolution, ToolSource};

use crate::{Core, Cx};

/// The tools behind the grammar's words for what plays: "pause", "next", "go to 3:20", "louder".
const MEDIA: [&str; 2] = ["apps_media", "desktop_volume"];

/// What the core knows of other audio.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Beside {
    playing: bool,
    /// The last turn that was heard while it played.
    turn: Option<TurnId>,
    /// The speech ring may still replay some of it, under new turn IDs.
    in_ring: bool,
}

impl Beside {
    /// Other audio started or ended, while the user was speaking the turn `hearing`.
    fn set(&mut self, playing: bool, hearing: Option<TurnId>) {
        self.playing = playing;
        if playing {
            self.turn = hearing.or(self.turn);
            self.in_ring = true;
        }
    }

    /// Whether it plays now.
    pub(crate) const fn playing(&self) -> bool {
        self.playing
    }

    /// The user starts to speak, or goes on, as `turn`, `replayed` from the ring or live.
    pub(crate) const fn hears(&mut self, turn: TurnId, replayed: bool) {
        if self.playing || (replayed && self.in_ring) {
            self.turn = Some(turn);
        }
    }

    /// `turn` ended. The ring replays in the order it was filled, so after a turn heard in quiet
    /// nothing of what played before is still to come.
    pub(crate) fn ended(&mut self, turn: TurnId) {
        self.in_ring &= self.during(turn);
    }

    /// Whether any of `turn`, which is being heard or has just ended, was heard while it played.
    pub(crate) fn during(&self, turn: TurnId) -> bool {
        self.playing || self.turn == Some(turn)
    }
}

impl Core {
    /// Other audio started or ended.
    pub(crate) fn other_audio(&mut self, cx: &mut Cx<'_>, playing: bool) {
        self.beside.set(playing, self.turns.hearing());
        if playing {
            self.held_beside(cx);
        } else {
            self.answers_can_count(cx);
        }
    }
}

/// Whether `resolution` is a command that needs no name while other audio plays: stop, mute, cancel,
/// undo, and the ones for what is playing. A video that says one of them does little harm,
/// and nobody should have to call Eileen first to have her be quiet.
pub(crate) fn needs_no_name(resolution: &Resolution) -> bool {
    match resolution {
        Resolution::Command { command, .. } => matches!(
            command,
            CoreCommand::Stop | CoreCommand::Mute | CoreCommand::Cancel { .. } | CoreCommand::Undo
        ),
        Resolution::Tool { tool, source, .. } => {
            *source == ToolSource::Grammar && MEDIA.contains(&tool.as_str())
        }
        Resolution::Skill { .. }
        | Resolution::Ambiguous { .. }
        | Resolution::Hints(_)
        | Resolution::Brain { .. } => false,
    }
}

#[cfg(test)]
mod tests {
    use eileen_contracts::ids::ToolName;
    use eileen_contracts::intent::{CoreCommand, Resolution, SlotValues, ToolSource};
    use serde_json::json;

    use super::needs_no_name;

    fn tool(name: &str, source: ToolSource) -> Resolution {
        Resolution::Tool { tool: ToolName::new(name).unwrap(), args: json!({}), source }
    }

    #[test]
    fn only_what_does_little_harm_needs_no_name() {
        for name in ["apps_media", "desktop_volume"] {
            assert!(needs_no_name(&tool(name, ToolSource::Grammar)), "{name}");
            for learned in [ToolSource::ConfirmedPhrasing, ToolSource::ExactRepeat] {
                assert!(!needs_no_name(&tool(name, learned)), "{name}: no built-in command");
            }
        }
        for name in ["apps_open_url", "desktop_launch_app"] {
            assert!(!needs_no_name(&tool(name, ToolSource::Grammar)), "{name}");
        }
        let command =
            |command| needs_no_name(&Resolution::Command { command, slots: SlotValues::new() });
        assert!(command(CoreCommand::Undo) && command(CoreCommand::Cancel { job: None }));
        assert!(!command(CoreCommand::Unmute) && !command(CoreCommand::PauseAgents));
        assert!(!command(CoreCommand::GoOn), "\"continue\" is a word of many a video");
        assert!(!needs_no_name(&Resolution::Brain { depth: None, addressee_unsure: false }));
    }
}
