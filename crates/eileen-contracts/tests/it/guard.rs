//! The call with which Codex's hook asks Eileen before it runs a tool (`guard`, BUILD.md section
//! 3.3.9, decision D110): its wire form, a shell this release does not know, a call that lacks a
//! part, which toolset has the tool, and what its schema marks as untrusted.

use eileen_contracts::ids::Untrusted;
use eileen_contracts::jobs::Toolset;
use eileen_contracts::tools::worker::{Guard, GuardShell};
use eileen_contracts::tools::{GUARD, input_schemas, toolset_members};
use serde_json::{Value, json};

/// Every part of the call, in the plan's order.
const PARTS: [&str; 5] = ["tool_name", "tool_input", "tool_use_id", "cwd", "shell"];

/// The arguments the hook sends: four that Codex fills in, and the shell Eileen wrote there.
fn call(shell: &Value) -> Value {
    json!({
        "tool_name": "Bash",
        "tool_input": { "command": "cargo test" },
        "tool_use_id": "call_7f3a",
        "cwd": "/work/atlas",
        "shell": shell
    })
}

#[test]
fn the_hook_s_call_has_the_plan_s_shape() {
    for (shell, name) in [(GuardShell::Posix, "posix"), (GuardShell::PowerShell, "powershell")] {
        let guard = Guard {
            tool_name: Untrusted::new("Bash".to_owned()),
            tool_input: Untrusted::new(json!({ "command": "cargo test" })),
            tool_use_id: "call_7f3a".to_owned(),
            cwd: Untrusted::new("/work/atlas".to_owned()),
            shell,
        };
        let form = call(&json!(name));
        assert_eq!(serde_json::to_value(&guard).unwrap(), form, "{name}: serialized form");
        assert_eq!(serde_json::from_value::<Guard>(form).unwrap(), guard, "{name}: parsed back");
    }
}

/// A command in a shell that Eileen cannot read is never judged as one it can read, so nothing but
/// the two exact names may stand for those.
#[test]
fn a_shell_nobody_here_knows_reads_as_other() {
    for name in ["other", "cmd", "fish", "bash", "Posix", "PowerShell", "powershell ", ""] {
        let guard: Guard = serde_json::from_value(call(&json!(name))).unwrap();
        assert_eq!(guard.shell, GuardShell::Other, "{name:?}");
    }
    assert_eq!(serde_json::to_value(GuardShell::Other).unwrap(), "other", "written");
    for wrong in [json!(null), json!(1), json!(["posix"])] {
        assert!(serde_json::from_value::<Guard>(call(&wrong)).is_err(), "no name at all: {wrong}");
    }
}

/// Half a call is an error, which stops it in Codex, and never a call that is judged by the parts
/// that did arrive.
#[test]
fn a_call_that_lacks_a_part_is_an_error_that_names_it() {
    for part in PARTS {
        let mut cut = call(&json!("posix"));
        assert!(cut.as_object_mut().unwrap().remove(part).is_some(), "{part} is a part");
        let error = serde_json::from_value::<Guard>(cut).unwrap_err().to_string();
        assert!(error.contains(part), "without {part}: {error}");
    }
}

#[test]
fn only_a_worker_s_toolset_has_the_guard() {
    for toolset in [
        Toolset::Brain,
        Toolset::Act,
        Toolset::Desktop,
        Toolset::Apps,
        Toolset::Learn,
        Toolset::Session,
        Toolset::Mesh,
        Toolset::Dev,
    ] {
        assert!(!toolset_members(toolset).contains(&GUARD), "{toolset:?}");
    }
    assert!(toolset_members(Toolset::Worker).contains(&GUARD), "the worker toolset");
}

/// What a model wrote is marked as untrusted. No field is marked as a path: the runtime reads the
/// judged call's paths by that call's own rules, and a mark here would have it read `cwd` as one
/// the guard itself opens.
#[test]
fn the_schema_requires_every_part_and_marks_what_a_model_wrote() {
    let schema = &input_schemas()[GUARD].schema;
    let required: Vec<&str> =
        schema["required"].as_array().unwrap().iter().map(|part| part.as_str().unwrap()).collect();
    assert_eq!(required, PARTS, "required");
    for part in PARTS {
        let field = &schema["properties"][part];
        let untrusted = matches!(part, "tool_name" | "tool_input" | "cwd");
        let mark = if untrusted { json!("untrusted") } else { Value::Null };
        assert_eq!(field["x-eileen-text"], mark, "{part}: {field}");
        assert!(field.get("x-eileen-path").is_none(), "{part} is no path of the guard's: {field}");
    }
}
