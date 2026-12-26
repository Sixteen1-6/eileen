use serde_json::{Value, json};

use super::super::tests::{answered, asked, text, told};
use super::super::{Id, Line, NoAnswer, answer, initialized, parse, request};
use super::*;

fn private(value: &str) -> Personal<String> {
    Personal::new(value.to_owned())
}

/// Checks the line that asks `asking` against the text it has to be.
#[track_caller]
fn written<R: Request>(asking: &R, expected: &str) {
    assert_eq!(request(3, asking), format!("{expected}\n"), "{}", R::METHOD);
}

#[test]
fn each_request_before_the_thread_is_the_line_that_codex_reads() {
    written(
        &Initialize::new("0.9.0"),
        concat!(
            r#"{"id":3,"method":"initialize","params":{"clientInfo":{"name":"eileen","#,
            r#""title":"Eileen","version":"0.9.0"},"capabilities":{"experimentalApi":true,"#,
            r#""explicitGatewayOauth":true,"optOutNotificationMethods":["#,
            r#""item/agentMessage/delta","item/commandExecution/outputDelta","#,
            r#""item/fileChange/outputDelta","item/fileChange/patchUpdated","item/plan/delta","#,
            r#""item/reasoning/summaryPartAdded","item/reasoning/summaryTextDelta","#,
            r#""item/reasoning/textDelta","turn/diff/updated"]}}}"#,
        ),
    );
    assert_eq!(initialized(), "{\"method\":\"initialized\"}\n", "and what follows its answer");
    written(
        &ReadAccount::default(),
        r#"{"id":3,"method":"account/read","params":{"refreshToken":false}}"#,
    );
    written(
        &ListHooks::Folders([private("/work")]),
        r#"{"id":3,"method":"hooks/list","params":{"cwds":["/work"]}}"#,
    );
    written(
        &ListHooks::Thread("t".into()),
        r#"{"id":3,"method":"hooks/list","params":{"threadId":"t"}}"#,
    );
    written(
        &ReadConfig::new("/work".into()),
        r#"{"id":3,"method":"config/read","params":{"cwd":"/work","includeLayers":true}}"#,
    );
}

#[test]
fn each_request_about_the_thread_is_the_line_that_codex_reads() {
    let mut config = Map::new();
    config.insert("web_search".into(), json!("disabled"));
    written(
        &StartThread::new("/work".into(), Some("gpt-6.3".into()), config),
        concat!(
            r#"{"id":3,"method":"thread/start","params":{"ephemeral":true,"#,
            r#""approvalPolicy":"on-request","approvalsReviewer":"user","#,
            r#""environments":[{"environmentId":"local","cwd":"/work"}],"model":"gpt-6.3","#,
            r#""config":{"web_search":"disabled"}}}"#,
        ),
    );
    written(
        &StartThread::new("/work".into(), None, Map::new()),
        concat!(
            r#"{"id":3,"method":"thread/start","params":{"ephemeral":true,"#,
            r#""approvalPolicy":"on-request","approvalsReviewer":"user","#,
            r#""environments":[{"environmentId":"local","cwd":"/work"}],"config":{}}}"#,
        ),
    );
    written(
        &ListFeatures { thread_id: "t".into() },
        r#"{"id":3,"method":"experimentalFeature/list","params":{"threadId":"t"}}"#,
    );
    written(
        &ListServers::new("t".into()),
        r#"{"id":3,"method":"mcpServerStatus/list","params":{"threadId":"t","serverName":"eileen"}}"#,
    );
    let context = |kind, value| Context { kind, value: private(value) };
    let mut turn = StartTurn {
        thread_id: "t".into(),
        input: [Input::Text { text: private("fix \"it\"\n") }],
        effort: Some("high".into()),
        additional_context: BTreeMap::from([
            ("eileen", context(ContextKind::Application, "speak")),
            ("repository", context(ContextKind::Untrusted, "use serde")),
        ]),
    };
    written(
        &turn,
        concat!(
            r#"{"id":3,"method":"turn/start","params":{"threadId":"t","#,
            r#""input":[{"type":"text","text":"fix \"it\"\n"}],"effort":"high","#,
            r#""additionalContext":{"eileen":{"kind":"application","value":"speak"},"#,
            r#""repository":{"kind":"untrusted","value":"use serde"}}}}"#,
        ),
    );
    turn.effort = None;
    turn.additional_context.clear();
    written(
        &turn,
        concat!(
            r#"{"id":3,"method":"turn/start","params":{"threadId":"t","#,
            r#""input":[{"type":"text","text":"fix \"it\"\n"}],"additionalContext":{}}}"#,
        ),
    );
    written(
        &InterruptTurn { thread_id: "t".into(), turn_id: "u".into() },
        r#"{"id":3,"method":"turn/interrupt","params":{"threadId":"t","turnId":"u"}}"#,
    );
    written(
        &CleanTerminals { thread_id: "t".into() },
        r#"{"id":3,"method":"thread/backgroundTerminals/clean","params":{"threadId":"t"}}"#,
    );
}

