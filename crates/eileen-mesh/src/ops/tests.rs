use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::{
    AgentRow, AnswerError, Closed, Creation, CreationId, Engine, Input, InputId, MAX_AGENTS,
    MAX_ANSWER_BYTES, MAX_ANSWERS, MAX_NAME_BYTES, MAX_PROMPT_UNITS, MAX_RECENT, MAX_TEXT_BYTES,
    MAX_WAIT_MS, MAX_WATCHED, MIN_WAIT_MS, Place, Recent, Request, RequestError, agents, closed,
    creation, input, ok, recent,
};
use crate::wire::{Activity, AgentId, Code, RequestId, RequestIds, UNREADABLE_ERROR};

fn agent(id: &str) -> AgentId {
    AgentId::parse(id).unwrap()
}

fn id(text: &str) -> RequestId {
    RequestId::parse(text).unwrap()
}

fn map(value: Value) -> Map<String, Value> {
    let Value::Object(map) = value else { panic!("not an object: {value}") };
    map
}

/// The request's id and its frame as JSON.
fn sent(request: &Request) -> (RequestId, Value) {
    let (id, text) = request.encode(&mut RequestIds::default()).unwrap();
    (id, serde_json::from_str(&text).unwrap())
}

const NONCE: [u8; 16] = [
    0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff,
];

fn start(place: Place, prompt: Option<&str>) -> Request {
    Request::Create {
        engine: Engine::CLAUDE,
        place,
        name: None,
        prompt: prompt.map(str::to_owned),
        creation: CreationId::from_nonce(NONCE),
    }
}

fn tell(text: &str, ack_ms: u32, taken_ms: u32) -> Request {
    Request::Tell {
        agent: agent("a1"),
        text: text.to_owned(),
        input: InputId::from_nonce(NONCE),
        ack_ms,
        taken_ms,
    }
}

#[test]
fn a_start_sends_what_upstreams_new_command_sends() {
    let request = Request::Create {
        engine: Engine::CODEX,
        place: Place::NewProject(Some("auth-fix".to_owned())),
        name: Some("auth".to_owned()),
        prompt: Some("fix the flaky login test".to_owned()),
        creation: CreationId::from_nonce(NONCE),
    };
    let expected = json!({
        "type": "agent_create",
        "payload": {
            "engine": "codex", "projectSource": "new", "projectName": "auth-fix",
            "bypassPermission": false, "prompt": "fix the flaky login test", "name": "auth",
            "creationId": "eileen-00112233445566778899aabbccddeeff", "requestId": "eileen-1"
        }
    });
    assert_eq!(sent(&request), (id("eileen-1"), expected), "a new project");

    let folder = start(Place::Folder("/home/u/code/api".to_owned()), None);
    let payload = sent(&folder).1["payload"].clone();
    let expected = json!({
        "engine": "claude", "cwd": "/home/u/code/api", "bypassPermission": false,
        "creationId": "eileen-00112233445566778899aabbccddeeff", "requestId": "eileen-1"
    });
    assert_eq!(payload, expected, "a folder, with no permission mode of Eileen's own");
}

#[test]
fn creation_ids_fit_the_daemons_rule() {
    let made = CreationId::from_nonce([0xff; 16]);
    assert_eq!(made.as_str(), format!("eileen-{}", "f".repeat(32)), "eileen- and the nonce");
    assert_eq!(CreationId::parse(made.as_str()), Some(made), "a made id fits");
    for fits in ["a".repeat(16), "a".repeat(96), "Ab_9-".repeat(4)] {
        assert!(CreationId::parse(&fits).is_some(), "{fits}");
    }
    let refused = ["a".repeat(15), "a".repeat(97), "eileen create 01".to_owned(), "e.".repeat(8)];
    for refused in refused {
        assert_eq!(CreationId::parse(&refused), None, "{refused}");
    }
}

#[test]
fn input_ids_are_program_and_a_version_4_uuid() {
    let made = InputId::from_nonce(NONCE);
    assert_eq!(made.as_str(), "program:00112233-4455-4677-8899-aabbccddeeff", "the nonce");
    let other = InputId::from_nonce([0xff; 16]);
    assert_eq!(other.as_str(), "program:ffffffff-ffff-4fff-bfff-ffffffffffff", "version, variant");
}

