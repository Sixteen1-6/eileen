use serde_json::{Map, Value, json};

use super::{
    Activity, AgentId, Code, EncodeError, Frame, Kind, MAX_DAEMON_FRAME_BYTES, MAX_FRAME_BYTES,
    MAX_ID_BYTES, MAX_MESSAGE_BYTES, MAX_OPEN_QUESTIONS, MachineId, Outcome, ParseError, RequestId,
    RequestIds, UNREADABLE_ERROR, machine_select, parse, request,
};

fn frame(value: &Value) -> Result<Frame, ParseError> {
    parse(value.to_string().as_bytes())
}

fn agent(id: &str) -> AgentId {
    AgentId::parse(id).unwrap()
}

fn req(id: &str) -> RequestId {
    RequestId::parse(id).unwrap()
}

#[test]
fn connected_names_the_machine_and_the_tool_features() {
    let parsed = frame(&json!({
        "type": "connected",
        "payload": {
            "machineId": "m-office", "transport": "local", "localProtocolVersion": 1,
            "terminalProtocolVersion": 3, "e2ee": false,
            "features": ["openclaw-local", "dial-watch"]
        }
    }));
    let expected = Frame::Connected {
        machine: MachineId::parse("m-office").unwrap(),
        features: vec![Kind::parse("openclaw-local").unwrap(), Kind::parse("dial-watch").unwrap()],
    };
    assert_eq!(parsed, Ok(expected), "a tool's connected frame");
}

#[test]
fn connected_at_another_protocol_version_is_refused() {
    let parsed = frame(&json!({
        "type": "connected", "payload": { "machineId": "m", "localProtocolVersion": 2 }
    }));
    assert_eq!(parsed, Err(ParseError::Version), "version 2");
    let text = frame(&json!({
        "type": "connected", "payload": { "machineId": "m", "localProtocolVersion": "1" }
    }));
    assert_eq!(text, Err(ParseError::Version), "a version that is not a number");
}

#[test]
fn a_relays_connected_carries_no_version_and_is_taken() {
    // Upstream's relay pool answers a select for another machine itself (lib/remoteRelay.ts).
    let relayed = frame(&json!({
        "type": "connected", "payload": { "machineId": "m-home", "e2ee": false }
    }));
    let expected =
        Frame::Connected { machine: MachineId::parse("m-home").unwrap(), features: vec![] };
    assert_eq!(relayed, Ok(expected), "no localProtocolVersion");
}

#[test]
fn the_daemons_refusals_of_the_line_are_frames() {
    let unavailable =
        frame(&json!({ "type": "machine_select_error", "payload": { "error": "NO_PEER_LINK" } }));
    assert_eq!(
        unavailable,
        Ok(Frame::MachineUnavailable { code: Code::parse("NO_PEER_LINK").unwrap() }),
        "machine_select_error"
    );
    let unnamed = frame(&json!({ "type": "machine_select_error" }));
    assert_eq!(
        unnamed,
        Ok(Frame::MachineUnavailable { code: Code::parse("MACHINE_UNAVAILABLE").unwrap() }),
        "the client's default code"
    );
    let large = frame(&json!({
        "type": "frame_too_large",
        "payload": { "error": "FRAME_TOO_LARGE", "bytes": 600_000, "limit": 524_288 }
    }));
    assert_eq!(large, Ok(Frame::TooLarge { bytes: 600_000, limit: 524_288 }), "frame_too_large");
}

#[test]
fn a_result_is_a_reply_to_the_request_it_names() {
    let parsed = frame(&json!({
        "type": "agents_list_result",
        "payload": { "requestId": "eileen-1", "agents": [{ "id": "a1" }] }
    }));
    let mut answer = Map::new();
    answer.insert("agents".to_owned(), json!([{ "id": "a1" }]));
    let Ok(Frame::Reply(reply)) = parsed else { panic!("not a reply: {parsed:?}") };
    assert_eq!(reply.request, Kind::parse("agents_list").unwrap(), "the request type");
    assert_eq!(reply.id, req("eileen-1"), "the request id");
    assert_eq!(reply.outcome, Outcome::Answer(answer), "the answer without its request id");
}

