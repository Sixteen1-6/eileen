//! The wire forms BUILD.md writes out, checked against the types: the dispatcher's rebuilt
//! tool arguments, the shim's pipe lines and its session file (section 3.3.9), the `approve` call
//! and reply as the real CLI sent and accepted them and its `PermissionRequest` hook body (2.5),
//! the HUD's lines (3.3.6), a speech command frame and what the judge of unnamed speech is asked
//! and says (3.3.7, 2.8), an enveloped input, a worker's
//! readiness, refusal and bypass events, why a brain ended, why a call to the model got no answer
//! and the plan's usage (3.3.3), and a recording line (3.3.16).

use eileen_contracts::config::{Config, UnnamedSpeech};
use eileen_contracts::core_io::{Content, Input, ShimRole, UserInput};
use eileen_contracts::desktop::{
    DesktopChange, DesktopDelta, DesktopState, PresentationState, Rect, WindowInfo,
};
use eileen_contracts::harness::{
    AccountProblem, BrainEvent, BrainExit, BrainSlot, FailedCall, HookDecision, HookReply,
    HookRequest, ServiceProblem, SessionSpec, SessionToken, WorkerCmd, WorkerEvent, WorkerRefusal,
};
use eileen_contracts::hud::{HudInput, HudInputLine, MAX_LINE_BYTES, PROTOCOL_VERSION};
use eileen_contracts::ids::{Envelope, MonoTime, Personal, TraceCtx, TurnId, Untrusted, WallTime};
use eileen_contracts::jobs::{PaidCredits, PlanUsage};
use eileen_contracts::record::{HookAnswerRecord, RecordLine};
use eileen_contracts::speech::{
    JudgeState, Judgement, SaidBefore, SaidBy, SpeechCmd, SpeechCommandFrame, VoiceEvent,
};
use eileen_contracts::tools::apps::{AppsMedia, AppsResolve, MediaAction, ResolveOp};
use eileen_contracts::tools::desktop::{
    DesktopWindow, LaunchAppOutput, StateOutput, VolumeGetOutput, VolumeMuteOutput,
    VolumeSetOutput, VolumeStepOutput, WaitForOutput, WaitMatch, WindowAction, WindowsOutput,
};
use eileen_contracts::tools::worker::{Approve, ApproveReply, PendingAsk};
use eileen_contracts::tools::{
    CallLine, CallMeta, DISPATCH_VERSION, DispatcherLine, ResultLine, SESSION_FILE_FORMAT,
    SessionFile, ShimHello, ShimLine, Welcome,
};
use proptest::prelude::*;
use serde_json::{Value, json};

fn round_trip<T>(value: &T, expected: &Value)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    assert_eq!(&serde_json::to_value(value).unwrap(), expected, "serialized form");
    assert_eq!(&serde_json::from_value::<T>(expected.clone()).unwrap(), value, "parsed back");
}

#[test]
fn worker_readiness_carries_the_pid_and_refusals_carry_only_a_reason() {
    round_trip(&WorkerEvent::Ready { pid: 42 }, &json!({ "ready": { "pid": 42 } }));
    round_trip(
        &WorkerEvent::Init {
            session_id: "s1".to_owned(),
            model: "mid".to_owned(),
            tools: Vec::new(),
            mcp_servers: vec!["eileen:connected".to_owned()],
            plugins: Vec::new(),
            capabilities: Vec::new(),
        },
        &json!({ "init": {
            "session_id": "s1", "model": "mid", "tools": [],
            "mcp_servers": ["eileen:connected"], "plugins": [], "capabilities": []
        } }),
    );
    for (reason, name) in [
        (WorkerRefusal::EileenNotConnected, "eileen_not_connected"),
        (WorkerRefusal::MemoryPathReported, "memory_path_reported"),
        (WorkerRefusal::CliNotFound, "cli_not_found"),
        (WorkerRefusal::CliTooOld, "cli_too_old"),
        (WorkerRefusal::TimedOut, "timed_out"),
        (WorkerRefusal::PermissionMode, "permission_mode"),
    ] {
        round_trip(&WorkerEvent::Refused { reason }, &json!({ "refused": { "reason": name } }));
    }
    for (problem, name) in ACCOUNT_PROBLEMS {
        let reason = WorkerRefusal::Account(problem);
        let account = json!({ "refused": { "reason": { "account": name } } });
        round_trip(&WorkerEvent::Refused { reason }, &account);
    }
}

#[test]
fn a_worker_hears_of_the_bypass_mode_and_says_what_came_of_it() {
    for on in [true, false] {
        round_trip(&WorkerCmd::SetBypass { on }, &json!({ "set_bypass": { "on": on } }));
        round_trip(&WorkerEvent::Bypass { on }, &json!({ "bypass": { "on": on } }));
    }
}

