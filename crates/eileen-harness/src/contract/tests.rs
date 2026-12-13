use std::path::PathBuf;

use serde_json::{Value, json};

use super::{
    ContractError, Drift, Kinds, MAX_DEPTH, MAX_KEY_BYTES, MAX_KINDS, MAX_PATHS, Path, Shapes,
    Side, Step, compare,
};

fn shapes(lines: &[Value]) -> Shapes {
    let mut shapes = Shapes::new();
    for line in lines {
        shapes.add_value(line);
    }
    shapes
}

/// A path written as it prints: keys joined by dots, `[]` and `{}` after a key.
fn path(text: &str) -> Path {
    let mut steps = Vec::new();
    for part in text.split('.') {
        let mut key = part;
        let mut tail = Vec::new();
        loop {
            if let Some(rest) = key.strip_suffix("[]") {
                tail.push(Step::Elem);
                key = rest;
            } else if let Some(rest) = key.strip_suffix("{}") {
                tail.push(Step::Value);
                key = rest;
            } else {
                break;
            }
        }
        steps.push(Step::Key(key.to_owned()));
        steps.extend(tail.into_iter().rev());
    }
    Path(steps)
}

const NUMBER: Kinds = Kinds(Kinds::NUMBER);
const STRING: Kinds = Kinds(Kinds::STRING);
const NULL: Kinds = Kinds(Kinds::NULL);
const OBJECT: Kinds = Kinds(Kinds::OBJECT);

fn scripts() -> Vec<(String, String)> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/harness-scripts");
    let mut scripts: Vec<(String, String)> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|file| file.extension().is_some_and(|ext| ext == "ndjson"))
        .map(|file| {
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(&file).unwrap())
        })
        .collect();
    scripts.sort();
    scripts
}

fn result_line() -> Value {
    json!({
        "type": "result", "subtype": "success", "is_error": false, "duration_ms": 4210,
        "num_turns": 2, "result": "Done.", "session_id": "s", "total_cost_usd": 0.01,
        "usage": {"input_tokens": 3, "output_tokens": 40},
        "modelUsage": {"claude-haiku-5-5": {"inputTokens": 3, "costUSD": 0.01}},
        "permission_denials": [], "uuid": "u"
    })
}

fn assistant_line(id: &str, input: &Value) -> Value {
    json!({
        "type": "assistant",
        "message": {
            "id": "msg_1", "role": "assistant", "stop_reason": null,
            "content": [{"type": "tool_use", "id": id, "name": "Bash", "input": input}]
        },
        "parent_tool_use_id": null, "session_id": "s",
        "wire_tool_inputs": {id: input}
    })
}

