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

use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::Tier;
use eileen_contracts::mesh::{
    MAX_WANT_BYTES, MAX_WANT_ITEMS, Want, WantCovers, WantNeed, WantReason, WantText,
};
use eileen_core::shell::Access;
use eileen_core::tiers::{Reason, Verdict, Why};
use eileen_harness::locate::ClaudeVersion;
use eileen_mesh::permit::digest;
use serde_json::Value;

use super::{TOO_LONG, TOO_MUCH};

/// How long a person has to answer, in seconds.
// FIXME(BUILD.md 6.13, S2): this is what `approvals.deadline_min` is unless somebody changed it. A
// node has to hand on that setting beside `routing` once it reads any.
pub(in crate::mesh) const ANSWER_WITHIN_S: u32 = 30 * 60;
/// How long the bypass mode has, which answers at once or not at all.
pub(super) const MODE_WITHIN_S: u32 = 20;

/// The first claude CLI that leaves every shell line to a shell when it is told to, with
/// `CLAUDE_CODE_DISABLE_IN_PROCESS_SHELL_READS` (BUILD.md section 2.12).
pub(in crate::mesh) const LEAVES_LINES: ClaudeVersion =
    ClaudeVersion { major: 2, minor: 1, patch: 333 };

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

/// What is known of a call beside what stands in it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Known<'a> {
    /// What the rule found it to be.
    pub(super) verdict: &'a Verdict,
    /// Whether the CLI may answer it itself.
    pub(super) itself: bool,
    /// Whether the agent may have read before it what is not its own.
    pub(super) has_read: bool,
    /// Whether the bypass mode is on.
    pub(super) under_mode: bool,
}

/// What the person is asked about the call of `tool` with `input` in `folder`, or what the agent
/// hears when that is more than a person can judge.
pub(super) fn want(
    tool: &str,
    input: &Value,
    folder: &str,
    Known { verdict, itself, has_read, under_mode }: Known<'_>,
) -> Result<Want, &'static str> {
    if is_too_long(tool, input) {
        return Err(TOO_LONG);
    }
    let reasons = &verdict.reasons;
    let mut why = why(reasons, itself);
    // Of what uses the web the rule says so itself.
    if has_read && !reasons.iter().any(|one| one.why == Why::WebAfterPrivate) {
        why.push(WantReason { rule: text("has_read"), text: text(HAS_READ), about: None });
    }
    let too_much = why.len() > MAX_WANT_ITEMS;
    if too_much && !under_mode {
        return Err(TOO_MUCH);
    }
    why.truncate(MAX_WANT_ITEMS);
    // No person gets to see the one that names only some of its reasons.
    let needs = if too_much { vec![WantNeed::Bypass] } else { needs(verdict) };
    let waits_s = if needs == [WantNeed::Bypass] { MODE_WITHIN_S } else { ANSWER_WITHIN_S };
    // The agent changes the project between two builds, and a yes to it is a yes to that.
    let builds =
        !itself && !reasons.is_empty() && reasons.iter().all(|one| one.why == Why::RunsProject);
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