/// A recording may hold a spec that was written before the mode was there.
#[test]
fn a_session_spec_that_does_not_name_the_bypass_mode_starts_without_it() {
    let mut spec = json!({
        "session": "ws_01M3250V000000000000000001", "pool": null, "kind": "coding",
        "route": "claude", "model": "mid", "effort": null, "cwd": "run/s/cwd", "worktree": null,
        "snapshot_ref": null, "append_system_prompt": "", "toolsets": ["worker"],
        "allowed_tools": [], "extra_mcp_servers": [], "builtin_tools": [],
        "disallowed_tools": [], "plugin_dirs": [], "snapshot": null, "resume_session": null,
        "chrome": false, "env": "worker_denylist", "build_slot": null, "memory_limit_mb": null,
        "trace": { "turn": null, "job": null, "call": null },
        "hook_endpoint": { "port": 9, "path": "hooks", "token": "" },
        "shim": { "pipe": "p", "token": "" },
    });
    let read = |spec: &Value| serde_json::from_value::<SessionSpec>(spec.clone()).unwrap();
    assert!(!read(&spec).bypass, "a spec from before the mode");
    spec["bypass"] = json!(true);
    assert!(read(&spec).bypass, "one that names it");
}

/// Every problem with an account, in a worker's refusal and in a brain's exit alike.
const ACCOUNT_PROBLEMS: [(AccountProblem, &str); 4] = [
    (AccountProblem::Unpaid, "unpaid"),
    (AccountProblem::OnHold, "on_hold"),
    (AccountProblem::Unverified, "unverified"),
    (AccountProblem::SubscriptionOff, "subscription_off"),
];

#[test]
fn a_brain_s_exit_says_why_and_one_from_before_reasons_still_reads() {
    let exited = |reason| BrainEvent::Exited {
        which: BrainSlot::Primary,
        instance: 7,
        code: Some(1),
        reason,
    };
    let plain = [
        (BrainExit::Ordered, "ordered"),
        (BrainExit::CliNotFound, "cli_not_found"),
        (BrainExit::CliTooOld, "cli_too_old"),
        (BrainExit::SignedOut, "signed_out"),
        (BrainExit::TimedOut, "timed_out"),
        (BrainExit::BadSetting, "bad_setting"),
        (BrainExit::Other, "other"),
    ]
    .map(|(reason, name)| (reason, json!(name)));
    let account = ACCOUNT_PROBLEMS
        .map(|(problem, name)| (BrainExit::Account(problem), json!({ "account": name })));
    for (reason, form) in plain.into_iter().chain(account) {
        round_trip(
            &exited(reason),
            &json!({ "exited": {
                "which": "primary", "instance": 7, "code": 1, "reason": form
            } }),
        );
    }
    let before = json!({ "exited": { "which": "primary", "instance": 7, "code": 1 } });
    assert_eq!(serde_json::from_value::<BrainEvent>(before).unwrap(), exited(BrainExit::Other));
}

#[test]
fn a_failed_call_says_its_problem_and_when_it_is_tried_again() {
    let limit = |model_only, resets_at| ServiceProblem::LimitReached { model_only, resets_at };
    let turn = TurnId::from_parts(1, 2);
    for (problem, retry_in_ms, form) in [
        (
            limit(false, Some(WallTime(5))),
            None,
            json!({ "limit_reached": { "model_only": false, "resets_at": 5 } }),
        ),
        (
            limit(true, None),
            None,
            json!({ "limit_reached": { "model_only": true, "resets_at": null } }),
        ),
        (ServiceProblem::Unreachable, Some(500), json!("unreachable")),
        (ServiceProblem::Busy, Some(32_000), json!("busy")),
    ] {
        let starts_over = retry_in_ms.is_some();
        let failed = Some(FailedCall { problem, retry_in_ms, starts_over });
        let form =
            json!({ "problem": form, "retry_in_ms": retry_in_ms, "starts_over": starts_over });
        round_trip(&WorkerEvent::Service { failed }, &json!({ "service": { "failed": form } }));
        round_trip(
            &BrainEvent::Service { instance: 7, turn, failed },
            &json!({ "service": { "instance": 7, "turn": turn, "failed": form } }),
        );
    }
    round_trip(&WorkerEvent::Service { failed: None }, &json!({ "service": { "failed": null } }));
}

