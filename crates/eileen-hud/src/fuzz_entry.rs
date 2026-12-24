//! The entry point of the `hud_line` fuzz target (BUILD.md section 4.7): HUD protocol lines. The
//! same bytes are read as a core-to-HUD state line and as a HUD-to-core input line, and a state
//! is drawn as the HUD process draws it. Its seed corpus under `fuzz/corpus/hud_line/` replays as
//! an ordinary test (`it::fuzz_corpus`). It returns `Err` naming the invariant an input broke and
//! never panics, because the HUD process links it.

use std::time::Duration;

use eileen_contracts::hud::HudInput;
use eileen_contracts::ids::WallTime;
use serde_json::Value;

use crate::draw::{Frame, Rect};
use crate::layout::Screen;
use crate::protocol::{
    LineError, MAX_JOBS, MAX_LINE_BYTES, MAX_SUGGESTIONS, PROTOCOL_VERSION, decode_input,
    decode_state, encode_input, encode_state,
};
use crate::session::{Click, MIN_SETTLE, Session, UNMUTE_SETTLE};
use crate::text::FixedWidth;

/// The monitors a state is drawn on: an ordinary one, a dense one to its left, and one too small
/// for the HUD at its full size.
const SCREENS: [Screen; 3] = [
    Screen { work_area: Rect { x: 0, y: 0, w: 1920, h: 1040 }, dpi_pct: 100 },
    Screen { work_area: Rect { x: -3840, y: -200, w: 3840, h: 2100 }, dpi_pct: 250 },
    Screen { work_area: Rect { x: 0, y: 0, w: 300, h: 200 }, dpi_pct: 100 },
];

/// One HUD protocol line, read both ways.
pub fn hud_line(data: &[u8]) -> Result<(), &'static str> {
    state_line_holds(data)?;
    input_line_holds(data)?;
    SCREENS.into_iter().try_for_each(|screen| frame_holds(data, screen))
}

/// A state the HUD accepts is drawn on the monitor and inside its two windows. No point of the
/// strip has two things to click, so one click never has two meanings, and a click on each control
/// sends that control's input once it has settled.
fn frame_holds(data: &[u8], screen: Screen) -> Result<(), &'static str> {
    let mut session = Session::new(screen, MIN_SETTLE, FixedWidth);
    if session.state_line(data, WallTime(1_765_000_000_000_000)).is_err() {
        return Ok(());
    }
    let mut at = Duration::ZERO;
    let mut drawn = None;
    session.draw(|frame| {
        drawn = Some(controls(frame, screen)?);
        Ok(at)
    })?;
    for (rect, input) in drawn.ok_or("an accepted state draws nothing")? {
        at += UNMUTE_SETTLE;
        let Click::Send(line) = session.click(rect.x, rect.y, true, at) else {
            return Err("a settled control does not take a click");
        };
        if decode_input(&line).map_or(true, |line| line.input != input) {
            return Err("a click does not send the control's input");
        }
    }
    Ok(())
}

/// The strip's controls, in a frame that keeps to its monitor and its windows.
fn controls(frame: &Frame, screen: Screen) -> Result<Vec<(Rect, HudInput)>, &'static str> {
    for window in [&frame.overlay, &frame.strip] {
        if !inside(&window.bounds, &screen.work_area) {
            return Err("a window reaches past the monitor's work area");
        }
        if !window.items.iter().all(|item| inside(item.rect(), &window.bounds)) {
            return Err("something is drawn outside its window");
        }
    }
    if frame.overlay.hits().next().is_some() {
        return Err("the click-through window has something to click");
    }
    let mut controls: Vec<(Rect, HudInput)> = Vec::new();
    for (rect, input) in frame.strip.hits() {
        if controls.iter().any(|(other, _)| overlap(rect, other)) {
            return Err("a point of the strip has two things to click");
        }
        controls.push((*rect, input.clone()));
    }
    Ok(controls)
}

