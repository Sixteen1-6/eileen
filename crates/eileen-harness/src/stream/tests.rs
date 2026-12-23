//! The parser and both mappings against the lines CLI 2.1.304 wrote in WP3's approval contract
//! test (copies under `tests/fixtures/wp3-approval/`), and against the documented shapes those
//! fixtures leave out.

use std::sync::Arc;

use eileen_contracts::harness::{BrainEvent, BrainSlot, WorkerEvent};
use eileen_contracts::ids::{TurnId, Untrusted, WallTime};
use eileen_contracts::jobs::{Cost, PlanUsage};
use eileen_trace::Redactor;
use serde_json::{Value, json};

use super::control::{self, CanUseTool, Message};
use super::{
    ApiRetry, Block, BrainAt, Compaction, CompactionTrigger, Denial, DenialKind, HookOutcome, Line,
    LoadError, MAX_KIND_BYTES, MAX_LINE_BYTES, MAX_LOAD_ERRORS, MAX_SKILL_NAME_BYTES,
    MAX_TOOL_INPUT_BYTES, PlanWindow, PlanWindows, RateLimit, RetryCause, ToolResult, brain_events,
    parse, worker_events,
};

const EVENTS: &str = include_str!("../../tests/fixtures/wp3-approval/stream-events.json");
const PT_ALLOW: &str = include_str!("../../tests/fixtures/wp3-approval/stream-pt-allow.json");
const STEER: &str = include_str!("../../tests/fixtures/wp3-approval/stream-steer.json");
const STDIO_ALLOW: &str = include_str!("../../tests/fixtures/wp3-approval/stream-stdio-allow.json");
const STDIO_CONTROL: &str = include_str!("../../tests/fixtures/wp3-approval/stdio-control.json");

/// For [`Line::denials`]: the guard asked about every call, as it did in the recorded runs.
fn every_call_asked(_tool_use_id: &str) -> bool {
    true
}

/// One recorded event, written as the line the CLI writes.
fn parse_value(event: &Value) -> Line {
    parse(event.to_string().as_bytes(), &Redactor::new())
}

/// A recorded run's events, in order, without the runner's own entries.
fn run(fixture: &str) -> Vec<Value> {
    let entries: Vec<Value> = serde_json::from_str(fixture).unwrap();
    entries.into_iter().filter_map(|entry| entry.get("event").cloned()).collect()
}

/// `stream-events.json`.
fn events() -> Value {
    serde_json::from_str(EVENTS).unwrap()
}

/// The `index`th `tool_result` block recorded for a case, inside the `user` line the runs show.
fn tool_result_line_at(case: &str, index: usize) -> Line {
    let recorded = events();
    let block = &recorded["tool_results"][case][index];
    assert!(block.is_object(), "stream-events.json records a tool_result for {case}");
    parse_value(&json!({ "type": "user", "message": { "role": "user", "content": [block] } }))
}

/// The first `tool_result` block recorded for a case, as a line.
fn tool_result_line(case: &str) -> Line {
    tool_result_line_at(case, 0)
}

/// The one tool result a line carries.
fn only_result(line: &Line) -> ToolResult {
    let Line::ToolResults(results) = line else { panic!("expected tool results, got {line:?}") };
    assert_eq!(results.len(), 1, "one tool result: {results:?}");
    results[0].clone()
}

/// A short name for a line of the pt-allow run.
fn kind(line: &Line) -> &'static str {
    match line {
        Line::Init(_) => "init",
        Line::Assistant(_) => "assistant",
        Line::ToolResults(_) => "tool results",
        Line::TextDelta(_) => "text delta",
        Line::Partial => "partial",
        Line::RateLimit(_) => "rate limit",
        Line::HookStarted(hook) => {
            if hook.event == "PreToolUse" {
                "guard started"
            } else {
                "hook started"
            }
        }
        Line::HookResponse(hook, outcome) => {
            if *outcome == HookOutcome::Success {
                if hook.event == "PreToolUse" { "guard answered" } else { "hook answered" }
            } else {
                "hook failed"
            }
        }
        Line::PermissionDenied(_) => "permission denied",
        Line::ApiRetry(_) => "api retry",
        Line::Compacted(_) => "compacted",
        Line::Result(_) => "result",
        Line::Control(_) => "control",
        Line::Unknown { .. } => "unknown",
        Line::Malformed { .. } => "malformed",
    }
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().unwrap().iter().map(|item| item.as_str().unwrap().to_owned()).collect()
}

fn untrusted(text: &str) -> Untrusted<String> {
    Untrusted::new(text.to_owned())
}

