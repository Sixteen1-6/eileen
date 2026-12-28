//! What is particular to `desktop_set_value`: the text that it puts into a field, and what the field
//! holds then. All else is as for a press ([`super::press`]).
//!
//! - **A text goes in as the user can be shown it.** What nobody would see in a question is taken out
//!   of it first.
//! - **The answer goes by what the field holds afterwards.** An app can refuse a text or write it in
//!   its own way (`1,934`), and the user can be typing there. The platform's `Verification` says
//!   `holds`, with the text or the number that is there now, `kept` when that is what was there
//!   before and not what was asked for, and `gone`, `begun` and `answered` as after a press.
//! - **What else has changed is told.** A field needs the cursor for a while, which the user can have
//!   somewhere in that app. When the platform knows of such a change, `observed` is an object, with
//!   what the field holds under `now` and a list under `also` ([`Also`]).
//! - **What a field held before is the user's,** so an answer never shows that, nor a text that is
//!   much longer than the one that was put there.

use eileen_contracts::core_io::Verification;
use eileen_contracts::desktop::sanitize;
use serde_json::Value;

use super::Failure;

/// The most characters that go into a field at once.
pub(super) const LONGEST_TEXT: usize = 10_000;

/// How many characters more than twice as long a text can be and still be an app's own way of writing
/// what was put there.
const MORE: usize = 20;

/// How far apart two numbers can be and still be the same one, as a part of the larger one.
const NEAR: f64 = 1e-6;

/// What a field holds once a text was put there, as far as anybody knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Holds {
    /// That text.
    It,
    /// Another one, which is not told when it is much longer.
    Another(Option<String>),
    /// What it held before.
    WhatItHeld,
    /// Nothing: it is not there any more.
    Gone,
    /// Nobody knows yet, because its app is not done.
    Begun,
    /// Nobody can read it.
    Unknown,
}

/// What has changed besides that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Also {
    /// `replaced`: a text is gone that was not put there from here.
    Replaced,
    /// `here`: the cursor is in the field now, where the user did not have it.
    Here,
    /// `moved`: the cursor is neither in the field nor where the user had it.
    Moved,
}

/// The text of a call as it goes into a field.
pub(super) fn text_of(value: &str) -> Result<String, Failure> {
    let text = sanitize(value, LONGEST_TEXT + 1).into_inner();
    if text.chars().nth(LONGEST_TEXT).is_some() { Err(Failure::TooLong) } else { Ok(text) }
}

impl Holds {
    /// What the platform found after `text` was put there.
    pub(super) fn after(text: &str, checked: &Verification) -> Self {
        let observed = checked.observed.get();
        let now = observed.get("now").unwrap_or(observed);
        let (is_it, now) = match (checked.kind.as_str(), now) {
            ("holds", Value::String(now)) => {
                let now = sanitize(now, LONGEST_TEXT + 1).into_inner();
                (now == text, now)
            }
            ("holds", Value::Number(now)) => {
                let both = now.as_f64().zip(text.trim().parse().ok());
                (both.is_some_and(|(now, asked)| is_near(now, asked)), now.to_string())
            }
            ("kept", _) => return Self::WhatItHeld,
            ("gone", _) => return Self::Gone,
            ("begun", _) => return Self::Begun,
            _ => return Self::Unknown,
        };
        let is_long = now.chars().nth(2 * text.chars().count() + MORE).is_some();
        if is_it { Self::It } else { Self::Another((!is_long).then_some(now)) }
    }

    /// What goes with the answer for whoever checks the step: the text that is there now, when that
    /// is told.
    pub(super) fn seen(&self, text: &str) -> Value {
        match self {
            Self::It => text.into(),
            Self::Another(Some(now)) => now.as_str().into(),
            Self::Another(None) | Self::WhatItHeld | Self::Gone | Self::Begun | Self::Unknown => {
                Value::Null
            }
        }
    }
}

impl Also {
    /// What the platform found besides what the field holds.
    pub(super) fn after(checked: &Verification) -> Vec<Self> {
        let also = checked.observed.get().get("also").and_then(Value::as_array);
        let known = |also: &Value| match also.as_str()? {
            "replaced" => Some(Self::Replaced),
            "here" => Some(Self::Here),
            "moved" => Some(Self::Moved),
            _ => None,
        };
        also.into_iter().flatten().filter_map(known).collect()
    }
}

/// Whether two numbers are the same but for how a computer rounds them.
fn is_near(one: f64, other: f64) -> bool {
    (one - other).abs() <= NEAR * one.abs().max(other.abs())
}
