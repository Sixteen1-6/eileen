//! The entry point of the `stub_script` fuzz target, which this crate owns: section 3.3.16 asks
//! a fuzz target of every parser of its formats, and the stub parses two, a script
//! (`StubScriptLine` lines) and the stdin lines a driver writes to it. The seed corpus under
//! `fuzz/corpus/stub_script/` replays through this function as an ordinary test
//! (`it::fuzz_corpus`). It returns `Ok` for every input that keeps the invariants it guards and
//! `Err` naming the broken one; it never panics.

use std::io::Cursor;
use std::sync::mpsc;

use eileen_contracts::record::StubScriptLine;
use serde_json::Value;

use crate::play::{self, Input, MAX_REQUEST_ID_BYTES};
use crate::script::{ScriptError, load};

/// The bytes as a script and as stdin. As a script (lossy UTF-8): `load` never panics; a
/// loaded line plays as one stdout line; an event's kept text is the value it loaded as; a
/// crash code fits an exit code; and every line serialises and loads again to the same line.
/// As stdin: the reader classifies every line without panicking, stops at the first broken
/// one, and a control request it passes on carries a `request_id` of 1 to 128 bytes.
pub fn stub_script(data: &[u8]) -> Result<(), &'static str> {
    script_holds(&String::from_utf8_lossy(data))?;
    stdin_holds(data)
}

fn script_holds(text: &str) -> Result<(), &'static str> {
    let script = match load(text) {
        Ok(script) => script,
        Err(ScriptError::EventText { .. }) => return Err("an event's json text was not found"),
        Err(
            ScriptError::Parse { .. }
            | ScriptError::CrashCode { .. }
            | ScriptError::LineBreak { .. },
        ) => return Ok(()),
    };
    for (_, step, event) in script.steps() {
        match (step, event) {
            (StubScriptLine::Event { json }, Some(text)) => {
                if text.contains(['\n', '\r']) {
                    return Err("an event would write a line break");
                }
                if serde_json::from_str::<Value>(text).ok().as_ref() != Some(json) {
                    return Err("an event's kept text is not the value it loaded as");
                }
            }
            (StubScriptLine::Event { .. }, None) => return Err("an event's text was not kept"),
            (StubScriptLine::Malformed { bytes }, _) if bytes.contains(['\n', '\r']) => {
                return Err("malformed bytes would write a line break");
            }
            (StubScriptLine::Crash { code }, _) if u8::try_from(*code).is_err() => {
                return Err("a crash code outside 0 to 255 loaded");
            }
            _ => {}
        }
        let printed =
            serde_json::to_string(step).map_err(|_| "a loaded line does not serialise")?;
        round_trips(step, &printed)?;
    }
    Ok(())
}

/// Parsing `printed` must recover exactly one line with the same value as `step`.
fn round_trips(step: &StubScriptLine, printed: &str) -> Result<(), &'static str> {
    let again = load(printed).map_err(|_| "a serialised line does not load again")?;
    let [(_, again)] = again.lines() else {
        return Err("a serialised line loads as more or fewer than one line");
    };
    let (Ok(before), Ok(after)) = (serde_json::to_value(step), serde_json::to_value(again)) else {
        return Err("a loaded line does not serialise to a value");
    };
    if before == after { Ok(()) } else { Err("a line changed through a round trip") }
}

fn stdin_holds(data: &[u8]) -> Result<(), &'static str> {
    let lines = data.split(|byte| *byte == b'\n').count();
    // Room for every line, so the reader never waits for a player.
    let (queue, input) = mpsc::sync_channel(lines);
    play::read_input(Cursor::new(data), &queue);
    drop(queue);
    let read: Vec<Input> = input.iter().collect();
    for (index, one) in read.iter().enumerate() {
        match one {
            Input::Control { request_id, .. }
                if request_id.is_empty() || request_id.len() > MAX_REQUEST_ID_BYTES =>
            {
                return Err("a control request passed on with a request_id outside 1 to 128 bytes");
            }
            Input::Broken(_) if index.saturating_add(1) != read.len() => {
                return Err("the reader read on after a broken line");
            }
            Input::User | Input::Control { .. } | Input::Other | Input::Broken(_) => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{StubScriptLine, round_trips};

    #[test]
    fn an_event_float_round_trips_exactly() {
        // Without `float_roundtrip`, this number read back as an adjacent float (#157).
        let step = StubScriptLine::Event { json: json!({"x": -6.481_044_486_608_049e-108}) };
        let text = serde_json::to_string(&step).unwrap();
        assert_eq!(round_trips(&step, &text), Ok(()), "{text}");
    }

    #[test]
    fn the_round_trip_rejects_an_adjacent_float() {
        let step = StubScriptLine::Event { json: json!({"total_cost_usd": 0.3_f64.next_up()}) };
        let changed = r#"{"kind":"event","json":{"total_cost_usd":0.3}}"#;
        assert_eq!(
            round_trips(&step, changed),
            Err("a line changed through a round trip"),
            "the two costs are adjacent floats"
        );
    }
}
