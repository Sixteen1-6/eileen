//! What every session turns off, and what the brain alone turns off (BUILD.md section 3.3.8,
//! "Claude CLI 2.1.346").

use super::{all_three, brain, files, flag_value, librarian};
use crate::SUBAGENT_TOOLS;

/// The variables only the brain sets.
pub(super) const BRAIN_VARS: [&str; 1] = ["DISABLE_AUTO_COMPACT"];

#[test]
fn no_session_gets_a_subagent_tool_or_a_workflow() {
    assert_eq!(SUBAGENT_TOOLS[..3], ["Task", "Agent", "Workflow"], "the subagent tools");
    for (kind, mut spec) in all_three() {
        spec.builtin_tools.extend(SUBAGENT_TOOLS.map(str::to_owned));
        spec.allowed_tools.extend(SUBAGENT_TOOLS.map(str::to_owned));
        spec.disallowed_tools = ["Task", "WebSearch", "Monitor"].map(str::to_owned).into();
        let files = files(&spec);
        assert_eq!(
            flag_value(&files, "--disallowedTools"),
            Some("Task,Agent,Workflow,WebSearch,Monitor"),
            "{kind}: the subagent tools first, each once, then the spec's own"
        );
        for flag in ["--tools", "--allowedTools"] {
            let listed = flag_value(&files, flag).unwrap_or_default();
            assert!(
                !listed.split(',').any(|tool| SUBAGENT_TOOLS.contains(&tool)),
                "{kind}: {flag} lists a subagent tool"
            );
        }
        assert_eq!(files.env.get("CLAUDE_CODE_DISABLE_WORKFLOWS"), Some("1"), "{kind}: off");
    }
}

#[test]
fn no_session_backgrounds_work_or_lowers_the_output_limit() {
    for (kind, spec) in all_three().into_iter().chain([("librarian", librarian())]) {
        let files = files(&spec);
        let env = &files.env;
        assert_eq!(env.get("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS"), Some("1"), "{kind}: off");
        assert_eq!(env.get("MAX_MCP_OUTPUT_TOKENS"), Some("25000"), "{kind}: the spill line");
        assert!(env.get("CLAUDE_AUTO_BACKGROUND_TASKS").is_none(), "{kind}: never set");
    }
}

#[test]
fn only_the_brain_turns_auto_compaction_off_and_loads_its_tools_up_front() {
    for (kind, spec) in all_three().into_iter().chain([("librarian", librarian())]) {
        let files = files(&spec);
        let is_brain = crate::session::is_brain(&spec);
        let compact = files.env.get("DISABLE_AUTO_COMPACT");
        assert_eq!(compact, is_brain.then_some("1"), "{kind}: auto-compaction");
        let always = files.mcp_config.pointer("/mcpServers/eileen/alwaysLoad");
        assert_eq!(always, is_brain.then_some(&serde_json::Value::Bool(true)), "{kind}: loading");
    }
    let files = files(&brain());
    assert_eq!(flag_value(&files, "--tools"), Some(""), "the brain lists no ToolSearch");
}
