//! What a worker's tool call is (BUILD.md section 2.12): its tier, whether only the user's own
//! hand can say yes to it, whether it reads something private, and why. A pure function of the
//! call and of the facts that the runtime adds to it, since the core cannot look at the disk.
//!
//! - **Tier 0 and 1**: it changes nothing, or something that is easy to undo.
//! - **Tier 2**: it needs the user's own yes; for some calls a yes by hand, because nobody could
//!   say in a sentence what they do. That is a click on the HUD or the system's own check of the
//!   person, beside the whole call, and never the voice.
//! - **Tier 3**: refused unless the user has allowed everything (section 2.12).
//!
//! [`claude_tool_tier`] says what a call is and no more. What becomes of it is a table of its own,
//! [`takes`] and [`decide`], for whoever lets it run, asks or refuses. What the function is not
//! told, it does not guess: a path or a repository without a fact, a field that no rule here knows
//! and a line that only a shell can read are tier 2 by hand.
//!
//! **What the facts cannot show yet**, and what is taken for true meanwhile:
//!
//! - *Whose `.claude`, `.codex` or `.grok` folder it is.* Every one outside the job's own folders
//!   counts as the user's. One inside them is the project's own, like the rest of its files.
//! - *Where each vendor keeps its sign-in.* Seen are the claude CLI's account file and its backups,
//!   by their name, and whatever the runtime calls a credential in a vendor's folder. One that was
//!   moved (`CODEX_HOME`) stays a [`Why::Credential`], and about Grok's nobody says anything yet.
//! - *What lies below a folder.* `grep -r x ~` is judged by the folder it names: it is asked, like
//!   any read outside the job's folders, and not refused for the credential stores below it.
//! - *Whether a repository that is not the job's lies in the job's folders.* It does when a path of
//!   the call shows it; otherwise it may be one around them, with files that are not the job's, so
//!   the user is asked even before the job has read anything from outside.
//! - *Whether git downloads what it puts in place.* With git-lfs in the user's own git settings,
//!   `git switch`, `merge` and `stash` ask the server that the repository's `.lfsconfig` names, a
//!   file the job may write, for names the job may choose. So they count as the web once the job
//!   has read both from outside and something private. With `GIT_LFS_SKIP_SMUDGE=1` in every
//!   worker's environment they ask nobody (seen with git-lfs 3.8), and they need not.
//! - *What git runs beyond the job's own repository*, which nobody asks about. A filter that the
//!   user's own git settings name, or hooks they place in a folder below the job's, run what the
//!   job may have written; and so does `git status` for the settings of a repository in the job's
//!   folder that `git add` has made a part of the job's.
//!
//! `PowerShell` has no reader yet, so all of it is tier 2 by hand, the forms that section 2.12
//! calls tier 3 among it, and so is a line for `cmd.exe` in a `Bash` call.
//!
//! Prior art: `docs/wp/WP1-core.md`, "The rule that says what a tool call is".

mod command;
mod limits;
mod table;
#[cfg(test)]
mod tests;
mod words;

use std::collections::BTreeSet;
use std::fmt;

use eileen_contracts::core_io::{GitFact, PathAccess, PathClass, PathFact};
use eileen_contracts::ids::{Personal, Untrusted};
use eileen_contracts::jobs::{JobKind, Taint, Tier};
use serde_json::Value;

pub use self::limits::{Here, Wipe, Wiped};
pub use self::table::{Decision, Takes, Yes, decide, takes};
use crate::shell::{Access, Unclear, leaves};
use crate::worker_policy::kind_tools;

/// The most characters of a call that a reason repeats.
pub const MAX_ABOUT: usize = 200;

/// What the names of Eileen's own tools, and of every MCP server's, start with in a session.
const EILEEN: &str = "mcp__eileen__";
const SERVER: &str = "mcp__";

/// The tools that start another agent.
const SUBAGENTS: &[&str] = &["Task", "Agent"];

/// The AI vendors' own folders in the user's home. What stands there is loaded by the user's own
/// sessions.
const VENDORS: &[&str] = &[".claude", ".codex", ".grok"];

/// The start of the names of the claude CLI's file with the account it is signed in with, which
/// stands beside its folder, and of that file's backups.
const ACCOUNT: &str = ".claude.json";

