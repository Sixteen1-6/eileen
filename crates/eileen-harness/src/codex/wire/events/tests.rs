use serde_json::{Value, json};

use super::super::Anything;
use super::super::tests::{raw, text, told};
use super::*;

#[test]
fn a_turn_is_read_with_how_it_ended() {
    let ended = |turn: &Value| {
        let end = told("turn/completed", &json!({ "threadId": "thr_1", "turn": turn }));
        let Event::TurnEnded(Some(TurnEvent { thread_id, turn })) = end else {
            panic!("a turn's end is {end:?}");
        };
        assert_eq!(thread_id, "thr_1", "its thread");
        turn
    };
    let turn = json!({
        "id": "turn_1", "items": [], "itemsView": "full", "status": "completed", "error": null,
        "startedAt": 1_766_620_800, "completedAt": 1_766_620_812, "durationMs": 12_345,
    });
    let done = Turn {
        id: "turn_1".into(),
        status: TurnStatus::Completed,
        error: None,
        duration_ms: Some(12_345),
    };
    assert_eq!(ended(&turn), done, "a turn that ended by itself");
    let started = told("turn/started", &json!({ "threadId": "thr_1", "turn": turn }));
    let event = TurnEvent { thread_id: "thr_1".into(), turn: done };
    assert_eq!(started, Event::TurnStarted(Some(event)), "one that begins has the same form");

    for (word, expected) in [
        ("interrupted", TurnStatus::Interrupted),
        ("failed", TurnStatus::Failed),
        ("inProgress", TurnStatus::Other),
        ("aWordOfLater", TurnStatus::Other),
    ] {
        let turn = ended(&json!({ "id": "turn_2", "items": [], "status": word }));
        assert_eq!(turn.status, expected, "{word}");
        assert_eq!((turn.error, turn.duration_ms), (None, None), "{word} says no more");
    }
}

#[test]
fn an_error_says_whether_it_is_a_matter_of_the_account() {
    let refused =
        |http_status_code| Some(Form::Known(Cause::HttpConnectionFailed { http_status_code }));
    let other = Some(Form::Other(Anything));
    for (info, expected) in [
        (json!("usageLimitExceeded"), Some(Form::Known(Cause::UsageLimitExceeded))),
        (json!("unauthorized"), Some(Form::Known(Cause::Unauthorized))),
        (json!({ "httpConnectionFailed": { "httpStatusCode": 401 } }), refused(Some(401))),
        (json!({ "httpConnectionFailed": { "httpStatusCode": null } }), refused(None)),
        (json!({ "httpConnectionFailed": {} }), refused(None)),
        (json!("serverOverloaded"), other),
        (json!({ "responseStreamDisconnected": { "httpStatusCode": 502 } }), other),
        (json!({ "activeTurnNotSteerable": { "turnKind": "review" } }), other),
        (Value::Null, None),
    ] {
        let error = json!({
            "message": "stream error", "codexErrorInfo": info, "additionalDetails": "try later",
        });
        let line = json!({ "threadId": "t", "turnId": "u", "willRetry": true, "error": error });
        let error = TurnError {
            message: text("stream error"),
            additional_details: Some(text("try later")),
            cause: expected,
        };
        let (thread_id, turn_id) = ("t".into(), "u".into());
        let event = ErrorEvent { thread_id, turn_id, error, will_retry: true };
        assert_eq!(told("error", &line), Event::Error(Some(event)), "{info}");
    }
    let bare = json!({ "id": "u", "items": [], "status": "failed", "error": { "message": "no" } });
    let Event::TurnEnded(Some(ended)) =
        told("turn/completed", &json!({ "threadId": "t", "turn": bare }))
    else {
        panic!("a turn that failed is one that ended");
    };
    let error = TurnError { message: text("no"), additional_details: None, cause: None };
    assert_eq!(ended.turn.error, Some(error), "an error with nothing but words");
}