#[test]
fn an_answer_before_the_thread_is_read() {
    let agent = "eileen/0.180.0 (Mac OS 27.2.0; arm64) unknown (eileen; 0.9.0)";
    let result = json!({
        "userAgent": agent, "codexHome": "/x/.codex", "platformFamily": "unix", "platformOs": "macos",
    });
    let expected = Initialized { user_agent: text(agent) };
    assert_eq!(answered::<Initialize>(&result), Ok(expected), "the first one");

    let plan = json!({ "type": "chatgpt", "email": "somebody@example.com", "planType": "plus" });
    for (account, expected) in [
        (plan, Some(AccountKind::Chatgpt)),
        (json!({ "type": "apiKey" }), Some(AccountKind::ApiKey)),
        (json!({ "type": "amazonBedrock" }), Some(AccountKind::Other)),
        (Value::Null, None),
    ] {
        let result = json!({ "account": account, "requiresOpenaiAuth": true });
        let account = expected.map(|kind| Account { kind });
        let expected = AccountRead { account, requires_openai_auth: true };
        assert_eq!(answered::<ReadAccount>(&result), Ok(expected), "{result}");
    }

    let hook = |extra: &Value| {
        let mut hook = json!({
            "key": "/x:pre_tool_use:0:0", "eventName": "preToolUse", "enabled": true,
            "isManaged": false, "currentHash": "sha256:1", "trustStatus": "trusted",
            "source": "sessionFlags", "sourcePath": "/x", "displayOrder": 0, "timeoutSec": 60,
        });
        hook.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        hook
    };
    let result = json!({ "data": [{ "cwd": "/work", "errors": [], "warnings": [], "hooks": [
        hook(&json!({ "handlerType": "mcpTool", "server": "eileen", "tool": "guard" })),
        hook(&json!({
            "handlerType": "command", "command": "sh", "eventName": "stop", "isManaged": true,
            "trustStatus": "managed", "enabled": false,
        })),
    ] }] });
    let guard = Hook {
        key: text("/x:pre_tool_use:0:0"),
        event_name: HookMoment::PreToolUse,
        enabled: true,
        is_managed: false,
        current_hash: text("sha256:1"),
        trust_status: Trust::Trusted,
        handler: HookHandler::McpTool { server: text("eileen"), tool: text("guard") },
    };
    let command = Hook {
        event_name: HookMoment::Other,
        enabled: false,
        is_managed: true,
        trust_status: Trust::Other,
        handler: HookHandler::Other,
        ..guard.clone()
    };
    let expected = Hooks { data: vec![FolderHooks { hooks: vec![guard, command] }] };
    assert_eq!(answered::<ListHooks>(&result), Ok(expected), "the hooks");

    let result = json!({ "config": { "model": "m" }, "origins": {}, "layers": [
        { "name": { "type": "project", "dotCodexFolder": "/work/.codex" }, "version": "1",
          "config": {}, "disabledReason": "not trusted" },
        { "name": { "type": "sessionFlags" }, "version": "1", "config": {} },
    ] });
    let layer = |kind, disabled_reason| Layer { name: LayerName { kind }, disabled_reason };
    let layers = vec![layer(LayerKind::Project, Some(Anything)), layer(LayerKind::Other, None)];
    let expected = ConfigRead { layers: Some(layers) };
    assert_eq!(answered::<ReadConfig>(&result), Ok(expected), "where the settings come from");
}

