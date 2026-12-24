use std::time::Duration;

use serde_json::{Value, json};

use super::*;
use crate::link::MAX_MESSAGE_BYTES;

const T0: Duration = Duration::from_secs(1000);
const SERVES: &[&str] = &["machine.about", "agent.start"];

fn machine(seed: u8) -> MachineId {
    MachineId::from_random([seed; 16])
}

fn about(seed: u8) -> About {
    About {
        machine: machine(seed),
        run: RunId::from_random([seed + 100; 16]),
        release: "0.1.0".to_owned(),
        can: BTreeMap::from([("agents".to_owned(), 2)]),
        serves: SERVES,
        expects: None,
    }
}

fn body(value: Value) -> Body {
    if let Value::Object(body) = value { body } else { panic!("not an object: {value}") }
}

fn json(message: &[u8]) -> Value {
    serde_json::from_slice(message).unwrap()
}

/// Two nodes that have greeted.
fn pair() -> (Talk, Talk) {
    let ((mut one, hello_one), (mut two, hello_two)) =
        (Talk::new(about(1), T0), Talk::new(about(2), T0));
    for (talk, hello, seed) in [(&mut one, hello_two, 2), (&mut two, hello_one, 1)] {
        let heard = talk.receive(&hello, &mut Vec::new());
        let Ok(Some(Heard::Greeted(peer))) = heard else { panic!("no greeting: {heard:?}") };
        let run = RunId::from_random([seed + 100; 16]);
        assert_eq!((peer.machine, peer.run, peer.version), (machine(seed), run, 1), "who it is");
    }
    (one, two)
}

/// What `talk` makes of `message`, and the messages it sends back.
fn hear(talk: &mut Talk, message: &Value) -> (Result<Option<Heard>, TalkError>, Vec<Value>) {
    let mut out = Vec::new();
    let heard = talk.receive(message.to_string().as_bytes(), &mut out);
    (heard, out.iter().map(|message| json(message)).collect())
}

#[test]
fn a_request_is_answered_once_and_refusals_keep_their_code() {
    let (mut one, mut two) = pair();
    let with = body(json!({"route": "claude"}));
    let (id, ask) = one.ask("agent.start", &with, T0).unwrap();
    let heard = two.receive(&ask, &mut Vec::new());
    assert_eq!(heard, Ok(Some(Heard::Ask { id, name: "agent.start".to_owned(), with })));
    let answer = two.answer(id, Ok(body(json!({"agent": "a1"})))).unwrap();
    assert_eq!(two.answer(id, Ok(Body::new())), None, "only once");
    let heard = one.receive(&answer, &mut Vec::new());
    let settled = Heard::Answer { id, answer: Ok(body(json!({"agent": "a1"}))) };
    assert_eq!(heard, Ok(Some(settled)));
    assert_eq!(one.receive(&answer, &mut Vec::new()), Ok(None), "a repeat is passed over");

    let (id, ask) = one.ask("agent.start", &Body::new(), T0).unwrap();
    two.receive(&ask, &mut Vec::new()).unwrap();
    let refusal = Refusal::new("route.missing", "Codex is not installed");
    let answer = two.answer(id, Err(refusal.clone())).unwrap();
    let heard = one.receive(&answer, &mut Vec::new());
    assert_eq!(heard, Ok(Some(Heard::Answer { id, answer: Err(refusal) })), "an open code");
}

