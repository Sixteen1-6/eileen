//! The lines in these tests have the form that codex-cli 0.180.0-alpha.5.1 gives in the schema that
//! it prints of itself, with contents made up for the test. Somebody compared the two by hand.

use serde_json::{Value, json};

use super::events::Event;
use super::questions::Question;
use super::requests::{ReadConfig, Request};
use super::*;

/// The kinds of event that are read, by their names.
const EVENTS: [&str; 10] = [
    "turn/started",
    "turn/completed",
    "turn/plan/updated",
    "item/started",
    "item/completed",
    "error",
    "hook/completed",
    "account/rateLimits/updated",
    "thread/tokenUsage/updated",
    "configWarning",
];
/// The kinds of question that can get a yes.
const QUESTIONS: [&str; 3] = [
    "item/commandExecution/requestApproval",
    "item/fileChange/requestApproval",
    "mcpServer/elicitation/request",
];

pub(super) fn raw<T>(value: T) -> Raw<T> {
    Untrusted::new(Personal::new(value))
}

pub(super) fn text(value: &str) -> Raw<String> {
    raw(value.to_owned())
}

/// An event's line, read.
pub(super) fn told(method: &str, params: &Value) -> Event {
    let line = json!({ "method": method, "params": params }).to_string();
    let line = parse(line.as_bytes());
    let Line::Event(event) = line else { panic!("{method} is {line:?}") };
    event
}

/// A question's line, read.
pub(super) fn asked(method: &str, params: &Value) -> Question {
    let line = json!({ "id": 4, "method": method, "params": params }).to_string();
    let line = parse(line.as_bytes());
    let Line::Question(Id::Number(4), question) = line else { panic!("{method} is {line:?}") };
    question
}

/// The answer to an `R`, read from its result.
pub(super) fn answered<R: Request>(result: &Value) -> Result<R::Answer, NoAnswer> {
    let line = json!({ "id": 1, "result": result }).to_string();
    assert_eq!(parse(line.as_bytes()), Line::Answer(Id::Number(1)), "the line of an answer");
    answer::<R>(line.as_bytes())
}

/// A line of one byte more than is read, which begins as `start` does.
fn too_long(start: &str) -> Vec<u8> {
    let mut line = start.as_bytes().to_vec();
    line.resize(MAX_LINE_BYTES + 1, b'x');
    line
}

