//! What a person reads of a call that waits for their yes: the whole call, and why it waits.
//!
//! - **Nothing is left out and nothing is cut.** The main parts of a tool's input have names of
//!   their own. Whatever else it holds is shown as JSON, also a field that nothing here knows. So
//!   two calls that look the same are the same.
//! - **Each reason stands there.** The one left out could be the one that matters.
//! - **One that is too long to read is not shown at all**, and nobody is asked about it. The same
//!   holds for one with more reasons than a request can name, except that the bypass mode can allow
//!   that one: nobody judges by its reasons there.
//! - **The agent's own words are marked.** What it says that a command does may be wrong.

#[cfg(test)]
mod tests;

use eileen_contracts::ids::{Personal, Untrusted};
use eileen_contracts::mesh::{
    MAX_WANT_BYTES, MAX_WANT_ITEMS, Want, WantCovers, WantNeed, WantReason, WantText,
};
use eileen_core::tiers::{Reason, Takes, Verdict, Why, Wipe, Yes};
use eileen_mesh::permit::digest;
use serde_json::Value;

use super::{TOO_LONG, TOO_MUCH};

/// How long a person has to answer, in seconds.
// FIXME(BUILD.md 6.13, S2): this is what `approvals.deadline_min` is unless somebody changed it. A
// node has to hand on that setting beside `routing` once it reads any.
pub(in crate::mesh) const ANSWER_WITHIN_S: u32 = 30 * 60;
/// How long the bypass mode has, which answers at once or not at all.
pub(super) const MODE_WITHIN_S: u32 = 20;

/// What a command is called. By this name the home finds the one that it puts into the sentence of
/// the system's own window, where the person gives their finger.
const COMMAND: &str = "command";
/// What the agent's own words about a command are called. They do nothing, so the home leaves out of
/// that sentence what has this name.
const AGENT_SAYS: &str = "the agent says";

/// The parts of a tool's input that have a name of their own, in the order to read them.
const PARTS: &[(&str, &[(&str, &str)])] = &[
    ("Bash", &[("command", COMMAND), ("description", AGENT_SAYS)]),
    ("PowerShell", &[("command", COMMAND), ("description", AGENT_SAYS)]),
    ("Write", &[("file_path", "file"), ("content", "content")]),
    (
        "Edit",
        &[
            ("file_path", "file"),
            ("old_string", "old text"),
            ("new_string", "new text"),
            (REPLACE_ALL, "replace all"),
        ],
    ),
    ("WebFetch", &[("url", "address"), ("prompt", "question")]),
];
/// The one of them that is no text.
const REPLACE_ALL: &str = "replace_all";
/// Why the CLI asks for what Eileen would let run.
pub(super) const CLI_ASKS: &str = "Claude Code itself asks before it does this.";
/// The name of a whole input of which no part has one.
const INPUT: &str = "input";
/// The name of what is left of any other.
const REST: &str = "other settings";

/// What a request says once the agent may have read what is not its own.
const HAS_READ: &str =
    "The agent may have read something outside its folder before, and could pass it on.";

/// What stands around a call of an agent.
#[derive(Debug, Clone, Copy)]
pub(super) struct Around<'a> {
    /// The agent's folder.
    pub(super) folder: &'a str,
    /// Whether the agent may have read before it what is not its own.
    pub(super) has_read: bool,
    /// Whether the bypass mode is on.
    pub(super) under_mode: bool,
}

/// What the person is asked about the call of `tool` with `input`, which the rule found to be
/// `verdict` and which needs `needs`, or what the agent hears when that is more than a person can
/// judge.
pub(super) fn want(
    tool: &str,
    input: &Value,
    verdict: &Verdict,
    mut needs: Vec<WantNeed>,
    around: Around<'_>,
) -> Result<Want, &'static str> {
    let Around { folder, has_read, under_mode } = around;
    if is_too_long(tool, input) {
        return Err(TOO_LONG);
    }
    let reasons = &verdict.reasons;
    let mut why = why(verdict);
    // Of what uses the web the rule says so itself.
    if has_read && !reasons.iter().any(|one| one.why == Why::WebAfterPrivate) {
        why.push(WantReason { rule: text("has_read"), text: text(HAS_READ), about: None });
    }
    let too_much = why.len() > MAX_WANT_ITEMS;
    if too_much && (!under_mode || needs.contains(&WantNeed::Finger)) {
        return Err(TOO_MUCH);
    }
    why.truncate(MAX_WANT_ITEMS);
    if too_much {
        // No person gets to see the one that names only some of its reasons.
        needs = vec![WantNeed::Bypass];
    }
    let waits_s = if needs == [WantNeed::Bypass] { MODE_WITHIN_S } else { ANSWER_WITHIN_S };
    // The agent changes the project between two builds, and a yes to it is a yes to that.
    let builds = verdict.wipes.is_none()
        && !reasons.is_empty()
        && reasons.iter().all(|one| one.why == Why::RunsProject);
    Ok(Want {
        tool: text(tool),
        folder: text(folder),
        shows: shows(tool, input),
        needs,
        covers: if builds { WantCovers::SameCall } else { WantCovers::ThisCall },
        why,
        waits_s,
    })
}