#[test]
fn plan_usage_from_before_credits_were_known_still_reads() {
    let paid = PaidCredits { model_only: true, resets_at: Some(WallTime(5)) };
    let usage =
        PlanUsage { five_hour_pct: Some(100), on_credits: Some(paid), ..PlanUsage::default() };
    let form = json!({
        "five_hour_pct": 100, "seven_day_pct": null, "resets_at": null,
        "on_credits": { "model_only": true, "resets_at": 5 }
    });
    round_trip(&usage, &form);
    let before = json!({ "five_hour_pct": 100, "seven_day_pct": null, "resets_at": null });
    let read = serde_json::from_value::<PlanUsage>(before).unwrap();
    assert_eq!(read, PlanUsage { on_credits: None, ..usage });
}

#[test]
fn tool_arguments_have_the_dispatcher_s_wire_form() {
    round_trip(
        &AppsMedia { action: MediaAction::Status, session: None },
        &json!({ "action": "status", "session": null }),
    );
    round_trip(
        &DesktopWindow { hwnd: 4523, action: WindowAction::Focus },
        &json!({ "hwnd": 4523, "action": "focus" }),
    );
    round_trip(
        &AppsResolve { op: ResolveOp::Goto { offset_s: 930.0, as_shown: true } },
        &json!({ "op": { "goto": { "offset_s": 930.0, "as_shown": true } } }),
    );
}

fn browser_window(hwnd: i64, is_private: bool, host: &str) -> WindowInfo {
    WindowInfo {
        hwnd,
        pid: 42,
        process: "browser".to_owned(),
        exe_version: None,
        title: Untrusted::new("Page".to_owned()),
        class: "Browser".to_owned(),
        monitor_ordinal: None,
        frame_rect: Rect::default(),
        z_order: 0,
        is_minimized: false,
        is_cloaked: false,
        is_foreground: false,
        is_eileen: false,
        is_private,
        url_host: Some(Personal::new(host.to_owned())),
    }
}

#[test]
fn desktop_results_clear_only_private_window_hosts() {
    let private = browser_window(1, true, "private.example");
    let public = browser_window(2, false, "public.example");
    let windows = vec![private.clone(), public.clone()];
    let state = DesktopState {
        captured_at: WallTime(12),
        monitors: vec![],
        windows: windows.clone(),
        foreground: None,
        focused_element: None,
        selection: None,
        caret: None,
        recent_references: vec![],
        presentation: PresentationState::Normal,
        mic_in_use_elsewhere: false,
        now_playing: None,
        degraded: vec![],
    };
    let delta = DesktopDelta {
        seq: 3,
        changes: vec![
            DesktopChange::WindowOpened(private.clone()),
            DesktopChange::WindowChanged(private.clone()),
            DesktopChange::WindowChanged(public.clone()),
        ],
    };
    let result = StateOutput { state: Some(state), delta };
    let wire = serde_json::to_value(&result).unwrap();
    let hidden = WindowInfo { url_host: None, ..private.clone() };
    let expected = json!([hidden, public]);
    assert_eq!(wire["state"]["windows"], expected, "snapshot");
    assert_eq!(wire["state"]["windows"][1]["url_host"], "public.example", "public host");
    assert_eq!(
        wire["delta"]["changes"],
        json!([{ "window_opened": hidden }, { "window_changed": hidden }, { "window_changed": public }]),
        "opened and changed windows"
    );
    assert_eq!(json!(WindowsOutput { windows })["windows"], expected, "window list");
    for (window, shown) in [(private, hidden), (public.clone(), public)] {
        let matched = Some(WaitMatch::Window(window));
        let wait =
            WaitForOutput { matched, condition: Some(0), snapshot_id: None, truncated: false };
        assert_eq!(json!(wait)["matched"]["window"], json!(shown), "wait match");
    }
    let cached = result.state.unwrap();
    assert_eq!(
        cached.windows[0].url_host.as_ref().unwrap().get(),
        "private.example",
        "the URL rule still has the cached host"
    );
}

#[test]
fn desktop_launch_distinguishes_new_and_reused_windows() {
    for newly_opened in [true, false] {
        let wire = json!({
            "window": { "hwnd": 12, "pid": 34 },
            "newly_opened": newly_opened,
            "previous_foreground": { "hwnd": 56, "pid": 78 },
            "candidates": []
        });
        let result: LaunchAppOutput = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(serde_json::to_value(result).unwrap(), wire, "newly opened: {newly_opened}");
    }
    let dry_run = LaunchAppOutput {
        window: None,
        newly_opened: false,
        previous_foreground: None,
        candidates: vec![],
    };
    round_trip(
        &dry_run,
        &json!({ "window": null, "newly_opened": false, "previous_foreground": null, "candidates": [] }),
    );
}