#[test]
fn a_line_is_an_answer_an_event_or_a_question_by_its_names() {
    let unknown = |name: &str| Event::Unknown(name.to_owned());
    for (line, expected) in [
        (r#"{"id":7,"result":{}}"#, Line::Answer(Id::Number(7))),
        (r#"{"id":7,"result":null}"#, Line::Answer(Id::Number(7))),
        (r#"{"id":"x-7","error":{"code":1,"message":"no"}}"#, Line::Answer(Id::Text("x-7".into()))),
        (r#"{"method":"skills/changed","params":{}}"#, Line::Event(unknown("skills/changed"))),
        (r#"{"method":"skills/changed"}"#, Line::Event(unknown("skills/changed"))),
        (
            r#"{"id":0,"method":"item/tool/call","params":{},"trace":{"id":3}}"#,
            Line::Question(Id::Number(0), Question::Unknown("item/tool/call".into())),
        ),
    ] {
        assert_eq!(parse(line.as_bytes()), expected, "{line}");
    }
}

#[test]
fn a_line_that_is_none_of_them_is_malformed() {
    let (not_json, not_ours) =
        ("the line is not one JSON object", "the line is no request, answer or event");
    for (line, expected) in [
        ("", not_json),
        ("null", not_json),
        ("[]", not_json),
        ("Codex is starting", not_json),
        (r#"{"id":1,"result":{}"#, not_json),
        (r#"{"id":1,"result":{}} {}"#, not_json),
        (r#"{"id":1.5,"result":{}}"#, not_json),
        (r#"{"id":null,"result":{}}"#, not_json),
        (r#"{"id":1,"id":2,"result":{}}"#, not_json),
        (r#"{"id":1,"result":{},"result":{}}"#, not_json),
        (r#"{"id":1,"error":{},"error":{}}"#, not_json),
        (r#"{"method":"error","method":"turn/completed","params":{}}"#, not_json),
        ("{}", not_ours),
        (r#"{"id":1}"#, not_ours),
        (r#"{"result":{}}"#, not_ours),
        (r#"{"id":1,"result":{},"error":{}}"#, not_ours),
        (r#"{"id":1,"method":"skills/changed","result":{}}"#, not_ours),
        (r#"{"method":"error","error":{}}"#, not_ours),
        (r#"{"id":1,"method":"error","params":{}}"#, "the line asks what is an event"),
        (
            r#"{"method":"item/fileChange/requestApproval","params":{}}"#,
            "the line tells what is a question",
        ),
        (r#"{"id":9223372036854775808,"result":{}}"#, not_json),
        (r#"{"id":[1],"result":{}}"#, not_json),
    ] {
        let line_len = u32::try_from(line.len()).unwrap();
        let malformed = Line::Malformed { line_len, reason: expected };
        assert_eq!(parse(line.as_bytes()), malformed, "{line}");
    }
}

#[test]
fn a_name_that_nobody_knows_is_kept_up_to_64_bytes() {
    // The 64th byte is the first of the two that `é` has.
    let name = format!("{}éé", "n".repeat(63));
    let cut = "n".repeat(63);
    assert_eq!(told(&name, &json!({})), Event::Unknown(cut.clone()), "an event");
    assert_eq!(asked(&name, &json!({})), Question::Unknown(cut), "a question");
}

#[test]
fn what_is_known_and_cannot_be_read_is_not_taken_for_unknown() {
    for method in EVENTS {
        for params in [json!({}), Value::Null, json!({ "threadId": 5 })] {
            let event = told(method, &params);
            let empty = matches!(
                event,
                Event::TurnStarted(None)
                    | Event::TurnEnded(None)
                    | Event::Plan(None)
                    | Event::ItemStarted(None)
                    | Event::ItemEnded(None)
                    | Event::Error(None)
                    | Event::HookRan(None)
                    | Event::Limits(None)
                    | Event::Tokens(None)
                    | Event::Warning(None)
            );
            assert!(empty, "{method} with {params} is {event:?}");
        }
    }
    for method in QUESTIONS {
        let question = asked(method, &json!({}));
        let empty = matches!(
            question,
            Question::Command(None) | Question::Patch(None) | Question::Server(None)
        );
        assert!(empty, "{method} is {question:?}");
    }
}

#[test]
fn a_line_that_is_too_long_is_named_and_not_read() {
    let turn = r#"{"method":"turn/completed","params":{"threadId":"t","turn":{"id":"u","items":[""#;
    assert_eq!(parse(&too_long(turn)), Line::Event(Event::TurnEnded(None)), "an event");

    let patch = r#"{"id":3,"method":"item/fileChange/requestApproval","params":{"reason":""#;
    let question = Line::Question(Id::Number(3), Question::Patch(None));
    assert_eq!(parse(&too_long(patch)), question, "a question");

    let result = too_long(r#"{"id":2,"result":{"config":{"model":""#);
    assert_eq!(parse(&result), Line::Answer(Id::Number(2)), "an answer");
    assert_eq!(answer::<ReadConfig>(&result), Err(NoAnswer::TooLong), "whoever asked is told");

    let nameless = Line::Malformed {
        line_len: u32::try_from(MAX_LINE_BYTES).unwrap() + 1,
        reason: "the line is no request, answer or event",
    };
    assert_eq!(parse(&too_long(r#"{"params":""#)), nameless, "without a name before the cut");
    assert_eq!(parse(&too_long("")), nameless, "no message at all");

    // Whole and valid, and still one byte too long.
    let mut warning = br#"{"method":"configWarning","params":{"summary":"s"}}"#.to_vec();
    assert!(matches!(parse(&warning), Line::Event(Event::Warning(Some(_)))), "it is a warning");
    warning.resize(MAX_LINE_BYTES, b' ');
    assert!(matches!(parse(&warning), Line::Event(Event::Warning(Some(_)))), "of the longest kind");
    warning.push(b' ');
    assert_eq!(parse(&warning), Line::Event(Event::Warning(None)), "and then of one byte more");
}

#[test]
fn a_cut_line_names_what_the_whole_one_does_or_nothing() {
    for line in [
        r#"{"id":1234,"method":"item/fileChange/requestApproval","params":{"itemId":"call_1"}}"#,
        r#"{"id":-56,"result":{"thread":{"id":"t"}}}"#,
        r#"{"id":"text \" é","error":{"code":-32600,"message":"no"}}"#,
        r#"{"params":{"id":99},"method":"turn/completed","id":78}"#,
    ] {
        let (named, whole) = Head::read(line.as_bytes());
        assert!(whole, "{line} is whole");
        for end in 0..line.len() {
            let (head, whole) = Head::read(&line.as_bytes()[..end]);
            assert!(!whole, "{line} is cut at {end}");
            assert!(head.id.is_none() || head.id == named.id, "{line} at {end}: {head:?}");
            assert!(head.method.is_none() || head.method == named.method, "{line} at {end}");
            assert!(!head.result || named.result, "{line} at {end}: {head:?}");
            assert!(!head.error || named.error, "{line} at {end}: {head:?}");
        }
    }
}
