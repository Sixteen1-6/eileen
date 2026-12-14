use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::{
    CLOSE_DEADLINE, Close, End, Event, HANDSHAKE_DEADLINE, MAX_OPEN_REQUESTS, REQUEST_DEADLINE,
    SendError, Session, State,
};
use crate::ops::{InputId, Request};
use crate::wire::{Activity, AgentId, Code, Frame, MachineId, Outcome, RequestId};

const T0: Duration = Duration::from_secs(100);

fn machine() -> MachineId {
    MachineId::parse("m-office").unwrap()
}

fn agent(id: &str) -> AgentId {
    AgentId::parse(id).unwrap()
}

fn id(text: &str) -> RequestId {
    RequestId::parse(text).unwrap()
}

fn bytes(value: &Value) -> Vec<u8> {
    value.to_string().into_bytes()
}

fn connected() -> Session {
    let (mut session, _) = Session::open(&machine(), T0);
    let event = session.receive(&bytes(&json!({
        "type": "connected", "payload": { "machineId": "m-office", "localProtocolVersion": 1 }
    })));
    assert_eq!(event, Event::Connected { machine: machine() }, "connected");
    session
}

fn list() -> Request {
    Request::ListAgents { include_stopped: false }
}

#[test]
fn the_line_opens_with_machine_select_and_waits_for_connected() {
    let (mut session, first) = Session::open(&machine(), T0);
    let sent: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(sent["type"], json!("machine_select"), "{first}");
    assert_eq!(session.send(&list(), T0), Err(SendError::NotConnected), "nothing before connected");
    let early = session.receive(&bytes(&json!({ "type": "dial_status", "payload": {} })));
    assert_eq!(early, Event::Ignored, "upstream's client ignores other frames first");
    assert_eq!(session.next_deadline(), Some(T0 + HANDSHAKE_DEADLINE), "the handshake's deadline");
}

#[test]
fn a_handshake_without_an_answer_ends_the_line() {
    let (mut session, _) = Session::open(&machine(), T0);
    let early = T0 + Duration::from_millis(19_999);
    assert_eq!(T0 + HANDSHAKE_DEADLINE, early + Duration::from_millis(1), "just before");
    assert_eq!(session.tick(early), Vec::new(), "not yet");
    let ended = session.tick(T0 + HANDSHAKE_DEADLINE);
    assert_eq!(ended, vec![Event::Ended { end: End::HandshakeTimeout, failed: Vec::new() }], "due");
    assert_eq!(session.state(), &State::Ended(End::HandshakeTimeout), "ended");
}

#[test]
fn a_refused_selection_or_another_version_ends_the_line() {
    let (mut session, _) = Session::open(&machine(), T0);
    let refused = session.receive(&bytes(
        &json!({ "type": "machine_select_error", "payload": { "error": "NO_PEER_LINK" } }),
    ));
    let end = End::MachineUnavailable(Code::parse("NO_PEER_LINK").unwrap());
    assert_eq!(refused, Event::Ended { end, failed: Vec::new() }, "machine_select_error");

    let (mut session, _) = Session::open(&machine(), T0);
    let version = session.receive(&bytes(&json!({
        "type": "connected", "payload": { "machineId": "m-office", "localProtocolVersion": 2 }
    })));
    assert_eq!(version, Event::Ended { end: End::Version, failed: Vec::new() }, "version 2");
}

#[test]
fn a_reply_settles_its_request_once() {
    let mut session = connected();
    let (sent, _) = session.send(&list(), T0).unwrap();
    assert_eq!(sent, id("eileen-1"), "the first id");
    assert_eq!(session.open_requests(), 1, "open");
    let reply = json!({
        "type": "agents_list_result", "payload": { "requestId": "eileen-1", "agents": [] }
    });
    let mut answer = Map::new();
    answer.insert("agents".to_owned(), json!([]));
    let expected =
        Event::Settled { id: sent, kind: "agents_list", outcome: Outcome::Answer(answer) };
    assert_eq!(session.receive(&bytes(&reply)), expected, "settled");
    assert_eq!(session.receive(&bytes(&reply)), Event::Ignored, "a second reply settles nothing");
    assert_eq!(session.open_requests(), 0, "none open");
}

