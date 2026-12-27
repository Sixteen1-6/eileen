//! One snapshot per contract module: its own definitions (references to other modules' types
//! stay `$ref`s, so a field added in one module changes only that module's file) and, for a
//! toolset, the full input schema of each tool whose argument struct it holds. The desktop
//! toolset also pins the output schema of every op, including the two tools shared with the
//! brain, and the brain's and the mesh toolset the output schemas they have. Keys are sorted, so a
//! feature-unified `preserve_order` cannot change a snapshot.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use eileen_contracts::jobs::Toolset;
use eileen_contracts::schema::{catalogue, module_names};
use eileen_contracts::tools::{brain, desktop, input_schemas, mesh, toolset_members};
use serde_json::{Value, json};

/// The snapshot file name of a module.
fn snapshot_name(module: &str) -> String {
    format!("contracts-{}", module.replace('/', "-"))
}

/// The document pinned for one module.
fn module_document(module: &str) -> Value {
    let catalogue = catalogue();
    let definitions = catalogue.modules.get(module).cloned().unwrap_or_default();
    let mut document = json!({ "definitions": definitions });
    let tools: BTreeMap<_, _> = input_schemas()
        .into_iter()
        .filter(|(_, input)| input.module == module)
        .map(|(name, input)| (name, input.schema))
        .collect();
    if !tools.is_empty() {
        document["tool_inputs"] = json!(tools);
    }
    if module == "tools/desktop" {
        document["tool_outputs"] = json!(desktop::output_schemas());
    }
    if module == "tools/brain" {
        document["tool_outputs"] = json!(brain::output_schemas());
    }
    if module == "tools/mesh" {
        document["tool_outputs"] = json!(mesh::output_schemas());
    }
    if module == "tools" {
        let toolsets: BTreeMap<_, _> = [
            Toolset::Brain,
            Toolset::Act,
            Toolset::Worker,
            Toolset::Desktop,
            Toolset::Apps,
            Toolset::Learn,
            Toolset::Session,
            Toolset::Mesh,
            Toolset::Dev,
        ]
        .into_iter()
        .map(|toolset| (serde_json::to_value(toolset).unwrap(), toolset_members(toolset)))
        .map(|(key, members)| (key.as_str().unwrap().to_owned(), members))
        .collect();
        document["toolsets"] = json!(toolsets);
    }
    document
}

fn assert_module_snapshot(module: &str) {
    let mut settings = insta::Settings::clone_current();
    settings.set_sort_maps(true);
    settings.set_prepend_module_to_snapshot(false);
    settings.set_snapshot_path("snapshots");
    settings.set_omit_expression(true);
    settings.bind(|| insta::assert_json_snapshot!(snapshot_name(module), module_document(module)));
}

/// The modules the snapshot tests cover, in order.
const SNAPSHOT_MODULES: &[&str] = &[
    "ids",
    "jobs",
    "core_io",
    "bus",
    "desktop",
    "hud",
    "speech",
    "harness",
    "tools",
    "tools/brain",
    "tools/worker",
    "tools/desktop",
    "tools/apps",
    "tools/learn",
    "tools/session",
    "tools/mesh",
    "tools/dev",
    "intent",
    "config",
    "connectors",
    "learn",
    "scenario",
    "record",
    "fleet",
    "ports",
    "machine",
    "mesh",
];

#[test]
fn ids_matches_its_snapshot() {
    assert_module_snapshot("ids");
}

#[test]
fn jobs_matches_its_snapshot() {
    assert_module_snapshot("jobs");
}

#[test]
fn core_io_matches_its_snapshot() {
    assert_module_snapshot("core_io");
}

#[test]
fn bus_matches_its_snapshot() {
    assert_module_snapshot("bus");
}

#[test]
fn desktop_matches_its_snapshot() {
    assert_module_snapshot("desktop");
}

#[test]
fn hud_matches_its_snapshot() {
    assert_module_snapshot("hud");
}

#[test]
fn speech_matches_its_snapshot() {
    assert_module_snapshot("speech");
}

#[test]
fn harness_matches_its_snapshot() {
    assert_module_snapshot("harness");
}

#[test]
fn tools_matches_its_snapshot() {
    assert_module_snapshot("tools");
}

#[test]
fn tools_brain_matches_its_snapshot() {
    assert_module_snapshot("tools/brain");
}

#[test]
fn tools_worker_matches_its_snapshot() {
    assert_module_snapshot("tools/worker");
}

#[test]
fn tools_desktop_matches_its_snapshot() {
    assert_module_snapshot("tools/desktop");
}

#[test]
fn tools_apps_matches_its_snapshot() {
    assert_module_snapshot("tools/apps");
}

#[test]
fn tools_learn_matches_its_snapshot() {
    assert_module_snapshot("tools/learn");
}

#[test]
fn tools_session_matches_its_snapshot() {
    assert_module_snapshot("tools/session");
}

#[test]
fn tools_mesh_matches_its_snapshot() {
    assert_module_snapshot("tools/mesh");
}

