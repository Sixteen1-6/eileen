//! The HUD's lines (BUILD.md section 3.3.6): the core's states, and what the HUD answers and sends.

use eileen_contracts::hud::{
    HudInput, HudInputLine, HudLine, HudState, HudStateLine, HudTookLine, Indicators,
    MAX_LINE_BYTES, PROTOCOL_VERSION,
};
use serde_json::json;

use super::round_trip;

#[test]
fn a_hud_input_line_has_the_documented_shape() {
    let job = "job_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F".parse().unwrap();
    let line =
        HudInputLine { v: PROTOCOL_VERSION, input: HudInput::CancelJob(job), physical: true };
    round_trip(
        &line,
        &json!({ "v": 1, "input": { "cancel_job": "job_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F" }, "physical": true }),
    );
    assert!(serde_json::to_vec(&line).unwrap().len() < MAX_LINE_BYTES, "within a line");
}

#[test]
fn a_hud_state_line_has_its_number_only_when_the_hud_is_to_answer() {
    let state: HudState = serde_json::from_value(json!({
        "v": 1,
        "layout": {
            "corner": "top_right",
            "scale_pct": 100,
            "opacity_pct": 85,
            "show_transcript": true,
            "high_contrast": false
        },
        "mic": "muted",
        "jobs": [],
        "approvals": [],
        "suggestions": [],
        "indicators": Indicators::default()
    }))
    .unwrap();
    let shown = serde_json::to_value(&state).unwrap();
    let line = |seq| HudStateLine { v: PROTOCOL_VERSION, seq, state: state.clone() };
    round_trip(&line(Some(1234)), &json!({ "v": 1, "seq": 1234, "state": shown }));
    round_trip(&line(None), &json!({ "v": 1, "state": shown }));
}

#[test]
fn a_line_from_the_hud_is_an_answer_or_an_input() {
    let took = HudTookLine { v: PROTOCOL_VERSION, took: 1234 };
    round_trip(&HudLine::Took(took), &json!({ "v": 1, "took": 1234 }));
    let input = HudInputLine { v: PROTOCOL_VERSION, input: HudInput::Mute, physical: false };
    round_trip(&HudLine::Input(input), &json!({ "v": 1, "input": "mute", "physical": false }));
    for neither in [json!({ "v": 1 }), json!({ "v": 1, "input": "mute" }), json!({ "took": 3 })] {
        assert!(serde_json::from_value::<HudLine>(neither.clone()).is_err(), "{neither}");
    }
}
