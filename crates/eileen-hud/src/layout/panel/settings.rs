//! The common settings panel (BUILD.md section 1, E14: "the common settings as clickable
//! controls; every change goes through the same flow and can be undone"): the HUD's size,
//! opacity and corner, and whether it shows what was heard. The values come from
//! `HudState.layout`. Each setting is a set of choices, and each choice sends `SetSetting` with
//! the key and its own value, so one click reaches it: the panel moves and changes size with the
//! HUD, and a button that went one step at a time would leave the pointer behind with each click.
//! Voice reaches every value between.

use eileen_contracts::hud::{Corner, HudInput, HudLayout};
use eileen_contracts::ids::Personal;
use serde_json::Value;

use super::{Block, Choice, Ctx, GAP, Panel, Tone, setting_height};
use crate::layout::{ASKING_OPACITY, OPACITY_RANGE, SCALE_RANGE};

/// The sizes to choose from, in percent.
const SCALES: [u16; 5] = [75, 100, 125, 150, 200];
/// The opacities to choose from, in percent.
const OPACITIES: [u8; 5] = [30, 50, 70, 90, 100];
/// The corners, in the places they have on the screen.
const CORNERS: [Corner; 4] =
    [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight];

/// The least height of the panel, with its row of sizes: a click on a size can leave less room, and
/// only another one takes it back.
pub(super) const LEAST: u32 = super::LEAST + GAP + setting_height(1);

/// The other sizes on offer, for a strip without room for them at `scale_pct`: the next smaller
/// one first, and the larger ones last. On a low screen a larger one can have the room where the
/// smaller ones have not, because the first run's row does not fit beside the panel there.
pub(in crate::layout) fn sizes_instead_of(scale_pct: u16) -> impl Iterator<Item = u16> {
    let smaller = SCALES.into_iter().rev().filter(move |pct| *pct < scale_pct);
    smaller.chain(SCALES.into_iter().filter(move |pct| *pct > scale_pct))
}

/// The panel for `layout`. The size comes first: at a large one the work area can be too short for
/// the whole panel, which is then cut from the end, and the way back to a smaller size has to stay.
/// When the strip has no room even for that, the HUD is drawn at another size while the panel is
/// open, and the caption says that the one now waits for room.
pub(super) fn panel(layout: HudLayout, ctx: Ctx<'_>) -> Panel {
    let scale = layout.scale_pct.clamp(SCALE_RANGE.0, SCALE_RANGE.1);
    let opacity = layout.opacity_pct.clamp(OPACITY_RANGE.0, OPACITY_RANGE.1);
    let waits = if ctx.scale.fitted { ", once there is room" } else { "" };
    let mut blocks = vec![
        choices(
            format!("Size: {scale} percent{waits}"),
            "hud.scale_pct",
            5,
            SCALES.map(|pct| (format!("{pct}%"), Value::from(pct), pct == scale)),
        ),
        choices(
            format!("Opacity: {opacity} percent"),
            "hud.opacity_pct",
            5,
            OPACITIES.map(|pct| (format!("{pct}%"), Value::from(pct), pct == opacity)),
        ),
    ];
    // This panel too stays readable, so a click on a faint opacity shows only once it is closed.
    // The line is there at every opacity, or a click on one would move the others.
    let note = if layout.high_contrast {
        "High contrast keeps the HUD fully opaque.".to_owned()
    } else {
        format!("Questions and panels show at {ASKING_OPACITY} percent or more, to stay readable.")
    };
    blocks.push(Block::line(&note, Tone::Dim, 2, ctx));
    blocks.push(choices(
        "Where the HUD sits".to_owned(),
        "hud.corner",
        2,
        CORNERS.map(|corner| {
            let (label, value) = named(corner);
            (label.to_owned(), Value::from(value), corner == layout.corner)
        }),
    ));
    blocks.push(choices(
        "What I hear".to_owned(),
        "hud.show_transcript",
        2,
        [("Shown", true), ("Hidden", false)].map(|(label, shown)| {
            (label.to_owned(), Value::from(shown), shown == layout.show_transcript)
        }),
    ));
    let undo = "Each change applies at once. Say \"undo that\" to go back.";
    blocks.push(Block::line(undo, Tone::Dim, 2, ctx));
    Panel { title: "Settings".to_owned(), blocks }
}

/// The setting `key`: its caption, then its choices as label, value and whether that is the value
/// now.
fn choices<const N: usize>(
    caption: String,
    key: &str,
    columns: u32,
    of: [(String, Value, bool); N],
) -> Block {
    let choice = |(label, value, now)| {
        let input = HudInput::SetSetting { key: key.to_owned(), value: Personal::new(value) };
        Choice { label, input, now }
    };
    Block::Setting { caption, choices: of.map(choice).into(), columns }
}

/// A corner as the panel names it and as `hud.corner` spells it.
const fn named(corner: Corner) -> (&'static str, &'static str) {
    match corner {
        Corner::TopLeft => ("Top left", "top_left"),
        Corner::TopRight => ("Top right", "top_right"),
        Corner::BottomLeft => ("Bottom left", "bottom_left"),
        Corner::BottomRight => ("Bottom right", "bottom_right"),
    }
}
