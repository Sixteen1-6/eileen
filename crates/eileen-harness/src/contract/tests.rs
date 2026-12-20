use std::path::PathBuf;

use serde_json::{Value, json};

use super::{
    ContractError, Drift, Kinds, MAX_DEPTH, MAX_KEY_BYTES, MAX_KINDS, MAX_PATHS, MAX_TOTAL_PATHS,
    Path, Shapes, Side, Step, compare,
};

fn shapes(lines: &[Value]) -> Shapes {
    let mut shapes = Shapes::new();
    for line in lines {
        shapes.add_value(line);
    }
    shapes
}

/// A path written as it prints: keys joined by dots, each followed by any of `[]`, `{}` and
/// `<variant>`.
fn path(text: &str) -> Path {
    let mut steps = Vec::new();
    for part in text.split('.') {
        let end = part.find(['[', '{', '<']).unwrap_or(part.len());
        steps.push(Step::Key(part.get(..end).unwrap().to_owned()));
        let mut rest = part.get(end..).unwrap();
        while !rest.is_empty() {
            if let Some(tail) = rest.strip_prefix("[]") {
                steps.push(Step::Elem);
                rest = tail;
            } else if let Some(tail) = rest.strip_prefix("{}") {
                steps.push(Step::Value);
                rest = tail;
            } else {
                let close = rest.find('>').unwrap();
                steps.push(Step::Variant(rest.get(1..close).unwrap().to_owned()));
                rest = rest.get(close + 1..).unwrap();
            }
        }
    }
    Path(steps)
}

const INTEGER: Kinds = Kinds(Kinds::INTEGER);
const STRING: Kinds = Kinds(Kinds::STRING);
const NULL: Kinds = Kinds(Kinds::NULL);
const OBJECT: Kinds = Kinds(Kinds::OBJECT);
const FLOAT: Kinds = Kinds(Kinds::FLOAT);

fn scripts() -> Vec<(String, Shapes)> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/harness-scripts");
    let mut scripts: Vec<(String, Shapes)> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|file| file.extension().is_some_and(|ext| ext == "ndjson"))
        .map(|file| {
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&file).unwrap();
            let shapes = Shapes::from_script(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, shapes)
        })
        .collect();
    scripts.sort_by(|a, b| a.0.cmp(&b.0));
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

fn tool_use_line(id: &str, input: &Value) -> Value {
    json!({
        "type": "assistant",
        "message": {
            "id": "msg_1", "type": "message", "role": "assistant", "stop_reason": null,
            "content": [{"type": "tool_use", "id": id, "name": "Bash", "input": input}]
        },
        "parent_tool_use_id": null, "session_id": "s",
        "wire_tool_inputs": {id: input}
    })
}

fn text_line(text: &str) -> Value {
    json!({
        "type": "assistant",
        "message": {
            "id": "msg_2", "type": "message", "role": "assistant", "stop_reason": "end_turn",
            "content": [{"type": "text", "text": text}]
        },
        "parent_tool_use_id": null, "session_id": "s"
    })
}

#[test]
fn every_recorded_script_reads_and_the_scripts_agree_on_each_fields_type() {
    let scripts = scripts();
    assert_eq!(scripts.len(), 12, "a script was added or removed; check this test still covers it");
    let mut union = Shapes::new();
    for (name, script) in &scripts {
        assert!(!script.capped(), "{name} met a cap");
        assert_eq!(script.not_events(), 0, "{name}");
        assert!(script.bounds_hold().is_ok(), "{name}");
        union.merge(script);
    }
    for (recorded_name, recorded) in &scripts {
        for (live_name, live) in &scripts {
            let retyped: Vec<String> = compare(recorded, live)
                .iter()
                .filter(|drift| matches!(drift, Drift::Retyped { .. }))
                .map(ToString::to_string)
                .collect();
            assert_eq!(retyped, Vec::<String>::new(), "{recorded_name} against {live_name}");
        }
    }
    assert!(!union.capped());
    assert!(union.bounds_hold().is_ok());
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
    let assistant = &union.kinds["assistant"];
    for variant in ["text", "tool_use"] {
        let block = path(&format!("message<message>.content[]<{variant}>"));
        assert!(assistant.contains_key(&block), "no {variant} block recorded");
    }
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
                recorded: INTEGER
            },
            Drift::Gone {
                kind: "result/success".into(),
                path: path("usage.output_tokens"),
                recorded: INTEGER
            },
        ]
    );
    assert!(drifts.iter().all(Drift::breaking));
}