#[test]
fn tools_dev_matches_its_snapshot() {
    assert_module_snapshot("tools/dev");
}

#[test]
fn intent_matches_its_snapshot() {
    assert_module_snapshot("intent");
}

#[test]
fn config_matches_its_snapshot() {
    assert_module_snapshot("config");
}

#[test]
fn connectors_matches_its_snapshot() {
    assert_module_snapshot("connectors");
}

#[test]
fn learn_matches_its_snapshot() {
    assert_module_snapshot("learn");
}

#[test]
fn scenario_matches_its_snapshot() {
    assert_module_snapshot("scenario");
}

#[test]
fn record_matches_its_snapshot() {
    assert_module_snapshot("record");
}

#[test]
fn fleet_matches_its_snapshot() {
    assert_module_snapshot("fleet");
}

#[test]
fn ports_matches_its_snapshot() {
    assert_module_snapshot("ports");
}

#[test]
fn machine_matches_its_snapshot() {
    assert_module_snapshot("machine");
}

#[test]
fn mesh_matches_its_snapshot() {
    assert_module_snapshot("mesh");
}

#[test]
fn every_module_has_a_snapshot_test() {
    assert_eq!(SNAPSHOT_MODULES, module_names().as_slice(), "one snapshot test per module");
}

#[test]
fn every_definition_has_one_owner() {
    let catalogue = catalogue();
    assert!(
        catalogue.unowned.is_empty(),
        "definitions no module registers: {:?}",
        catalogue.unowned
    );
    assert!(catalogue.duplicates.is_empty(), "schema names used twice: {:?}", catalogue.duplicates);
    assert!(
        catalogue.inlined.is_empty(),
        "registered types with no definition: {:?}",
        catalogue.inlined
    );
    for (module, definitions) in &catalogue.modules {
        assert!(!definitions.is_empty(), "module {module} registers no type");
    }
}

#[test]
fn every_tool_of_every_toolset_has_an_input_schema() {
    let inputs = input_schemas();
    for toolset in [
        Toolset::Brain,
        Toolset::Act,
        Toolset::Worker,
        Toolset::Desktop,
        Toolset::Apps,
        Toolset::Learn,
        Toolset::Session,
        Toolset::Mesh,
        Toolset::Dev,
    ] {
        for tool in toolset_members(toolset) {
            let input = inputs.get(tool);
            assert!(input.is_some(), "{toolset:?} lists {tool}, which has no argument struct");
            let schema = &input.unwrap().schema;
            assert_eq!(schema["type"], "object", "{tool}'s input is a JSON object");
        }
    }
    let listed: Vec<_> = [
        Toolset::Brain,
        Toolset::Worker,
        Toolset::Desktop,
        Toolset::Apps,
        Toolset::Learn,
        Toolset::Session,
        Toolset::Mesh,
        Toolset::Dev,
    ]
    .into_iter()
    .flat_map(|toolset| toolset_members(toolset).iter().copied())
    .collect();
    for tool in inputs.keys() {
        assert!(listed.contains(tool), "{tool} has a schema but no toolset lists it");
    }
}

/// The wire tag is a string for a unit action and the required key for one with a payload.
fn desktop_ops(input: &Value) -> BTreeSet<&str> {
    let Some(action) = input["properties"].get("action") else {
        return BTreeSet::from([""]);
    };
    let pointer = action["$ref"].as_str().unwrap().strip_prefix('#').unwrap();
    let variants = input.pointer(pointer).unwrap()["oneOf"].as_array().unwrap();
    variants
        .iter()
        .map(|variant| {
            variant["const"].as_str().or_else(|| variant["required"][0].as_str()).unwrap()
        })
        .collect()
}

#[test]
fn every_desktop_operation_has_an_output_schema() {
    let inputs = input_schemas();
    let outputs = desktop::output_schemas();
    let catalogue = catalogue();
    let definitions = &catalogue.modules["tools/desktop"];
    let mut seen = BTreeSet::new();
    let tools = toolset_members(Toolset::Desktop);
    assert_eq!(outputs.len(), tools.len(), "one output table per desktop tool");
    for &tool in tools {
        let ops = &outputs[tool];
        let actual: BTreeSet<_> = ops.keys().copied().collect();
        assert_eq!(actual, desktop_ops(&inputs[tool].schema), "{tool} action tags");
        for (op, schema) in ops {
            let name = schema["title"].as_str().unwrap();
            assert!(seen.insert(name), "{tool} {op} reuses {name}");
            assert!(definitions.contains_key(name), "{name} is missing from the catalogue");
            assert_eq!(schema["type"], "object", "{tool} {op} output");
            assert!(
                schema["properties"].as_object().is_some_and(|p| !p.is_empty()),
                "{tool} {op} must expose fields to recipes"
            );
        }
    }
}