#[test]
fn only_engines_upstream_starts_are_named() {
    assert_eq!(Engine::parse("codex"), Some(Engine::CODEX), "codex");
    assert_eq!(Engine::parse("claude").map(Engine::as_str), Some("claude"), "claude");
    assert_eq!(Engine::parse("terminal"), None, "a plain terminal is no agent");
    assert_eq!(Engine::parse("deepseek"), None, "not an upstream engine");
}

#[test]
fn an_answer_carries_the_questions_id_and_never_answers_a_permission_prompt() {
    let mut answers = BTreeMap::new();
    answers.insert("Run the migration now?".to_owned(), "Yes".to_owned());
    let request = Request::Answer { agent: agent("a1"), question: id("q-55"), answers };
    let expected = json!({
        "type": "question_response",
        "payload": {
            "agentId": "a1", "answers": { "Run the migration now?": "Yes" },
            "allowPermissions": false, "requestId": "q-55"
        }
    });
    assert_eq!(sent(&request), (id("q-55"), expected), "the question's id, not a counter's");
}

#[test]
fn the_other_requests_carry_upstreams_fields() {
    let cases = [
        (Request::ListAgents { include_stopped: true }, json!({ "includeStopped": true })),
        (
            Request::CreateStatus { creation: CreationId::from_nonce(NONCE) },
            json!({ "creationId": "eileen-00112233445566778899aabbccddeeff" }),
        ),
        (
            tell("now the tests", 20_000, 30_000),
            json!({
                "agentId": "a1", "text": "now the tests", "ackMs": 20_000, "takenMs": 30_000,
                "inputId": "program:00112233-4455-4677-8899-aabbccddeeff"
            }),
        ),
        (Request::Recent { agent: agent("a1"), count: 3 }, json!({ "agentId": "a1", "n": 3 })),
        (
            Request::Watch { agents: vec![agent("a1"), agent("a2")] },
            json!({ "agentIds": ["a1", "a2"] }),
        ),
        (
            Request::Close {
                agent: agent("a1"),
                row: ("s-91".to_owned(), "2026-12-13T02:00:00.000Z".to_owned()),
                now: false,
            },
            json!({
                "agentId": "a1", "sessionId": "s-91", "createdAt": "2026-12-13T02:00:00.000Z",
                "mode": "idle"
            }),
        ),
        (
            Request::Close { agent: agent("a1"), row: (String::new(), "t".to_owned()), now: true },
            json!({ "agentId": "a1", "sessionId": "", "createdAt": "t", "mode": "now" }),
        ),
    ];
    for (request, mut expected) in cases {
        expected["requestId"] = json!("eileen-1");
        let (_, frame) = sent(&request);
        assert_eq!(frame["type"], json!(request.kind()), "{request:?}");
        assert_eq!(frame["payload"], expected, "{request:?}");
    }
}