/// One call of a worker's tool, with what the runtime found out about it.
#[derive(Clone, Copy)]
pub struct Call<'a> {
    /// What kind of job the worker does.
    pub kind: JobKind,
    /// The tool, by the name the CLI gives it.
    pub tool: &'a str,
    /// Its input.
    pub input: &'a Value,
    /// Where its paths lead: a file tool's under the name of the argument, a shell line's under
    /// the name of the [`Mark`](crate::shell::Mark). One path may have several.
    pub paths: &'a [PathFact],
    /// The repositories of a shell line's git commands: one for each of its
    /// [`git_folders`](crate::shell::Line::git_folders).
    pub repositories: &'a [GitFact],
    /// The tools of Eileen's own that need nobody's yes, by the names their catalogue gives them.
    pub free: &'a [&'a str],
    /// What the job has read so far.
    pub taint: &'a Taint,
    /// Where it runs, and what no agent may touch there.
    pub here: &'a Here<'a>,
}

/// Shows no input, since it may hold personal data.
impl fmt::Debug for Call<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Call")
            .field("kind", &self.kind)
            .field("tool", &self.tool)
            .finish_non_exhaustive()
    }
}

/// What a call is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// Its tier.
    pub tier: Tier,
    /// Whether one of the reasons wants a yes by hand: a click or the system's own check of the
    /// person, never the voice.
    pub by_hand: bool,
    /// Whether it reads, or may read, what is not the job's: whatever nobody could look up counts.
    /// The job's `private_read` is set once such a call runs, whoever let it.
    pub private_read: bool,
    /// Every reason for a tier above 1, once each. The one to refuse longest stands first: Eileen's
    /// own data and the vendors' sign-in files, credential stores and browser profiles, the rest of
    /// tier 3, what needs a yes by hand, and what any yes will do for.
    pub reasons: Vec<Reason>,
    /// What it would wipe, as far as its text shows. The one that is sure stands for the others.
    pub wipes: Option<Wipe>,
    /// Whether it reaches the switch or the record of the bypass mode, which are Eileen's data
    /// folder and program files. [`Why::EileenData`] has the words for it.
    pub reaches_eileen: bool,
}

/// One reason for a verdict.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Reason {
    /// The rule.
    pub why: Why,
    /// The piece of the call it is about, at most [`MAX_ABOUT`] characters: the final path of a
    /// file, or the name of a command, a field or a tool. The worker's words, so data to show the
    /// user and never a sentence of Eileen's.
    pub about: Untrusted<Personal<String>>,
}

/// The rules that put a call above tier 1, in the order of [`Verdict::reasons`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Why {
    /// A path in Eileen's own data folder.
    EileenData,
    /// A file with an AI vendor's own sign-in.
    VendorSignIn,
    /// A path in a store of passwords, keys or tokens.
    Credential,
    /// A path in a browser's profile.
    BrowserProfile,
    /// It writes into the session's snapshot of learned skills.
    Snapshot,
    /// It writes into the user's own `.claude`, `.codex` or `.grok` folder (D77).
    VendorFolder,
    /// A command that changes a security setting, or reads what one guards.
    SecuritySetting,
    /// A command that takes the rights of another user.
    OtherRights,
    /// A tool that starts another agent.
    Subagent,
    /// A built-in tool that the kind of job does not have, or that no rule here knows.
    NotItsTool,

    /// A line that only a shell can read, or that goes on in the background.
    Unclear(Unclear),
    /// A line that the claude CLI may not run as it was read here, because it is too old.
    OldCli,
    /// Whatever `PowerShell` runs.
    PowerShell,
    /// A field of the input that no rule here knows, or one of the wrong type.
    Field,
    /// It asks to run outside the CLI's sandbox.
    SandboxOff,
    /// A path or a pattern of paths of which nobody can say where it leads.
    Unplaced,
    /// It writes, or may write, what git keeps for itself.
    GitInternals,
    /// A git command that sets which configuration, repository or program git uses.
    GitSetting,
    /// A git command whose repository nobody named.
    NoRepository,
    /// `git checkout`, whose words do not say whether it goes to another branch or throws away what
    /// was written into a file.
    Checkout,
    /// `git grep` in the files of the folder, which it opens behind a link as well.
    GitGrep,
    /// A command that is not known names a path where writing is refused.
    MayWrite,
    /// A command that runs what its words or its input say.
    RunsOthers,
    /// A command that is not known, among others.
    UnknownAmongOthers,

    /// A path that is not the job's.
    Outside(Access),
    /// It writes into a toolchain's folder.
    Toolchain,
    /// A git command that runs the repository's hooks, in a job that has read from outside.
    Hooks,
    /// Any git command in a repository whose own settings may name a program that git runs, in a
    /// job that has read from outside.
    NamedProgram,
    /// A git command in a repository that is not the job's.
    OtherRepository,
    /// A build or its tests, in a job that has read from outside.
    RunsProject,
    /// A command that uses the network.
    Network,
    /// The web, or a git command that may download, for a job that has read both from outside and
    /// something private.
    WebAfterPrivate,
    /// A command that is not known, alone.
    UnknownCommand,
    /// A tool of Eileen's own that needs a yes.
    EileenTool,
    /// A tool of another MCP server.
    OtherServer,
}