#[test]
fn a_new_type_is_breaking_but_a_first_value_after_null_and_a_type_not_seen_again_are_not() {
    let recorded = shapes(&[tool_use_line("toolu_1", &json!({})), text_line("done")]);
    assert_eq!(compare(&recorded, &shapes(&[text_line("done")])), Vec::new());

    let mut float = result_line();
    float["duration_ms"] = json!(4210.5);
    float["num_turns"] = json!(-1);
    float["result"] = json!(null);
    let drifts = compare(&shapes(&[result_line()]), &shapes(&[float]));
    assert_eq!(
        drifts.iter().map(ToString::to_string).collect::<Vec<_>>(),
        [
            "retyped: result/success duration_ms is now also float (recorded integer)",
            "retyped: result/success num_turns is now also negative integer (recorded integer)",
            "retyped: result/success result is now also null (recorded string)",
        ]
    );
    assert!(drifts.iter().all(Drift::breaking));

    let mut stopped = tool_use_line("toolu_1", &json!({}));
    stopped["message"]["stop_reason"] = json!("tool_use");
    let drifts = compare(&shapes(&[tool_use_line("toolu_1", &json!({}))]), &shapes(&[stopped]));
    assert_eq!(
        drifts,
        [Drift::Valued {
            kind: "assistant".into(),
            path: path("message<message>.stop_reason"),
            new: STRING
        }]
    );
    assert!(!drifts[0].breaking());
}

#[test]
fn an_answer_without_a_tool_is_a_variant_not_seen_and_a_new_variant_is_an_addition() {
    let recorded =
        shapes(&[tool_use_line("toolu_1", &json!({"command": "ls"})), text_line("Listed.")]);
    assert_eq!(compare(&recorded, &shapes(&[text_line("No tool needed.")])), Vec::new());

    let mut thinking = tool_use_line("toolu_2", &json!({}));
    let block = thinking["message"]["content"][0].clone();
    thinking["message"]["content"] = json!([{"type": "thinking", "thinking": "Hm."}, block]);
    let drifts = compare(&recorded, &shapes(&[thinking]));
    assert_eq!(
        drifts,
        [Drift::Added {
            kind: "assistant".into(),
            path: path("message<message>.content[]<thinking>"),
            live: OBJECT
        }]
    );
    assert!(!drifts[0].breaking());

    let delta = |delta: Value| json!({"type": "stream_event", "event": {"type": "content_block_delta", "index": 0, "delta": delta}});
    let recorded = shapes(&[delta(json!({"type": "text_delta", "text": "Hi"}))]);
    let live = shapes(&[delta(json!({"type": "input_json_delta", "partial_json": "{\"a\""}))]);
    assert_eq!(
        compare(&recorded, &live),
        [Drift::Added {
            kind: "stream_event/content_block_delta".into(),
            path: path("event<content_block_delta>.delta<input_json_delta>"),
            live: OBJECT
        }]
    );

    let mut renamed = text_line("done");
    renamed["message"]["content"][0] = json!({"type": "text", "body": "done"});
    let drifts = compare(&shapes(&[text_line("done")]), &shapes(&[renamed]));
    assert_eq!(
        drifts.iter().map(ToString::to_string).collect::<Vec<_>>(),
        [
            "gone: assistant message<message>.content[]<text>.text (string)",
            "added: assistant message<message>.content[]<text>.body (string)",
        ]
    );
}

#[test]
fn a_replay_that_sends_nothing_or_no_events_is_breaking() {
    let recorded = shapes(&[result_line(), text_line("done")]);
    let mut live = Shapes::new();
    live.add_line(b"Error: not signed in\n");
    live.add_value(&json!({"kind": "result"}));
    let drifts = compare(&recorded, &live);
    assert_eq!(
        drifts.iter().map(ToString::to_string).collect::<Vec<_>>(),
        [
            "not events: 2 live lines without a string type",
            "not seen live: assistant",
            "not seen live: result/success",
        ]
    );
    assert!(drifts.iter().all(Drift::breaking));
}

