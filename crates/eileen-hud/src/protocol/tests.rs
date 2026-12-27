use eileen_contracts::bus::{HudOnlyReason, VoiceApproval};
use eileen_contracts::hud::{
    Corner, FirstRunChoice, FirstRunView, HeardLine, HudApproval, HudInput, HudJob, HudLayout,
    HudPanel, HudState, Indicators, MicState, MuteMark,
};
use eileen_contracts::ids::{Personal, Untrusted, WallTime};
use eileen_contracts::jobs::{JobStatus, Tier};
use serde_json::json;

use super::samples::every_input;
use super::{
    JsonFault, LineError, MAX_JOBS, MAX_LINE_BYTES, MAX_SUGGESTIONS, decode_input, decode_state,
    decode_state_line, encode_input, encode_state, encode_took,
};

const JOB: &str = "job_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F";
const APPROVAL: &str = "appr_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F";
const TURN: &str = "turn_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F";

fn job(name: &str) -> HudJob {
    HudJob {
        id: JOB.parse().unwrap(),
        name: name.to_owned(),
        ordinal: Some(1),
        route: "Claude".to_owned(),
        status: JobStatus::Running,
        line: Some(Untrusted::new("running the tests".to_owned())),
        pct: Some(40),
        focus: true,
        paused: false,
    }
}

/// A state that sets most fields, so a round trip covers the nested types.
fn busy_state() -> HudState {
    HudState {
        v: 1,
        layout: HudLayout {
            corner: Corner::TopRight,
            scale_pct: 125,
            opacity_pct: 90,
            show_transcript: true,
            high_contrast: false,
        },
        mic: MicState::Hearing { level_pct: 62 },
        mute: MuteMark::default(),
        conversation: Some(8),
        heard: Some(HeardLine {
            text: Personal::new("move this to the left half\r\nplease".to_owned()),
            is_final: true,
            addressed: Some(true),
            turn: TURN.parse().unwrap(),
        }),
        speaking: Some("Done.".to_owned()),
        jobs: vec![job("fix the build"), job("write the summary")],
        approvals: vec![HudApproval {
            id: APPROVAL.parse().unwrap(),
            summary: "Send the email to Sam".to_owned(),
            tier: Tier::Consequential,
            seconds_left_voice: None,
            deadline: WallTime(1_765_000_000_000_000),
            voice: VoiceApproval::HudOnly { reason: HudOnlyReason::MicInUse },
        }],
        intent: None,
        input_lock: Some("fix the build".to_owned()),
        lease: None,
        watch: None,
        panel: Some(HudPanel::Error {
            id: 3,
            sentence: "The speech models are missing.".to_owned(),
            fix_label: Some("Download them".to_owned()),
        }),
        hint: Some("Also looked up the rivers.".to_owned()),
        suggestions: vec!["mute".to_owned(), "what am I looking at".to_owned()],
        first_run: Some(FirstRunView {
            choices: vec![FirstRunChoice::Tour, FirstRunChoice::Skip, FirstRunChoice::Surprise],
            consent_own_voice: false,
            progress_pct: None,
            reveal: false,
        }),
        indicators: Indicators {
            learning: true,
            plan_usage_pct: Some(31),
            ..Indicators::default()
        },
    }
}

/// A valid input line padded with JSON whitespace to exactly `len` body bytes.
fn padded_input(len: usize) -> Vec<u8> {
    let mut line = br#"{"v":1,"input":"mute","physical":true"#.to_vec();
    line.resize(len - 1, b' ');
    line.push(b'}');
    line
}

#[test]
fn a_state_round_trips_through_one_line() {
    let state = busy_state();
    let line = encode_state(&state).unwrap();
    let body = line.strip_suffix(b"\n").expect("it ends the line");
    assert!(!body.contains(&b'\n'), "one line break");
    assert_eq!(decode_state(&line).unwrap(), state);

    let crlf = [line.strip_suffix(b"\n").unwrap(), b"\r\n"].concat();
    assert_eq!(decode_state(&crlf).unwrap(), state, "a Windows line ending");
    assert_eq!(decode_state(line.strip_suffix(b"\n").unwrap()).unwrap(), state, "no ending");
}

