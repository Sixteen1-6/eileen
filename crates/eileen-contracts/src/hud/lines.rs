//! The lines on the two pipes between the core and the HUD (BUILD.md section 3.3.6): core to HUD
//! `{"v":1,"seq":1234,"state":{...}}` ([`HudStateLine`]); HUD to core
//! `{"v":1,"input":{...},"physical":true}` ([`HudInputLine`]), and `{"v":1,"took":1234}` once it
//! shows that state ([`HudTookLine`]). The core's side reads both of the HUD's kinds as a
//! [`HudLine`]. A line has [`MAX_LINE_BYTES`] at most.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{HudInput, HudState};
use crate::schema::Registry;

/// The protocol version both line kinds carry.
pub const PROTOCOL_VERSION: u16 = 1;

/// The longest line either side may send, 64 KiB.
pub const MAX_LINE_BYTES: usize = 64 * 1024;

/// One core-to-HUD line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HudStateLine {
    /// The protocol version, [`PROTOCOL_VERSION`].
    pub v: u16,
    /// The number of the effect that carried the state (`Envelope::seq`), with which the HUD
    /// answers once it shows the state. A line without one gets no answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    /// The full state.
    pub state: HudState,
}

/// Any HUD-to-core line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum HudLine {
    /// The HUD shows a state.
    Took(HudTookLine),
    /// The user clicked or typed, or the pages turn another way.
    Input(HudInputLine),
}

/// The HUD's answer to a state line with a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HudTookLine {
    /// The protocol version, [`PROTOCOL_VERSION`].
    pub v: u16,
    /// The [`HudStateLine::seq`] of the state that the HUD shows now, as far as it can show it:
    /// the last one, of several that came at once. Everything else that the HUD has to say about
    /// that state came before.
    pub took: u64,
}

/// One HUD-to-core line with an input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct HudInputLine {
    /// The protocol version, [`PROTOCOL_VERSION`].
    pub v: u16,
    /// What was clicked or typed, or which ways the pages turn.
    pub input: HudInput,
    /// Whether the click passed the check of BUILD.md section 2.9 for the user's own hand. Always
    /// false on Linux and, for now, on macOS.
    pub physical: bool,
}

pub(super) fn register(r: &mut Registry) {
    r.add::<HudStateLine>();
    r.add::<HudLine>();
    r.add::<HudTookLine>();
    r.add::<HudInputLine>();
}
