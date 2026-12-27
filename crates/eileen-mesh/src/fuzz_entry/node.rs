//! The `mesh_node` target's oracle: each line of the input is one message from the other node.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde_json::Value;

use crate::node::{
    About, Body, Heard, MAX_CAPABILITIES, MAX_NAME_BYTES, MAX_OPEN, MAX_TEXT_BYTES, MachineId,
    RunId, Talk,
};

const SERVES: &[&str] = &["agent.start"];

pub(super) fn holds(data: &[u8]) -> Result<(), &'static str> {
    let about = About {
        machine: MachineId::from_random([1; 16]),
        run: RunId::from_random([5; 16]),
        release: String::new(),
        can: BTreeMap::new(),
        serves: SERVES,
        expects: None,
    };
    let (mut talk, _) = Talk::new(about, Duration::ZERO);
    let (mut open, mut asked, mut greeted) = (BTreeSet::new(), BTreeSet::new(), false);
    for message in data.split(|byte| *byte == b'\n') {
        let object = matches!(serde_json::from_slice(message), Ok(Value::Object(_)));
        let mut out = Vec::new();
        let Ok(heard) = talk.receive(message, &mut out) else {
            return if greeted && object {
                Err("an object ended the conversation")
            } else {
                Ok(())
            };
        };
        if !object {
            return Err("something other than an object was heard");
        }
        if out.len() > 1 || (heard.is_some() && !out.is_empty()) {
            return Err("one message was heard and refused, or refused twice");
        }
        for refusal in &out {
            let refusal: Value =
                serde_json::from_slice(refusal).map_err(|_| "a refusal is not JSON")?;
            let id = refusal.get("id").and_then(Value::as_u64).ok_or("a refusal of nothing")?;
            if refusal.pointer("/no/code").is_none() || open.contains(&id) {
                return Err("a refusal that is none, or that settles an open request");
            }
        }
        match heard {
            Some(Heard::Greeted(peer)) => {
                if greeted || peer.release.len() > MAX_TEXT_BYTES {
                    return Err("greeted twice, or by a release past its limit");
                }
                if peer.capabilities().count() > MAX_CAPABILITIES {
                    return Err("more capabilities than the limit");
                }
                greeted = true;
                for _ in 0..4 {
                    let sent = talk.ask("agent.start", &Body::new(), Duration::ZERO);
                    asked.insert(sent.map_err(|_| "a greeted node cannot be asked")?.0);
                }
            }
            Some(Heard::Ask { id, name, .. }) => {
                if !SERVES.contains(&name.as_str()) || !open.insert(id) || open.len() > MAX_OPEN {
                    return Err("a request nobody serves, one open already, or one too many");
                }
                // Half are answered at once, so that both a full and an empty table are met.
                if id % 2 == 0 && open.remove(&id) && talk.answer(id, Ok(Body::new())).is_none() {
                    return Err("an open request could not be answered");
                }
            }
            Some(Heard::Answer { id, answer }) => {
                if !asked.remove(&id) {
                    return Err("an answer to nothing that was asked");
                }
                if answer.is_err_and(|refusal| {
                    refusal.code.len() > MAX_NAME_BYTES || refusal.text.len() > MAX_TEXT_BYTES
                }) {
                    return Err("a refusal past its limits");
                }
            }
            Some(Heard::Event { name, .. }) if name.is_empty() || name.len() > MAX_NAME_BYTES => {
                return Err("an event with a name past its limits");
            }
            Some(Heard::Expired(_)) => return Err("a message made a request expire"),
            Some(Heard::Event { .. }) | None => {}
        }
        if !greeted {
            return Err("something was heard before the greeting");
        }
    }
    if talk.end() != asked.into_iter().collect::<Vec<_>>() {
        return Err("the requests without an answer are not those that had none");
    }
    Ok(())
}