#[test]
fn a_result_with_an_error_is_a_refusal_with_its_clipped_message() {
    let long = "x".repeat(MAX_MESSAGE_BYTES - 1) + "é";
    let parsed = frame(&json!({
        "type": "agent_create_result",
        "payload": { "requestId": "eileen-2", "error": "SPAWN_LIMIT", "message": long }
    }));
    let Ok(Frame::Reply(reply)) = parsed else { panic!("not a reply: {parsed:?}") };
    let Outcome::Refused { code, message } = reply.outcome else { panic!("not refused") };
    assert_eq!(code, Code::parse("SPAWN_LIMIT").unwrap(), "the code");
    assert_eq!(message, Some("x".repeat(MAX_MESSAGE_BYTES - 1)), "cut before the split character");

    let detail = frame(&json!({
        "type": "question_response_result",
        "payload": { "requestId": "eileen-3", "error": "STALE_QUESTION", "detail": "answered" }
    }));
    let Ok(Frame::Reply(reply)) = detail else { panic!("not a reply: {detail:?}") };
    let expected = Outcome::Refused {
        code: Code::parse("STALE_QUESTION").unwrap(),
        message: Some("answered".to_owned()),
    };
    assert_eq!(reply.outcome, expected, "detail stands in for message");
}

#[test]
fn a_result_without_a_usable_request_id_is_malformed() {
    for payload in [json!({}), json!({ "requestId": 7 }), json!({ "requestId": "" })] {
        let parsed = frame(&json!({ "type": "agents_list_result", "payload": payload }));
        assert_eq!(parsed, Err(ParseError::Field("requestId")), "{payload}");
    }
    let bare = frame(&json!({ "type": "_result", "payload": { "requestId": "r" } }));
    assert_eq!(bare, Err(ParseError::Type), "a result of no request");
}

#[test]
fn a_reply_with_an_unreadable_error_still_settles_its_request() {
    for error in [json!(5), json!(""), json!({ "code": "X" }), json!("TWO WORDS")] {
        let parsed = frame(&json!({
            "type": "agent_close_result",
            "payload": { "requestId": "eileen-6", "error": error, "message": "busy" }
        }));
        let Ok(Frame::Reply(reply)) = parsed else { panic!("not a reply: {parsed:?}") };
        let expected = Outcome::Refused {
            code: Code::parse(UNREADABLE_ERROR).unwrap(),
            message: Some("busy".to_owned()),
        };
        assert_eq!((reply.id, reply.outcome), (req("eileen-6"), expected), "{error}");
    }
}

#[test]
fn null_fields_are_read_as_absent() {
    let answered = frame(&json!({
        "type": "agent_close_result", "payload": { "requestId": "eileen-7", "error": null }
    }));
    let Ok(Frame::Reply(reply)) = answered else { panic!("not a reply: {answered:?}") };
    let mut answer = Map::new();
    answer.insert("error".to_owned(), Value::Null);
    assert_eq!(reply.outcome, Outcome::Answer(answer), "a null error is no refusal");
    let window = frame(&json!({
        "type": "agent_activity", "agentId": null,
        "payload": { "agentId": "a1", "state": null, "activity": { "state": "idle" } }
    }));
    assert_eq!(window, Ok(Frame::Activity { agent: agent("a1"), state: Activity::Idle }), "nulls");
    let payload = frame(&json!({ "type": "agent_synced", "agentId": "a1", "payload": null }));
    assert_eq!(payload, Ok(Frame::Synced { agent: agent("a1") }), "a null payload");
}

