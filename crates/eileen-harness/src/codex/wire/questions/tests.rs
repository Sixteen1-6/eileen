use serde_json::{Value, json};

use super::super::tests::{asked, raw, text};
use super::*;

/// The question about a command with nothing but what Codex always says.
fn command() -> CommandQuestion {
    CommandQuestion {
        thread_id: "t".into(),
        turn_id: "u".into(),
        item_id: "call_1".into(),
        kind: CommandAsk::Command,
        approval_id: None,
        network_approval_context: None,
        additional_permissions: None,
    }
}

#[test]
fn a_question_about_a_command_says_what_a_yes_would_allow() {
    let there = Some(Anything);
    let host = json!({ "host": "example.com", "protocol": "https" });
    let network = json!({ "network": { "enabled": true } });
    let typing = CommandAsk::Other;
    for (name, value, expected) in [
        ("reason", json!("to look"), command()),
        ("kind", json!("command"), command()),
        ("kind", json!("writeStdin"), CommandQuestion { kind: typing, ..command() }),
        ("kind", json!("aWordOfLater"), CommandQuestion { kind: typing, ..command() }),
        ("approvalId", json!("a-1"), CommandQuestion { approval_id: there, ..command() }),
        ("approvalId", Value::Null, command()),
        (
            "networkApprovalContext",
            host,
            CommandQuestion { network_approval_context: there, ..command() },
        ),
        (
            "additionalPermissions",
            network,
            CommandQuestion { additional_permissions: there, ..command() },
        ),
    ] {
        let mut params = json!({
            "threadId": "t", "turnId": "u", "itemId": "call_1", "startedAtMs": 1,
            "command": "ls", "cwd": "/work", "availableDecisions": ["accept", "cancel"],
        });
        params[name] = value;
        let question = asked("item/commandExecution/requestApproval", &params);
        assert_eq!(question, Question::Command(Some(expected)), "{params}");
    }
}

#[test]
fn a_question_about_a_patch_says_whether_a_yes_would_last() {
    let mut params = json!({
        "threadId": "t", "turnId": "u", "itemId": "call_2", "startedAtMs": 1, "reason": null,
    });
    let mut question = PatchQuestion {
        thread_id: "t".into(),
        turn_id: "u".into(),
        item_id: "call_2".into(),
        grant_root: None,
    };
    let method = "item/fileChange/requestApproval";
    assert_eq!(asked(method, &params), Question::Patch(Some(question.clone())), "for this once");
    params["grantRoot"] = json!("/work");
    question.grant_root = Some(Anything);
    assert_eq!(asked(method, &params), Question::Patch(Some(question)), "and for the session");
}

#[test]
fn a_question_of_a_server_is_told_from_one_about_a_call_of_its_tool() {
    let about = |meta: &Value| {
        let params = json!({
            "threadId": "t", "turnId": "u", "serverName": "docs", "mode": "form",
            "message": "Allow it?", "requestedSchema": { "type": "object", "properties": {} },
            "_meta": meta,
        });
        let question = asked("mcpServer/elicitation/request", &params);
        let Question::Server(Some(ServerQuestion {
            thread_id,
            server_name,
            mode: Mode::Form { about, to_fill_in: false },
        })) = question
        else {
            panic!("a server's question is {question:?}");
        };
        assert_eq!((thread_id, server_name), ("t".to_owned(), text("docs")), "whose it is");
        about
    };
    let call = |tool_params| {
        let (mark, tool_name) = (ToolCallMark::McpToolCall, text("search"));
        Some(Form::Known(ToolCall { mark, tool_name, tool_params: raw(tool_params) }))
    };
    let kind = "mcp_tool_call";
    let input = json!({ "query": "serde" });
    let meta = json!({
        "codex_approval_kind": kind, "tool_name": "search", "tool_params": input,
        "persist": ["session", "always"], "tool_title": "Search",
    });
    assert_eq!(about(&meta), call(input), "a call");
    let meta = json!({ "codex_approval_kind": kind, "tool_name": "search" });
    assert_eq!(about(&meta), call(Value::Null), "a call without input");
    assert_eq!(about(&Value::Null), None, "nothing");
    for meta in [
        json!({}),
        json!([kind]),
        json!([kind, "search", null]),
        json!({ "tool_name": "search" }),
        json!({ "codex_approval_kind": "tool_suggestion", "tool_name": "search" }),
        json!({ "codex_approval_kind": kind }),
    ] {
        assert_eq!(about(&meta), Some(Form::Other(Anything)), "no call: {meta}");
    }
    let method = "mcpServer/elicitation/request";
    let fields = json!({ "city": { "type": "string" } });
    for (schema, to_fill_in) in [
        (json!({ "type": "object", "properties": fields }), Some(true)),
        (json!({ "type": "object" }), Some(false)),
        (json!({ "properties": ["city"] }), None),
        (json!([{ "city": 1 }]), None),
        (Value::Null, None),
    ] {
        let params = json!({
            "threadId": "t", "serverName": "docs", "mode": "form", "requestedSchema": schema,
        });
        let mode = |to_fill_in| Mode::Form { about: None, to_fill_in };
        let question = to_fill_in.map(|to_fill_in| {
            let (thread_id, server_name) = ("t".into(), text("docs"));
            ServerQuestion { thread_id, server_name, mode: mode(to_fill_in) }
        });
        assert_eq!(asked(method, &params), Question::Server(question), "{schema}");
    }
    for mode in ["url", "openai/form", "aWordOfLater"] {
        let params = json!({ "threadId": "t", "serverName": "docs", "mode": mode, "url": "u" });
        let question =
            ServerQuestion { thread_id: "t".into(), server_name: text("docs"), mode: Mode::Other };
        let expected = Question::Server(Some(question));
        assert_eq!(asked("mcpServer/elicitation/request", &params), expected, "{mode}");
    }
}