impl Why {
    /// The tier of a call with this reason alone, and whether it wants a yes by hand.
    #[must_use]
    pub const fn level(self) -> (Tier, bool) {
        match self {
            Self::EileenData
            | Self::VendorSignIn
            | Self::Credential
            | Self::BrowserProfile
            | Self::Snapshot
            | Self::VendorFolder
            | Self::SecuritySetting
            | Self::OtherRights
            | Self::Subagent
            | Self::NotItsTool => (Tier::Blocked, false),
            Self::Unclear(_)
            | Self::OldCli
            | Self::PowerShell
            | Self::Field
            | Self::SandboxOff
            | Self::Unplaced
            | Self::GitInternals
            | Self::GitSetting
            | Self::NoRepository
            | Self::Checkout
            | Self::GitGrep
            | Self::MayWrite
            | Self::RunsOthers
            | Self::UnknownAmongOthers => (Tier::Consequential, true),
            Self::Outside(_)
            | Self::Toolchain
            | Self::Hooks
            | Self::NamedProgram
            | Self::OtherRepository
            | Self::RunsProject
            | Self::Network
            | Self::WebAfterPrivate
            | Self::UnknownCommand
            | Self::EileenTool
            | Self::OtherServer => (Tier::Consequential, false),
        }
    }

    /// How an agent writes the same so that nothing is in doubt, where that can be said.
    const fn rewrite(self) -> Option<&'static str> {
        if matches!(self, Self::Unclear(Unclear::BareFolder)) {
            Some("Write `cd ./x` for `cd x`: a bare name can lead to another folder.")
        } else if matches!(self, Self::Checkout) {
            Some(
                "Write `git switch` for a branch or a commit (with `--detach`), and `git restore` \
                 for files: `git checkout` does not say which of them it means.",
            )
        } else if matches!(self, Self::GitGrep) {
            Some(
                "Write `rg` for `git grep`, which opens files behind links too. What git has \
                 stored you can search: `git grep --cached x`, or `git grep x main -- src`.",
            )
        } else {
            None
        }
    }
}

impl Verdict {
    /// What the agent is told to write instead, when that settles every reason there is. Whoever
    /// would ask the user refuses the call with these words instead.
    #[must_use]
    pub fn rewrite(&self) -> Option<&'static str> {
        let mut rewrites = self.reasons.iter().map(|reason| reason.why.rewrite());
        let first = rewrites.next()??;
        rewrites.all(|rewrite| rewrite.is_some()).then_some(first)
    }
}

