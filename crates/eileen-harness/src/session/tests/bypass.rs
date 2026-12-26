//! What a session that starts under the user's bypass mode gets (BUILD.md section 2.20), and that
//! every other session starts with what it always did.

use std::collections::BTreeMap;

use eileen_contracts::harness::SessionSpec;
use serde_json::json;

use super::{
    all_three, brain, coding_worker, computer_use_worker, files, flag_value, librarian,
    portable_argv,
};
use crate::session::{SessionFiles, starts_in_bypass};
use crate::tools::{KEPT_OUT_TOOLS, OTHER_TOOLS};

/// One session of each kind that is started today.
fn every_kind() -> Vec<(&'static str, SessionSpec)> {
    all_three().into_iter().chain([("librarian", librarian())]).collect()
}

/// The environment a session starts with, without the id of the process that runs this test. Only
/// the variable that holds the id is changed: on Windows the id can be 10000, as a wait is.
fn environment(files: &SessionFiles) -> Vec<String> {
    let own = std::process::id().to_string();
    let shown = |name: &str, value: &str| {
        let is_own = name == "EILEEN_CORE_PID" && value == own;
        if is_own { "<own pid>" } else { value }.to_owned()
    };
    files.env.vars().map(|(name, value)| format!("{name}={}", shown(name, value))).collect()
}

/// The snapshots beside this one's parent hold the arguments of the other three and the settings,
/// which every kind shares.
#[test]
fn a_session_outside_the_mode_starts_with_what_it_always_did() {
    let settings = files(&coding_worker()).settings;
    let mut starts = BTreeMap::new();
    for (kind, spec) in every_kind() {
        let files = files(&spec);
        assert_eq!(files.settings, settings, "{kind}: the settings are the coding worker's");
        starts.insert(format!("{kind}: environment"), environment(&files));
    }
    starts.insert("librarian: arguments".to_owned(), portable_argv(&files(&librarian())));
    insta::assert_json_snapshot!("outside_the_mode", starts);
}

/// `spec` as one that starts under the mode.
fn under(spec: &SessionSpec) -> SessionSpec {
    SessionSpec { bypass: true, ..spec.clone() }
}

/// Puts `value` after `flag` on the command line.
fn set(argv: &mut [String], flag: &str, value: &str) {
    let at = argv.iter().position(|arg| arg == flag).unwrap();
    value.clone_into(&mut argv[at + 1]);
}

#[test]
fn a_worker_under_the_mode_gets_every_tool_and_may_enter_the_bypass_behind_the_same_guard() {
    for (kind, spec) in [("coding", coding_worker()), ("computer use", computer_use_worker())] {
        let (outside, under) = (files(&spec), files(&under(&spec)));
        let mut argv = outside.argv.clone();
        set(&mut argv, "--tools", "default");
        set(
            &mut argv,
            "--disallowedTools",
            "Task,Agent,Workflow,SendMessage,RemoteTrigger,Monitor,CronCreate,ScheduleWakeup,\
             McpEvents,REPL,EnterWorktree,ExitWorktree,Agent(web-fetch)",
        );
        let approvals = argv.iter().position(|arg| arg == "mcp__eileen__approve").unwrap();
        argv.insert(approvals + 1, "--allow-dangerously-skip-permissions".to_owned());
        assert_eq!(under.argv, argv, "{kind}: nothing else of the command line differs");
        assert_eq!(flag_value(&under, "--permission-mode"), Some("dontAsk"), "{kind}: at first");

        let mut settings = outside.settings.clone();
        settings["disableBundledSkills"] = json!(true);
        let tripwire = settings["hooks"].as_object_mut().unwrap().remove("PermissionRequest");
        assert!(tripwire.is_some(), "{kind}: outside the mode it is there");
        assert_eq!(under.settings, settings, "{kind}: nor of the settings");
        let guard = &under.settings["hooks"]["PreToolUse"][0]["hooks"][0];
        assert_eq!(guard["onFailure"], "block", "{kind}: the guard fails closed: {guard}");
        let mut servers = outside.mcp_config.clone();
        servers["mcpServers"]["eileen"]["alwaysLoad"] = json!(true);
        assert_eq!(under.mcp_config, servers, "{kind}: the same servers, and no tool put off");
        assert_eq!(environment(&under), environment(&outside), "{kind}: the same environment");
        assert_eq!(under.cwd, outside.cwd, "{kind}: the same folder");
    }
}

#[test]
fn neither_the_brain_nor_the_librarian_ever_starts_under_the_mode() {
    for (kind, spec) in [("brain", brain()), ("librarian", librarian())] {
        assert!(!starts_in_bypass(&under(&spec)), "{kind}: whatever its spec says");
        let (told, never) = (files(&under(&spec)), files(&spec));
        assert_eq!(told.argv, never.argv, "{kind}: its arguments");
        assert_eq!(told.settings, never.settings, "{kind}: its settings");
        assert_eq!(told.mcp_config, never.mcp_config, "{kind}: its servers");
        assert_eq!(environment(&told), environment(&never), "{kind}: its environment");
    }
    assert!(!starts_in_bypass(&coding_worker()), "a worker does when its spec says so");
    assert!(starts_in_bypass(&under(&coding_worker())), "and only then");
}

#[test]
fn a_tool_that_starts_agents_goes_on_or_moves_the_folder_stays_out_whatever_a_spec_says() {
    let kept_out = KEPT_OUT_TOOLS.map(|(tool, _)| tool);
    let mut spec = under(&coding_worker());
    spec.builtin_tools.extend(kept_out.map(str::to_owned));
    spec.allowed_tools.extend(kept_out.map(str::to_owned));
    let named = |spec: &SessionSpec| {
        let files = files(spec);
        let denied = flag_value(&files, "--disallowedTools").unwrap().split(',');
        denied.map(str::to_owned).collect::<Vec<_>>()
    };
    let denied = named(&spec);
    assert_eq!(denied[..12], kept_out, "each of them, since such a session has every other tool");
    assert_eq!(denied[12..], ["Agent(web-fetch)"], "and this agent, for the tool it stands for");
    assert!(!denied.iter().any(|tool| OTHER_TOOLS.contains(&tool.as_str())), "none but them");
    let files = files(&spec);
    let allowed = flag_value(&files, "--allowedTools").unwrap();
    assert_eq!(allowed, "Bash,PowerShell,Read,Edit,Write,Glob,Grep,mcp__eileen__*", "none of them");
    spec.disallowed_tools = ["Monitor", "WebSearch"].map(str::to_owned).into();
    assert_eq!(named(&spec)[13..], ["WebSearch"], "then the spec's own, each once");
}