#[test]
fn pushed_events_name_their_agent() {
    let cases = [
        (
            json!({
                "type": "agent_activity", "agentId": "a1",
                "payload": { "agentId": "a1", "state": "working" }
            }),
            Frame::Activity { agent: agent("a1"), state: Activity::Working },
        ),
        (
            json!({
                "type": "turn_ended", "agentId": "a1",
                "payload": { "agentId": "a1", "state": "idle", "subagent": true }
            }),
            Frame::TurnEnded { agent: agent("a1"), state: Activity::Idle, subagent: true },
        ),
        (
            json!({ "type": "turn_ended", "agentId": "a1", "payload": { "agentId": "a1" } }),
            Frame::TurnEnded { agent: agent("a1"), state: Activity::Idle, subagent: false },
        ),
        (
            json!({
                "type": "commander_question", "agentId": "a1",
                "payload": { "agentId": "a1", "requestId": "q1" }
            }),
            Frame::QuestionOpened { agent: agent("a1"), request: req("q1") },
        ),
        (
            json!({
                "type": "commander_question_close", "agentId": "a1",
                "payload": { "requestId": "q1" }
            }),
            Frame::QuestionClosed { agent: agent("a1"), request: req("q1") },
        ),
        (
            json!({ "type": "agent_synced", "agentId": "a1", "payload": { "agentId": "a1" } }),
            Frame::Synced { agent: agent("a1") },
        ),
        (
            json!({ "type": "agent_deleted", "payload": { "agentId": "a1" } }),
            Frame::Deleted { agent: agent("a1") },
        ),
    ];
    for (value, expected) in cases {
        assert_eq!(frame(&value), Ok(expected), "{value}");
    }
}

#[test]
fn a_windows_activity_frame_and_an_unknown_state_are_read() {
    let window = frame(&json!({
        "type": "agent_activity", "agentId": "a1",
        "payload": { "activity": { "state": "working", "epoch": "e", "validForMs": 120_000 } }
    }));
    assert_eq!(
        window,
        Ok(Frame::Activity { agent: agent("a1"), state: Activity::Working }),
        "nested"
    );
    let novel = frame(&json!({
        "type": "agent_activity", "agentId": "a1", "payload": { "state": "napping" }
    }));
    assert_eq!(
        novel,
        Ok(Frame::Activity { agent: agent("a1"), state: Activity::Unknown }),
        "novel"
    );
    let none = frame(&json!({ "type": "agent_activity", "agentId": "a1", "payload": {} }));
    assert_eq!(none, Err(ParseError::Field("state")), "no state at all");
}

#[test]
fn two_different_agent_ids_in_one_frame_are_malformed() {
    let parsed = frame(&json!({
        "type": "agent_deleted", "agentId": "a1", "payload": { "agentId": "a2" }
    }));
    assert_eq!(parsed, Err(ParseError::Field("agentId")), "top level and payload disagree");
    let missing = frame(&json!({ "type": "agent_synced", "payload": {} }));
    assert_eq!(missing, Err(ParseError::Field("agentId")), "no agent");
}

#[test]
fn open_questions_are_listed_up_to_the_limit() {
    let ids: Vec<String> = (0..=MAX_OPEN_QUESTIONS).map(|n| format!("q{n}")).collect();
    let parsed =
        frame(&json!({ "type": "commander_questions_open", "payload": { "requestIds": ids } }));
    assert_eq!(parsed, Err(ParseError::Field("requestIds")), "one past the limit");
    let few = frame(&json!({
        "type": "commander_questions_open", "payload": { "requestIds": ["q1", "q2"] }
    }));
    assert_eq!(few, Ok(Frame::QuestionsOpen { requests: vec![req("q1"), req("q2")] }), "two open");
}

#[test]
fn other_types_are_named_and_not_read() {
    let parsed = frame(&json!({ "type": "dial_status", "payload": { "anything": [1, 2] } }));
    assert_eq!(
        parsed,
        Ok(Frame::Other { kind: Kind::parse("dial_status").unwrap() }),
        "dial_status"
    );
}

#[test]
fn malformed_text_is_refused_by_name() {
    let cases: [(&[u8], ParseError); 6] = [
        (b"", ParseError::NotJson),
        (b"\xff\xfe", ParseError::NotJson),
        (b"{\"type\":", ParseError::NotJson),
        (b"[1,2]", ParseError::NotObject),
        (b"{\"payload\":{}}", ParseError::Type),
        (b"{\"type\":\"agent_deleted\",\"payload\":[]}", ParseError::Field("payload")),
    ];
    for (bytes, expected) in cases {
        assert_eq!(parse(bytes), Err(expected), "{}", String::from_utf8_lossy(bytes));
    }
    let long_type = format!("{{\"type\":\"{}\"}}", "t".repeat(101));
    assert_eq!(parse(long_type.as_bytes()), Err(ParseError::Type), "a type past 100 bytes");
}

