use std::collections::{BTreeMap, BTreeSet};

use eileen_contracts::core_io::{Content, Rung};
use eileen_contracts::ids::{ConnectorId, Untrusted};
use eileen_contracts::jobs::{Tier, Toolset};
use eileen_contracts::tools::{ObservesRule, TierRule, ToolSpec, input_schemas};
use serde_json::json;

use super::{CatalogueError, Mistake, Op, Tool, schema_hash, selector, specs, within_budget};

fn connector() -> ConnectorId {
    ConnectorId::new("pc.test").unwrap()
}

const fn op(op: &'static str) -> Op {
    Op::new(op, TierRule::Fixed(Tier::Reversible), ObservesRule::None)
}

fn tool(name: &'static str, ops: &[&'static str]) -> Tool {
    Tool {
        name,
        description: "For a test.",
        ops: ops.iter().copied().map(op).collect(),
        timeout_ms: 1_000,
        budget: 10,
        rung: Rung::Uia,
    }
}

fn one(tool: Tool) -> Result<ToolSpec, Mistake> {
    match specs(&connector(), vec![tool]) {
        Ok(specs) => Ok(specs.into_iter().next().unwrap()),
        Err(CatalogueError { mistake, .. }) => Err(mistake),
    }
}

const VOLUME: [&str; 4] = ["set", "step", "mute", "get"];

#[test]
fn a_spec_takes_everything_it_can_from_the_contracts() {
    let spec = one(tool("desktop_volume", &VOLUME)).unwrap();
    assert_eq!(spec.toolset, Toolset::Desktop, "its home, though act lends it to the brain");
    assert_eq!(spec.selector.as_deref(), Some("action"));
    assert_eq!(spec.input_schema, input_schemas()["desktop_volume"].schema);
    assert!(spec.ops.iter().all(|op| op.output_schema.is_some()), "{:?}", spec.ops);
    assert_eq!((spec.connector, spec.budget.tokens()), (connector(), 10));

    let plain = one(tool("jobs_status", &[""])).unwrap();
    assert_eq!((plain.selector, plain.toolset), (None, Toolset::Brain));
    assert_eq!(plain.ops[0].output_schema, None, "it has no result struct yet");
}

/// The tools BUILD.md section 3.3.9 ("Ops and selectors") names, and no others.
#[test]
fn every_tool_with_ops_is_found_by_its_selector() {
    let inputs = input_schemas();
    let mut found: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (name, input) in &inputs {
        if let Some((field, tags)) = selector(&input.schema) {
            assert!(tags.len() > 1, "{name}: {tags:?}");
            found.entry(field).or_default().insert(*name);
        }
    }
    let op = ["apps_explorer", "apps_image", "apps_office", "apps_photoshop", "apps_resolve"];
    let action = ["apps_media", "desktop_volume", "desktop_window", "jobs_control"];
    assert_eq!(found, BTreeMap::from([("op", op.into()), ("action", action.into())]));
}

#[test]
fn a_tool_that_does_not_match_its_contract_is_refused() {
    let plain = || tool("jobs_status", &[""]);
    let words = |count: usize| -> &'static str { "x".repeat(count).leak() };
    let reads = |tier| Op { read_only: true, ..Op::new("", tier, ObservesRule::None) };
    let ops = |declared: &[&str], chosen: &[&str]| Mistake::Ops {
        declared: declared.iter().map(|op| (*op).to_owned()).collect(),
        chosen: chosen.iter().map(|op| (*op).to_owned()).collect(),
    };
    for (tool, mistake) in [
        (tool("jobs_stats", &[""]), Mistake::Unknown),
        (Tool { description: "", ..plain() }, Mistake::Description),
        (Tool { description: words(601), ..plain() }, Mistake::Description),
        (Tool { timeout_ms: 0, ..plain() }, Mistake::Timeout),
        (Tool { budget: 0, ..plain() }, Mistake::Budget),
        (Tool { budget: 20_001, ..plain() }, Mistake::Budget),
        (tool("jobs_status", &[]), ops(&[], &[""])),
        (tool("jobs_status", &["all"]), ops(&["all"], &[""])),
        (tool("desktop_volume", &[""]), ops(&[""], &VOLUME)),
        (tool("desktop_volume", &VOLUME[..3]), ops(&VOLUME[..3], &VOLUME)),
        (
            tool("desktop_volume", &["set", "step", "mute", "mute"]),
            ops(&["set", "step", "mute", "mute"], &VOLUME),
        ),
        (
            Tool { ops: vec![reads(TierRule::Fixed(Tier::Reversible))], ..plain() },
            Mistake::ReadOnly(""),
        ),
        (Tool { ops: vec![reads(TierRule::ByArgs)], ..plain() }, Mistake::ReadOnly("")),
    ] {
        assert_eq!(one(tool), Err(mistake));
    }
    let most = Tool {
        description: words(600),
        ops: vec![reads(TierRule::Fixed(Tier::Observe))],
        budget: 20_000,
        ..plain()
    };
    assert!(one(most).is_ok());
    let twice = specs(&connector(), vec![plain(), plain()]).unwrap_err();
    assert_eq!(twice.mistake, Mistake::Twice);
    assert_eq!(twice.to_string(), "the tool jobs_status: it is declared twice");
}

#[test]
fn the_hash_follows_every_schema_and_not_the_order_of_their_keys() {
    let spec = one(tool("desktop_volume", &VOLUME)).unwrap();
    let hash = |input: &str, ops| schema_hash(&serde_json::from_str(input).unwrap(), ops);
    assert_eq!(spec.schema_hash, schema_hash(&spec.input_schema, &spec.ops));
    assert_eq!(spec.schema_hash.len(), 64);
    assert_eq!(
        hash(r#"{"b":{"d":1,"c":2},"a":3}"#, &spec.ops),
        hash(r#"{"a":3,"b":{"c":2,"d":1}}"#, &spec.ops)
    );
    let turned = one(tool("desktop_volume", &["get", "mute", "step", "set"])).unwrap();
    assert_eq!(turned, spec, "the order of the declaration does not count");
    let mut ops = spec.ops.clone();
    ops[3].output_schema = Some(json!({}));
    assert_ne!(spec.schema_hash, schema_hash(&spec.input_schema, &ops), "an op's output");
    assert_ne!(spec.schema_hash, schema_hash(&json!({}), &spec.ops), "the input");
}

#[test]
fn an_answer_over_its_budget_becomes_an_error_that_names_the_tool() {
    let spec = one(tool("jobs_status", &[""])).unwrap();
    let answer = |letters: usize| [Content::Text(Untrusted::new("x".repeat(letters)))];
    assert_eq!(within_budget(&spec, &answer(20)), Ok(()));
    let said = within_budget(&spec, &answer(21)).unwrap_err().to_string();
    assert!(said.starts_with("jobs_status answered with about 11 tokens of text"), "{said}");
    assert!(said.contains("may send 10,") && !said.contains("xx"), "{said}");
}