#[test]
fn requests_the_daemon_would_refuse_for_their_form_are_not_built() {
    let answer = |answers: &[(&str, &str)]| Request::Answer {
        agent: agent("a1"),
        question: id("q"),
        answers: answers.iter().map(|(q, a)| ((*q).to_owned(), (*a).to_owned())).collect(),
    };
    let long_answer = "y".repeat(MAX_ANSWER_BYTES + 1);
    let many: Vec<String> = (0..=MAX_ANSWERS).map(|n| format!("q{n}")).collect();
    let many: Vec<(&str, &str)> = many.iter().map(|q| (q.as_str(), "y")).collect();
    let watched = (0..=MAX_WATCHED).map(|n| agent(&format!("a{n}"))).collect();
    // Two UTF-16 units each: the daemon counts the prompt as JavaScript does.
    let wide = "\u{1f600}".repeat(MAX_PROMPT_UNITS / 2 + 1);
    let cases = [
        (Request::Recent { agent: agent("a1"), count: 0 }, "count"),
        (Request::Recent { agent: agent("a1"), count: MAX_RECENT + 1 }, "count"),
        (Request::Watch { agents: watched }, "agents"),
        (answer(&[]), "answers"),
        (answer(&many), "answers"),
        (answer(&[("Proceed?", &long_answer)]), "answers"),
        (tell("", 20_000, 30_000), "text"),
        (tell(" \n\t", 20_000, 30_000), "text"),
        (tell("go", MIN_WAIT_MS - 1, 30_000), "ack_ms"),
        (tell("go", 20_000, MAX_WAIT_MS + 1), "taken_ms"),
        (start(Place::Folder("code/api".to_owned()), None), "place"),
        (start(Place::Folder("C:code".to_owned()), None), "place"),
        (start(Place::Folder(String::new()), None), "place"),
        (start(Place::NewProject(None), Some(&"p".repeat(MAX_PROMPT_UNITS + 1))), "prompt"),
        (start(Place::NewProject(None), Some(&wide)), "prompt"),
    ];
    let mut ids = RequestIds::default();
    for (request, field) in cases {
        assert_eq!(request.encode(&mut ids), Err(RequestError::Range(field)), "{request:?}");
    }

    let within = [
        start(Place::Folder("C:\\Users\\u\\code".to_owned()), None),
        start(Place::Folder("\\\\server\\share".to_owned()), None),
        start(Place::NewProject(None), Some(&format!("  {}  ", "p".repeat(MAX_PROMPT_UNITS)))),
        tell("go", MIN_WAIT_MS, MAX_WAIT_MS),
        answer(&[("Proceed?", &"y".repeat(MAX_ANSWER_BYTES))]),
    ];
    for request in within {
        assert!(request.encode(&mut ids).is_ok(), "{request:?}");
    }
}

#[test]
fn agent_rows_keep_what_the_tools_read() {
    let long_id = "s".repeat(129);
    let answer = map(json!({
        "agents": [
            {
                "id": "a-7f3", "name": "check", "engine": "claude", "status": "active",
                "activity": { "state": "working", "epoch": "e" }, "sessionId": "s-91",
                "createdAt": "2026-12-13T02:00:00.000Z", "starting": false, "tmuxPane": "%3"
            },
            {
                "id": "a-8", "name": format!("{}\u{e9}", "n".repeat(MAX_NAME_BYTES - 1)),
                "engine": "zed", "activity": null, "sessionId": long_id, "createdAt": "t"
            },
            { "name": "no id" },
            { "id": "a b" },
            7
        ]
    }));
    let expected = vec![
        AgentRow {
            id: agent("a-7f3"),
            name: "check".to_owned(),
            engine: "claude".to_owned(),
            status: "active".to_owned(),
            activity: Activity::Working,
            row: Some(("s-91".to_owned(), "2026-12-13T02:00:00.000Z".to_owned())),
            starting: false,
        },
        AgentRow {
            id: agent("a-8"),
            name: "n".repeat(MAX_NAME_BYTES - 1),
            engine: "zed".to_owned(),
            status: String::new(),
            activity: Activity::Unknown,
            row: None,
            starting: false,
        },
    ];
    let read = agents(&answer);
    assert_eq!(read, Ok(expected), "a name cut whole, a long session dropped, bad rows left out");
}

#[test]
fn an_agent_list_past_its_limit_or_without_a_list_is_refused() {
    let rows: Vec<Value> = (0..=MAX_AGENTS).map(|n| json!({ "id": format!("a{n}") })).collect();
    let answer = map(json!({ "agents": rows }));
    assert_eq!(agents(&answer), Err(AnswerError::TooMany("agents")), "one past the limit");
    assert_eq!(agents(&Map::new()), Err(AnswerError::Field("agents")), "no list");
}