/// What it takes to allow a call that the rule found to be `verdict`.
// FIXME(#1204): a call that wipes a home folder or a disk needs the person's finger too, each time,
// and the bypass mode does not stand in for that. Until the rule says which does, the mode alone lets
// one run, so this module may not reach `main` before that change. The test of it is
// `mesh::agent::tests::mode::the_mode_alone_lets_a_wipe_run`.
fn needs(verdict: &Verdict) -> Vec<WantNeed> {
    vec![if verdict.tier == Tier::Blocked { WantNeed::Bypass } else { WantNeed::Yes }]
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

/// All `reasons`, for the person, and that the CLI may answer the call `itself`.
fn why(reasons: &[Reason], itself: bool) -> Vec<WantReason> {
    let reason = |reason: &Reason| {
        let (rule, words) = rule(reason.why);
        let about = reason.about.get().get();
        let about = (!about.is_empty()).then(|| text(about));
        WantReason { rule: text(rule), text: text(words), about }
    };
    let mut why: Vec<_> = reasons.iter().map(reason).collect();
    if itself {
        let words = format!(
            "The claude CLI on the agent's computer may be older than {LEAVES_LINES}, and then it \
             may read this line in its own way. Update it there to be asked less."
        );
        why.push(WantReason { rule: text("old_cli"), text: Untrusted::new(words), about: None });
    }
    why
}

/// The same for the agent, in one text. That may leave some out, since nobody decides by it.
pub(super) fn because(reasons: &[Reason], itself: bool) -> String {
    let one = |WantReason { rule: _, text, about }| match about {
        Some(about) => format!("{}: {:?}.", text.get().trim_end_matches('.'), about.get()),
        None => text.into_inner(),
    };
    let all = why(reasons, itself);
    let more = all.len().saturating_sub(MAX_WANT_ITEMS);
    let mut said: Vec<_> = all.into_iter().take(MAX_WANT_ITEMS).map(one).collect();
    if more > 0 {
        said.push(format!("And {more} more."));
    }
    said.join(" ")
}

/// The name of a rule, and what it says of a call that it stopped.
///
/// This belongs to [`eileen_core::tiers`], since the core's own approvals have to say the same.
const fn rule(why: Why) -> (&'static str, &'static str) {
    match why {
        Why::EileenData => ("eileen_data", "It uses Eileen's own files."),
        Why::VendorSignIn => ("vendor_sign_in", "It uses the file with an AI vendor's sign-in."),
        Why::Credential => ("credential", "It uses a store of passwords, keys or tokens."),
        Why::BrowserProfile => ("browser_profile", "It uses a browser's cookies and passwords."),
        Why::Snapshot => ("snapshot", "It changes the skills that Eileen gave the agent."),
        Why::VendorFolder => {
            ("vendor_folder", "It changes what other sessions of an AI tool load when they start.")
        }
        Why::SecuritySetting => {
            ("security_setting", "It changes a security setting, or reads what one guards.")
        }
        Why::OtherRights => ("other_rights", "It takes the rights of another user."),
        Why::Subagent => ("subagent", "It starts another agent."),
        Why::NotItsTool => ("not_its_tool", "It is a tool that agents do not have."),

        Why::Unclear(_) => ("unclear", "Only a shell can tell what this line does."),
        Why::PowerShell => ("powershell", "Eileen cannot read PowerShell."),
        Why::Field => ("field", "It has a part that Eileen does not know."),
        Why::SandboxOff => ("sandbox_off", "It asks to run outside the sandbox."),
        Why::Unplaced => ("unplaced", "Eileen cannot tell where this path leads."),
        Why::GitInternals => ("git_internals", "It may change what git keeps for itself."),
        Why::GitSetting => {
            ("git_setting", "It sets which configuration, repository or program git uses.")
        }
        Why::NoRepository => {
            ("no_repository", "Eileen cannot tell which repository this git command uses.")
        }
        Why::MayWrite => {
            ("may_write", "Eileen does not know what this does to a place that nothing may change.")
        }
        Why::RunsOthers => ("runs_others", "It runs whatever its words or its input say."),
        Why::UnknownAmongOthers => {
            ("unknown_among_others", "Eileen does not know this one of its commands.")
        }

        Why::Outside(Access::Read) => ("outside", "It reads outside the agent's folder."),
        Why::Outside(Access::Write) => ("outside", "It writes outside the agent's folder."),
        Why::Outside(Access::Either) => {
            ("outside", "It may read or write outside the agent's folder.")
        }
        Why::Toolchain => ("toolchain", "It changes a folder with programs that builds use."),
        Why::Hooks => {
            ("hooks", "It runs the repository's hooks, which the agent may have written.")
        }
        Why::NamedProgram => (
            "named_program",
            "It may run a program that the repository's settings name, and that the agent may have \
             written.",
        ),
        Why::OtherRepository => {
            ("other_repository", "It uses a repository that is not the agent's.")
        }
        Why::RunsProject => {
            ("runs_project", "It runs the project's code, which the agent may have written.")
        }
        Why::Network => ("network", "It uses the network."),
        Why::WebAfterPrivate => {
            ("web_after_private", "It could tell the web what the agent read outside its folder.")
        }
        Why::UnknownCommand => ("unknown_command", "Eileen does not know this command."),
        Why::EileenTool => ("eileen_tool", "It is a tool of Eileen's that needs a yes."),
        Why::OtherServer => ("other_server", "It is a tool of another program."),
    }
}

fn text(text: &str) -> Untrusted<String> {
    Untrusted::new(text.to_owned())
}