#[test]
fn every_recorded_script_matches_itself_and_the_scripts_cover_the_parsers_kinds() {
    let mut union = Shapes::new();
    let mut count = 0;
    for (name, text) in scripts() {
        let script = Shapes::from_script(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(compare(&script, &script), Vec::new(), "{name}");
        assert!(!script.capped(), "{name} reached a cap");
        assert_eq!(script.not_events(), 0, "{name}");
        union.merge(&script);
        count += 1;
    }
    assert_eq!(count, 11, "a script was added or removed; check this test still covers it");
    assert_eq!(compare(&union, &union), Vec::new());
    assert!(!union.capped());
    assert_eq!(
        union.kinds().collect::<Vec<_>>(),
        [
            "assistant",
            "result/success",
            "stream_event/content_block_delta",
            "stream_event/content_block_start",
            "stream_event/content_block_stop",
            "stream_event/message_delta",
            "stream_event/message_start",
            "stream_event/message_stop",
            "system/init",
            "user",
        ]
    );
}

#[test]
fn a_recorded_field_the_cli_stops_sending_is_gone_and_breaking() {
    let recorded = shapes(&[result_line()]);
    let mut line = result_line();
    line.as_object_mut().unwrap().remove("duration_ms");
    line["usage"].as_object_mut().unwrap().remove("output_tokens");
    let drifts = compare(&recorded, &shapes(&[line]));
    assert_eq!(
        drifts,
        [
            Drift::Gone {
                kind: "result/success".into(),
                path: path("duration_ms"),
                recorded: NUMBER
            },
            Drift::Gone {
                kind: "result/success".into(),
                path: path("usage.output_tokens"),
                recorded: NUMBER
            },
        ]
    );
    assert!(drifts.iter().all(Drift::breaking));
}

#[test]
fn a_type_the_recordings_never_had_is_breaking_and_a_type_not_seen_again_is_not() {
    let mut ended = assistant_line("toolu_1", &json!({"command": "ls"}));
    ended["message"]["stop_reason"] = json!("end_turn");
    let recorded = shapes(&[assistant_line("toolu_1", &json!({"command": "ls"})), ended.clone()]);
    assert_eq!(compare(&recorded, &shapes(&[ended])), Vec::new());

    let mut line = result_line();
    line["duration_ms"] = json!("4210");
    let drifts = compare(&shapes(&[result_line()]), &shapes(&[line]));
    assert_eq!(
        drifts,
        [Drift::Retyped {
            kind: "result/success".into(),
            path: path("duration_ms"),
            recorded: NUMBER,
            new: STRING
        }]
    );
    assert!(drifts[0].breaking());
}

#[test]
fn additions_and_new_kinds_are_reported_once_each_after_what_breaks() {
    let init = json!({"type": "system", "subtype": "init", "tools": ["Bash"], "model": "m"});
    let user = json!({"type": "user", "message": {"role": "user", "content": "hi"}});
    let recorded = shapes(&[init.clone(), user, result_line()]);

    let mut new_init = init;
    new_init["fast_mode_state"] = json!("off");
    new_init["plan"] = json!({"name": "max", "limits": {"weekly": 1}});
    new_init.as_object_mut().unwrap().remove("model");
    let hook = json!({"type": "system", "subtype": "hook_started", "hook_name": "PreToolUse"});
    let drifts = compare(&recorded, &shapes(&[new_init, hook, result_line()]));
    assert_eq!(
        drifts,
        [
            Drift::Gone { kind: "system/init".into(), path: path("model"), recorded: STRING },
            Drift::Added {
                kind: "system/init".into(),
                path: path("fast_mode_state"),
                live: STRING
            },
            Drift::Added { kind: "system/init".into(), path: path("plan"), live: OBJECT },
            Drift::Unseen { kind: "user".into() },
            Drift::NewKind { kind: "system/hook_started".into() },
        ]
    );
    assert_eq!(drifts.iter().filter(|d| d.breaking()).count(), 1);
}

#[test]
fn tool_inputs_tool_ids_and_model_ids_are_data_not_fields() {
    let mut other_result = result_line();
    other_result["modelUsage"] = json!({"claude-sonnet-5-5": {"inputTokens": 9, "costUSD": 0.2}});
    other_result["permission_denials"] =
        json!([{"tool_name": "Bash", "tool_use_id": "toolu_9", "tool_input": {"x": [1]}}]);
    let mut denied = result_line();
    denied["permission_denials"] =
        json!([{"tool_name": "Bash", "tool_use_id": "toolu_2", "tool_input": {"command": "rm"}}]);
    let recorded = shapes(&[
        assistant_line("toolu_1", &json!({"command": "ls", "description": "list"})),
        result_line(),
        denied,
    ]);
    let live = shapes(&[
        assistant_line("toolu_77", &json!({"file_path": "a.txt", "content": {"deep": [1, 2]}})),
        other_result,
    ]);
    assert_eq!(compare(&recorded, &live), Vec::new());

    let assistant = &recorded.kinds["assistant"];
    assert_eq!(assistant[&path("wire_tool_inputs{}")], OBJECT);
    assert_eq!(assistant[&path("message.content[].input")], OBJECT);
    assert!(!assistant.keys().any(|p| p.to_string().contains("command")));
    assert_eq!(recorded.kinds["result/success"][&path("modelUsage{}.costUSD")], NUMBER);
}

#[test]
fn nothing_under_an_empty_array_or_a_retyped_value_is_called_gone() {
    let recorded = shapes(&[json!({
        "type": "system", "subtype": "init", "tools": ["Bash"],
        "mcp_servers": [{"name": "eileen", "status": "connected"}],
        "memory_paths": {"auto": "x"}
    })]);
    let live = shapes(&[json!({
        "type": "system", "subtype": "init", "tools": [], "mcp_servers": [], "memory_paths": null
    })]);
    assert_eq!(
        compare(&recorded, &live),
        [Drift::Retyped {
            kind: "system/init".into(),
            path: path("memory_paths"),
            recorded: OBJECT,
            new: NULL
        }]
    );

    let without = shapes(&[json!({"type": "system", "subtype": "init", "tools": ["Bash"]})]);
    let drifts = compare(&recorded, &without);
    assert_eq!(
        drifts.iter().map(ToString::to_string).collect::<Vec<_>>(),
        ["gone: system/init mcp_servers (array)", "gone: system/init memory_paths (object)"]
    );
}

#[test]
fn lines_are_told_apart_by_type_and_subtype_and_the_rest_are_counted() {
    let mut live = Shapes::new();
    for line in [
        json!({"type": "system", "subtype": "init"}),
        json!({"type": "result", "subtype": "error_during_execution"}),
        json!({"type": "stream_event", "event": {"type": "content_block_delta"}}),
        json!({"type": "control_request", "request_id": "1", "request": {"subtype": "can_use_tool"}}),
        json!({"type": "control_response", "response": {"subtype": "success"}}),
        json!({"type": "assistant", "subtype": 7}),
        json!({"type": "rate_limit_event"}),
        json!({"type": 3}),
        json!(["system"]),
    ] {
        live.add_value(&line);
    }
    live.add_line(b"{\"type\":\"user\"}\n");
    live.add_line(b"{\"type\":\"user\"");
    let mut long = br#"{"type":"user","pad":""#.to_vec();
    long.resize(crate::stream::MAX_LINE_BYTES, b'a');
    long.extend_from_slice(b"\"}");
    live.add_line(&long);
    assert_eq!(
        live.kinds().collect::<Vec<_>>(),
        [
            "assistant",
            "control_request/can_use_tool",
            "control_response/success",
            "rate_limit_event",
            "result/error_during_execution",
            "stream_event/content_block_delta",
            "system/init",
            "user",
        ]
    );
    assert_eq!(live.not_events(), 4);
    assert!(!live.capped());
}

#[test]
fn what_a_live_run_sends_is_bounded_and_a_cap_is_reported_as_breaking() {
    let mut deep = json!(1);
    for _ in 0..MAX_DEPTH + 5 {
        deep = json!({"a": deep});
    }
    let recorded = shapes(&[json!({"type": "user"})]);
    let live = shapes(&[json!({"type": "user", "deep": deep})]);
    assert!(live.capped());
    assert!(live.kinds["user"].keys().all(|p| p.0.len() <= MAX_DEPTH + 1));
    let drifts = compare(&recorded, &live);
    assert_eq!(drifts[0], Drift::Capped { side: Side::Live });
    assert!(drifts[0].breaking());

    let wide: serde_json::Map<String, Value> =
        (0..MAX_PATHS + 10).map(|i| (format!("k{i}"), json!(i))).collect();
    let mut wide_line = json!({"type": "user"});
    wide_line["wide"] = Value::Object(wide);
    let live = shapes(&[wide_line]);
    assert!(live.capped());
    assert_eq!(live.kinds["user"].len(), MAX_PATHS);

    let many =
        shapes(&(0..MAX_KINDS + 10).map(|i| json!({"type": format!("t{i}")})).collect::<Vec<_>>());
    assert!(many.capped());
    assert_eq!(many.kinds().count(), MAX_KINDS);

    let odd = shapes(&[json!({"type": "sys\u{1b}[31mtem", "é".repeat(100): 1})]);
    assert_eq!(odd.kinds().collect::<Vec<_>>(), ["sys?[31mtem"]);
    let key = odd.kinds["sys?[31mtem"].keys().find_map(|p| match p.0.first() {
        Some(Step::Key(key)) if key != "type" => Some(key.clone()),
        _ => None,
    });
    assert_eq!(key, Some("é".repeat(MAX_KEY_BYTES / 2)));
}

#[test]
fn a_script_line_that_is_not_a_script_line_is_named() {
    assert_eq!(
        Shapes::from_script("{\"kind\":\"await_user\"}\n\nnot json\n"),
        Err(ContractError::Script { line: 3 })
    );
    let script = Shapes::from_script(
        "{\"kind\":\"await_user\"}\n{\"kind\":\"delay\",\"ms\":5}\n{\"kind\":\"event\",\"json\":{\"type\":\"user\"}}\n",
    )
    .unwrap();
    assert_eq!(script.kinds().collect::<Vec<_>>(), ["user"]);
}

#[test]
fn each_drift_reads_as_one_line_naming_the_kind_the_path_and_the_types() {
    let lines = [
        Drift::Capped { side: Side::Recorded },
        Drift::Capped { side: Side::Live },
        Drift::Gone {
            kind: "assistant".into(),
            path: path("message.usage.speed"),
            recorded: STRING,
        },
        Drift::Retyped {
            kind: "result/success".into(),
            path: path("modelUsage{}.costUSD"),
            recorded: NUMBER,
            new: Kinds(Kinds::STRING | Kinds::NULL),
        },
        Drift::Added {
            kind: "user".into(),
            path: path("message.content[].citations"),
            live: OBJECT,
        },
        Drift::Added {
            kind: "user".into(),
            path: Path(vec![Step::Key("a.b \"c\"".into())]),
            live: NULL,
        },
        Drift::NewKind { kind: "system/hook_started".into() },
        Drift::Unseen { kind: "stream_event/message_stop".into() },
    ]
    .iter()
    .map(ToString::to_string)
    .collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            "capped: the recorded shapes reached a limit",
            "capped: the live shapes reached a limit",
            "gone: assistant message.usage.speed (string)",
            "retyped: result/success modelUsage{}.costUSD is now also null|string (recorded number)",
            "added: user message.content[].citations (object)",
            "added: user \"a.b \\\"c\\\"\" (null)",
            "new kind of line: system/hook_started",
            "not seen live: stream_event/message_stop",
        ]
    );
    assert_eq!(Path::default().to_string(), "(the line)");
}