#[test]
fn desktop_volume_rejects_invalid_percentages_on_read() {
    let valid = json!({ "percent": 100, "muted": false });
    let invalid = json!({ "percent": 101, "muted": true });
    assert!(serde_json::from_value::<VolumeGetOutput>(invalid.clone()).is_err(), "get");
    for field in ["current", "previous"] {
        let mut change = json!({ "current": valid, "previous": valid });
        change[field] = invalid.clone();
        assert!(serde_json::from_value::<VolumeSetOutput>(change.clone()).is_err(), "set {field}");
        assert!(
            serde_json::from_value::<VolumeStepOutput>(change.clone()).is_err(),
            "step {field}"
        );
        assert!(serde_json::from_value::<VolumeMuteOutput>(change).is_err(), "mute {field}");
    }
}

#[test]
fn desktop_volume_checks_percentages_on_write() {
    let current = VolumeGetOutput { percent: 100, muted: false };
    let previous = VolumeGetOutput { percent: 0, muted: true };
    round_trip(
        &VolumeSetOutput { current, previous },
        &json!({
            "current": { "percent": 100, "muted": false },
            "previous": { "percent": 0, "muted": true }
        }),
    );
    let invalid = VolumeGetOutput { percent: 101, muted: true };
    assert!(serde_json::to_value(invalid).is_err(), "get");
    for (current, previous) in [(invalid, previous), (current, invalid)] {
        assert!(serde_json::to_value(VolumeSetOutput { current, previous }).is_err(), "set");
        assert!(serde_json::to_value(VolumeStepOutput { current, previous }).is_err(), "step");
        assert!(serde_json::to_value(VolumeMuteOutput { current, previous }).is_err(), "mute");
    }
}

#[test]
fn a_hud_input_line_has_the_documented_shape() {
    let job = "job_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F".parse().unwrap();
    let line =
        HudInputLine { v: PROTOCOL_VERSION, input: HudInput::CancelJob(job), physical: true };
    round_trip(
        &line,
        &json!({ "v": 1, "input": { "cancel_job": "job_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F" }, "physical": true }),
    );
    assert!(serde_json::to_vec(&line).unwrap().len() < MAX_LINE_BYTES, "within a line");
}

#[test]
fn a_speech_command_frame_carries_its_context_and_span() {
    let speak = "speak_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F".parse().unwrap();
    let frame =
        SpeechCommandFrame { ctx: TraceCtx::default(), span: 7, cmd: SpeechCmd::Cancel { speak } };
    round_trip(
        &frame,
        &json!({
            "ctx": { "turn": null, "job": null, "call": null },
            "span": 7,
            "cmd": { "cancel": { "speak": "speak_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F" } }
        }),
    );
}

#[test]
fn the_judge_is_asked_with_what_was_said_before_and_answers_in_one_word() {
    let turn: TurnId = "turn_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F".parse().unwrap();
    let words = |text: &str| Personal::new(text.to_owned());
    let line = |by, text, ms_ago| SaidBefore { by, text: words(text), ms_ago };
    round_trip(
        &SpeechCmd::Judge {
            turn,
            said: words("and on Sunday?"),
            before: vec![
                line(SaidBy::Someone, "want coffee?", 41_000),
                line(SaidBy::ToEileen, "what's the weather tomorrow?", 9000),
                line(SaidBy::Eileen, "Rain, then clear.", 4000),
            ],
        },
        &json!({ "judge": {
            "turn": "turn_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F",
            "said": "and on Sunday?",
            "before": [
                { "by": "someone", "text": "want coffee?", "ms_ago": 41_000 },
                { "by": "to_eileen", "text": "what's the weather tomorrow?", "ms_ago": 9000 },
                { "by": "eileen", "text": "Rain, then clear.", "ms_ago": 4000 },
            ],
        } }),
    );
    for (verdict, word) in
        [(Judgement::No, "no"), (Judgement::Unsure, "unsure"), (Judgement::Yes, "yes")]
    {
        round_trip(
            &VoiceEvent::Judged { turn, verdict },
            &json!({ "judged": { "turn": "turn_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F", "verdict": word } }),
        );
    }
    round_trip(&VoiceEvent::Judge(JudgeState::FilesMissing), &json!({ "judge": "files_missing" }));
}

#[test]
fn settings_from_before_the_judge_ask_it() {
    let old: Config =
        serde_json::from_value(json!({ "conversation": { "window_s": 30 } })).unwrap();
    assert_eq!((old.conversation.window_s, old.conversation.unnamed), (30, UnnamedSpeech::Judge));
    let window = json!({ "conversation": { "unnamed": "window" } });
    let set: Config = serde_json::from_value(window).unwrap();
    assert_eq!(set.conversation.unnamed, UnnamedSpeech::Window);
}