#[test]
fn desktop_volume_changes_keep_both_levels_for_undo() {
    let catalogue = catalogue();
    let desktop = &catalogue.modules["tools/desktop"];
    let level = &desktop["VolumeGetOutput"]["properties"];
    assert_eq!(level["percent"]["type"], "integer", "master volume");
    assert_eq!(level["percent"]["maximum"], 100, "same upper bound as the wire type");
    assert_eq!(level["muted"]["type"], "boolean", "mute is independent of volume");
    for op in ["VolumeSetOutput", "VolumeStepOutput", "VolumeMuteOutput"] {
        let schema = &desktop[op];
        for field in ["current", "previous"] {
            assert_eq!(
                schema["properties"][field]["$ref"], "#/$defs/VolumeGetOutput",
                "{op}.{field} must carry both percent and mute"
            );
            assert!(schema["required"].as_array().unwrap().contains(&json!(field)), "{op}.{field}");
        }
    }
}

#[test]
fn desktop_window_changes_keep_the_inverse_target() {
    let catalogue = catalogue();
    let desktop = &catalogue.modules["tools/desktop"];
    for op in [
        "WindowMinimizeOutput",
        "WindowMaximizeOutput",
        "WindowRestoreOutput",
        "WindowMoveOutput",
        "WindowSnapOutput",
    ] {
        let schema = &desktop[op];
        let fields = &schema["properties"];
        assert_eq!(fields["window"]["$ref"], "#/$defs/WindowRef", "{op} target");
        assert_eq!(fields["previous_state"]["$ref"], "#/$defs/WindowState", "{op} undo");
        assert!(
            schema["required"].as_array().unwrap().contains(&json!("previous_state")),
            "{op} must say which state to restore"
        );
        if matches!(op, "WindowMaximizeOutput" | "WindowMoveOutput" | "WindowSnapOutput") {
            assert_eq!(fields["previous_rect"]["$ref"], "#/$defs/Rect", "{op} undo");
        }
    }
    for previous in ["normal", "minimized", "maximized"] {
        let restored = json!({
            "window": { "hwnd": 12, "pid": 34 },
            "rect": { "x": 0, "y": 0, "w": 640, "h": 480 },
            "previous_state": previous
        });
        let output: desktop::WindowRestoreOutput =
            serde_json::from_value(restored.clone()).unwrap();
        assert_eq!(serde_json::to_value(output).unwrap(), restored, "restore from {previous}");
    }
    let show = &desktop["WindowShowOutput"]["properties"];
    assert_eq!(
        show["previous_foreground"]["anyOf"][0]["$ref"], "#/$defs/WindowRef",
        "Back restores the window that had the foreground before Show"
    );
}

#[test]
fn path_and_match_fields_carry_their_extensions() {
    let inputs = input_schemas();
    let open_path = &inputs["apps_open_path"].schema;
    assert_eq!(open_path["properties"]["path"]["x-eileen-path"], true, "apps_open_path.path");
    let open_url = &inputs["apps_open_url"].schema;
    assert_eq!(
        open_url["properties"]["wait_for_media_title"]["x-eileen-match"], true,
        "apps_open_url.wait_for_media_title"
    );
    let wait = &inputs["desktop_wait_for"].schema["$defs"];
    let opens = &wait["WaitCondition"]["oneOf"][0]["properties"]["window_open"];
    for (field, schema) in [
        ("title_contains", &opens["properties"]["title_contains"]),
        ("query", &wait["ElementQuery"]["properties"]["query"]),
    ] {
        assert_eq!(schema["x-eileen-match"], true, "desktop_wait_for's {field}");
    }
}

/// A caller learns each desktop cap from the schema it is served, not only from a refusal.
#[test]
fn desktop_input_caps_reach_the_input_schemas() {
    let inputs = input_schemas();
    for tool in ["desktop_type_text", "desktop_insert_text"] {
        let text = &inputs[tool].schema["properties"]["text"];
        assert_eq!(text["maxLength"], json!(desktop::TEXT_MAX_CHARS), "{tool}.text");
    }
    let launch = &inputs["desktop_launch_app"].schema["properties"]["wait_main_window_ms"];
    assert_eq!(launch["maximum"], json!(desktop::LAUNCH_WAIT_MAX_MS), "wait_main_window_ms");
    let wait = &inputs["desktop_wait_for"].schema["properties"];
    assert_eq!(wait["conditions"]["minItems"], json!(1), "desktop_wait_for.conditions");
    assert_eq!(
        wait["conditions"]["maxItems"],
        json!(desktop::WAIT_FOR_MAX_CONDITIONS),
        "desktop_wait_for.conditions"
    );
    assert_eq!(wait["timeout_ms"]["maximum"], json!(desktop::WAIT_FOR_MAX_MS), "timeout_ms");
}

#[test]
fn no_snapshot_file_is_unreferenced() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/it/snapshots");
    let expected: Vec<String> =
        SNAPSHOT_MODULES.iter().map(|module| format!("{}.snap", snapshot_name(module))).collect();
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&folder).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        assert!(expected.contains(&name), "{name} in {} belongs to no test", folder.display());
        found.push(name);
    }
    for name in &expected {
        assert!(found.contains(name), "{name} is missing: a module has no snapshot test");
    }
}
