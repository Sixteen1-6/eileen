//! What every session turns off, and what the brain alone turns off (BUILD.md section 3.3.8,
//! "Claude CLI 2.1.346").

use eileen_contracts::harness::SessionSpec;

use super::{all_three, brain, config, files, flag_value, host, librarian};
use crate::session::session_files;
use crate::tools::{KEPT_OUT_TOOLS, is_kept_out};

/// The variables only the brain sets.
pub(super) const BRAIN_VARS: [&str; 2] =
    ["DISABLE_AUTO_COMPACT", "CLAUDE_STREAM_FIRST_BYTE_TIMEOUT_MS"];

#[test]
fn no_session_gets_a_subagent_tool_or_a_workflow() {
    let kept_out = KEPT_OUT_TOOLS.map(|(tool, _)| tool.to_owned());
    for (kind, mut spec) in all_three() {
        spec.builtin_tools.extend(kept_out.clone());
        spec.allowed_tools.extend(kept_out.clone());
        spec.disallowed_tools = ["Task", "WebSearch", "Monitor"].map(str::to_owned).into();
        let files = files(&spec);
        assert_eq!(
            flag_value(&files, "--disallowedTools"),
            Some("Task,Agent,Workflow,WebSearch,Monitor"),
            "{kind}: the subagent tools first, each once, then the spec's own"
        );
        for flag in ["--tools", "--allowedTools"] {
            let listed = flag_value(&files, flag).unwrap_or_default();
            assert!(!listed.split(',').any(is_kept_out), "{kind}: {flag} lists one: {listed}");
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

/// Such a mod runs inside the CLI, where it could answer for the guard (section 2.20).
#[test]
fn no_session_looks_for_a_mod_that_its_agent_writes_whatever_the_user_set() {
    let watch = "CLAUDE_CODE_PLUGIN_DIR_WATCH";
    let mut theirs = host();
    theirs.vars.push((watch.to_owned(), "1".to_owned()));
    for (kind, spec) in all_three().into_iter().chain([("librarian", librarian())]) {
        for bypass in [false, true] {
            let spec = SessionSpec { bypass, ..spec.clone() };
            let files = session_files(&spec, &config(), &theirs).unwrap();
            assert_eq!(files.env.get(watch), Some("0"), "{kind}, under the mode: {bypass}");
        }
    }
}

/// A job can wait for a network that comes back, and a person cannot.
#[test]
fn only_the_brain_gives_up_soon_on_a_call_that_gets_no_answer_at_all() {
    let wait = "CLAUDE_STREAM_FIRST_BYTE_TIMEOUT_MS";
    let mut theirs = host();
    theirs.vars.push((wait.to_owned(), "600000".to_owned()));
    for (kind, spec) in all_three().into_iter().chain([("librarian", librarian())]) {
        let files = session_files(&spec, &config(), &theirs).unwrap();
        let is_brain = crate::session::is_brain(&spec);
        assert_eq!(files.env.get(wait), is_brain.then_some("10000"), "{kind}");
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