#[test]
fn an_enveloped_input_round_trips() {
    let turn: TurnId = "turn_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F".parse().unwrap();
    let envelope = Envelope {
        seq: 41,
        at: WallTime(1_792_627_199_000_000),
        mono: MonoTime(12_000_000_000),
        ctx: TraceCtx { turn: Some(turn), job: None, call: None },
        body: Input::Voice(VoiceEvent::SpeechEnded { turn }),
    };
    let text = serde_json::to_string(&envelope).unwrap();
    assert_eq!(serde_json::from_str::<Envelope<Input>>(&text).unwrap(), envelope, "voice");
    let typed = Envelope {
        body: Input::User(UserInput::Typed { text: Personal::new("hi".to_owned()) }),
        ..envelope
    };
    assert_eq!(
        serde_json::to_value(&typed).unwrap()["body"],
        json!({ "user": { "typed": { "text": "hi" } } }),
        "externally tagged, snake_case"
    );
}

#[test]
fn a_hook_answer_line_names_the_input_it_answers() {
    let line = RecordLine::HookAnswer(HookAnswerRecord {
        input: 12,
        mono: MonoTime(5),
        reply: HookReply::PreToolUse {
            request: 3,
            decision: HookDecision::Ask { reason: "tier 2".to_owned(), words: None },
        },
    });
    round_trip(
        &line,
        &json!({
            "hook_answer": {
                "input": 12,
                "mono": 5,
                "reply": { "pre_tool_use": { "request": 3, "decision": { "ask": { "reason": "tier 2", "words": null } } } }
            }
        }),
    );
}

/// A record from before an `ask` could bring words reads as one without any.
#[test]
fn a_decision_brings_its_words_beside_it() {
    round_trip(
        &HookDecision::Tell { words: "for you".to_owned() },
        &json!({ "tell": { "words": "for you" } }),
    );
    let ask = |words| HookDecision::Ask { reason: "tier 2".to_owned(), words };
    round_trip(
        &ask(Some("for you".to_owned())),
        &json!({ "ask": { "reason": "tier 2", "words": "for you" } }),
    );
    let old = json!({ "ask": { "reason": "tier 2" } });
    assert_eq!(serde_json::from_value::<HookDecision>(old).unwrap(), ask(None));
}

/// The session file of section 3.3.9, as the plan writes it.
#[test]
fn the_session_file_has_the_plan_s_shape() {
    round_trip(
        &SessionFile {
            format: SESSION_FILE_FORMAT,
            pipe: "eileen-dispatch-owner".to_owned(),
            pid: 4242,
            token: SessionToken::new("9f86d081884c7d65".to_owned()),
        },
        &json!({ "format": 1, "pipe": "eileen-dispatch-owner", "pid": 4242, "token": "9f86d081884c7d65" }),
    );
}

/// The four lines of section 3.3.9's shim protocol, as the plan writes them.
#[test]
fn the_shim_s_pipe_lines_have_the_plan_s_shape() {
    let worker = "ws_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F".parse().unwrap();
    for (role, text) in [
        (ShimRole::Brain, json!("brain")),
        (ShimRole::Worker(worker), json!({ "worker": "ws_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F" })),
        (ShimRole::Librarian, json!("librarian")),
        (ShimRole::Session, json!("session")),
        (ShimRole::Dev, json!("dev")),
    ] {
        let token = SessionToken::new("9f86d081884c7d65".to_owned());
        round_trip(
            &ShimLine::Hello(ShimHello { v: DISPATCH_VERSION, token, role }),
            &json!({ "hello": { "v": 1, "token": "9f86d081884c7d65", "role": text } }),
        );
    }
    round_trip(
        &DispatcherLine::Welcome(Welcome { tools: Vec::new() }),
        &json!({ "welcome": { "tools": [] } }),
    );
    let traceparent = "00-0198c6a3b2c94e5f8a7b6c5d4e3f2a1b-00f067aa0ba902b7-01";
    round_trip(
        &ShimLine::Call(CallLine {
            id: 7,
            tool: "jobs_status".parse().unwrap(),
            args: Untrusted::new(json!({ "job": null })),
            meta: CallMeta {
                traceparent: Some(traceparent.to_owned()),
                tool_use_id: Some("toolu_01A".to_owned()),
            },
        }),
        &json!({ "call": { "id": 7, "tool": "jobs_status", "args": { "job": null }, "meta": { "traceparent": traceparent, "tool_use_id": "toolu_01A" } } }),
    );
    round_trip(
        &DispatcherLine::Result(ResultLine {
            id: 7,
            content: vec![Content::Text(Untrusted::new("2 jobs running".to_owned()))],
            is_error: false,
        }),
        &json!({ "result": { "id": 7, "content": [{ "text": "2 jobs running" }], "is_error": false } }),
    );
    let bare: ShimLine = serde_json::from_value(
        json!({ "call": { "id": 8, "tool": "jobs_status", "args": {}, "meta": {} } }),
    )
    .unwrap();
    assert!(
        matches!(
            bare,
            ShimLine::Call(CallLine {
                meta: CallMeta { traceparent: None, tool_use_id: None },
                ..
            })
        ),
        "a call with neither, as from another client"
    );
    let wrong_way = json!({ "welcome": { "tools": [] } });
    assert!(serde_json::from_value::<ShimLine>(wrong_way).is_err(), "a shim never sends a welcome");
}

