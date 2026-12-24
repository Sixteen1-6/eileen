//! The text rule (BUILD.md section 3.3.1, check 26): every free-text string reachable from
//! `Input`, `ToolResult`, `DesktopState` and the desktop operation results is `Untrusted` or
//! `Personal` (their schemas carry `x-eileen-text`), or is listed in `text-allowlist.toml` with
//! a reason. A string with an `enum`, `const`, `pattern` or `format` is not free text.
//! A schema that accepts any value (`true`, or one with no `type`, `$ref`, `const`, `enum` or
//! combinator, as schemars writes a `serde_json::Value`) can hold free text, and so can the
//! keys of a map.

use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::core_io::{Input, ToolResult};
use eileen_contracts::desktop::DesktopState;
use eileen_contracts::schema::catalogue;
use eileen_contracts::tools::{desktop, mesh};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value};

#[derive(Deserialize)]
struct Allowlist {
    allow: BTreeMap<String, String>,
}

/// The reasons for every allowed plain string, by path.
fn allowlist() -> BTreeMap<String, String> {
    let text = include_str!("../../text-allowlist.toml");
    toml::from_str::<Allowlist>(text).unwrap().allow
}

/// True for a schema that accepts a free-text string: a string with no `enum`, `const`,
/// `pattern` or `format`, or a schema that accepts any value.
fn is_free_text(schema: &Map<String, Value>) -> bool {
    let accepts_string = match schema.get("type") {
        Some(Value::String(kind)) => kind == "string",
        Some(Value::Array(kinds)) => kinds.iter().any(|kind| kind == "string"),
        Some(_) => false,
        None => return accepts_any_value(schema),
    };
    accepts_string
        && ["enum", "const", "pattern", "format"].iter().all(|k| !schema.contains_key(*k))
}

/// True for an object schema that constrains nothing: no type, reference, constant, enum or
/// combinator.
fn accepts_any_value(schema: &Map<String, Value>) -> bool {
    ["type", "$ref", "const", "enum", "oneOf", "anyOf", "allOf", "not"]
        .iter()
        .all(|k| !schema.contains_key(*k))
}

/// True for an object schema whose keys are free text: a map (`additionalProperties` that
/// allows something) with no `propertyNames` rule.
fn has_free_keys(schema: &Map<String, Value>) -> bool {
    let open =
        schema.get("additionalProperties").is_some_and(|values| values != &Value::Bool(false));
    let named = schema
        .get("propertyNames")
        .and_then(Value::as_object)
        .is_some_and(|names| ["pattern", "enum", "const"].iter().any(|k| names.contains_key(*k)));
    open && !named
}

/// The definition a `$ref` names.
fn ref_name(reference: &str) -> Option<&str> {
    reference.strip_prefix("#/$defs/")
}

/// Collects the free-text paths under `schema` and the definitions it refers to.
fn walk(schema: &Value, path: &str, found: &mut BTreeSet<String>, refs: &mut Vec<String>) {
    let map = match schema {
        Value::Bool(true) => {
            found.insert(path.to_owned());
            return;
        }
        Value::Object(map) => map,
        Value::Null
        | Value::Bool(false)
        | Value::Number(_)
        | Value::String(_)
        | Value::Array(_) => {
            return;
        }
    };
    if map.contains_key("x-eileen-text") {
        return;
    }
    if let Some(Value::String(reference)) = map.get("$ref") {
        refs.extend(ref_name(reference).map(str::to_owned));
        return;
    }
    if is_free_text(map) {
        found.insert(path.to_owned());
    }
    if has_free_keys(map) {
        found.insert(format!("{path}{{key}}"));
    }
    if let Some(Value::Object(properties)) = map.get("properties") {
        for (name, property) in properties {
            walk(property, &format!("{path}.{name}"), found, refs);
        }
    }
    if let Some(items) = map.get("items") {
        walk(items, &format!("{path}[]"), found, refs);
    }
    if let Some(Value::Array(items)) = map.get("prefixItems") {
        for (index, item) in items.iter().enumerate() {
            walk(item, &format!("{path}[{index}]"), found, refs);
        }
    }
    if let Some(values) = map.get("additionalProperties") {
        walk(values, &format!("{path}{{}}"), found, refs);
    }
    for key in ["oneOf", "anyOf", "allOf"] {
        if let Some(Value::Array(alternatives)) = map.get(key) {
            for alternative in alternatives {
                walk(alternative, path, found, refs);
            }
        }
    }
}