#[test]
fn a_node_from_another_release_is_understood() {
    // A later one: more versions, capabilities of another form, fields and kinds nobody here knows.
    let (mut talk, _) = Talk::new(about(1), T0);
    let later = json!({"hello": {
        "speaks": [3, 2, 1, "four"], "machine": "m-2", "run": "r-7", "release": "9.0.0",
        "mood": "good",
        "can": {"agents": 7, "holograms": 1, "odd": {"since": 3}, "no name": 1},
    }, "signed": true});
    let (heard, _) = hear(&mut talk, &later);
    let Ok(Some(Heard::Greeted(peer))) = heard else { panic!("{heard:?}") };
    assert_eq!((peer.version, peer.machine.as_str()), (1, "m-2"), "the version both speak");
    assert_eq!(peer.capabilities().collect::<Vec<_>>(), [("agents", 7), ("holograms", 1)]);
    assert_eq!((peer.can("agents"), peer.can("odd")), (Some(7), None), "asked for by name");

    let unknown = [
        json!({"stream": 4, "bytes": "…"}),
        json!({"id": 1, "cancel": true}),
        json!({"id": "one", "ask": "agent.start"}),
        json!({"id": 99, "ok": {}}),
        json!({"event": ["two", "names"]}),
        json!({"hello": {"speaks": [1]}}),
        json!({}),
    ];
    for message in unknown {
        assert_eq!(hear(&mut talk, &message), (Ok(None), vec![]), "passed over: {message}");
    }
    let (heard, sent) = hear(&mut talk, &json!({"id": 5, "ask": "hologram.show", "with": {}}));
    assert_eq!(heard, Ok(None), "never reaches the caller");
    let text = "this computer's Eileen does not serve hologram.show";
    assert_eq!(sent, [json!({"id": 5, "no": {"code": NOT_SUPPORTED, "text": text}})]);
    let event = json!({"event": "hologram.shown", "with": {"by": "a1"}, "at": 3});
    let heard = Heard::Event { name: "hologram.shown".to_owned(), with: body(json!({"by": "a1"})) };
    assert_eq!(hear(&mut talk, &event), (Ok(Some(heard)), vec![]), "the caller's to pass over");
    assert!(talk.ask("agent.start", &Body::new(), T0).is_ok(), "and the line is still up");
}

#[test]
fn an_earlier_release_with_the_least_it_may_say_is_understood() {
    let (mut talk, _) = Talk::new(about(1), T0);
    let hello = json!({"hello": {"speaks": [1], "machine": "m", "run": "r"}});
    let (heard, _) = hear(&mut talk, &hello);
    let Ok(Some(Heard::Greeted(peer))) = heard else { panic!("{heard:?}") };
    assert_eq!((peer.release.as_str(), peer.capabilities().count()), ("", 0));
    let (heard, _) = hear(&mut talk, &json!({"id": 1, "ask": "agent.start"}));
    let asked = Heard::Ask { id: 1, name: "agent.start".to_owned(), with: Body::new() };
    assert_eq!(heard, Ok(Some(asked)), "no fields read as none");
    let (id, _) = talk.ask("agent.start", &Body::new(), T0).unwrap();
    let (heard, _) = hear(&mut talk, &json!({"id": id, "no": "because"}));
    let refused = Heard::Answer { id, answer: Err(Refusal::new(BAD_REQUEST, "")) };
    assert_eq!(heard, Ok(Some(refused)), "a refusal of another form still settles the request");
}

/// The bytes of version 1. A change here breaks computers that run an older release: add a
/// version instead.
#[test]
fn version_1_is_written_as_it_always_was() {
    let (mut talk, hello) = Talk::new(about(1), T0);
    let id = "01010101010101010101010101010101";
    let expected = json!({"hello": {
        "speaks": [1, 4_000_000_000_u64], "machine": id, "run": "65".repeat(16),
        "release": "0.1.0", "can": {"agents": 2, "x-never": 1},
    }});
    assert_eq!(json(&hello), expected, "with a version and a capability that do not exist");
    hear(&mut talk, &expected).0.unwrap();
    let with = body(json!({"route": "claude"}));
    let (_, ask) = talk.ask("agent.start", &with, T0).unwrap();
    assert_eq!(json(&ask), json!({"id": 1, "ask": "agent.start", "with": {"route": "claude"}}));
    let event = talk.tell("agent.ended", &with).unwrap();
    assert_eq!(json(&event), json!({"event": "agent.ended", "with": {"route": "claude"}}));
    for (id, answer, expected) in [
        (8, Ok(Body::new()), json!({"id": 8, "ok": {}})),
        (9, Err(Refusal::new("gone", "it ended")), {
            json!({"id": 9, "no": {"code": "gone", "text": "it ended"}})
        }),
    ] {
        hear(&mut talk, &json!({"id": id, "ask": "agent.start"})).0.unwrap();
        assert_eq!(json(&talk.answer(id, answer).unwrap()), expected);
    }
}