/// The approve server's conversation with the real CLI (2.1.304) in WP3's contract test: the
/// `tools/call` it received and the `allow` and `deny` replies the CLI accepted. A copy of the
/// research fixture (`fixtures/wp3-approval/README.md`).
const MCP_APPROVE: &str = include_str!("fixtures/wp3-approval/mcp-approve.json");

/// The hook requests of the same test, among them the tier guard's `ask` for that call.
const HOOKS: &str = include_str!("fixtures/wp3-approval/hooks.json");

/// The recorded messages of one conversation of `mcp-approve.json` in one direction.
fn recorded(conversation: &str, dir: &str) -> Vec<Value> {
    let fixture: Value = serde_json::from_str(MCP_APPROVE).unwrap();
    let lines = fixture[conversation].as_array().unwrap();
    lines.iter().filter(|line| line["dir"] == dir).map(|line| line["msg"].clone()).collect()
}

/// The text of the one block in the recorded reply to the `approve` call (JSON-RPC id 2).
fn recorded_reply(conversation: &str) -> String {
    let replies = recorded(conversation, "send");
    let reply = replies.iter().find(|msg| msg["id"] == 2).unwrap();
    let content = reply["result"]["content"].as_array().unwrap();
    assert_eq!(content.len(), 1, "{conversation}: one block");
    assert_eq!(content[0]["type"], "text", "{conversation}: a text block");
    content[0]["text"].as_str().unwrap().to_owned()
}

/// A recorded reply's JSON as `serde_json` writes it, compact. The recording's keys are already
/// sorted, which is also the order the reply writes them in.
fn compact(text: &str) -> String {
    serde_json::to_string(&serde_json::from_str::<Value>(text).unwrap()).unwrap()
}

/// The CLI's `tools/call` for `approve`, parsed.
fn recorded_call() -> Approve {
    let calls = recorded("allow", "recv");
    let call = calls.iter().find(|msg| msg["method"] == "tools/call").unwrap();
    assert_eq!(call["params"]["name"], "approve", "the tool");
    let approve: Approve = serde_json::from_value(call["params"]["arguments"].clone()).unwrap();
    assert_eq!(
        call["params"]["_meta"]["claudecode/toolUseId"],
        approve.tool_use_id.as_str(),
        "the request's _meta names the same use"
    );
    approve
}

/// A `PreToolUse` request for `tool_input`, as the runtime hands the guard's hook body to the
/// core, with the facts the runtime adds left empty.
fn pre_tool_use(tool_name: &str, tool_input: Value, tool_use_id: &str) -> HookRequest {
    HookRequest::PreToolUse {
        request: 1,
        tool_name: tool_name.to_owned(),
        tool_input: Untrusted::new(tool_input),
        tool_use_id: tool_use_id.to_owned(),
        paths: Vec::new(),
        git: Vec::new(),
        urls: Vec::new(),
    }
}

/// The recorded `PreToolUse` request the guard answered `ask`, the one whose input it stored.
fn guard_ask() -> HookRequest {
    let hooks: Value = serde_json::from_str(HOOKS).unwrap();
    let ask = &hooks["pre_tool_use_ask"];
    assert_eq!(ask["reply"]["hookSpecificOutput"]["permissionDecision"], "ask", "the guard asked");
    let body = &ask["body"];
    assert_eq!(body["hook_event_name"], "PreToolUse", "a PreToolUse body");
    pre_tool_use(
        body["tool_name"].as_str().unwrap(),
        body["tool_input"].clone(),
        body["tool_use_id"].as_str().unwrap(),
    )
}

