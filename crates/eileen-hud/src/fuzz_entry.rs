//! The entry point of the `hud_line` fuzz target (BUILD.md section 4.7): HUD protocol lines. The
//! same bytes are read as a core-to-HUD state line and as a HUD-to-core input line. Its seed
//! corpus under `fuzz/corpus/hud_line/` replays as an ordinary test (`it::fuzz_corpus`). It
//! returns `Err` naming the invariant an input broke and never panics, because the HUD process
//! links it.

use serde_json::Value;

use crate::protocol::{
    LineError, MAX_JOBS, MAX_LINE_BYTES, MAX_SUGGESTIONS, PROTOCOL_VERSION, decode_input,
    decode_state, encode_input, encode_state,
};

/// One HUD protocol line, read both ways.
pub fn hud_line(data: &[u8]) -> Result<(), &'static str> {
    state_line_holds(data)?;
    input_line_holds(data)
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