#[test]
fn an_answer_about_the_thread_is_read() {
    let result = json!({
        "thread": { "id": "thr_1", "ephemeral": true, "sessionId": "thr_1", "turns": [] },
        "model": "gpt-6.3", "modelProvider": "openai", "cwd": "/work",
        "approvalPolicy": "on-request", "approvalsReviewer": "user",
        "sandbox": { "type": "readOnly" }, "activePermissionProfile": { "id": ":workspace" },
    });
    let thread = ThreadStarted {
        thread: Thread { id: "thr_1".into(), ephemeral: true },
        model: text("gpt-6.3"),
        cwd: text("/work"),
        approval_policy: Form::Known(ApprovalPolicy::OnRequest),
        approvals_reviewer: Form::Known(Reviewer::User),
        active_permission_profile: Some(Profile { id: text(":workspace") }),
    };
    assert_eq!(answered::<StartThread>(&result), Ok(thread.clone()), "as it was asked for");
    let granular = json!({ "granular": {
        "mcp_elicitations": true, "rules": true, "sandbox_approval": true,
    } });
    for policy in [json!("never"), json!("untrusted"), json!("aWordOfLater"), granular] {
        let mut result = result.clone();
        result["approvalPolicy"] = policy;
        result["approvalsReviewer"] = json!("auto_review");
        result["activePermissionProfile"] = Value::Null;
        let expected = ThreadStarted {
            approval_policy: Form::Other(Anything),
            approvals_reviewer: Form::Other(Anything),
            active_permission_profile: None,
            ..thread.clone()
        };
        assert_eq!(answered::<StartThread>(&result), Ok(expected), "{result}");
    }

    let result = json!({ "data": [
        { "name": "apps", "enabled": false, "defaultEnabled": true, "stage": "stable" },
        { "name": "plugins", "enabled": true, "defaultEnabled": true, "stage": "beta" },
    ], "nextCursor": null });
    let feature = |name: &str, enabled| Feature { name: name.to_owned(), enabled };
    let data = vec![feature("apps", false), feature("plugins", true)];
    let expected = Features { data, next_cursor: None };
    assert_eq!(answered::<ListFeatures>(&result), Ok(expected), "the features");

    let result = json!({ "data": [{
        "name": "eileen", "tools": { "ask_user": { "name": "ask_user", "inputSchema": {} } },
        "resources": [], "resourceTemplates": [], "authStatus": "unsupported",
    }], "nextCursor": "1" });
    let Servers { data, next_cursor } = answered::<ListServers>(&result).unwrap();
    let [Server { name, tools }] = &data[..] else { panic!("one server, not {data:?}") };
    assert_eq!((name.as_str(), next_cursor), ("eileen", Some(Anything)), "not all of them");
    assert_eq!(tools.keys().collect::<Vec<_>>(), ["ask_user"], "its tools");

    let result = json!({ "turn": { "id": "turn_1", "items": [], "status": "inProgress" } });
    let turn = answered::<StartTurn>(&result).unwrap().turn;
    assert_eq!(turn.id, "turn_1", "the turn");
    assert_eq!(answered::<InterruptTurn>(&json!({})), Ok(Anything), "nothing to read");
    assert_eq!(answered::<CleanTerminals>(&json!({})), Ok(Anything), "here too");
}

#[test]
fn a_request_without_an_answer_to_use_fails_with_its_reason() {
    let refused = br#"{"id":1,"error":{"code":-32600,"message":"key sk-1 is bad","data":{"a":1}}}"#;
    let no = NoAnswer::Refused { code: -32600, message: text("key sk-1 is bad") };
    assert_eq!(parse(refused), Line::Answer(Id::Number(1)), "a refusal is an answer");
    assert_eq!(answer::<StartTurn>(refused), Err(no.clone()), "with Codex's words");
    assert_eq!(no.to_string(), "Codex refused the request with the code -32600", "not in the log");
    assert!(!format!("{no:?}").contains("sk-1"), "nor by {{:?}}: {no:?}");

    for line in [
        r#"{"id":1,"result":null}"#,
        r#"{"id":1,"result":{}}"#,
        r#"{"id":1,"result":{"turn":{"id":5,"status":"completed"}}}"#,
        r#"{"id":1,"error":{"message":"no code"}}"#,
        r#"{"id":1,"error":"words"}"#,
        r#"{"id":1}"#,
        "words",
    ] {
        assert_eq!(answer::<StartTurn>(line.as_bytes()), Err(NoAnswer::Unreadable), "{line}");
    }
}