/// The CLI's `tools/call` for `approve` parses as `Approve`, and it answers the guard's ask:
/// the same tool, the same `tool_use_id` and an equal input. A call that differs in any one of
/// them does not.
#[test]
fn the_recorded_approve_call_parses_and_matches_the_guard_s_ask() {
    let approve = recorded_call();
    assert_eq!(
        approve,
        Approve {
            tool_name: "Bash".to_owned(),
            input: json!({
                "command": "touch tier2-asked.txt",
                "description": "Create empty file tier2-asked.txt"
            }),
            tool_use_id: "toolu_01RoL4SGHmKKGragXFts7H5p".to_owned(),
        },
        "the recorded arguments"
    );
    let ask = PendingAsk::from_guard_ask(&guard_ask()).unwrap();
    assert_eq!(ask.tool_use_id(), approve.tool_use_id, "the ask is held under the call's id");
    assert!(approve.matches_ask(&ask), "the call the CLI made answers the guard's ask");
    let mut changed = approve.clone();
    changed.input["command"] = json!("touch somewhere-else.txt");
    assert!(!changed.matches_ask(&ask), "a different input");
    let mut other_use = approve.clone();
    other_use.tool_use_id = "toolu_01OTHERASK".to_owned();
    assert!(!other_use.matches_ask(&ask), "another ask");
    let mut other_tool = approve;
    other_tool.tool_name = "PowerShell".to_owned();
    assert!(!other_tool.matches_ask(&ask), "another tool");
}

/// Only the guard's `PreToolUse` request makes a pending ask. A `PermissionRequest` carrying the
/// same tool and input does not (under `dontAsk` the CLI never sends one, and its body has no
/// `tool_use_id`), nor does any other hook request.
#[test]
fn only_a_pre_tool_use_request_makes_a_pending_ask() {
    let call = recorded_call();
    let permission = HookRequest::PermissionRequest {
        request: 2,
        tool_name: call.tool_name.clone(),
        tool_input: Untrusted::new(call.input.clone()),
        tool_use_id: Some(call.tool_use_id),
    };
    assert!(PendingAsk::from_guard_ask(&permission).is_none(), "a permission request");
    let without_id = HookRequest::PermissionRequest {
        request: 3,
        tool_name: call.tool_name.clone(),
        tool_input: Untrusted::new(call.input.clone()),
        tool_use_id: None,
    };
    assert!(PendingAsk::from_guard_ask(&without_id).is_none(), "one with no id, as 2.1.304 sends");
    let denied = HookRequest::PermissionDenied { tool_name: call.tool_name };
    assert!(PendingAsk::from_guard_ask(&denied).is_none(), "a denial");
    let ask = PendingAsk::from_guard_ask(&guard_ask()).unwrap();
    assert_eq!(ask.tool_name(), "Bash", "the stored tool");
    assert_eq!(ask.input().get(), &call.input, "the stored input");
}

/// The `PermissionRequest` body the CLI sent in the contract test (the report's section 2.3)
/// has no `tool_use_id`, so the request the core sees has none: written without the field, it
/// parses as `None`, and `None` writes back as null.
#[test]
fn a_permission_request_without_a_tool_use_id_parses() {
    let hooks: Value = serde_json::from_str(HOOKS).unwrap();
    let body = &hooks["permission_request"]["body"];
    assert_eq!(body["hook_event_name"], "PermissionRequest", "a PermissionRequest body");
    assert!(body.get("tool_use_id").is_none(), "the CLI sent no tool_use_id");
    let expected = HookRequest::PermissionRequest {
        request: 4,
        tool_name: body["tool_name"].as_str().unwrap().to_owned(),
        tool_input: Untrusted::new(body["tool_input"].clone()),
        tool_use_id: None,
    };
    let without_field = json!({
        "permission_request": {
            "request": 4,
            "tool_name": body["tool_name"],
            "tool_input": body["tool_input"]
        }
    });
    assert_eq!(
        serde_json::from_value::<HookRequest>(without_field).unwrap(),
        expected,
        "no field is no id"
    );
    round_trip(
        &expected,
        &json!({
            "permission_request": {
                "request": 4,
                "tool_name": body["tool_name"],
                "tool_input": body["tool_input"],
                "tool_use_id": null
            }
        }),
    );
}

/// A `PermissionRequest` that does carry an id keeps it both ways, so a later CLI that sends one
/// loses nothing.
#[test]
fn a_permission_request_with_a_tool_use_id_round_trips() {
    let request = HookRequest::PermissionRequest {
        request: 5,
        tool_name: "Bash".to_owned(),
        tool_input: Untrusted::new(json!({ "command": "mkdir tier0-unlisted" })),
        tool_use_id: Some("toolu_01PERMISSIONREQUEST".to_owned()),
    };
    round_trip(
        &request,
        &json!({
            "permission_request": {
                "request": 5,
                "tool_name": "Bash",
                "tool_input": { "command": "mkdir tier0-unlisted" },
                "tool_use_id": "toolu_01PERMISSIONREQUEST"
            }
        }),
    );
}