#[test]
fn the_pt_allow_run_parses_to_its_event_sequence() {
    let lines: Vec<Line> = run(PT_ALLOW).iter().map(parse_value).collect();
    let kinds: Vec<&str> = lines.iter().map(kind).collect();
    let expected = [
        "init",
        "assistant",
        "guard started",
        "guard answered",
        "hook started",
        "hook answered",
        "tool results",
        "assistant",
        "hook started",
        "hook answered",
        "result",
    ];
    assert_eq!(kinds, expected, "the run's lines, in order");
    let Line::Init(init) = &lines[0] else { panic!("the run starts with init") };
    assert!(init.connected("eileen"), "the approve server is connected");
    assert!(!init.connected("other"), "no other server is");
    assert!(init.offers("interrupt_receipt_v1"), "the interrupt is offered");
    assert_eq!(init.permission_mode.as_deref(), Some("dontAsk"), "the pinned mode");
    assert_eq!(init.cli_version.as_deref(), Some("2.1.304"), "the recorded CLI");
    assert!(init.memory_path.is_none(), "auto memory was off for the run");
    assert!(
        lines.iter().all(|line| line.denials(every_call_asked).is_empty()),
        "an allowed ask is no denial"
    );
}

#[test]
fn the_pt_allow_run_maps_to_worker_events() {
    let events = run(PT_ALLOW);
    let mapped: Vec<WorkerEvent> =
        events.iter().flat_map(|event| worker_events(parse_value(event))).collect();
    let id = "toolu_01RoL4SGHmKKGragXFts7H5p";
    let answer = "1. `touch tier2-asked.txt` - ran (completed with no output).";
    let expected = vec![
        WorkerEvent::Init {
            session_id: "a3b57c79-73b3-485d-8511-c5ae9b1cdac5".to_owned(),
            model: "claude-haiku-5-5".to_owned(),
            tools: vec!["Bash".to_owned()],
            mcp_servers: vec!["eileen:connected".to_owned()],
            plugins: Vec::new(),
            capabilities: strings(&events[0]["capabilities"]),
        },
        WorkerEvent::ToolUse {
            tool_use_id: id.to_owned(),
            name: "Bash".to_owned(),
            input: Untrusted::new(json!({
                "command": "touch tier2-asked.txt",
                "description": "Create empty file tier2-asked.txt",
            })),
        },
        WorkerEvent::ToolResult { tool_use_id: id.to_owned(), ok: true, observed: None },
        WorkerEvent::Text { delta: untrusted(answer) },
        WorkerEvent::TurnDone {
            cost: Cost {
                duration_ms: 16_622,
                api_ms: 2_621,
                model_turns: 2,
                tokens_in: 4 + 1_130,
                tokens_out: 118,
                tokens_cache_read: 9_066,
            },
            is_error: false,
            summary: untrusted(answer),
        },
    ];
    assert_eq!(mapped, expected, "the worker events of the pt-allow run");
    let Line::Result(result) = parse_value(&events[10]) else { panic!("the run ends with result") };
    assert_eq!(result.context_tokens, 2 + 130 + 5_033 + 27, "the last request's tokens");
}

#[test]
fn the_guard_deny_is_a_denial_in_the_tool_result_and_the_result() {
    let result = only_result(&tool_result_line("guard-deny"));
    assert!(result.is_error, "the call was refused");
    assert_eq!(result.denial, Some(DenialKind::Guard), "the guard refused it");
    let id = "toolu_01BUAWis45bYchXjZgxUTqVZ";
    let listed = parse_value(&events()["results"]["guard-deny"][0]).denials(every_call_asked);
    let expected = Denial {
        tool_use_id: Some(id.to_owned()),
        tool_name: Some("Bash".to_owned()),
        kind: DenialKind::Listed,
    };
    assert_eq!(listed, [expected], "the result lists the same call");
    let from_result = tool_result_line("guard-deny").denials(every_call_asked);
    assert_eq!(from_result[0].tool_use_id.as_deref(), Some(id), "the same id, counted once");
}

#[test]
fn failed_approve_calls_count_as_denials() {
    for case in ["pt-iserror", "pt-exit", "pt-hang-mcptimeout", "pt-missing-server"] {
        let line = tool_result_line(case);
        assert_eq!(only_result(&line).denial, Some(DenialKind::ApproveFailed), "{case}");
        assert_eq!(line.denials(every_call_asked).len(), 1, "{case} counts as one denial");
    }
    let result = parse_value(&events()["results"]["pt-iserror"][0]);
    assert!(
        result.denials(every_call_asked).is_empty(),
        "the CLI's result leaves the failed approve call out"
    );
}

#[test]
fn a_failed_call_the_guard_did_not_ask_about_is_no_denial() {
    let failed = json!({ "type": "user", "message": { "role": "user", "content": [
        { "type": "tool_result", "tool_use_id": "toolu_act", "is_error": true,
          "content": "<tool_use_error>Error calling tool (mcp__eileen__act): Connection closed</tool_use_error>" },
    ] } });
    let line = parse_value(&failed);
    assert_eq!(only_result(&line).denial, Some(DenialKind::ApproveFailed), "the text's wrapper");
    assert!(line.denials(|_| false).is_empty(), "an MCP tool's own error, never sent to approve");
    let asked = line.denials(|id| id == "toolu_act");
    assert_eq!(asked.len(), 1, "the same text after an ask is a failed approve call");
    let recorded = tool_result_line("pt-iserror");
    assert!(recorded.denials(|_| false).is_empty(), "the recorded text, unasked");
}

#[test]
fn every_failed_guard_blocks_as_a_guard_denial() {
    let cases = [
        "guard-dead-block",
        "guard-hang-block",
        "guard-garbage-block",
        "guard-500-block",
        "guard-baddecision-block",
        "steer",
    ];
    for case in cases {
        assert_eq!(only_result(&tool_result_line(case)).denial, Some(DenialKind::Guard), "{case}");
    }
}