/// `ToolResult.output` is an opaque `Untrusted<Value>`, so also start at each desktop and Mesh
/// result to check the types the server uses before it serializes that value.
fn free_text_paths() -> BTreeSet<String> {
    let definitions: BTreeMap<_, _> = catalogue().modules.into_values().flatten().collect();
    let mut queue = vec![
        Input::schema_name().into_owned(),
        ToolResult::schema_name().into_owned(),
        DesktopState::schema_name().into_owned(),
    ];
    let mut found = BTreeSet::new();
    for ops in desktop::output_schemas().into_values().chain(mesh::output_schemas().into_values()) {
        for output in ops.into_values() {
            queue.push(output["title"].as_str().unwrap().to_owned());
        }
    }
    let mut seen = BTreeSet::new();
    while let Some(name) = queue.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        walk(&definitions[&name], &name, &mut found, &mut queue);
    }
    found
}

#[test]
fn free_text_is_wrapped_or_allowlisted() {
    let found = free_text_paths();
    let allowed = allowlist();
    let unwrapped: Vec<_> = found.iter().filter(|path| !allowed.contains_key(*path)).collect();
    assert!(
        unwrapped.is_empty(),
        "wrap free text in Untrusted or Personal, or give a reason in text-allowlist.toml. \
         Unwrapped paths include {unwrapped:#?}"
    );
    let stale: Vec<_> = allowed.keys().filter(|path| !found.contains(*path)).collect();
    assert!(stale.is_empty(), "text-allowlist.toml lists paths that no longer exist: {stale:#?}");
    let unexplained: Vec<_> = allowed
        .iter()
        .filter(|(_, reason)| reason.trim().len() < 10)
        .map(|(path, _)| path)
        .collect();
    assert!(unexplained.is_empty(), "allowlist entries need a reason: {unexplained:#?}");
}

#[test]
fn the_walk_sees_a_plain_string_and_skips_a_wrapped_one() {
    let schema = serde_json::json!({
        "type": "object",
        "properties": {
            "plain": { "type": "string" },
            "maybe": { "type": ["string", "null"] },
            "wrapped": { "type": "string", "x-eileen-text": "untrusted" },
            "id": { "type": "string", "pattern": "^job_" },
            "kind": { "type": "string", "enum": ["a", "b"] },
            "list": { "type": "array", "items": { "type": "string" } },
            "pair": { "type": "array", "prefixItems": [{ "type": "string" }, { "type": "integer" }] },
            "other": { "$ref": "#/$defs/Other" },
            "any": true,
            "any2": { "description": "x" },
            "any_wrapped": { "description": "x", "x-eileen-text": "personal" },
            "count": { "type": "integer" },
            "choice": { "oneOf": [{ "const": "a" }, { "type": "integer" }] },
            "names": { "type": "object", "additionalProperties": { "type": "integer" } },
            "closed": { "type": "object", "additionalProperties": false }
        }
    });
    let (mut found, mut refs) = (BTreeSet::new(), Vec::new());
    walk(&schema, "T", &mut found, &mut refs);
    let expected: BTreeSet<String> =
        ["T.plain", "T.maybe", "T.list[]", "T.pair[0]", "T.any", "T.any2", "T.names{key}"]
            .into_iter()
            .map(str::to_owned)
            .collect();
    assert_eq!(found, expected, "free text");
    assert_eq!(refs, ["Other"], "references followed");
}

#[test]
fn the_machine_profile_s_names_are_wrapped_and_its_plain_strings_listed() {
    let found = free_text_paths();
    assert!(
        found.contains("MachineFacts.os_build"),
        "the walk reaches the machine profile through Input::Machine: {found:#?}"
    );
    let catalogue = catalogue();
    let machine = &catalogue.modules["machine"];
    for (definition, kind) in
        [("CpuFacts", "untrusted"), ("AdapterFacts", "untrusted"), ("EndpointFacts", "personal")]
    {
        assert_eq!(
            machine[definition]["properties"]["name"]["x-eileen-text"], kind,
            "{definition}.name is {kind}"
        );
        let path = format!("{definition}.name");
        assert!(!found.contains(&path), "{path} is wrapped, so it is not free text");
    }
    let allowed = allowlist();
    let listed: Vec<&str> = allowed
        .keys()
        .map(String::as_str)
        .filter(|path| {
            ["MachineFacts.", "AdapterFacts.", "BenchKind.", "BenchConditions.", "BenchResult."]
                .iter()
                .any(|prefix| path.starts_with(prefix))
        })
        .collect();
    assert_eq!(
        listed,
        [
            "AdapterFacts.driver",
            "BenchConditions.eileen_version",
            "BenchKind.asr.engine",
            "BenchKind.clone_ttfa.engine",
            "BenchKind.embed.model",
            "BenchKind.tts.engine",
            "BenchResult.failed.reason",
            "MachineFacts.degraded[]",
            "MachineFacts.execution_providers[]",
            "MachineFacts.os_build",
        ],
        "the machine profile's plain strings, each listed with a reason"
    );
}