#[test]
fn nothing_private_shows_in_the_requests_and_their_answers() {
    let secret = "sk-made-up-1";
    let result = json!({ "config": { "env": { "KEY": secret } }, "origins": {}, "layers": [
        { "name": { "type": "user", "file": secret }, "version": secret, "config": { "k": secret } },
    ] });
    let read = answered::<ReadConfig>(&result).unwrap();
    assert!(!format!("{read:?}").contains(secret), "the settings: {read:?}");
    let account = json!({ "type": "chatgpt", "email": secret, "planType": "plus" });
    let result = json!({ "account": account, "requiresOpenaiAuth": true });
    let read = answered::<ReadAccount>(&result).unwrap();
    assert!(!format!("{read:?}").contains(secret), "the account: {read:?}");

    let agent = answered::<Initialize>(&json!({ "userAgent": secret })).unwrap();
    assert!(!format!("{agent:?}").contains(secret), "the computer: {agent:?}");

    let mut config = Map::new();
    config.insert("mcp_servers.eileen".into(), json!({ "env": { "TOKEN": secret } }));
    let start = StartThread::new("/work".into(), None, config);
    assert!(!format!("{start:?}").contains(secret), "what the thread starts with: {start:?}");
    assert!(request(1, &start).contains(secret), "though Codex gets it");
}

/// Checks that a line of Codex's shows nothing of `secret` once it is read.
#[track_caller]
fn hides(secret: &str, method: &str, params: &Value) {
    let shown = if method.ends_with("request") || method.ends_with("requestApproval") {
        format!("{:?}", asked(method, params))
    } else {
        format!("{:?}", told(method, params))
    };
    assert!(shown.contains("Some(") && !shown.contains(secret), "{method}: {shown}");
}

#[test]
fn nothing_private_shows_in_the_events_and_the_questions() {
    let secret = "sk-made-up-1";
    let tool = json!({ "codex_approval_kind": "mcp_tool_call", "tool_name": secret,
        "tool_params": { "a": secret } });
    let error = json!({ "message": secret, "additionalDetails": secret });
    for (method, params) in [
        (
            "turn/completed",
            json!({ "threadId": "t", "turn": {
            "id": "u", "status": "failed", "error": error } }),
        ),
        (
            "turn/plan/updated",
            json!({ "threadId": "t", "turnId": "u", "explanation": secret,
            "plan": [{ "step": secret, "status": "pending" }] }),
        ),
        ("error", json!({ "threadId": "t", "turnId": "u", "error": error, "willRetry": false })),
        (
            "hook/completed",
            json!({ "threadId": "t", "run": {
            "id": secret, "eventName": "stop", "status": "failed", "sourcePath": secret,
            "entries": [{ "kind": "error", "text": secret }] } }),
        ),
        ("configWarning", json!({ "summary": secret, "details": secret })),
        (
            "item/fileChange/requestApproval",
            json!({ "threadId": "t", "turnId": "u",
            "itemId": "c", "reason": secret, "grantRoot": secret }),
        ),
        (
            "item/commandExecution/requestApproval",
            json!({ "threadId": "t", "turnId": "u",
            "itemId": "c", "reason": secret, "command": secret, "cwd": secret,
            "networkApprovalContext": { "host": secret } }),
        ),
        (
            "mcpServer/elicitation/request",
            json!({ "threadId": "t", "serverName": secret,
            "mode": "form", "message": secret, "_meta": tool,
            "requestedSchema": { "properties": { secret: { "title": secret } } } }),
        ),
        (
            "mcpServer/elicitation/request",
            json!({ "threadId": "t", "serverName": secret,
            "mode": "url", "url": secret }),
        ),
    ] {
        hides(secret, method, &params);
    }
}

#[test]
fn nothing_private_shows_in_the_items() {
    let secret = "sk-made-up-1";
    for item in [
        json!({ "type": "agentMessage", "text": secret }),
        json!({ "type": "commandExecution", "id": "c", "command": secret,
            "cwd": secret, "status": "completed" }),
        json!({ "type": "fileChange", "id": "c", "status": "completed",
            "changes": [{ "path": secret }] }),
        json!({ "type": "mcpToolCall", "id": "c", "status": "completed",
            "server": secret, "tool": secret, "arguments": secret }),
        json!({ "type": "imageView", "id": "c", "path": secret }),
    ] {
        hides(secret, "item/started", &json!({ "threadId": "t", "turnId": "u", "item": item }));
    }
}