#[test]
fn a_reply_of_another_type_settles_nothing() {
    let mut session = connected();
    session.send(&list(), T0).unwrap();
    let other = json!({
        "type": "agent_close_result", "payload": { "requestId": "eileen-1", "closed": true }
    });
    assert_eq!(session.receive(&bytes(&other)), Event::Ignored, "same id, other type");
    assert_eq!(session.open_requests(), 1, "still open");
}

#[test]
fn an_answer_to_a_question_is_matched_by_the_questions_id() {
    let mut session = connected();
    let mut answers = BTreeMap::new();
    answers.insert("Run it?".to_owned(), "Yes".to_owned());
    let request = Request::Answer { agent: agent("a1"), question: id("q-55"), answers };
    let (sent, _) = session.send(&request, T0).unwrap();
    assert_eq!(sent, id("q-55"), "the question's id");
    assert_eq!(session.send(&request, T0), Err(SendError::AlreadyOpen), "answered twice at once");
    let stale = json!({
        "type": "question_response_result",
        "payload": { "requestId": "q-55", "error": "STALE_QUESTION", "detail": "another dialog" }
    });
    let Event::Settled { outcome, .. } = session.receive(&bytes(&stale)) else {
        panic!("unsettled")
    };
    let refused = Outcome::Refused {
        code: Code::parse("STALE_QUESTION").unwrap(),
        message: Some("another dialog".to_owned()),
    };
    assert_eq!(outcome, refused, "the refusal reaches the caller");
}

#[test]
fn requests_pass_their_deadlines_and_late_replies_are_ignored() {
    let mut session = connected();
    session.send(&list(), T0).unwrap();
    let row = ("s".to_owned(), "2026-12-13T02:00:00.000Z".to_owned());
    let close = Request::Close { agent: agent("a1"), row, now: false };
    session.send(&close, T0).unwrap();
    assert_eq!(session.next_deadline(), Some(T0 + REQUEST_DEADLINE), "the list's comes first");
    let expired = session.tick(T0 + REQUEST_DEADLINE);
    assert_eq!(
        expired,
        vec![Event::Expired { id: id("eileen-1"), kind: "agents_list" }],
        "the list"
    );
    assert_eq!(session.next_deadline(), Some(T0 + CLOSE_DEADLINE), "the close waits longer");
    let late = json!({
        "type": "agents_list_result", "payload": { "requestId": "eileen-1", "agents": [] }
    });
    assert_eq!(session.receive(&bytes(&late)), Event::Ignored, "too late");
}

#[test]
fn an_inputs_deadline_covers_its_own_waits() {
    let mut session = connected();
    let tell = Request::Tell {
        agent: agent("a1"),
        text: "go on".to_owned(),
        input: InputId::from_nonce([7; 16]),
        ack_ms: 5_000,
        taken_ms: 30_000,
    };
    session.send(&tell, T0).unwrap();
    assert_eq!(session.next_deadline(), Some(T0 + Duration::from_secs(45)), "5 s, 30 s and 10 s");
}

#[test]
fn open_requests_are_bounded() {
    let mut session = connected();
    for _ in 0..MAX_OPEN_REQUESTS {
        session.send(&list(), T0).unwrap();
    }
    assert_eq!(session.send(&list(), T0), Err(SendError::Full), "one past the limit");
}

#[test]
fn pushed_events_pass_through_and_other_frames_do_not() {
    let mut session = connected();
    let pushed = session.receive(&bytes(&json!({
        "type": "agent_activity", "agentId": "a1", "payload": { "agentId": "a1", "state": "idle" }
    })));
    let expected = Event::Pushed(Frame::Activity { agent: agent("a1"), state: Activity::Idle });
    assert_eq!(pushed, expected, "a watch's event");
    let other = session.receive(&bytes(&json!({ "type": "dial_status", "payload": {} })));
    assert_eq!(other, Event::Ignored, "another type");
    let bad = session.receive(b"{");
    assert!(matches!(bad, Event::Malformed(_)), "{bad:?}");
    assert!(
        matches!(session.state(), State::Connected { .. }),
        "a bad frame does not end the line"
    );
}