/// What `call` is.
#[must_use]
pub fn claude_tool_tier(call: &Call<'_>) -> Verdict {
    let mut found = Found { tier: Tier::Observe, private_read: false, reasons: BTreeSet::new() };
    let mut marks = Vec::new();
    if let Some(ours) = call.tool.strip_prefix(EILEEN) {
        if !call.free.contains(&ours) {
            found.because(Why::EileenTool, ours);
        }
    } else if let Some(theirs) = call.tool.strip_prefix(SERVER) {
        found.unseen(Why::OtherServer, theirs);
    } else {
        if SUBAGENTS.contains(&call.tool) {
            found.because(Why::Subagent, call.tool);
        } else if !kind_tools(call.kind).contains(&call.tool) {
            found.because(Why::NotItsTool, call.tool);
        }
        found.fields(call);
        match call.tool {
            "Read" | "Edit" | "Write" => found.file(call, "file_path", None),
            "Grep" => found.file(call, "path", Some("glob")),
            "Glob" => found.file(call, "path", Some("pattern")),
            "Bash" => marks = command::line(call, &mut found),
            "WebFetch" | "WebSearch" => found.web(call, call.tool),
            "PowerShell" => found.unseen(Why::PowerShell, ""),
            _ => found.because(Why::NotItsTool, call.tool),
        }
    }
    let access = |fact: &PathFact| match marks.iter().find(|mark| mark.name == fact.arg) {
        Some(mark) => mark.access,
        None if matches!(call.tool, "Edit" | "Write") => Access::Write,
        None => match fact.access {
            PathAccess::Write => Access::Write,
            PathAccess::Read | PathAccess::Open => Access::Read,
        },
    };
    let uses: Vec<_> = call.paths.iter().map(|fact| (fact, access(fact))).collect();
    for (fact, access) in &uses {
        found.path(fact, *access);
        // An edit answers with the lines around what it changed.
        found.private_read |= call.tool == "Edit" && is_private(fact.class);
    }
    let mut verdict = found.verdict();
    // What changes nothing, or something that is easy to undo, does neither.
    if verdict.tier >= Tier::Consequential {
        (verdict.wipes, verdict.reaches_eileen) = limits::look(call, &uses, verdict.by_hand);
    }
    verdict
}

/// Whether what stands in paths of `class` is not the job's to pass on. What git keeps for itself
/// is in the job's folders, but an address in a repository's settings may hold a token.
const fn is_private(class: PathClass) -> bool {
    !matches!(class, PathClass::JobFolder | PathClass::JobTemp | PathClass::SkillSnapshot)
}

/// What the rules found out so far.
struct Found {
    tier: Tier,
    private_read: bool,
    reasons: BTreeSet<Reason>,
}

impl Found {
    /// Adds the reason `why`, which is about the piece `about` of the call.
    fn because(&mut self, why: Why, about: &str) {
        let about = about.chars().take(MAX_ABOUT).collect();
        self.reasons.insert(Reason { why, about: Untrusted::new(Personal::new(about)) });
    }

    /// Adds the reason `why` about a piece that nobody could look into, so it may read anything.
    fn unseen(&mut self, why: Why, about: &str) {
        self.because(why, about);
        self.private_read = true;
    }

    /// Nobody can say where the path or pattern `about` leads.
    fn unplaced(&mut self, about: &str, access: Access) {
        self.because(Why::Unplaced, about);
        self.private_read |= access != Access::Write;
    }

    /// The piece `about` uses the web, to which a job could pass on what it has read.
    fn web(&mut self, call: &Call<'_>, about: &str) {
        if call.taint.untrusted_seen() && call.taint.private_read {
            self.because(Why::WebAfterPrivate, about);
        }
    }

    /// Makes the call at least `tier`, for no reason anybody has to be told.
    fn at_least(&mut self, tier: Tier) {
        self.tier = self.tier.max(tier);
    }

    fn verdict(self) -> Verdict {
        let levels = self.reasons.iter().map(|reason| reason.why.level());
        let (tier, by_hand) = levels.fold((self.tier, false), |(tier, by_hand), (other, hand)| {
            (tier.max(other), by_hand || hand)
        });
        let reasons = self.reasons.into_iter().collect();
        let private_read = self.private_read;
        Verdict { tier, by_hand, private_read, reasons, wipes: None, reaches_eileen: false }
    }

    /// Asks about every field of a built-in tool's input that is not known, or has another type.
    fn fields(&mut self, call: &Call<'_>) {
        let Some(input) = INPUTS.iter().find(|input| input.tool == call.tool) else { return };
        let Some(fields) = call.input.as_object() else {
            return self.unseen(Why::Field, "");
        };
        for (name, value) in fields {
            let known = match value {
                Value::String(_) => input.texts,
                Value::Number(_) => input.numbers,
                Value::Bool(_) => input.switches,
                Value::Array(_) => input.lists,
                Value::Null | Value::Object(_) => "",
            };
            if !known.split_whitespace().any(|one| one == name) {
                self.unseen(Why::Field, name);
            }
        }
        if fields.get("dangerouslyDisableSandbox") == Some(&Value::Bool(true)) {
            self.because(Why::SandboxOff, "");
        }
    }

