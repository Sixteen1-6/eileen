//! The CLI's built-in tools, each sorted by what it would do to the session that calls it (BUILD.md
//! sections 2.5 and 2.20).
//!
//! What a call does to the user's computer is the guard's to judge. What a tool does to the session
//! itself the guard cannot undo, so a tool of [`KEPT_OUT_TOOLS`] is in no session.
//!
//! A session has the tools its spec names. One that starts under the user's bypass mode has all of
//! the CLI's but those kept out, and so gets a tool that a later CLI brings before anybody has
//! sorted it. [`unsorted`] finds such a tool: the driver logs that a session has one, and
//! `real_claude::bypass` fails and names it. It then goes on one of the two lists here.

/// Why no session gets a tool of the CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeptOut {
    /// It starts subagents, which no session has in v0.1.
    StartsSubagents,
    /// It speaks to agents elsewhere, or what it starts goes on after its turn has ended.
    GoesOn,
    /// It moves the session to another folder. Eileen looks every path up from the one the session
    /// started in, so the guard would judge another file than the one that is opened. The shell's
    /// `git worktree add` does the same work.
    MovesFolder,
}

/// The CLI's tools that no session gets, each with why: `--tools` and `--allowedTools` never list
/// one, whatever a spec says, and `--disallowedTools` names those a session would have otherwise.
///
/// - `Task` and `Agent` are one tool: `system/init` lists it as `Task`, and the model calls it
///   `Agent` (WP3's approval contract test, section 2.5). `Workflow` runs a script that starts
///   subagents of its own; every session also turns workflows off by the environment.
/// - `SendMessage` resumes an agent or speaks to another session, and `RemoteTrigger` starts agents
///   on the vendor's computers. `Monitor`, `CronCreate`, `ScheduleWakeup` and `McpEvents` start
///   a turn after the one they were called in, and code that `REPL` runs in the CLI's bypass can go
///   on for hours (<https://code.claude.com/docs/en/code-mode>).
pub const KEPT_OUT_TOOLS: [(&str, KeptOut); 12] = [
    ("Task", KeptOut::StartsSubagents),
    ("Agent", KeptOut::StartsSubagents),
    ("Workflow", KeptOut::StartsSubagents),
    ("SendMessage", KeptOut::GoesOn),
    ("RemoteTrigger", KeptOut::GoesOn),
    ("Monitor", KeptOut::GoesOn),
    ("CronCreate", KeptOut::GoesOn),
    ("ScheduleWakeup", KeptOut::GoesOn),
    ("McpEvents", KeptOut::GoesOn),
    ("REPL", KeptOut::GoesOn),
    ("EnterWorktree", KeptOut::MovesFolder),
    ("ExitWorktree", KeptOut::MovesFolder),
];

/// The other tools of the CLI's reference (<https://code.claude.com/docs/en/tools-reference>, read
/// on 2026-12-24), none of which does what keeps a tool out.
pub const OTHER_TOOLS: [&str; 49] = [
    "Artifact",
    "AskUserQuestion",
    "Bash",
    "CodeHost",
    "CronDelete",
    "CronList",
    "Edit",
    "EndConversation",
    "EnterPlanMode",
    "ExitPlanMode",
    "Glob",
    "Grep",
    "LSP",
    "ListAgents",
    "ListConnectors",
    "ListMcpResourcesTool",
    "ListPlugins",
    "ListSkills",
    "NotebookEdit",
    "PowerShell",
    "PushNotification",
    "Read",
    "ReadMcpResourceTool",
    "ReadNotifications",
    "ReportFindings",
    "SearchMcpRegistry",
    "SearchPlugins",
    "SearchSkills",
    "SendFeedback",
    "SendUserFile",
    "ShareOnboardingGuide",
    "Skill",
    "SubagentHandback",
    "SuggestConnectors",
    "SuggestPluginInstall",
    "SuggestSkills",
    "TaskCreate",
    "TaskGet",
    "TaskList",
    "TaskOutput",
    "TaskStop",
    "TaskUpdate",
    "TodoWrite",
    "ToolSearch",
    "WaitForMcpServers",
    "WebFetch",
    "WebSearch",
    "Write",
    "propose_skills",
];

/// Those of [`KEPT_OUT_TOOLS`] that `--disallowedTools` names: all of them where `--tools` is the
/// CLI's own whole set (`every_tool`), and otherwise the ones that start subagents, though a
/// session then has no tool that `--tools` does not list.
pub(crate) fn denied_tools(every_tool: bool) -> Vec<&'static str> {
    let named = |why: KeptOut| every_tool || why == KeptOut::StartsSubagents;
    KEPT_OUT_TOOLS.into_iter().filter(|(_, why)| named(*why)).map(|(tool, _)| tool).collect()
}

/// Whether no session gets `tool`.
#[must_use]
pub fn is_kept_out(tool: &str) -> bool {
    KEPT_OUT_TOOLS.iter().any(|(kept_out, _)| *kept_out == tool)
}

/// The tools a `system/init` lists that nobody has sorted yet. An MCP server's are no tools of the
/// CLI's.
pub fn unsorted(listed: &[String]) -> impl Iterator<Item = &str> {
    let sorted = |tool: &str| is_kept_out(tool) || OTHER_TOOLS.contains(&tool);
    listed
        .iter()
        .map(String::as_str)
        .filter(move |tool| !tool.starts_with("mcp__") && !sorted(tool))
}

#[cfg(test)]
mod tests;