#[test]
fn an_item_is_read_by_its_kind() {
    let completed = ItemStatus::Completed;
    for (item, expected) in [
        (
            json!({ "type": "agentMessage", "id": "msg_1", "text": "Done.", "phase": "final_answer" }),
            Item::AgentMessage { text: text("Done.") },
        ),
        (
            json!({
                "type": "commandExecution", "id": "call_1", "command": "/bin/zsh -lc 'ls'",
                "cwd": "/work", "commandActions": [], "status": "completed", "exitCode": 0,
                "aggregatedOutput": "src\n", "source": "agent",
            }),
            Item::CommandExecution {
                id: "call_1".into(),
                command: text("/bin/zsh -lc 'ls'"),
                cwd: text("/work"),
                status: completed,
            },
        ),
        (
            json!({
                "type": "fileChange", "id": "call_2", "status": "completed",
                "changes": [{ "path": "src/lib.rs", "kind": { "type": "add" }, "diff": "+x" }],
            }),
            Item::FileChange {
                id: "call_2".into(),
                changes: vec![FileChange { path: text("src/lib.rs") }],
                status: completed,
            },
        ),
        (
            json!({
                "type": "mcpToolCall", "id": "call_3", "server": "docs", "tool": "search",
                "arguments": { "query": "serde" }, "status": "completed", "result": null,
            }),
            Item::McpToolCall {
                id: "call_3".into(),
                server: text("docs"),
                tool: text("search"),
                arguments: raw(json!({ "query": "serde" })),
                status: completed,
            },
        ),
        (
            json!({ "type": "imageView", "id": "call_4", "path": "/work/a.png" }),
            Item::ImageView { id: "call_4".into(), path: text("/work/a.png") },
        ),
        (json!({ "type": "reasoning", "id": "rs_1", "summary": [], "content": [] }), Item::Other),
        (json!({ "type": "aKindOfLater", "text": 5 }), Item::Other),
    ] {
        let mut params = json!({ "threadId": "t", "turnId": "u", "startedAtMs": 1, "item": item });
        let (thread_id, turn_id) = ("t".into(), "u".into());
        let event = ItemEvent { thread_id, turn_id, item: expected };
        assert_eq!(
            told("item/started", &params),
            Event::ItemStarted(Some(event.clone())),
            "{item}"
        );
        assert_eq!(told("item/completed", &params), Event::ItemEnded(Some(event)), "{item}");

        // Without the status or the path it is still known, so it cannot pass for `Other`.
        for name in ["text", "status", "path"] {
            if params["item"].as_object_mut().unwrap().remove(name).is_some()
                && item["type"] != "aKindOfLater"
            {
                assert_eq!(told("item/started", &params), Event::ItemStarted(None), "{item}");
            }
        }
    }
    for word in ["inProgress", "failed", "declined", "aWordOfLater"] {
        let item = json!({ "type": "fileChange", "id": "c", "changes": [], "status": word });
        let params = json!({ "threadId": "t", "turnId": "u", "item": item });
        let status = ItemStatus::Other;
        let item = Item::FileChange { id: "c".into(), changes: Vec::new(), status };
        let event = ItemEvent { thread_id: "t".into(), turn_id: "u".into(), item };
        assert_eq!(told("item/completed", &params), Event::ItemEnded(Some(event)), "{word}");
    }
}

#[test]
fn a_plan_is_read() {
    let plan = json!({
        "threadId": "t", "turnId": "u", "explanation": "because",
        "plan": [
            { "step": "read", "status": "completed" }, { "step": "write", "status": "inProgress" },
            { "step": "test", "status": "pending" }, { "step": "ship", "status": "aWordOfLater" },
        ],
    });
    let steps = [
        ("read", StepStatus::Completed),
        ("write", StepStatus::InProgress),
        ("test", StepStatus::Pending),
        ("ship", StepStatus::Other),
    ];
    let plan_event = PlanEvent {
        thread_id: "t".into(),
        turn_id: "u".into(),
        plan: steps.map(|(step, status)| PlanStep { step: text(step), status }).into(),
    };
    assert_eq!(told("turn/plan/updated", &plan), Event::Plan(Some(plan_event)));
}