#[test]
fn route_and_mode_denials_are_told_apart_from_tool_errors() {
    let denial_of = |case: &str| only_result(&tool_result_line(case)).denial;
    let invalid = denial_of("pt-garbage");
    assert_eq!(invalid, Some(DenialKind::ApproveInvalid), "a malformed approve reply");
    assert_eq!(denial_of("pr-unlisted-dontAsk"), Some(DenialKind::Mode), "the mode's refusal");
    let declined = only_result(&tool_result_line("pt-deny"));
    assert!(declined.is_error, "an approve deny is an error");
    assert_eq!(declined.denial, None, "its text is Eileen's own; the result lists it");
    let ran = tool_result_line_at("steer", 1);
    assert_eq!(only_result(&ran).denial, None, "a call that ran");
    assert!(!only_result(&ran).is_error, "and succeeded");
}

#[test]
fn permission_denied_events_name_their_reason() {
    let recorded = events();
    let Line::PermissionDenied(asked) = parse_value(&recorded["permission_denied_hook_ask"][0])
    else {
        panic!("a permission_denied event")
    };
    assert_eq!(asked.kind, DenialKind::Guard, "an ask that found no route");
    assert_eq!(asked.tool_name.as_deref(), Some("Bash"), "the tool");
    assert_eq!(asked.tool_use_id.as_deref(), Some("toolu_01AFdFK9efL5UDFfPT2PJYM1"), "the call");
    let Line::PermissionDenied(mode) = parse_value(&recorded["permission_denied_mode"][0]) else {
        panic!("a permission_denied event")
    };
    assert_eq!(mode.kind, DenialKind::Mode, "the mode refused it");
    let failed = parse_value(&recorded["hook_response_failed_block"][0]);
    assert!(matches!(failed, Line::HookResponse(_, HookOutcome::Error)), "{failed:?}");
}

#[test]
fn the_steer_run_s_second_turn_starts_with_init_again() {
    let lines: Vec<Line> = run(STEER).iter().map(parse_value).collect();
    let inits = lines.iter().filter(|line| matches!(line, Line::Init(_))).count();
    assert_eq!(inits, 2, "the CLI writes init at the start of each turn");
    let results: Vec<&Line> = lines.iter().filter(|line| matches!(line, Line::Result(_))).collect();
    assert_eq!(results.len(), 2, "one result per turn");
    assert_eq!(
        results[0].denials(every_call_asked).len(),
        1,
        "the first turn's call waited for the user"
    );
    assert!(results[1].denials(every_call_asked).is_empty(), "the steered retry ran");
    let unknown = Line::Unknown { kind: "system/thinking_tokens".to_owned() };
    assert!(lines.contains(&unknown), "a system subtype the parser keeps nothing of");
    assert!(lines.iter().all(|line| !matches!(line, Line::Malformed { .. })), "every line parses");
}