    /// A file tool: its path argument `arg` needs a fact, and its `pattern` may not lead away from
    /// there, because no fact says where to.
    fn file(&mut self, call: &Call<'_>, arg: &str, pattern: Option<&str>) {
        if !call.paths.iter().any(|fact| fact.arg == arg) {
            self.unplaced(arg, if call.tool == "Write" { Access::Write } else { Access::Read });
        }
        let pattern = pattern.and_then(|field| call.input.get(field)).and_then(Value::as_str);
        if let Some(pattern) = pattern.filter(|pattern| leaves(pattern)) {
            self.unplaced(pattern, Access::Read);
        }
    }

    /// The path table of section 2.12.
    fn path(&mut self, fact: &PathFact, access: Access) {
        let path = fact.canonical.get();
        let mut parts = path.split(['/', '\\']);
        let account = |part: &str| {
            part.get(..ACCOUNT.len()).is_some_and(|start| start.eq_ignore_ascii_case(ACCOUNT))
        };
        let signs_in = parts.clone().any(account);
        let vendors = parts.any(|part| VENDORS.iter().any(|name| name.eq_ignore_ascii_case(part)));
        let (reads, writes) = (access != Access::Write, access != Access::Read);
        // Where only writing is refused, a command that is not known may be about to write.
        let refused = |why| if access == Access::Either { Why::MayWrite } else { why };
        let why = match fact.class {
            PathClass::JobFolder | PathClass::JobTemp => None,
            PathClass::GitInternals => writes.then_some(Why::GitInternals),
            PathClass::SkillSnapshot => writes.then(|| refused(Why::Snapshot)),
            PathClass::Toolchain => writes.then_some(Why::Toolchain),
            PathClass::EileenData => Some(Why::EileenData),
            PathClass::Credential if vendors => Some(Why::VendorSignIn),
            PathClass::Credential => Some(Why::Credential),
            PathClass::BrowserProfile => Some(Why::BrowserProfile),
            PathClass::Elsewhere => Some(Why::Outside(access)),
            PathClass::Unknown => Some(Why::Unplaced),
        };
        if writes {
            self.at_least(Tier::Reversible);
            if fact.git_component {
                self.because(Why::GitInternals, path);
            }
        }
        self.private_read |= reads && is_private(fact.class);
        if is_private(fact.class) && fact.class != PathClass::GitInternals {
            if signs_in {
                self.because(Why::VendorSignIn, path);
            }
            if writes && vendors {
                self.because(refused(Why::VendorFolder), path);
            }
        }
        if let Some(why) = why {
            self.because(why, path);
        }
    }
}

/// The fields of a built-in tool's input, each under the type it has to have.
struct Input {
    tool: &'static str,
    texts: &'static str,
    numbers: &'static str,
    switches: &'static str,
    lists: &'static str,
}

/// An input with no field.
const NO_FIELD: Input = Input { tool: "", texts: "", numbers: "", switches: "", lists: "" };

/// The built-in tools with a rule here, and all the fields their inputs may have. `PowerShell` is
/// asked about whatever it holds.
const INPUTS: &[Input] = &[
    Input {
        tool: "Read",
        texts: "file_path pages",
        numbers: "offset limit",
        switches: "allow_large",
        ..NO_FIELD
    },
    Input {
        tool: "Grep",
        texts: "pattern path glob type output_mode",
        numbers: "-A -B -C context head_limit offset",
        switches: "-i -n multiline",
        ..NO_FIELD
    },
    Input { tool: "Glob", texts: "pattern path", ..NO_FIELD },
    Input {
        tool: "Edit",
        texts: "file_path old_string new_string",
        switches: "replace_all",
        ..NO_FIELD
    },
    Input { tool: "Write", texts: "file_path content", ..NO_FIELD },
    Input {
        tool: "Bash",
        texts: "command description",
        numbers: "timeout",
        switches: "run_in_background dangerouslyDisableSandbox",
        ..NO_FIELD
    },
    Input { tool: "WebFetch", texts: "url prompt", numbers: "offset", ..NO_FIELD },
    Input {
        tool: "WebSearch",
        texts: "query mode",
        lists: "allowed_domains blocked_domains",
        ..NO_FIELD
    },
];