#[test]
fn only_a_question_about_one_call_that_was_read_gets_a_yes() {
    let there = Some(Anything);
    let patch = |grant_root| {
        Question::Patch(Some(PatchQuestion {
            thread_id: "t".into(),
            turn_id: "u".into(),
            item_id: "call_2".into(),
            grant_root,
        }))
    };
    let server = |mode| {
        let (thread_id, server_name) = ("t".into(), text("docs"));
        Question::Server(Some(ServerQuestion { thread_id, server_name, mode }))
    };
    let form = |about| Mode::Form { about, to_fill_in: false };
    let call = ToolCall {
        mark: ToolCallMark::McpToolCall,
        tool_name: text("search"),
        tool_params: raw(Value::Null),
    };
    let id = Id::Number(0);
    for (question, yes, no) in [
        (
            Question::Command(Some(command())),
            r#"{"id":0,"result":{"decision":"accept"}}"#,
            r#"{"id":0,"result":{"decision":"decline"}}"#,
        ),
        (
            patch(None),
            r#"{"id":0,"result":{"decision":"accept"}}"#,
            r#"{"id":0,"result":{"decision":"decline"}}"#,
        ),
        (
            server(form(Some(Form::Known(call.clone())))),
            r#"{"id":0,"result":{"action":"accept"}}"#,
            r#"{"id":0,"result":{"action":"decline"}}"#,
        ),
    ] {
        assert_eq!(question.reply(&id, Decision::Accept), format!("{yes}\n"), "{question:?}");
        assert_eq!(question.reply(&id, Decision::Decline), format!("{no}\n"), "{question:?}");
    }
    let again = CommandQuestion { approval_id: there, ..command() };
    assert!(Question::Command(Some(again)).takes_a_yes(), "another try of this command");

    let typing = CommandQuestion { kind: CommandAsk::Other, ..command() };
    let host = CommandQuestion { network_approval_context: there, ..command() };
    let more = CommandQuestion { additional_permissions: there, ..command() };
    let filled_in = Mode::Form { about: Some(Form::Known(call)), to_fill_in: true };
    for (question, field) in [
        (Question::Command(Some(typing)), "decision"),
        (Question::Command(Some(host)), "decision"),
        (Question::Command(Some(more)), "decision"),
        (server(filled_in), "action"),
        (patch(there), "decision"),
        (server(form(None)), "action"),
        (server(form(Some(Form::Other(Anything)))), "action"),
        (server(Mode::Other), "action"),
    ] {
        let no = format!("{{\"id\":0,\"result\":{{\"{field}\":\"decline\"}}}}\n");
        assert_eq!(question.reply(&id, Decision::Accept), no, "no yes to {question:?}");
    }

    let refusal = r#"{"id":"x-7","error":{"code":-32601,"message":"Eileen does not answer this"}}"#;
    for question in [
        Question::Command(None),
        Question::Patch(None),
        Question::Server(None),
        Question::Unknown("item/permissions/requestApproval".into()),
    ] {
        for decision in [Decision::Accept, Decision::Decline] {
            let reply = question.reply(&Id::Text("x-7".into()), decision);
            assert_eq!(reply, format!("{refusal}\n"), "{decision:?} to {question:?}");
        }
    }
}