/// The reply, built from the guard's ask, is the text the CLI accepted: one block holding
/// `{"behavior":"allow","updatedInput":...}` or `{"behavior":"deny","message":...}`.
#[test]
fn the_approve_reply_matches_the_recorded_allow_and_deny_lines() {
    let allow = ApproveReply::allow(PendingAsk::from_guard_ask(&guard_ask()).unwrap());
    let deny = ApproveReply::deny("Eileen: the user declined this (test)");
    for (conversation, reply) in [("allow", &allow), ("deny_reply", &deny)] {
        let line = recorded_reply(conversation);
        assert_eq!(reply.text(), compact(&line), "{conversation}: the text");
        assert_eq!(
            serde_json::from_str::<Value>(&reply.text()).unwrap(),
            serde_json::from_str::<Value>(&line).unwrap(),
            "{conversation}: the JSON the CLI accepted"
        );
        assert_eq!(
            reply.content(),
            Content::Text(Untrusted::new(compact(&line))),
            "{conversation}: the one text block"
        );
    }
}

/// An allow carries the input the guard stored, not the call's: when the two differ, the call
/// does not match, and the allow still holds the stored input.
#[test]
fn an_allow_carries_the_stored_input_not_the_call_s() {
    let stored = json!({ "command": "git push origin main" });
    let ask =
        PendingAsk::from_guard_ask(&pre_tool_use("Bash", stored.clone(), "toolu_01")).unwrap();
    let call = Approve {
        tool_name: "Bash".to_owned(),
        input: json!({ "command": "git push --force origin main" }),
        tool_use_id: "toolu_01".to_owned(),
    };
    assert!(!call.matches_ask(&ask), "the dispatcher refuses this call");
    let reply = ApproveReply::allow(ask);
    let ApproveReply::Allow { updated_input } = &reply else { panic!("an allow: {reply:?}") };
    assert_eq!(updated_input.get().get(), &stored, "the stored input");
    let text: Value = serde_json::from_str(&reply.text()).unwrap();
    assert_eq!(text, json!({ "behavior": "allow", "updatedInput": stored }), "the text");
}

/// Any JSON value: escapes, every char, large and negative integers, floats and nesting.
fn json_value() -> impl Strategy<Value = Value> {
    let text = prop::collection::vec(any::<char>(), 0..8)
        .prop_map(|chars| chars.into_iter().collect::<String>());
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        any::<f64>()
            .prop_filter_map("finite", |x| serde_json::Number::from_f64(x).map(Value::Number)),
        text.clone().prop_map(Value::String),
    ];
    leaf.prop_recursive(4, 32, 4, move |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
            prop::collection::vec((text.clone(), inner), 0..4)
                .prop_map(|pairs| Value::Object(pairs.into_iter().collect())),
        ]
    })
}

proptest! {
    /// `allow` carries whatever input the guard stored, unchanged: its text is that value exactly
    /// as `serde_json` writes it on its own, inside the allow shape and nothing else.
    #[test]
    fn allow_carries_any_stored_value_unchanged(value in json_value()) {
        let input = serde_json::to_string(&value).unwrap();
        let ask = PendingAsk::from_guard_ask(&pre_tool_use("Bash", value, "toolu_01")).unwrap();
        let text = ApproveReply::allow(ask).text();
        prop_assert_eq!(&text, &format!(r#"{{"behavior":"allow","updatedInput":{input}}}"#));
        let parsed: Value = serde_json::from_str(&text).unwrap();
        prop_assert_eq!(parsed.as_object().map(serde_json::Map::len), Some(2), "two keys");
        prop_assert_eq!(&parsed["behavior"], "allow", "an allow");
    }
}

proptest! {
    /// A float in a written line reads back to the same number, bit for bit: the workspace's
    /// `serde_json` parses floats exactly (its `float_roundtrip` feature), which recordings and
    /// replay rely on.
    #[test]
    fn a_written_float_reads_back_exactly(
        x in any::<f64>().prop_filter("finite", |x| x.is_finite())
    ) {
        let text = serde_json::to_string(&json!({ "x": x })).unwrap();
        let read: Value = serde_json::from_str(&text).unwrap();
        prop_assert_eq!(read["x"].as_f64().map(f64::to_bits), Some(x.to_bits()), "{}", text);
    }
}
