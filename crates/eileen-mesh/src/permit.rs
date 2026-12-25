//! What a yes to an agent on another computer is for (BUILD.md section 3.3.18, rule 4).
//!
//! The two computers may run different releases of Eileen, so a [`Want`] can hold something that
//! the one where the person reads it does not know and leaves out. So a yes names what was shown
//! there by its [`digest`], which comes out the same only where nothing was left out, and the
//! agent's computer takes it only then (`allows`).
//!
//! It also says how far it goes. One that lasts is a choice of the person's own, where the request
//! offers it. What the bypass mode or a finger allowed ends with that call.
//!
//! # Prior art
//!
//! Read on 2026-12-24: Happy (ec72c10f), Paseo (bc15df2) and Codex (1c48bf80c5) name a request by
//! its id alone, so a client that shows half of one says yes to all of it.

#[cfg(test)]
pub(crate) mod tests;

use std::collections::BTreeMap;

use eileen_contracts::mesh::{PermitAgent, PermitAnswer, PermitBy, Want, WantCovers, WantNeed};
use serde_json::Value;

use crate::agents::NOT_SHOWN;
use crate::node::{BAD_REQUEST, Body, Refusal};

/// The fields that a yes does not depend on. How far it goes stands in the yes itself, so an older
/// Eileen can still allow one call where a later one offers more.
const LEFT_OUT: [&str; 3] = ["covers", "why", "waits_s"];

/// What names `want` in a [`PermitAgent`], as this release of Eileen reads it: BLAKE3, in hex, of
/// its JSON as RFC 8785 writes that, without what is null, what a yes could be for, why it asks and
/// how long it waits. What a later release adds counts, unless it is null. `None` for one that
/// cannot be written, which nobody can say yes to.
#[must_use]
pub fn digest(want: &Want) -> Option<String> {
    let Ok(Value::Object(fields)) = serde_json::to_value(want) else { return None };
    Some(blake3::hash(written(fields).as_bytes()).to_hex().to_string())
}

/// The text that the digest is of.
fn written(mut fields: Body) -> String {
    fields.retain(|name, _| !LEFT_OUT.contains(&name.as_str()));
    // Texts and lists of them, and no number, whose form RFC 8785 would settle too.
    canonical(Value::Object(fields)).to_string()
}

/// `value` with the names of each object in order, and without those that say nothing.
fn canonical(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(canonical).collect(),
        Value::Object(fields) => {
            let fields: BTreeMap<_, _> =
                fields.into_iter().filter(|(_, value)| !value.is_null()).collect();
            Value::Object(
                fields.into_iter().map(|(name, value)| (name, canonical(value))).collect(),
            )
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => value,
    }
}

/// Whether `permit` lets the call of `want` run; an error for an answer that settles nothing.
pub(crate) fn allows(want: &Want, permit: &PermitAgent) -> Result<bool, Refusal> {
    let lasts = match permit.answer {
        PermitAnswer::Deny => return Ok(false),
        PermitAnswer::Other => return Err(Refusal::new(BAD_REQUEST, "that is no yes and no no")),
        PermitAnswer::AllowOnce => false,
        PermitAnswer::AllowSame => true,
    };
    let needs = |need| want.needs.contains(&need);
    let enough = match permit.by {
        // A finger stands for a yes too, and nothing but the mode for the mode.
        PermitBy::Person => !needs(WantNeed::Bypass) && !needs(WantNeed::Other),
        PermitBy::Bypass => {
            !needs(WantNeed::Other) && (needs(WantNeed::Bypass) || !needs(WantNeed::Finger))
        }
        PermitBy::Rule | PermitBy::Other => false,
    };
    if !enough || want.needs.is_empty() {
        return Err(Refusal::new(BAD_REQUEST, "who said that yes cannot allow this"));
    }
    let may_last = want.covers == WantCovers::SameCall
        && permit.by == PermitBy::Person
        && !needs(WantNeed::Finger);
    if lasts && !may_last {
        return Err(Refusal::new(BAD_REQUEST, "a yes to this is for one call"));
    }
    if digest(want).as_ref() != Some(&permit.shown) {
        let why = "that yes is for something else than what this agent wants to do";
        return Err(Refusal::new(NOT_SHOWN, why));
    }
    Ok(true)
}
