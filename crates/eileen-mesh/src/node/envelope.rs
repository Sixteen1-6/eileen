//! The JSON objects between two nodes. A message is one of:
//!
//! - `{"hello": {"speaks": [1], "machine": "…", "run": "…", "release": "…", "can": {"…": 1}}}`
//! - `{"id": 7, "ask": "…", "with": {…}}`
//! - `{"id": 7, "ok": {…}}` or `{"id": 7, "no": {"code": "…", "text": "…"}}`
//! - `{"event": "…", "with": {…}}`
//!
//! What is missing but not needed reads as empty; what is not known is passed over.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{
    About, BAD_REQUEST, Body, MAX_CAPABILITIES, MachineId, Refusal, RunId, VERSIONS, cut, is_name,
};

/// A version no release will ever speak, and a capability none will have.
const NEVER: (u64, &str) = (4_000_000_000, "x-never");

/// A message as read.
#[derive(Debug, PartialEq)]
pub(super) enum Message {
    Hello(Hello),
    Ask {
        id: u64,
        name: String,
        with: Body,
    },
    /// A request with an id but no usable name.
    Unusable {
        id: u64,
    },
    Answer {
        id: u64,
        answer: Result<Body, Refusal>,
    },
    Event {
        name: String,
        with: Body,
    },
    /// A kind this build does not know.
    Other,
}

#[derive(Debug, PartialEq)]
pub(super) struct Hello {
    pub(super) speaks: Vec<u64>,
    pub(super) machine: Option<MachineId>,
    pub(super) run: Option<RunId>,
    pub(super) release: String,
    pub(super) can: BTreeMap<String, u64>,
}

/// Reads one message. `None` when it is not a JSON object, which no version sends.
pub(super) fn read(message: &[u8]) -> Option<Message> {
    let Ok(Value::Object(mut fields)) = serde_json::from_slice(message) else { return None };
    if let Some(Value::Object(hello)) = fields.remove("hello") {
        return Some(Message::Hello(read_hello(&hello)));
    }
    let with = body(fields.remove("with"));
    if let Some(Value::String(name)) = fields.get("event") {
        return Some(if is_name(name) {
            Message::Event { name: name.clone(), with }
        } else {
            Message::Other
        });
    }
    let Some(id) = fields.get("id").and_then(Value::as_u64) else { return Some(Message::Other) };
    if let Some(ask) = fields.get("ask") {
        return Some(match ask.as_str().filter(|name| is_name(name)) {
            Some(name) => Message::Ask { id, name: name.to_owned(), with },
            None => Message::Unusable { id },
        });
    }
    if let Some(no) = fields.get("no") {
        let text = |key| no.get(key).and_then(Value::as_str).unwrap_or_default();
        let code = Some(text("code")).filter(|code| is_name(code)).unwrap_or(BAD_REQUEST);
        return Some(Message::Answer { id, answer: Err(Refusal::new(code, text("text"))) });
    }
    Some(match fields.remove("ok") {
        Some(ok) => Message::Answer { id, answer: Ok(body(Some(ok))) },
        None => Message::Other,
    })
}

fn body(value: Option<Value>) -> Body {
    if let Some(Value::Object(body)) = value { body } else { Body::new() }
}

fn read_hello(hello: &Body) -> Hello {
    let text = |key| hello.get(key).and_then(Value::as_str);
    let speaks = hello.get("speaks").and_then(Value::as_array);
    let can = hello.get("can").and_then(Value::as_object);
    Hello {
        speaks: speaks.into_iter().flatten().filter_map(Value::as_u64).collect(),
        machine: text("machine").and_then(MachineId::parse),
        run: text("run").and_then(RunId::parse),
        release: cut(text("release").unwrap_or_default()),
        can: can
            .into_iter()
            .flatten()
            .filter_map(|(name, version)| Some((name.clone(), version.as_u64()?)))
            .filter(|(name, _)| is_name(name))
            .take(MAX_CAPABILITIES)
            .collect(),
    }
}

pub(super) fn hello(about: &About) -> Vec<u8> {
    let mut can = about.can.clone();
    can.insert(NEVER.1.to_owned(), 1);
    let speaks: Vec<u64> = VERSIONS.into_iter().chain([NEVER.0]).collect();
    write(&json!({"hello": {
        "speaks": speaks,
        "machine": about.machine.as_str(),
        "run": about.run.as_str(),
        "release": cut(&about.release),
        "can": can,
    }}))
}

pub(super) fn ask(id: u64, name: &str, with: &Body) -> Vec<u8> {
    write(&json!({"id": id, "ask": name, "with": with}))
}

pub(super) fn answer(id: u64, answer: Result<Body, Refusal>) -> Vec<u8> {
    write(&match answer {
        Ok(body) => json!({"id": id, "ok": body}),
        Err(Refusal { code, text }) => json!({"id": id, "no": {"code": code, "text": cut(&text)}}),
    })
}

pub(super) fn event(name: &str, with: &Body) -> Vec<u8> {
    write(&json!({"event": name, "with": with}))
}

fn write(message: &Value) -> Vec<u8> {
    message.to_string().into_bytes()
}
