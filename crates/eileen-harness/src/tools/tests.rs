//! How the CLI's tools are sorted.

use std::collections::BTreeSet;

use super::{KEPT_OUT_TOOLS, OTHER_TOOLS, unsorted};

/// The tools of the CLI's reference (<https://code.claude.com/docs/en/tools-reference>) in the
/// order of its table, read on 2026-12-24.
const REFERENCE: &str = "\
    Agent Artifact AskUserQuestion Bash CodeHost CronCreate CronDelete CronList Edit \
    EndConversation EnterPlanMode EnterWorktree ExitPlanMode ExitWorktree Glob Grep \
    ListAgents ListConnectors ListMcpResourcesTool ListPlugins ListSkills LSP McpEvents \
    Monitor NotebookEdit PowerShell propose_skills PushNotification Read \
    ReadMcpResourceTool ReadNotifications RemoteTrigger REPL ReportFindings \
    ScheduleWakeup SearchMcpRegistry SearchPlugins SearchSkills SendFeedback SendMessage \
    SendUserFile ShareOnboardingGuide Skill SubagentHandback SuggestConnectors \
    SuggestPluginInstall SuggestSkills TaskCreate TaskGet TaskList TaskOutput TaskStop \
    TaskUpdate TodoWrite ToolSearch WaitForMcpServers WebFetch WebSearch Workflow Write";

#[test]
fn each_tool_of_the_cli_is_sorted_once() {
    let kept_out = KEPT_OUT_TOOLS.map(|(tool, _)| tool);
    let sorted: Vec<&str> = [&kept_out[..], &OTHER_TOOLS[..]].concat();
    let once: BTreeSet<&str> = sorted.iter().copied().collect();
    assert_eq!(once.len(), sorted.len(), "a tool stands on one of the two lists, and once");
    assert!(OTHER_TOOLS.is_sorted(), "in order, so that a new one has its place");
}

#[test]
fn every_tool_of_the_reference_is_sorted_and_no_other() {
    let reference: Vec<String> = REFERENCE.split_whitespace().map(str::to_owned).collect();
    assert_eq!(unsorted(&reference).collect::<Vec<_>>(), Vec::<&str>::new(), "on neither list");
    let there = |tool: &str| reference.iter().any(|listed| listed == tool);
    let kept_out = KEPT_OUT_TOOLS.map(|(tool, _)| tool);
    let ours = kept_out.into_iter().chain(OTHER_TOOLS).filter(|tool| !there(tool));
    // The name that an init has for `Agent`.
    assert_eq!(ours.collect::<Vec<_>>(), ["Task"], "not in the reference");
}

#[test]
fn a_tool_that_nobody_has_sorted_is_found_in_an_inits_list() {
    let listed = ["Bash", "Task", "EnterWorktree", "mcp__eileen__approve", "MoveSession", "Read"];
    let listed = listed.map(str::to_owned);
    assert_eq!(unsorted(&listed).collect::<Vec<_>>(), ["MoveSession"], "the CLI's own, and new");
    assert_eq!(unsorted(&[]).count(), 0, "a session without tools has none");
}