#[test]
fn additions_and_new_kinds_are_reported_once_each_after_what_breaks() {
    let init = json!({"type": "system", "subtype": "init", "tools": ["Bash"], "model": "m"});
    let recorded = shapes(&[init.clone(), result_line()]);

    let mut new_init = init;
    new_init["fast_mode_state"] = json!("off");
    new_init["plan"] = json!({"name": "max", "limits": {"weekly": 1}});
    new_init.as_object_mut().unwrap().remove("model");
    let hook = json!({"type": "system", "subtype": "hook_started", "hook_name": "PreToolUse"});
    let mut result = result_line();
    result["usage"] = json!(null);
    let drifts = compare(&recorded, &shapes(&[new_init, hook, result, result_line()]));
    assert_eq!(
        drifts,
        [
            Drift::Retyped {
                kind: "result/success".into(),
                path: path("usage"),
                recorded: OBJECT,
                new: NULL
            },
            Drift::Gone { kind: "system/init".into(), path: path("model"), recorded: STRING },
            Drift::Added {
                kind: "system/init".into(),
                path: path("fast_mode_state"),
                live: STRING
            },
            Drift::Added { kind: "system/init".into(), path: path("plan"), live: OBJECT },
            Drift::NewKind { kind: "system/hook_started".into() },
        ]
    );
    assert_eq!(drifts.iter().filter(|d| d.breaking()).count(), 2);

    let recorded = shapes(&[json!({"type": "user", "meta": null})]);
    let live = shapes(&[json!({"type": "user", "meta": {"a": 1, "b": {"c": 2}}})]);
    assert_eq!(
        compare(&recorded, &live).iter().map(ToString::to_string).collect::<Vec<_>>(),
        ["valued: user meta is now object (recorded only as null)"]
    );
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
        tool_use_line("toolu_1", &json!({"command": "ls", "description": "list"})),
        result_line(),
        denied,
    ]);
    let live = shapes(&[
        tool_use_line("toolu_77", &json!({"file_path": "a.txt", "content": {"deep": [1, 2]}})),
        other_result,
    ]);
    assert_eq!(compare(&recorded, &live), Vec::new());

    let assistant = &recorded.kinds["assistant"];
    assert_eq!(assistant[&path("wire_tool_inputs{}")].kinds, OBJECT);
    assert_eq!(assistant[&path("message<message>.content[]<tool_use>.input")].kinds, OBJECT);
    assert!(!assistant.keys().any(|p| p.to_string().contains("command")));
    assert_eq!(recorded.kinds["result/success"][&path("modelUsage{}.costUSD")].kinds, FLOAT);
}