/// Whether `inner` lies in `outer`, checked without the layout's own arithmetic.
fn inside(inner: &Rect, outer: &Rect) -> bool {
    let ([left, top, right, bottom], outer) = (edges(inner), edges(outer));
    left >= outer[0] && top >= outer[1] && right <= outer[2] && bottom <= outer[3]
}

/// Whether the two share a point.
fn overlap(a: &Rect, b: &Rect) -> bool {
    let ([left, top, right, bottom], b) = (edges(a), edges(b));
    left < b[2] && b[0] < right && top < b[3] && b[1] < bottom
}

/// The left, top, right and bottom edges.
fn edges(rect: &Rect) -> [i64; 4] {
    let (x, y) = (i64::from(rect.x), i64::from(rect.y));
    [x, y, x + i64::from(rect.w), y + i64::from(rect.h)]
}

/// An accepted state line kept every rule of the protocol module, and writes back to one line
/// that reads as the same state.
fn state_line_holds(data: &[u8]) -> Result<(), &'static str> {
    let Ok(state) = decode_state(data) else { return Ok(()) };
    accepted_body_holds(data)?;
    if state.jobs.len() > MAX_JOBS {
        return Err("a state with more jobs than the HUD draws was accepted");
    }
    if state.suggestions.len() > MAX_SUGGESTIONS {
        return Err("a state with more suggestions than the HUD draws was accepted");
    }
    match encode_state(&state) {
        // Writing may take more bytes than reading did, as it can for an input line.
        Err(LineError::TooLong { .. }) => Ok(()),
        Err(_) => Err("an accepted state could not be written"),
        Ok(line) => {
            written_line_holds(&line)?;
            if decode_state(&line).as_ref() == Ok(&state) {
                Ok(())
            } else {
                Err("a written state did not read back the same")
            }
        }
    }
}

/// An accepted input line kept every rule of the protocol module, and writes back to one line
/// that reads as the same input with the same `physical` flag.
fn input_line_holds(data: &[u8]) -> Result<(), &'static str> {
    let Ok(read) = decode_input(data) else { return Ok(()) };
    accepted_body_holds(data)?;
    if read.v != PROTOCOL_VERSION {
        return Err("an input line of another version was accepted");
    }
    match encode_input(&read.input, read.physical) {
        // Writing can take more bytes than reading did: `1e2` in a typed setting value is
        // written back as `100.0`.
        Err(LineError::TooLong { .. }) => Ok(()),
        Err(_) => Err("an accepted input could not be written"),
        Ok(line) => {
            written_line_holds(&line)?;
            if decode_input(&line).as_ref() == Ok(&read) {
                Ok(())
            } else {
                Err("a written input did not read back the same")
            }
        }
    }
}

/// The body of an accepted line is within the limit, holds no line break and carries
/// version 1. Checked here without the protocol module's own reader.
fn accepted_body_holds(data: &[u8]) -> Result<(), &'static str> {
    let body =
        data.strip_suffix(b"\n").map_or(data, |body| body.strip_suffix(b"\r").unwrap_or(body));
    if body.len() > MAX_LINE_BYTES {
        return Err("a line over the limit was accepted");
    }
    if body.contains(&b'\n') {
        return Err("a line holding a line break was accepted");
    }
    let version =
        serde_json::from_slice::<Value>(body).ok().and_then(|line| line.get("v")?.as_u64());
    if version != Some(u64::from(PROTOCOL_VERSION)) {
        return Err("a line without version 1 was accepted");
    }
    Ok(())
}

/// A written line is one line within the limit, ended by `\n`.
fn written_line_holds(line: &[u8]) -> Result<(), &'static str> {
    let Some(body) = line.strip_suffix(b"\n") else {
        return Err("a written line does not end with a line break");
    };
    if body.contains(&b'\n') {
        return Err("a written line holds a second line break");
    }
    if body.len() > MAX_LINE_BYTES {
        return Err("a written line is over the limit");
    }
    Ok(())
}
