//! Which speech counts as said to Eileen (BUILD.md sections 2.8 and 3.3.11).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::schema::Registry;

/// The conversation window and the addressee score.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ConversationConfig {
    /// How long the window stays open after Eileen's last turn, seconds.
    pub window_s: u16,
    /// How long an unnamed follow-up counts, seconds.
    pub follow_up_s: u16,
    /// Score unnamed speech when the user is alone.
    pub alone_scoring: bool,
    /// The points an unnamed utterance needs to be addressed.
    pub addressee_min_points: u8,
    /// How far under the reference level a turn may be, dB.
    pub level_margin_db: u8,
    /// Who hears what is said in quiet without the name.
    pub unnamed: UnnamedSpeech,
}

/// Who hears what is said without the name while nothing else plays and no call is on, beyond
/// commands, replies and follow-ups (decision D113).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UnnamedSpeech {
    /// A small model on this computer decides first; what may be for Eileen goes to the brain.
    #[default]
    Judge,
    /// The brain hears all of it, which uses more of the plan.
    Brain,
    /// Nobody: without the name only commands, replies, follow-ups and what the local score takes for
    /// a request count.
    Window,
}

impl Default for ConversationConfig {
    fn default() -> Self {
        Self {
            window_s: 45,
            follow_up_s: 8,
            alone_scoring: true,
            addressee_min_points: 2,
            level_margin_db: 6,
            unnamed: UnnamedSpeech::Judge,
        }
    }
}

pub(super) fn register(r: &mut Registry) {
    r.add::<ConversationConfig>();
    r.add::<UnnamedSpeech>();
}