#[test]
fn a_close_fails_every_open_request() {
    let mut session = connected();
    session.send(&list(), T0).unwrap();
    session.send(&list(), T0).unwrap();
    let ended = session.closed(Some(4404));
    let failed = vec![(id("eileen-1"), "agents_list"), (id("eileen-2"), "agents_list")];
    assert_eq!(ended, Event::Ended { end: End::Closed(Close::NoPeerLink), failed }, "4404");
    assert_eq!(session.send(&list(), T0), Err(SendError::NotConnected), "ended");
    assert_eq!(session.closed(Some(1000)), Event::Ignored, "closed once");
    assert_eq!(session.tick(T0 + CLOSE_DEADLINE), Vec::new(), "no deadlines after the end");
}

#[test]
fn close_codes_name_their_reasons() {
    let cases = [
        (4404, Close::NoPeerLink),
        (4403, Close::MachineMismatch),
        (4400, Close::BadFrame),
        (4401, Close::Refused),
        (1009, Close::TooLarge),
        (1001, Close::ShuttingDown),
        (1011, Close::Unavailable),
        (1012, Close::Unavailable),
        (1013, Close::Unavailable),
        (1000, Close::Other(1000)),
    ];
    for (code, expected) in cases {
        assert_eq!(Close::from_code(code), expected, "{code}");
    }
    let (mut session, _) = Session::open(&machine(), T0);
    let none = session.closed(None);
    assert_eq!(
        none,
        Event::Ended { end: End::Closed(Close::Other(1005)), failed: Vec::new() },
        "none"
    );
}

#[test]
fn a_relays_connected_without_a_version_connects_the_line() {
    let (mut session, _) = Session::open(&machine(), T0);
    let relayed = session.receive(&bytes(&json!({
        "type": "connected", "payload": { "machineId": "m-office", "e2ee": false }
    })));
    assert_eq!(relayed, Event::Connected { machine: machine() }, "another machine, by its relay");
}

#[test]
fn an_answer_and_a_request_that_share_an_id_are_both_kept() {
    let mut session = connected();
    session.send(&list(), T0).unwrap();
    let mut answers = BTreeMap::new();
    answers.insert("Run it?".to_owned(), "Yes".to_owned());
    // The daemon chose the question's id, and it is the counter's next.
    let answer = Request::Answer { agent: agent("a1"), question: id("eileen-2"), answers };
    session.send(&answer, T0).unwrap();
    let (second, _) = session.send(&list(), T0).unwrap();
    assert_eq!(second, id("eileen-2"), "the same id");
    assert_eq!(session.open_requests(), 3, "neither replaced the other");
    let listed = session.receive(&bytes(&json!({
        "type": "agents_list_result", "payload": { "requestId": "eileen-2", "agents": [] }
    })));
    assert!(matches!(listed, Event::Settled { kind: "agents_list", .. }), "{listed:?}");
    let answered = session.receive(&bytes(&json!({
        "type": "question_response_result", "payload": { "requestId": "eileen-2", "ok": true }
    })));
    assert!(matches!(answered, Event::Settled { kind: "question_response", .. }), "{answered:?}");
    assert_eq!(session.open_requests(), 1, "only the first list is left");
}

#[test]
fn a_refusal_past_the_limit_or_a_broken_connection_fails_every_open_request() {
    let mut session = connected();
    session.send(&list(), T0).unwrap();
    let large = session.receive(&bytes(&json!({
        "type": "frame_too_large",
        "payload": { "error": "FRAME_TOO_LARGE", "bytes": 600_000, "limit": 524_288 }
    })));
    let end = End::TooLarge { bytes: 600_000, limit: 524_288 };
    let failed = vec![(id("eileen-1"), "agents_list")];
    assert_eq!(large, Event::Ended { end, failed }, "frame_too_large after connected");

    let mut session = connected();
    session.send(&list(), T0).unwrap();
    let failed = vec![(id("eileen-1"), "agents_list")];
    assert_eq!(session.broken(), Event::Ended { end: End::Broken, failed }, "broken");
    assert_eq!(session.broken(), Event::Ignored, "ended once");
    assert_eq!(session.closed(Some(1000)), Event::Ignored, "a close after it changes nothing");
}