#[test]
fn nothing_under_an_empty_array_or_a_retyped_value_is_called_gone() {
    let recorded = shapes(&[json!({
        "type": "system", "subtype": "init", "tools": ["Bash"],
        "mcp_servers": [{"name": "eileen", "status": "connected"}],
        "memory_paths": {"auto": "x"}
    })]);
    let live = shapes(&[json!({
        "type": "system", "subtype": "init", "tools": [], "mcp_servers": [], "memory_paths": "x"
    })]);
    assert_eq!(
        compare(&recorded, &live),
        [Drift::Retyped {
            kind: "system/init".into(),
            path: path("memory_paths"),
            recorded: OBJECT,
            new: STRING
        }]
    );

    let without = shapes(&[json!({"type": "system", "subtype": "init", "tools": ["Bash"]})]);
    assert_eq!(
        compare(&recorded, &without).iter().map(ToString::to_string).collect::<Vec<_>>(),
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
    assert_eq!(live.not_events(), 3);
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
    assert_eq!(live.kinds["user"].keys().map(|p| p.0.len()).max(), Some(MAX_DEPTH));
    let drifts = compare(&recorded, &live);
    assert_eq!(drifts[0], Drift::Capped { side: Side::Live });
    assert!(drifts[0].breaking());
    assert!(live.bounds_hold().is_ok());

    let wide: serde_json::Map<String, Value> =
        (0..MAX_PATHS + 10).map(|i| (format!("k{i}"), json!(i))).collect();
    let mut wide_line = json!({"type": "user"});
    wide_line["wide"] = Value::Object(wide.clone());
    let live = shapes(&[wide_line]);
    assert!(live.capped());
    assert_eq!(live.kinds["user"].len(), MAX_PATHS);

    let budget: Vec<Value> = (0..MAX_TOTAL_PATHS / MAX_PATHS + 2)
        .map(|i| {
            let mut wide_kind = json!({"type": format!("t{i}")});
            wide_kind["wide"] = Value::Object(wide.clone());
            wide_kind
        })
        .collect();
    let live = shapes(&budget);
    assert!(live.capped());
    assert_eq!(live.total, MAX_TOTAL_PATHS);
    assert!(live.bounds_hold().is_ok());

    let many =
        shapes(&(0..MAX_KINDS + 10).map(|i| json!({"type": format!("t{i}")})).collect::<Vec<_>>());
    assert!(many.capped());
    assert_eq!(many.kinds().count(), MAX_KINDS);

    let odd = shapes(&[json!({"type": "sys\u{1b}[31mtem", "é".repeat(100): 1})]);
    assert!(odd.capped(), "a cut key merges keys, so it marks the side");
    assert_eq!(odd.kinds().collect::<Vec<_>>(), ["sys?[31mtem"]);
    let key = odd.kinds["sys?[31mtem"].keys().find_map(|p| match p.0.first() {
        Some(Step::Key(key)) if key != "type" => Some(key.clone()),
        _ => None,
    });
    assert_eq!(key, Some("é".repeat(MAX_KEY_BYTES / 2)));

    let mut long = br#"{"type":"user","pad":""#.to_vec();
    long.resize(crate::stream::MAX_LINE_BYTES, b'a');
    long.extend_from_slice(b"\"}");
    let mut live = Shapes::new();
    live.add_line(&long);
    assert!(live.capped());
    assert_eq!((live.kinds().count(), live.not_events()), (0, 0));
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
        Drift::NotEvents { side: Side::Live, count: 3 },
        Drift::Unseen { kind: "stream_event/message_stop".into() },
        Drift::Gone {
            kind: "assistant".into(),
            path: path("message<message>.usage.speed"),
            recorded: STRING,
        },
        Drift::Retyped {
            kind: "result/success".into(),
            path: path("modelUsage{}.costUSD"),
            recorded: FLOAT,
            new: Kinds(Kinds::STRING | Kinds::NULL),
        },
        Drift::Valued {
            kind: "assistant".into(),
            path: path("message<message>.container"),
            new: OBJECT,
        },
        Drift::Added { kind: "user".into(), path: path("message.content[]<image>"), live: OBJECT },
        Drift::Added {
            kind: "user".into(),
            path: Path(vec![Step::Key("a.b \"c\"".into())]),
            live: NULL,
        },
        Drift::NewKind { kind: "system/hook_started".into() },
    ]
    .iter()
    .map(ToString::to_string)
    .collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            "capped: the recorded shapes met a limit",
            "not events: 3 live lines without a string type",
            "not seen live: stream_event/message_stop",
            "gone: assistant message<message>.usage.speed (string)",
            "retyped: result/success modelUsage{}.costUSD is now also null|string (recorded float)",
            "valued: assistant message<message>.container is now object (recorded only as null)",
            "added: user message.content[]<image> (object)",
            "added: user \"a.b \\\"c\\\"\" (null)",
            "new kind of line: system/hook_started",
        ]
    );
    assert_eq!(Path::default().to_string(), "(the line)");
}