#[test]
fn what_a_hook_did_is_read() {
    let run = json!({
        "id": "pre-tool-use:0:/x:call_9", "eventName": "preToolUse", "handlerType": "mcpTool",
        "executionMode": "sync", "scope": "turn", "sourcePath": "/x", "displayOrder": 0,
        "startedAt": 1, "status": "blocked",
        "entries": [{ "kind": "feedback", "text": "not here" }, { "kind": "warning", "text": "w" }],
    });
    let entry = |kind, words| HookEntry { kind, text: text(words) };
    let hook_event = HookEvent {
        thread_id: "t".into(),
        turn_id: Some("u".into()),
        run: HookRun {
            id: text("pre-tool-use:0:/x:call_9"),
            event_name: HookMoment::PreToolUse,
            status: HookStatus::Blocked,
            entries: vec![
                entry(HookEntryKind::Feedback, "not here"),
                entry(HookEntryKind::Other, "w"),
            ],
        },
    };
    let params = json!({ "threadId": "t", "turnId": "u", "run": run });
    assert_eq!(told("hook/completed", &params), Event::HookRan(Some(hook_event)));

    let ran = |moment: &str, status: &str, kind: &str| {
        let run = json!({
            "id": "r", "eventName": moment, "status": status,
            "entries": [{ "kind": kind, "text": "x" }],
        });
        let Event::HookRan(Some(HookEvent { run, .. })) =
            told("hook/completed", &json!({ "threadId": "t", "run": run }))
        else {
            panic!("a hook at {moment} that {status} with {kind}");
        };
        (run.event_name, run.status, run.entries.first().map(|entry| entry.kind))
    };
    let (moment, status, kind) = (HookMoment::Other, HookStatus::Other, HookEntryKind::Other);
    for (words, expected) in [
        (
            ("preToolUse", "failed", "error"),
            (HookMoment::PreToolUse, HookStatus::Failed, HookEntryKind::Error),
        ),
        (("postToolUse", "completed", "context"), (moment, status, kind)),
        (("aWordOfLater", "aWordOfLater", "aWordOfLater"), (moment, status, kind)),
    ] {
        let (moment, status, kind) = expected;
        assert_eq!(ran(words.0, words.1, words.2), (moment, status, Some(kind)), "{words:?}");
    }
}

#[test]
fn the_limits_the_tokens_and_a_warning_are_read() {
    let limits = json!({ "rateLimits": {
        "limitId": "codex", "primary": { "usedPercent": 12, "windowDurationMins": 300, "resetsAt": 9 },
        "secondary": { "usedPercent": 40 }, "planType": "plus",
    } });
    let window = |used_percent, window_duration_mins, resets_at| {
        Some(LimitWindow { used_percent, window_duration_mins, resets_at })
    };
    let limits_event = LimitsEvent {
        rate_limits: Limits {
            limit_id: Some("codex".into()),
            primary: window(12, Some(300), Some(9)),
            secondary: window(40, None, None),
        },
    };
    assert_eq!(
        told("account/rateLimits/updated", &limits),
        Event::Limits(Some(limits_event)),
        "it"
    );

    let used = json!({
        "totalTokens": 130, "inputTokens": 100, "cachedInputTokens": 80, "outputTokens": 30,
        "reasoningOutputTokens": 10,
    });
    let usage = json!({ "total": used, "last": used, "modelContextWindow": 272_000 });
    let total = Tokens { input: 100, cached_input: 80, output: 30 };
    let tokens_event = TokensEvent {
        thread_id: "t".into(),
        turn_id: "u".into(),
        token_usage: TokenUsage { total },
    };
    let params = json!({ "threadId": "t", "turnId": "u", "tokenUsage": usage });
    let expected = Event::Tokens(Some(tokens_event));
    assert_eq!(told("thread/tokenUsage/updated", &params), expected, "the tokens");

    let summary = "Error parsing rules; custom rules not applied.";
    let warning = WarningEvent { summary: text(summary) };
    let params = json!({ "summary": summary, "details": "line 3", "path": "/x" });
    assert_eq!(told("configWarning", &params), Event::Warning(Some(warning)), "a warning");
}