/// What the home is asked about the call of `tool` with `input` in `folder`, which the CLI asks for by
/// itself. `None` when it is too long. That is for the bypass mode alone: outside its own bypass, the
/// CLI refuses it and asks nobody.
pub(super) fn of_the_cli(tool: &str, input: &Value, folder: &str) -> Option<Want> {
    if is_too_long(tool, input) {
        return None;
    }
    Some(Want {
        tool: text(tool),
        folder: text(folder),
        shows: shows(tool, input),
        needs: vec![WantNeed::Bypass],
        covers: WantCovers::ThisCall,
        why: vec![WantReason { rule: text("cli_asks"), text: text(CLI_ASKS), about: None }],
        waits_s: MODE_WITHIN_S,
    })
}

/// Whether nobody can be asked about a call of `tool` with `input`: it is over the contract's limit
/// for all of it. So what waits here is small.
fn is_too_long(tool: &str, input: &Value) -> bool {
    tool.len().saturating_add(input.to_string().len()) > MAX_WANT_BYTES
}

/// What the call of `want` is known by when it comes again: all of it but what the agent says about
/// it, which does nothing. A model finds other words each time.
pub(super) fn known_by(want: &Want) -> Option<String> {
    let mut want = want.clone();
    want.shows.retain(|part| part.what.get() != AGENT_SAYS);
    digest(&want)
}

/// What the home is asked for when a call takes `takes`, or `None` when it cannot give that. Every yes
/// at the home is one by hand beside the whole call.
pub(super) fn needs(takes: Takes) -> Option<Vec<WantNeed>> {
    match takes {
        Takes::Nothing | Takes::Never => None,
        Takes::Yes(Yes::Any | Yes::ByHand) => Some(vec![WantNeed::Yes]),
        Takes::Yes(Yes::Finger) => Some(vec![WantNeed::Finger]),
        Takes::Mode { finger: false } => Some(vec![WantNeed::Bypass]),
        Takes::Mode { finger: true } => Some(vec![WantNeed::Bypass, WantNeed::Finger]),
    }
}

/// The whole `input` of a call of `tool`, in parts.
fn shows(tool: &str, input: &Value) -> Vec<WantText> {
    let part = |what, words| WantText { what: text(what), text: Untrusted::new(words) };
    let named = PARTS.iter().find(|(of, _)| *of == tool).map(|(_, named)| *named);
    let mut rest = input.clone();
    let mut shows = Vec::new();
    if let Value::Object(fields) = &mut rest {
        for (field, what) in named.unwrap_or_default() {
            // One that has another type than it should is part of the rest.
            if let Some(words) = fields.get(*field).and_then(|value| plain(field, value)) {
                fields.remove(*field);
                shows.push(part(what, words));
            }
        }
    }
    if shows.is_empty() {
        shows.push(part(INPUT, rest.to_string()));
    } else if rest.as_object().is_some_and(|fields| !fields.is_empty()) {
        shows.push(part(REST, rest.to_string()));
    }
    shows
}

/// The `value` of a part that has a name, without the marks of JSON.
fn plain(field: &str, value: &Value) -> Option<String> {
    if field == REPLACE_ALL {
        value.as_bool().map(|all| if all { "yes" } else { "no" }.to_owned())
    } else {
        value.as_str().map(str::to_owned)
    }
}

/// Why the call of `verdict` needs a yes, for the person: that it wipes something, which matters most,
/// and each reason of the rule.
fn why(verdict: &Verdict) -> Vec<WantReason> {
    let reason = |rule: &str, words: &str, about: &Untrusted<Personal<String>>| {
        let about = about.get().get();
        let about = (!about.is_empty()).then(|| text(about));
        WantReason { rule: text(rule), text: text(words), about }
    };
    let wipe = verdict.wipes.iter().map(|wipe| reason(Wipe::RULE, wipe.words(), &wipe.about));
    let reasons = verdict.reasons.iter();
    wipe.chain(reasons.map(|one| reason(one.why.rule(), one.why.words(), &one.about))).collect()
}

/// The same for the agent, in one text, after that it reaches Eileen's own files, which no person is
/// asked about. That may leave some reasons out, since nobody decides by it.
pub(super) fn because(verdict: &Verdict) -> String {
    let own = verdict.reaches_eileen
        && !verdict.reasons.iter().any(|reason| reason.why == Why::EileenData);
    let own = own.then(|| Why::EileenData.words().to_owned());
    let rule = verdict.wipes.iter().map(Wipe::sentence);
    let rule = rule.chain(verdict.reasons.iter().map(Reason::sentence)).map(Personal::into_inner);
    let mut all = own.into_iter().chain(rule);
    let mut said: Vec<_> = all.by_ref().take(MAX_WANT_ITEMS).collect();
    let more = all.count();
    if more > 0 {
        said.push(format!("And {more} more."));
    }
    said.join(" ")
}

fn text(text: &str) -> Untrusted<String> {
    Untrusted::new(text.to_owned())
}