#[test]
fn a_union_whose_type_is_dropped_renamed_or_retyped_is_breaking() {
    let recorded = shapes(&[text_line("done")]);
    let mut renamed = text_line("done");
    renamed["message"]["content"][0] = json!({"kind": "text", "text": "done"});
    let drifts = compare(&recorded, &shapes(&[renamed]));
    assert_eq!(
        drifts.iter().map(ToString::to_string).collect::<Vec<_>>(),
        [
            "gone: assistant message<message>.content[].type (string)",
            "added: assistant message<message>.content[].kind (string)",
            "added: assistant message<message>.content[].text (string)",
        ]
    );
    assert!(drifts[0].breaking());

    let mut retyped = text_line("done");
    retyped["message"]["content"][0]["type"] = json!(3);
    assert_eq!(
        compare(&recorded, &shapes(&[retyped])).iter().map(ToString::to_string).collect::<Vec<_>>(),
        [
            "retyped: assistant message<message>.content[].type is now also integer (recorded string)",
            "added: assistant message<message>.content[].text (string)",
        ]
    );

    let delta = |delta: Value| json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": delta}});
    let drifts = compare(
        &shapes(&[delta(json!({"type": "text_delta", "text": "Hi"}))]),
        &shapes(&[delta(json!({"text": "Hi"}))]),
    );
    assert_eq!(
        drifts.iter().map(ToString::to_string).collect::<Vec<_>>(),
        [
            "gone: stream_event/content_block_delta event<content_block_delta>.delta.type (string)",
            "added: stream_event/content_block_delta event<content_block_delta>.delta.text (string)",
        ]
    );
}

#[test]
fn an_object_that_gains_a_type_is_reported_by_that_type_alone() {
    let recorded = shapes(&[result_line()]);
    let mut typed = result_line();
    typed["usage"]["type"] = json!("usage");
    assert_eq!(
        compare(&recorded, &shapes(&[typed])),
        [
            Drift::Added { kind: "result/success".into(), path: path("usage.type"), live: STRING },
            Drift::Added {
                kind: "result/success".into(),
                path: path("usage<usage>"),
                live: OBJECT
            },
        ]
    );
}

#[test]
fn presence_is_counted_per_object_so_a_field_some_objects_lack_is_optional() {
    let results =
        |blocks: Value| json!({"type": "user", "message": {"role": "user", "content": blocks}});
    let recorded = shapes(&[results(json!([
        {"type": "tool_result", "tool_use_id": "a", "content": "ok"},
        {"type": "tool_result", "tool_use_id": "b", "content": "no", "is_error": true},
    ]))]);
    let live =
        shapes(&[results(json!([{"type": "tool_result", "tool_use_id": "c", "content": "ok"}]))]);
    assert_eq!(compare(&recorded, &live), Vec::new());

    let mut empty = result_line();
    empty["usage"] = json!(null);
    let recorded = shapes(&[result_line(), empty]);
    let mut dropped = result_line();
    dropped["usage"].as_object_mut().unwrap().remove("output_tokens");
    assert_eq!(
        compare(&recorded, &shapes(&[dropped])),
        [Drift::Gone {
            kind: "result/success".into(),
            path: path("usage.output_tokens"),
            recorded: INTEGER
        }]
    );
}

#[test]
fn a_whole_number_in_a_float_field_is_not_drift_and_nothing_is_added_under_a_retyped_value() {
    let mut whole = result_line();
    whole["total_cost_usd"] = json!(0);
    whole["modelUsage"]["claude-haiku-5-5"]["costUSD"] = json!(-1);
    assert_eq!(compare(&shapes(&[result_line()]), &shapes(&[whole])), Vec::new());

    let recorded = shapes(&[json!({"type": "system", "subtype": "init", "tools": "Bash"})]);
    let live = shapes(&[json!({"type": "system", "subtype": "init", "tools": ["Bash"]})]);
    assert_eq!(
        compare(&recorded, &live).iter().map(ToString::to_string).collect::<Vec<_>>(),
        ["retyped: system/init tools is now also array (recorded string)"]
    );
}

#[test]
fn merged_scripts_count_as_one_side_that_saw_every_line() {
    let lines = [tool_use_line("toolu_1", &json!({})), text_line("done"), result_line()];
    let mut merged = shapes(&lines[..1]);
    merged.merge(&shapes(&lines[1..]));
    assert_eq!(merged, shapes(&lines));
    assert!(merged.bounds_hold().is_ok());
    assert_eq!(compare(&merged, &shapes(&[text_line("again"), result_line()])), Vec::new());
}

#[test]
fn a_kind_or_variant_name_that_had_to_change_marks_its_side() {
    assert!(shapes(&[json!({"type": "sys\u{1b}tem"})]).capped());
    assert!(shapes(&[json!({"type": "x".repeat(200)})]).capped());
    assert!(shapes(&[json!({"type": "user", "block": {"type": "t\u{7}"}})]).capped());
    assert!(!shapes(&[json!({"type": "user", "block": {"type": "text"}})]).capped());
}