#[test]
fn a_start_is_followed_to_its_agent_or_its_refusal() {
    let failed = |code: Code, detail: &str| Creation::Failed { code, detail: detail.to_owned() };
    let cases = [
        (
            json!({
                "creationId": "c", "state": "created", "level": "native",
                "agent": { "id": "a-9", "name": "auth", "engine": "codex" }
            }),
            Creation::Created(agent("a-9")),
        ),
        (
            json!({ "state": "unavailable", "createdAgentId": "a-9" }),
            Creation::Unavailable(agent("a-9")),
        ),
        (
            json!({
                "state": "failed", "preparedFolder": "/p",
                "failure": { "code": "PROJECT_EXISTS", "detail": "taken", "existingFolder": "/p" }
            }),
            failed(Code::parse("PROJECT_EXISTS").unwrap(), "taken"),
        ),
        (
            json!({ "state": "failed", "failure": { "code": "no such code", "reason": "why" } }),
            failed(Code::parse(UNREADABLE_ERROR).unwrap(), "why"),
        ),
        (json!({ "state": "failed" }), failed(Code::unreadable(), "")),
        (json!({ "state": "pending" }), Creation::Pending { installing: false }),
        (
            json!({ "state": "pending", "held": { "service": "install", "detail": "d" } }),
            Creation::Pending { installing: true },
        ),
        (json!({ "state": "unconfirmed" }), Creation::Unconfirmed),
        (json!({ "state": "missing" }), Creation::Missing),
        (json!({ "state": "cancelled" }), Creation::Cancelled),
    ];
    for (answer, expected) in cases {
        assert_eq!(creation(&map(answer.clone())), Ok(expected), "{answer}");
    }
    let refused = [
        (json!({ "state": "created", "agentId": "a-9" }), AnswerError::Field("agent")),
        (json!({ "state": "unavailable" }), AnswerError::Field("createdAgentId")),
        (json!({ "state": "dreaming" }), AnswerError::Field("state")),
    ];
    for (answer, error) in refused {
        assert_eq!(creation(&map(answer.clone())), Err(error), "{answer}");
    }
}

#[test]
fn words_given_are_taken_refused_or_followed() {
    let cases = [
        (json!({ "state": "taken", "inputId": "i", "takenAt": 1 }), Input::Taken),
        (
            json!({ "state": "rejected", "reason": "agent_gone" }),
            Input::Rejected { reason: "agent_gone".to_owned(), may_be_typed: false },
        ),
        (
            json!({ "state": "rejected", "reason": "paste_failed: partial" }),
            Input::Rejected { reason: "paste_failed: partial".to_owned(), may_be_typed: true },
        ),
        (json!({ "state": "timeout", "cancelled": true, "written": false }), Input::Cancelled),
        (json!({ "state": "timeout", "cancelled": false, "written": true }), Input::Unconfirmed),
        (json!({ "state": "unknown", "reason": "no_turn" }), Input::Unconfirmed),
    ];
    for (answer, expected) in cases {
        assert_eq!(input(&map(answer.clone())), Ok(expected), "{answer}");
    }
}

#[test]
fn recaps_and_asks_are_cut_at_a_character_and_bounded() {
    let long = format!("{}\u{e9}", "r".repeat(MAX_TEXT_BYTES - 1));
    let answer = map(json!({
        "agentId": "a1",
        "events": [
            { "recap": "Fixed the test." },
            { "text": long },
            { "recap": "", "text": "Ran the suite." },
            { "recap": "  " },
            7
        ],
        "asks": ["fix the flaky login test", "", 3]
    }));
    let expected = Recent {
        recaps: vec![
            "Fixed the test.".to_owned(),
            "r".repeat(MAX_TEXT_BYTES - 1),
            "Ran the suite.".to_owned(),
        ],
        asks: vec!["fix the flaky login test".to_owned()],
    };
    assert_eq!(recent(&answer), Ok(expected), "kept, cut, told by text and skipped");
    let six: Vec<Value> = (0..6).map(|_| json!({ "recap": "x" })).collect();
    let answer = map(json!({ "events": six, "asks": [] }));
    assert_eq!(recent(&answer), Err(AnswerError::TooMany("events")), "past the daemon's five");
}

#[test]
fn a_close_is_read_only_from_closed() {
    assert_eq!(closed(&map(json!({ "closed": true }))), Ok(Closed::Kept), "kept");
    let none = map(json!({ "closed": true, "withoutConversation": true }));
    assert_eq!(closed(&none), Ok(Closed::WithoutConversation), "none to keep");
    for answer in [json!({}), json!({ "deferred": true }), json!({ "activity": { "state": "x" } })]
    {
        assert_eq!(closed(&map(answer.clone())), Err(AnswerError::Field("closed")), "{answer}");
    }
    assert_eq!(ok(&map(json!({ "ok": true }))), Ok(()), "a plain yes");
    assert_eq!(ok(&Map::new()), Err(AnswerError::Field("ok")), "no yes");
}