#[test]
fn an_unknown_type_is_unknown() {
    let line = parse(br#"{"type":"surprise","detail":1}"#, &Redactor::new());
    assert_eq!(line, Line::Unknown { kind: "surprise".to_owned() }, "an unknown type");
    assert!(worker_events(line).is_empty(), "it gives no worker event");
    let long = format!(r#"{{"type":"{}"}}"#, "x".repeat(500));
    let Line::Unknown { kind } = parse(long.as_bytes(), &Redactor::new()) else {
        panic!("a long unknown type is still unknown")
    };
    assert_eq!(kind.len(), MAX_KIND_BYTES, "its name is capped");
}

#[test]
fn an_over_long_line_is_malformed_before_parsing() {
    let shell = r#"{"type":"assistant","message":{"content":[{"type":"text","text":""}]}}"#;
    let fill = MAX_LINE_BYTES - shell.len();
    let at_cap = shell.replace(r#""text":"""#, &format!(r#""text":"{}""#, "a".repeat(fill)));
    assert_eq!(at_cap.len(), MAX_LINE_BYTES, "a line exactly at the cap");
    assert!(matches!(parse(at_cap.as_bytes(), &Redactor::new()), Line::Assistant(_)), "parses");
    let over = format!("{at_cap} ");
    let line = parse(over.as_bytes(), &Redactor::new());
    let line_len = u32::try_from(over.len()).unwrap();
    assert!(matches!(line, Line::Malformed { line_len: len, .. } if len == line_len), "{line:?}");
    assert_eq!(worker_events(line), [WorkerEvent::Malformed { line_len }], "one event");
}

#[test]
fn invalid_lines_are_malformed_with_their_length() {
    let invalid: [&[u8]; 6] = [
        b"not json",
        b"[1,2]",
        br#"{"type":3}"#,
        b"{\"type\":\"\xff\"}",
        br#"{"type":"system","subtype":"init","model":"m"}"#,
        br#"{"type":"user","message":{"content":[{"type":"tool_result","is_error":true}]}}"#,
    ];
    for line in invalid {
        let line_len = u32::try_from(line.len()).unwrap();
        let parsed = parse(line, &Redactor::new());
        assert!(
            matches!(parsed, Line::Malformed { line_len: len, .. } if len == line_len),
            "{parsed:?}"
        );
    }
}

#[test]
fn a_skill_call_becomes_skill_invoked() {
    let line = br#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_1","name":"Skill","input":{"skill":"eileen-learned:resolve-goto-offset","args":"15:30"}}]}}"#;
    let events = worker_events(parse(line, &Redactor::new()));
    let expected = WorkerEvent::SkillInvoked {
        name: "eileen-learned:resolve-goto-offset".to_owned(),
        args: untrusted("15:30"),
    };
    assert_eq!(events, [expected], "the Skill call, and no tool use beside it");
    let unnamed = br#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"toolu_2","name":"Skill","input":{}}]}}"#;
    let events = worker_events(parse(unnamed, &Redactor::new()));
    assert!(matches!(&events[..], [WorkerEvent::ToolUse { .. }]), "no skill named: {events:?}");
    let long = json!({ "type": "assistant", "message": { "content": [
        { "type": "tool_use", "id": "toolu_3", "name": "Skill",
          "input": { "skill": format!("ghp_abcdefghijklmnopqrstuvwxyz0123456789:{}", "s".repeat(1_000)) } },
    ] } });
    let Line::Assistant(blocks) = parse_value(&long) else { panic!("an assistant line") };
    let [Block::SkillInvoked { name, .. }] = &blocks[..] else { panic!("{blocks:?}") };
    assert!(name.len() <= MAX_SKILL_NAME_BYTES, "a skill's name is capped: {} bytes", name.len());
    assert!(name.starts_with("[redacted:github_token]"), "and redacted first: {name}");
}

#[test]
fn narration_lines_are_split_from_text() {
    let text =
        "Starting.\n> Opening Resolve\nThe timeline is open.\r\n> \n>not narration\r\n>  Done  ";
    let line = json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": text }] } });
    let Line::Assistant(blocks) = parse_value(&line) else { panic!("an assistant line") };
    let expected = [
        Block::Text(untrusted("Starting.")),
        Block::Narration(untrusted("Opening Resolve")),
        Block::Text(untrusted("The timeline is open.\n>not narration")),
        Block::Narration(untrusted("Done")),
    ];
    assert_eq!(
        blocks, expected,
        "text and narration, in order; an empty narration line is dropped"
    );
    let events = worker_events(Line::Assistant(blocks));
    assert!(
        matches!(events[1], WorkerEvent::Narration { .. }),
        "narration reaches the worker events"
    );
}

#[test]
fn a_tool_input_is_redacted_and_capped() {
    let redactor = Arc::new(Redactor::new());
    let _token = redactor.add_literal("hook-token-5f2a9c").unwrap();
    let secret =
        json!({ "command": "echo ghp_abcdefghijklmnopqrstuvwxyz0123456789 hook-token-5f2a9c" });
    let line = json!({ "type": "assistant", "message": { "content": [
        { "type": "tool_use", "id": "toolu_1", "name": "Bash", "input": secret },
        { "type": "tool_use", "id": "toolu_2", "name": "Write", "input": { "content": "x".repeat(5_000) } },
    ] } });
    let Line::Assistant(blocks) = parse(line.to_string().as_bytes(), &redactor) else {
        panic!("an assistant line")
    };
    let [Block::ToolUse(redacted), Block::ToolUse(long)] = &blocks[..] else {
        panic!("{blocks:?}")
    };
    let command = redacted.input.get()["command"].as_str().unwrap();
    assert!(!command.contains("ghp_"), "the token is gone: {command}");
    assert!(!command.contains("hook-token-5f2a9c"), "the session's literal is gone: {command}");
    assert!(command.contains("[redacted:"), "and marked: {command}");
    let Value::String(cut) = long.input.get() else {
        panic!("an input over the cap is cut to text")
    };
    assert!(cut.starts_with(r#"{"content":"xxx"#), "it keeps the start: {cut}");
    let wire = long.input.get().to_string().len();
    assert!(wire <= MAX_TOOL_INPUT_BYTES, "{wire} bytes as JSON, quotes and escapes counted");
}

#[test]
fn a_secret_across_the_cut_is_redacted_whole() {
    // The token starts 2,033 bytes into the input's JSON text (a newline before it is the two
    // bytes of its escape there) and ends 40 bytes later, so a cut made before the redaction
    // would keep `ghp_` and the token's first characters, too few for the redactor to find
    // them afterwards.
    let command = format!(
        "{}\nghp_abcdefghijklmnopqrstuvwxyz0123456789 {}",
        "x".repeat(2_019),
        "y".repeat(200)
    );
    let line = json!({ "type": "assistant", "message": { "content": [
        { "type": "tool_use", "id": "toolu_1", "name": "Bash", "input": { "command": command } },
    ] } });
    let Line::Assistant(blocks) = parse(line.to_string().as_bytes(), &Redactor::new()) else {
        panic!("an assistant line")
    };
    let [Block::ToolUse(call)] = &blocks[..] else { panic!("{blocks:?}") };
    let Value::String(cut) = call.input.get() else {
        panic!("an input over the cap is cut to text")
    };
    assert!(!cut.contains("ghp_"), "no part of the token is left: {cut}");
    assert!(cut.starts_with(r#"{"command":"xxx"#), "it keeps the start");
    let wire = call.input.get().to_string().len();
    assert!(wire <= MAX_TOOL_INPUT_BYTES, "{wire} bytes as JSON");
}

/// Tokens of three kinds, each at the start of a line or after a tab, as a heredoc or a written
/// file holds them.
const LINE_START_TOKENS: &str = "cat <<EOF > .env\nghp_abcdefghijklmnopqrstuvwxyz0123456789\n\tsk-abcdefghijklmnopqrstuvwx\r\nAKIAIOSFODNN7EXAMPLE\nEOF";

/// The token texts [`LINE_START_TOKENS`] holds.
const LINE_START_SECRETS: [&str; 3] = ["ghp_abcdefghij", "sk-abcdefghij", "AKIAIOSFODNN7EXAMPLE"];

#[test]
fn a_token_at_the_start_of_a_line_in_an_input_is_redacted() {
    // Serialized, the newline, tab or return before each token is the letter of its escape,
    // after which the redactor's token rules see no word start; each string is redacted raw.
    let long = format!("{}{LINE_START_TOKENS}{}", "x".repeat(1_800), "y".repeat(500));
    let line = json!({ "type": "assistant", "message": { "content": [
        { "type": "tool_use", "id": "toolu_1", "name": "Bash", "input": { "command": LINE_START_TOKENS } },
        { "type": "tool_use", "id": "toolu_2", "name": "Write",
          "input": { "file_path": r"C:\work\.env", "content": long } },
        { "type": "tool_use", "id": "toolu_3", "name": "Skill",
          "input": { "skill": "deploy", "args": { "env": LINE_START_TOKENS } } },
        { "type": "tool_use", "id": "toolu_4", "name": "Edit",
          "input": { LINE_START_TOKENS: 1 } },
    ] } });
    let Line::Assistant(blocks) = parse_value(&line) else { panic!("an assistant line") };
    let [
        Block::ToolUse(short),
        Block::ToolUse(cut),
        Block::SkillInvoked { args, .. },
        Block::ToolUse(key),
    ] = &blocks[..]
    else {
        panic!("{blocks:?}")
    };
    assert!(short.input.get().is_object(), "an input under the cap keeps its shape");
    let Value::String(cut_text) = cut.input.get() else { panic!("an input over the cap is cut") };
    assert!(cut.input.get().to_string().len() <= MAX_TOOL_INPUT_BYTES, "the cut input fits");
    let kept = [
        ("under the cap", short.input.get().to_string()),
        ("over the cap", cut_text.clone()),
        ("in a skill's arguments", args.get().clone()),
        ("in an object key", key.input.get().to_string()),
    ];
    for (place, text) in kept {
        for secret in LINE_START_SECRETS {
            assert!(!text.contains(secret), "{secret} is gone {place}: {text}");
        }
        assert!(text.contains("[redacted:github_token]"), "and marked {place}: {text}");
    }
}

#[test]
fn a_token_right_after_another_match_is_redacted() {
    // A token needs a word start. Right after another match it has none until that match is
    // replaced, so one pass of the redactor leaves it and the next would find it.
    let redactor = Arc::new(Redactor::new());
    let _token = redactor.add_literal("hook-token-5f2a9c").unwrap();
    let chained = "hook-token-5f2a9cAKIAIOSFODNN7EXAMPLEghp_abcdefghijklmnopqrstuvwxyz0123456789";
    let line = json!({ "type": "assistant", "message": { "content": [
        { "type": "tool_use", "id": "toolu_1", "name": "Bash", "input": { chained: chained } },
        { "type": "tool_use", "id": "toolu_2", "name": "Skill",
          "input": { "skill": chained, "args": chained } },
    ] } });
    let Line::Assistant(blocks) = parse(line.to_string().as_bytes(), &redactor) else {
        panic!("an assistant line")
    };
    let [Block::ToolUse(call), Block::SkillInvoked { name, args }] = &blocks[..] else {
        panic!("{blocks:?}")
    };
    let all = "[redacted:secret][redacted:aws_key][redacted:github_token]";
    assert_eq!(call.input.get(), &json!({ all: all }), "a key and a value, in three passes");
    assert_eq!(name, all, "a skill's name");
    assert_eq!(args.get(), all, "and its arguments");
}

#[test]
fn an_auth_failure_in_the_result_becomes_auth_failed() {
    let failed = |text: &str, status: Option<u16>| {
        json!({ "type": "result", "subtype": "success", "is_error": true, "num_turns": 0,
                "duration_ms": 120, "duration_api_ms": 0, "result": text, "api_error_status": status })
    };
    for (text, status) in [
        ("Failed to authenticate: OAuth session expired and could not be refreshed", None),
        ("Not logged in \u{b7} Please run /login", None),
        ("API Error: something went wrong", Some(401)),
    ] {
        let events = worker_events(parse_value(&failed(text, status)));
        let [WorkerEvent::AuthFailed { message }, WorkerEvent::TurnDone { is_error: true, .. }] =
            &events[..]
        else {
            panic!("{text}: {events:?}")
        };
        assert_eq!(message.get(), text, "the vendor's message");
    }
    let answer = json!({ "type": "result", "subtype": "success", "is_error": false, "num_turns": 1,
                         "result": "Failed to authenticate with the registry, so I stopped." });
    let events = worker_events(parse_value(&answer));
    assert!(
        matches!(&events[..], [WorkerEvent::TurnDone { .. }]),
        "an answer is no failure: {events:?}"
    );
}

#[test]
fn rate_limit_events_become_one_window_each() {
    let event = |info: Value| json!({ "type": "rate_limit_event", "rate_limit_info": info, "uuid": "u", "session_id": "s" });
    let five_hour = event(json!({ "status": "allowed_warning", "resetsAt": 1_761_055_200,
                                  "rateLimitType": "five_hour", "utilization": 0.83 }));
    let five = RateLimit {
        window: PlanWindow::FiveHour,
        pct: Some(83),
        resets_at: Some(WallTime(1_761_055_200_000_000)),
    };
    assert_eq!(parse_value(&five_hour), Line::RateLimit(five), "the five-hour window");
    let seven_day = event(json!({ "status": "allowed", "resetsAt": 1_761_400_000,
                                  "rateLimitType": "seven_day", "utilization": 0.4 }));
    let seven = RateLimit {
        window: PlanWindow::SevenDay,
        pct: Some(40),
        resets_at: Some(WallTime(1_761_400_000_000_000)),
    };
    assert_eq!(parse_value(&seven_day), Line::RateLimit(seven), "the seven-day window");
    let rejected = event(json!({ "status": "rejected", "rateLimitType": "seven_day" }));
    let Line::RateLimit(full) = parse_value(&rejected) else { panic!("a rate-limit line") };
    assert_eq!(full.pct, Some(100), "a rejected window is full");
    for window in ["seven_day_opus", "seven_day_sonnet", "overage", ""] {
        let other = event(json!({ "status": "allowed_warning", "resetsAt": 1_761_055_200,
                                  "rateLimitType": window, "utilization": 0.95 }));
        let kind = format!("rate_limit_event/{window}");
        assert_eq!(parse_value(&other), Line::Unknown { kind }, "{window:?} is no plan window");
    }
    let long = event(json!({ "status": "allowed", "rateLimitType": "w".repeat(500) }));
    let Line::Unknown { kind } = parse_value(&long) else { panic!("an unknown window") };
    assert_eq!(kind.len(), "rate_limit_event/".len() + MAX_KIND_BYTES, "its name is cut");
    assert!(worker_events(Line::RateLimit(five)).is_empty(), "the worker mapping waits");
    let at = BrainAt { which: BrainSlot::Primary, instance: 3, turn: None };
    assert!(brain_events(Line::RateLimit(five), at).is_empty(), "and so does the brain's");
}

#[test]
fn plan_windows_keep_both_windows_and_the_nearer_reset() {
    let at = |seconds: i64| WallTime(seconds * 1_000_000);
    let five =
        RateLimit { window: PlanWindow::FiveHour, pct: Some(83), resets_at: Some(at(5_000)) };
    let seven =
        RateLimit { window: PlanWindow::SevenDay, pct: Some(40), resets_at: Some(at(9_000)) };
    let mut plan = PlanWindows::default();
    let usage = |five_hour_pct, seven_day_pct, resets_at| PlanUsage {
        five_hour_pct,
        seven_day_pct,
        resets_at: Some(at(resets_at)),
    };
    assert_eq!(plan.update(five, at(1_000)), usage(Some(83), None, 5_000), "one window");
    assert_eq!(
        plan.update(seven, at(1_000)),
        usage(Some(83), Some(40), 5_000),
        "a seven-day event keeps the five-hour figure and the nearer reset"
    );
    let soon = RateLimit { resets_at: Some(at(2_000)), ..seven };
    assert_eq!(plan.update(soon, at(1_000)), usage(Some(83), Some(40), 2_000), "the nearer one");
    assert_eq!(
        plan.update(seven, at(5_000)),
        usage(None, Some(40), 9_000),
        "a window past its reset has started again"
    );
}

#[test]
fn partial_text_reaches_the_brain_and_not_the_worker() {
    let delta = json!({ "type": "stream_event", "session_id": "s", "uuid": "u",
        "event": { "type": "content_block_delta", "index": 0, "delta": { "type": "text_delta", "text": "Sure" } } });
    let line = parse_value(&delta);
    assert_eq!(line, Line::TextDelta(untrusted("Sure")), "a text delta");
    assert!(worker_events(line.clone()).is_empty(), "the worker waits for the whole message");
    let turn = TurnId::from_parts(1, 2);
    let at = BrainAt { which: BrainSlot::Spare, instance: 9, turn: Some(turn) };
    let spoken = BrainEvent::TextDelta { instance: 9, turn, text: untrusted("Sure") };
    assert_eq!(brain_events(line.clone(), at), [spoken], "the brain speaks it");
    assert!(brain_events(line, BrainAt { turn: None, ..at }).is_empty(), "not without a turn");
    let start = json!({ "type": "stream_event", "event": { "type": "message_start" } });
    assert_eq!(parse_value(&start), Line::Partial, "other partial messages");
    let events = run(PT_ALLOW);
    let init = parse_value(&events[0]);
    assert!(matches!(init, Line::Init(_)), "the recorded turn starts with init");
    assert!(brain_events(init, at).is_empty(), "readiness precedes the first user line");
    let done = brain_events(parse_value(&events[10]), at);
    let [BrainEvent::TurnDone { context_tokens, is_error: false, .. }] = &done[..] else {
        panic!("a result ends the brain's turn: {done:?}")
    };
    assert_eq!(*context_tokens, 5_192, "the context after the turn");
}

#[test]
fn the_stdio_run_carries_a_can_use_tool_request() {
    let kinds: Vec<&str> = run(STDIO_ALLOW).iter().map(|event| kind(&parse_value(event))).collect();
    assert!(!kinds.contains(&"malformed"), "every line parses: {kinds:?}");
    assert_eq!(kinds.iter().filter(|name| **name == "control").count(), 1, "one control line");
    assert_eq!(kinds.iter().filter(|name| **name == "result").count(), 1, "one turn");
    let control_line = run(STDIO_ALLOW)
        .into_iter()
        .find(|event| event["type"] == "control_request")
        .expect("the stdio run records a control request");
    let Line::Control(Message::CanUseTool(ask)) = parse_value(&control_line) else {
        panic!("a can_use_tool request")
    };
    let CanUseTool { tool_name, tool_use_id, reason, input, .. } = *ask;
    assert_eq!(tool_name, "Bash", "the tool");
    assert_eq!(tool_use_id.as_deref(), Some("toolu_01YSZyCZJoHiAaZxpR6zJzNG"), "the guard's call");
    assert_eq!(reason, Some(untrusted("Eileen: tier 2, asking the user (appr_01TEST)")), "why");
    assert_eq!(input.get()["command"], "touch tier2-asked.txt", "the input");
    let recorded: Value = serde_json::from_str(STDIO_CONTROL).unwrap();
    for verdict in ["allow", "deny"] {
        let answer = recorded[verdict][1]["sent_to_cli"].to_string();
        let parsed = control::parse(answer.as_bytes(), &Redactor::new());
        assert!(
            matches!(parsed, Ok(Message::Response { error: None, .. })),
            "{verdict}: {parsed:?}"
        );
    }
}

#[test]
fn the_subagent_constant_names_both_spellings() {
    // system/init lists the tool as Task, and the model calls it Agent (section 2.5 of the
    // approval contract report), so both are disallowed by name.
    assert_eq!(crate::SUBAGENT_TOOLS[..2], ["Task", "Agent"], "both spellings");
}

/// The documented shape (headless documentation, "Handle API retries", read 2026-12-13), until
/// a recorded run replaces it.
#[test]
fn an_api_retry_line_is_typed_and_gives_no_event_of_its_own() {
    let line = br#"{"type":"system","subtype":"api_retry","attempt":2,"max_retries":10,"retry_delay_ms":4000,"error_status":529,"error":"overloaded","uuid":"u","session_id":"s"}"#;
    let parsed = parse(line, &Redactor::new());
    let expected = ApiRetry {
        attempt: 2,
        max_retries: 10,
        retry_delay_ms: 4000,
        error_status: Some(529),
        cause: RetryCause::Overloaded,
    };
    assert_eq!(parsed, Line::ApiRetry(expected), "every field read");
    assert!(worker_events(parsed.clone()).is_empty(), "no worker event until WP3 proposes one");
    let at =
        BrainAt { which: BrainSlot::Primary, instance: 1, turn: Some(TurnId::from_parts(1, 1)) };
    assert!(brain_events(parsed, at).is_empty(), "nor a brain event");
}

/// The documented shapes (the Agent SDK's `SDKCompactBoundaryMessage` and `SDKSystemMessage`, read
/// 2026-12-23), until a recorded run replaces them.
#[test]
fn a_compaction_is_typed_even_without_its_numbers_and_gives_no_event() {
    let read = |line: &str| {
        let parsed = parse(line.as_bytes(), &Redactor::new());
        assert!(worker_events(parsed.clone()).is_empty(), "the driver logs it");
        let Line::Compacted(compaction) = parsed else { panic!("{parsed:?}") };
        compaction
    };
    assert_eq!(
        read(
            r#"{"type":"system","subtype":"compact_boundary","uuid":"u","session_id":"s","compact_metadata":{"trigger":"auto","pre_tokens":155000,"post_tokens":9000}}"#
        ),
        Compaction {
            trigger: CompactionTrigger::Auto,
            pre_tokens: Some(155_000),
            post_tokens: Some(9_000)
        }
    );
    let none =
        Compaction { trigger: CompactionTrigger::Unknown, pre_tokens: None, post_tokens: None };
    assert_eq!(read(r#"{"type":"system","subtype":"compact_boundary"}"#), none);
    let odd = r#"{"type":"system","subtype":"compact_boundary","compact_metadata":{"trigger":"C:\\x","pre_tokens":-1}}"#;
    assert_eq!(read(odd), none, "no text of the CLI's is kept");
}

#[test]
fn an_init_names_what_the_cli_did_not_load_without_its_messages() {
    let errors = |extra: Value| {
        let mut line =
            json!({"type": "system", "subtype": "init", "session_id": "s", "model": "m"});
        line.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let parsed = parse(line.to_string().as_bytes(), &Redactor::new());
        let Line::Init(init) = parsed else { panic!("{parsed:?}") };
        init.load_errors
    };
    assert_eq!(errors(json!({})), [], "the keys are left out when nothing failed");
    let failed = errors(json!({
        "plugin_errors": [{"plugin": "eileen-learned@inline", "type": "manifest-invalid",
                           "message": "bad /Users/someone/plugin.json", "path": "/Users/someone"}],
        "mcp_server_errors": [{"name": "/Users/someone/x", "type": "two words", "message": "m"}, 7],
    }));
    let error = |part, name: &str, kind: &str| LoadError {
        part,
        name: name.to_owned(),
        kind: kind.to_owned(),
    };
    assert_eq!(
        failed,
        [
            error("plugin", "eileen-learned@inline", "manifest-invalid"),
            error("mcp_server", "unreadable", "unreadable"),
            error("mcp_server", "unreadable", "unreadable"),
        ]
    );
    let many = json!({ "plugin_errors": vec![json!({"plugin": "p", "type": "t"}); 100] });
    assert_eq!(errors(many).len(), MAX_LOAD_ERRORS, "bounded");
}

#[test]
fn every_documented_retry_cause_is_named_and_others_are_kept_short() {
    let causes = [
        ("authentication_failed", RetryCause::AuthenticationFailed),
        ("oauth_org_not_allowed", RetryCause::OauthOrgNotAllowed),
        ("account_on_hold", RetryCause::AccountOnHold),
        ("billing_error", RetryCause::BillingError),
        ("rate_limit", RetryCause::RateLimit),
        ("overloaded", RetryCause::Overloaded),
        ("invalid_request", RetryCause::InvalidRequest),
        ("model_not_found", RetryCause::ModelNotFound),
        ("server_error", RetryCause::ServerError),
        ("max_output_tokens", RetryCause::MaxOutputTokens),
        ("cloud_credential_error", RetryCause::CloudCredentialError),
        ("unknown", RetryCause::Unknown),
    ];
    for (name, cause) in causes {
        let line = json!({"type": "system", "subtype": "api_retry", "attempt": 1,
            "max_retries": 3, "retry_delay_ms": 0, "error_status": null, "error": name});
        let Line::ApiRetry(retry) = parse(line.to_string().as_bytes(), &Redactor::new()) else {
            panic!("{name}: an api_retry line")
        };
        assert_eq!(retry.cause, cause, "{name}");
        assert_eq!(retry.error_status, None, "{name}: no HTTP response");
    }
}

#[test]
fn a_new_retry_cause_is_kept_short_and_a_missing_one_is_unknown() {
    let retry = |cause: Value| {
        let line = json!({"type": "system", "subtype": "api_retry", "attempt": 1,
            "max_retries": 3, "retry_delay_ms": 0, "error": cause});
        let Line::ApiRetry(retry) = parse(line.to_string().as_bytes(), &Redactor::new()) else {
            panic!("an api_retry line")
        };
        retry.cause
    };
    let long = "x".repeat(MAX_KIND_BYTES * 2);
    assert_eq!(retry(json!(long)), RetryCause::Other("x".repeat(MAX_KIND_BYTES)), "cut");
    let wide = "\u{e9}".repeat(MAX_KIND_BYTES);
    let RetryCause::Other(cut) = retry(json!(wide)) else { panic!("a new cause") };
    assert!(cut.len() <= MAX_KIND_BYTES && wide.starts_with(&cut), "cut on a character");
    assert_eq!(retry(Value::Null), RetryCause::Unknown, "no category");
    assert_eq!(retry(json!(7)), RetryCause::Unknown, "a category that is not text");
}

#[test]
fn a_retry_without_each_count_is_malformed_and_large_numbers_saturate() {
    let base = json!({"type": "system", "subtype": "api_retry", "attempt": 1,
        "max_retries": 3, "retry_delay_ms": 0, "error": "overloaded"});
    for (key, bad) in [
        ("attempt", Value::Null),
        ("max_retries", Value::Null),
        ("retry_delay_ms", Value::Null),
        ("attempt", json!(-1)),
        ("attempt", json!(1.5)),
        ("attempt", json!("two")),
    ] {
        let mut line = base.clone();
        line[key] = bad.clone();
        let parsed = parse(line.to_string().as_bytes(), &Redactor::new());
        assert!(matches!(parsed, Line::Malformed { .. }), "{key} = {bad}");
    }
    let mut line = base;
    line["attempt"] = json!(u64::MAX);
    line["error_status"] = json!(70_000);
    let Line::ApiRetry(retry) = parse(line.to_string().as_bytes(), &Redactor::new()) else {
        panic!("an api_retry line with large numbers")
    };
    assert_eq!(retry.attempt, u32::MAX, "the attempt saturates");
    assert_eq!(retry.error_status, None, "a status outside u16 is none");
}