#[test]
fn a_state_keeps_its_number_and_may_have_none() {
    let state = busy_state();
    let plain = encode_state(&state).unwrap();
    let read = decode_state_line(&plain).unwrap();
    assert_eq!((read.v, read.seq, &read.state), (1, None, &state));
    let line = |seq: &str| {
        let body = plain.strip_prefix(br#"{"v":1,"#).unwrap();
        [format!(r#"{{"v":1,"seq":{seq},"#).as_bytes(), body].concat()
    };
    for (seq, number) in [("0", Some(0)), ("18446744073709551615", Some(u64::MAX)), ("null", None)]
    {
        let read = decode_state_line(&line(seq)).unwrap();
        assert_eq!((read.seq, read.state), (number, state.clone()), "{seq}");
    }
    for seq in ["-1", "1.5", "\"7\"", "18446744073709551616"] {
        let refused = decode_state_line(&line(seq)).unwrap_err();
        assert!(matches!(refused, LineError::Json { fault: JsonFault::Shape, .. }), "{seq}");
    }
}

#[test]
fn an_answer_is_a_line_of_its_own_and_no_input() {
    assert_eq!(encode_took(0).unwrap(), b"{\"v\":1,\"took\":0}\n");
    let line = encode_took(u64::MAX).unwrap();
    assert_eq!(line, b"{\"v\":1,\"took\":18446744073709551615}\n");
    assert!(matches!(decode_input(&line), Err(LineError::Json { fault: JsonFault::Shape, .. })));
}

#[test]
fn every_input_round_trips_with_its_physical_flag() {
    for input in every_input() {
        for physical in [true, false] {
            let line = encode_input(&input, physical).unwrap();
            assert_eq!(line.last(), Some(&b'\n'));
            let read = decode_input(&line).unwrap();
            assert_eq!((read.v, &read.input, read.physical), (1, &input, physical), "{line:?}");
        }
    }
}

#[test]
fn the_limit_counts_the_body_without_its_line_ending() {
    let at_limit = padded_input(MAX_LINE_BYTES);
    assert!(decode_input(&at_limit).is_ok(), "exactly at the limit");
    assert!(decode_input(&[at_limit.as_slice(), b"\r\n"].concat()).is_ok(), "with an ending");

    let over = padded_input(MAX_LINE_BYTES + 1);
    assert_eq!(decode_input(&over), Err(LineError::TooLong { len: MAX_LINE_BYTES + 1 }));
    assert_eq!(
        decode_state(&[over.as_slice(), b"\n"].concat()),
        Err(LineError::TooLong { len: MAX_LINE_BYTES + 1 }),
        "refused before it is parsed as either kind",
    );
}

#[test]
fn a_line_break_inside_the_body_is_refused() {
    let line = b"{\"v\":1,\n\"input\":\"mute\",\"physical\":true}\n";
    assert_eq!(decode_input(line), Err(LineError::NotOneLine { at: 7 }));
    let state = encode_state(&busy_state()).unwrap();
    let split = [&state[..10], b"\n", &state[10..]].concat();
    assert_eq!(decode_state(&split), Err(LineError::NotOneLine { at: 10 }));
}

#[test]
fn another_version_is_named_even_in_a_shape_this_one_does_not_know() {
    assert_eq!(
        decode_state(br#"{"v":2,"state":{"hologram":true}}"#),
        Err(LineError::Version { found: 2 }),
    );
    assert_eq!(
        decode_input(br#"{"v":0,"input":"wave","physical":true}"#),
        Err(LineError::Version { found: 0 }),
    );
}

#[test]
fn a_refusal_never_quotes_the_line() {
    let cases: [(&[u8], JsonFault); 5] = [
        (br#"{"v":1,"input":"call_my_mother","physical":true}"#, JsonFault::Shape),
        (br#"{"v":1,"input":{"fix":{"error":1,"mother":2}},"physical":true}"#, JsonFault::Shape),
        (br#"{"v":1,"input":"mute"}"#, JsonFault::Shape),
        (br#"{"v":1,"input":{"drop_file":{"path":"mother"#, JsonFault::Truncated),
        (b"{\"v\":1,\"input\":\"mother\xff\",\"physical\":true}", JsonFault::Syntax),
    ];
    for (line, fault) in cases {
        let error = decode_input(line).unwrap_err();
        assert!(
            matches!(error, LineError::Json { fault: found, .. } if found == fault),
            "{error:?}"
        );
        assert!(!error.to_string().contains("mother"), "{error}");
        assert!(!format!("{error:?}").contains("mother"), "{error:?}");
    }
    assert!(matches!(
        decode_state(b"not json"),
        Err(LineError::Json { fault: JsonFault::Syntax, .. })
    ));
}

#[test]
fn a_state_with_more_than_the_hud_draws_is_refused_both_ways() {
    let mut jobs = busy_state();
    jobs.jobs = vec![job("one"); MAX_JOBS + 1];
    assert_eq!(encode_state(&jobs), Err(LineError::TooManyJobs { count: MAX_JOBS + 1 }));
    let mut fits = jobs.clone();
    fits.jobs.truncate(MAX_JOBS);
    let line = encode_state(&fits).unwrap();
    let mut value: serde_json::Value = serde_json::from_slice(&line).unwrap();
    value["state"]["jobs"] = serde_json::to_value(&jobs.jobs).unwrap();
    let over = serde_json::to_vec(&value).unwrap();
    assert_eq!(decode_state(&over), Err(LineError::TooManyJobs { count: MAX_JOBS + 1 }));

    let mut suggestions = busy_state();
    suggestions.suggestions = vec!["mute".to_owned(); MAX_SUGGESTIONS + 1];
    assert_eq!(
        encode_state(&suggestions),
        Err(LineError::TooManySuggestions { count: MAX_SUGGESTIONS + 1 }),
    );
    value["state"]["jobs"] = json!([]);
    value["state"]["suggestions"] = json!(["a", "b", "c", "d"]);
    let over = serde_json::to_vec(&value).unwrap();
    assert_eq!(decode_state(&over), Err(LineError::TooManySuggestions { count: 4 }));
}

#[test]
fn an_input_too_long_for_one_line_is_not_written() {
    let path = "a".repeat(MAX_LINE_BYTES);
    let drop = HudInput::DropFile { path: Personal::new(path) };
    assert!(
        matches!(encode_input(&drop, true), Err(LineError::TooLong { len }) if len > MAX_LINE_BYTES)
    );
}

#[test]
fn a_blank_line_is_named_as_blank() {
    for line in [&b""[..], b"\n", b"  \t \r\n"] {
        assert_eq!(decode_input(line), Err(LineError::Blank), "{line:?}");
        assert_eq!(decode_state(line), Err(LineError::Blank), "{line:?}");
    }
}

// Regression: serde skips an unknown field without checking its UTF-8, escapes or numbers, so
// these lines were accepted while no JSON reader would parse them, and the `hud_line` fuzz entry
// failed on them (fuzz/regressions/hud_line/ignored-field-*).
#[test]
fn an_ignored_field_must_still_be_valid_json() {
    let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
    let fields: [&[u8]; 4] = [b"\"\xff\"", br#""\ud800""#, b"1e400", deep.as_bytes()];
    for field in fields {
        let input = [br#"{"v":1,"input":"mute","physical":true,"x":"#, field, b"}"].concat();
        let error = decode_input(&input).unwrap_err();
        assert!(matches!(error, LineError::Json { fault: JsonFault::Syntax, .. }), "{error:?}");

        let mut state = encode_state(&busy_state()).unwrap();
        state.truncate(state.len() - 3); // `}}\n`
        let state = [state.as_slice(), br#","x":"#, field, b"}}"].concat();
        let error = decode_state(&state).unwrap_err();
        assert!(matches!(error, LineError::Json { fault: JsonFault::Syntax, .. }), "{error:?}");
    }
}