#[test]
fn a_greeting_that_cannot_be_used_ends_the_conversation() {
    let expecting = About { expects: Some(machine(2)), ..about(1) };
    let cases = [
        (
            "newer only",
            json!({"hello": {"speaks": [2], "machine": "m"}}),
            TalkError::NoCommonVersion,
        ),
        ("no versions", json!({"hello": {"machine": "m"}}), TalkError::NoCommonVersion),
        ("newer, named otherwise", json!({"hello": {"speaks": [2]}}), TalkError::NoCommonVersion),
        ("no machine", json!({"hello": {"speaks": [1], "run": "r"}}), TalkError::NoGreeting),
        ("no run", json!({"hello": {"speaks": [1], "machine": "m"}}), TalkError::NoGreeting),
        (
            "a bad id",
            json!({"hello": {"speaks": [1], "machine": "../m", "run": "r"}}),
            TalkError::NoGreeting,
        ),
        (
            "a bad run",
            json!({"hello": {"speaks": [1], "machine": "m", "run": 1}}),
            TalkError::NoGreeting,
        ),
        ("a request first", json!({"id": 1, "ask": "agent.start"}), TalkError::NoGreeting),
        ("no object", json!([1]), TalkError::NoGreeting),
        (
            "another machine",
            json!({"hello": {"speaks": [1], "machine": "m", "run": "r"}}),
            TalkError::WrongMachine,
        ),
    ];
    for (name, greeting, error) in cases {
        let (mut talk, _) = Talk::new(expecting.clone(), T0);
        assert_eq!(hear(&mut talk, &greeting), (Err(error), vec![]), "{name}");
        assert_eq!(hear(&mut talk, &greeting).0, Err(TalkError::Ended), "{name}: for good");
        assert_eq!(talk.ask("agent.start", &Body::new(), T0), Err(AskError::NotGreeted), "{name}");
    }
    let (mut talk, _) = Talk::new(expecting, T0);
    let (_, hello) = Talk::new(about(2), T0);
    assert!(talk.receive(&hello, &mut Vec::new()).is_ok(), "the expected machine");
    assert_eq!(hear(&mut talk, &json!("text")).0, Err(TalkError::Unreadable), "no object later");
    assert_eq!(talk.ask("agent.start", &Body::new(), T0), Err(AskError::NotGreeted), "ended");
}

#[test]
fn requests_expire_and_a_silent_node_is_given_up() {
    let (mut talk, _) = Talk::new(about(1), T0);
    let nearly = Duration::from_nanos(1);
    let limit = T0 + GREETING_DEADLINE;
    assert_eq!(talk.deadline(), Some(limit));
    assert_eq!(talk.tick(limit.saturating_sub(nearly)), Ok(vec![]), "just before");
    assert_eq!(talk.tick(limit), Err(TalkError::Late), "no greeting");
    assert_eq!(talk.deadline(), None, "ended");

    let (mut one, _) = pair();
    assert_eq!(one.deadline(), None, "nothing to wait for");
    let second = Duration::from_secs(1);
    let (first, _) = one.ask("agent.start", &Body::new(), T0).unwrap();
    let (later, _) = one.ask("agent.start", &Body::new(), T0 + second).unwrap();
    let limit = T0 + ASK_DEADLINE;
    assert_eq!(one.deadline(), Some(limit), "the first to expire");
    assert_eq!(one.tick(limit.saturating_sub(nearly)), Ok(vec![]));
    assert_eq!(one.tick(limit), Ok(vec![Heard::Expired(first)]), "it alone");
    let (heard, _) = hear(&mut one, &json!({"id": first, "ok": {}}));
    assert_eq!(heard, Ok(None), "its answer comes too late");
    assert_eq!(one.end(), [later], "what the end of the line leaves without an answer");
    assert_eq!(hear(&mut one, &json!({})).0, Err(TalkError::Ended));
}