#[test]
fn a_frame_past_the_read_limit_is_refused_and_one_past_the_send_limit_is_read() {
    let padded = |size: usize| {
        let mut bytes = br#"{"type":"dial_status","payload":{"pad":""#.to_vec();
        bytes.resize(size - 3, b'p');
        bytes.extend_from_slice(b"\"}}");
        bytes
    };
    let sent_too_large = padded(MAX_FRAME_BYTES + 1);
    assert!(matches!(parse(&sent_too_large), Ok(Frame::Other { .. })), "the daemon sends more");
    let mut bytes = padded(MAX_DAEMON_FRAME_BYTES);
    assert!(matches!(parse(&bytes), Ok(Frame::Other { .. })), "exactly at the limit");
    bytes.insert(50, b'p');
    let bytes_past = MAX_DAEMON_FRAME_BYTES + 1;
    assert_eq!(parse(&bytes), Err(ParseError::TooLarge { bytes: bytes_past }), "one past");
}

#[test]
fn ids_are_bounded_and_printable() {
    assert!(AgentId::parse(&"a".repeat(MAX_ID_BYTES)).is_some(), "at the limit");
    assert!(AgentId::parse(&"a".repeat(MAX_ID_BYTES + 1)).is_none(), "past the limit");
    assert!(AgentId::parse("").is_none(), "empty");
    assert!(AgentId::parse("a\nb").is_none(), "a control character");
    assert!(AgentId::parse("a b").is_none(), "a space");
    assert!(AgentId::parse("caf\u{e9}").is_none(), "a letter outside ASCII");
    assert!(AgentId::parse("a\u{202e}b").is_none(), "a bidirectional override");
    assert!(AgentId::parse("a\u{200b}b").is_none(), "a zero-width space");
    assert!(Kind::parse(&"k".repeat(100)).is_some(), "a type at 100 bytes");
    assert!(Kind::parse(&"k".repeat(101)).is_none(), "a type past 100 bytes");
}

#[test]
fn machine_select_introduces_eileen_as_a_tool() {
    let text = machine_select(&MachineId::parse("m-office").unwrap());
    let value: Value = serde_json::from_str(&text).unwrap();
    let expected = json!({
        "type": "machine_select",
        "payload": { "machineId": "m-office", "localProtocolVersion": 1, "tool": true }
    });
    assert_eq!(value, expected, "{text}");
}

#[test]
fn a_request_carries_its_id_in_its_payload() {
    let mut payload = Map::new();
    payload.insert("agentIds".to_owned(), json!(["a1"]));
    payload.insert("requestId".to_owned(), json!("spoofed"));
    let text = request(&Kind::parse("agents_watch").unwrap(), &req("eileen-4"), payload).unwrap();
    let value: Value = serde_json::from_str(&text).unwrap();
    let expected = json!({
        "type": "agents_watch", "payload": { "agentIds": ["a1"], "requestId": "eileen-4" }
    });
    assert_eq!(value, expected, "the payload's own requestId is replaced");
}

#[test]
fn a_request_past_the_daemons_limit_is_not_encoded() {
    let mut payload = Map::new();
    payload.insert("text".to_owned(), Value::String("w".repeat(MAX_FRAME_BYTES)));
    let refused = request(&Kind::parse("message").unwrap(), &req("eileen-5"), payload);
    let Err(EncodeError::TooLarge { bytes }) = refused else { panic!("encoded: {refused:?}") };
    assert!(bytes > MAX_FRAME_BYTES, "{bytes} bytes");
}

#[test]
fn request_ids_count_up_from_one() {
    let mut ids = RequestIds::default();
    assert_eq!(ids.next_id(), req("eileen-1"), "first");
    assert_eq!(ids.next_id(), req("eileen-2"), "second");
}