#[test]
fn open_requests_are_bounded_each_way() {
    let (mut one, mut two) = pair();
    for _ in 0..MAX_OPEN {
        let (id, ask) = one.ask("agent.start", &Body::new(), T0).unwrap();
        let heard = two.receive(&ask, &mut Vec::new());
        assert!(matches!(heard, Ok(Some(Heard::Ask { id: same, .. })) if same == id));
    }
    assert_eq!(one.ask("agent.start", &Body::new(), T0), Err(AskError::Full));
    let (heard, sent) = hear(&mut two, &json!({"id": 1000, "ask": "agent.start"}));
    assert_eq!((heard, &sent[0]["no"]["code"]), (Ok(None), &json!(BUSY)), "a node that ignores it");
    for again in [json!({"id": 1, "ask": "agent.start"}), json!({"id": 1, "ask": "nothing"})] {
        assert_eq!(hear(&mut two, &again), (Ok(None), vec![]), "an open id is not used twice");
    }
    let first = two.answer(1, Ok(Body::new())).unwrap();
    let (heard, _) = hear(&mut two, &json!({"id": 1000, "ask": "agent.start"}));
    assert!(matches!(heard, Ok(Some(Heard::Ask { id: 1000, .. }))), "there is room again");

    // The other node still works on what expired here, so none of it makes room before its answer.
    let late = T0 + ASK_DEADLINE;
    assert_eq!(one.tick(late).unwrap().len(), MAX_OPEN);
    assert_eq!(one.ask("agent.start", &Body::new(), late), Err(AskError::Full));
    assert_eq!(one.receive(&first, &mut Vec::new()), Ok(None), "its answer comes too late");
    one.ask("agent.start", &Body::new(), late).unwrap();
    assert_eq!(one.ask("agent.start", &Body::new(), late), Err(AskError::Full));
}

#[test]
fn names_texts_and_sizes_are_bounded() {
    let (mut one, mut two) = pair();
    let long = "n".repeat(MAX_NAME_BYTES + 1);
    for name in ["", "agent start", "агент", &long] {
        assert_eq!(one.ask(name, &Body::new(), T0), Err(AskError::Name), "{name}");
        assert_eq!(one.tell(name, &Body::new()), Err(AskError::Name), "{name}");
        let (heard, sent) = hear(&mut two, &json!({"id": 3, "ask": name}));
        assert_eq!((heard, &sent[0]["no"]["code"]), (Ok(None), &json!(BAD_REQUEST)), "{name}");
    }
    let huge = body(json!({"text": "x".repeat(MAX_MESSAGE_BYTES)}));
    let refused = one.ask("agent.start", &huge, T0);
    assert!(matches!(refused, Err(AskError::TooLarge(size)) if size > MAX_MESSAGE_BYTES));
    assert!(matches!(one.tell("agent.said", &huge), Err(AskError::TooLarge(_))));
    assert_eq!(one.deadline(), None, "nothing was opened");
    hear(&mut two, &json!({"id": 4, "ask": "agent.start"})).0.unwrap();
    let answer = json(&two.answer(4, Ok(huge)).unwrap());
    assert_eq!(answer["no"]["code"], TOO_LARGE, "an answer too large is a refusal, not silence");

    let text = "é".repeat(MAX_TEXT_BYTES);
    assert_eq!(Refusal::new("c", &text).text.len(), MAX_TEXT_BYTES, "whole characters");
    let can: BTreeMap<_, _> = (0..MAX_CAPABILITIES + 9).map(|n| (format!("c{n}"), 1)).collect();
    let (mut talk, _) = Talk::new(about(1), T0);
    let hello = json!({"hello": {
        "speaks": [1], "machine": "m", "run": "r", "release": text, "can": can,
    }});
    let Ok(Some(Heard::Greeted(peer))) = hear(&mut talk, &hello).0 else { panic!("no greeting") };
    assert_eq!(peer.release.len(), MAX_TEXT_BYTES);
    assert_eq!(peer.capabilities().count(), MAX_CAPABILITIES);
}

#[test]
fn a_machine_id_reads_back() {
    let id = MachineId::from_random(*b"sixteen bytes ok");
    assert_eq!(MachineId::parse(id.as_str()), Some(id.clone()));
    assert_eq!(id.to_string().len(), 32, "all 128 bits");
    assert_ne!(id, machine(1));
    for bad in ["", "A", "a b", "a/b", &"a".repeat(MAX_NAME_BYTES + 1)] {
        assert_eq!(MachineId::parse(bad), None, "{bad}");
    }
}
