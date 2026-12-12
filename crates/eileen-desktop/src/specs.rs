//! The desktop connector's tool specifications (BUILD.md sections 2.6 and 3.3.9).

use eileen_contracts::core_io::Rung;
use eileen_contracts::ids::{ConnectorId, ParseError, ToolName};
use eileen_contracts::jobs::{ObservedSource, Tier, Toolset};
use eileen_contracts::tools::ObservesRule::ByTarget;
use eileen_contracts::tools::TierRule::ByArgs;
use eileen_contracts::tools::{
    ObservesRule, OpSpec, TierRule, ToolSpec, desktop, input_schemas, toolset_members,
};

const OBSERVE: TierRule = TierRule::Fixed(Tier::Observe);
const REVERSIBLE: TierRule = TierRule::Fixed(Tier::Reversible);

/// The call deadline of a tool that makes one bounded UIA or window request.
const UIA_DEADLINE_MS: u32 = 5_000;

/// The longest `desktop_wait_for` wait the contract accepts (section 3.3.9).
const MAX_WAIT_MS: u32 = 30_000;

/// A desktop tool cannot be published with an incomplete contract or permission table.
#[derive(Debug, thiserror::Error)]
pub enum SpecError {
    /// A connector or tool name failed contract validation.
    #[error(transparent)]
    Identifier(#[from] ParseError),
    /// A member of the desktop toolset has no declaration here.
    #[error("missing desktop declaration for {0}")]
    Undeclared(&'static str),
    /// The argument registry has no entry for the tool.
    #[error("missing input schema for {0}")]
    MissingInput(&'static str),
    /// The declared operations and the result registry disagree.
    #[error("output schemas do not match the operations of {0}")]
    OutputMismatch(&'static str),
    /// The schemas could not be encoded for the recipe hash.
    #[error("cannot encode desktop schemas: {0}")]
    Encoding(#[from] serde_json::Error),
}

/// Build the `pc.desktop` tools in contract order. The dispatcher also exposes a subset to
/// the brain, but each tool has just one declaration and one schema hash.
pub fn tool_specs() -> Result<Vec<ToolSpec>, SpecError> {
    let connector = ConnectorId::new("pc.desktop")?;
    let mut inputs = input_schemas();
    let mut outputs = desktop::output_schemas();
    let members = toolset_members(Toolset::Desktop);
    let mut specs = Vec::with_capacity(members.len());
    for &name in members {
        let (description, rung, mut ops) = declaration(name)?;
        let mut input_schema = inputs.remove(name).ok_or(SpecError::MissingInput(name))?.schema;
        let mut results = outputs.remove(name).ok_or(SpecError::OutputMismatch(name))?;
        if results.len() != ops.len() {
            return Err(SpecError::OutputMismatch(name));
        }

        // Hash the JSON pair [input, {tag: output}]. Sort nested objects too, since another
        // workspace member can enable serde_json's preserve_order feature.
        input_schema.sort_all_objects();
        for result in results.values_mut() {
            result.sort_all_objects();
        }
        let bytes = serde_json::to_vec(&(&input_schema, &results))?;
        let schema_hash = blake3::hash(&bytes).to_hex().to_string();
        let selector = (!results.contains_key("")).then(|| "action".to_owned());
        for op in &mut ops {
            let result = results.remove(op.op.as_str()).ok_or(SpecError::OutputMismatch(name))?;
            op.output_schema = Some(result);
        }

        // A main window can take longer than one UIA deadline to appear. Paced typing
        // needs 30 ms per character. A wait may use all of its 30 seconds (section 3.3.9)
        // and must still return its "nothing matched" result before the call deadline.
        let timeout_ms = match name {
            "desktop_launch_app" | "desktop_type_text" | "desktop_insert_text" => 30_000,
            "desktop_wait_for" => MAX_WAIT_MS + UIA_DEADLINE_MS,
            _ => UIA_DEADLINE_MS,
        };
        specs.push(ToolSpec {
            name: ToolName::new(name)?,
            connector: connector.clone(),
            toolset: Toolset::Desktop,
            description: description.to_owned(),
            ops,
            selector,
            timeout_ms,
            input_schema,
            schema_hash,
            rung,
        });
    }
    Ok(specs)
}

/// Section 3.3.9 gives the base tiers. A fixed tier is always that tier, so every op that sends
/// input to a window is `ByArgs`: section 2.6 makes any input to a terminal, the Run dialog,
/// the registry editor, Task Manager or the security pages of Settings tier 2, and typed or
/// set text that the Redactor or the Luhn check flags tier 3, whatever the base tier.
fn declaration(name: &'static str) -> Result<(&'static str, Rung, Vec<OpSpec>), SpecError> {
    use Rung::{AppApi, Uia, Vision};

    let read = |description, rung, source| (description, rung, vec![op("", OBSERVE, source)]);
    let pointer = |description, tier| (description, Vision, vec![foreground(tier)]);
    let screen = ObservesRule::Fixed(ObservedSource::Screen);
    Ok(match name {
        "desktop_state" => {
            read("Read cached desktop state or changes since a sequence.", Uia, ByTarget)
        }
        "desktop_look" => {
            read("See one image of the screen, foreground or a window.", Vision, screen)
        }
        "desktop_windows" => read("List windows in front-to-back order.", Uia, ByTarget),
        "desktop_tree" => read("Find controls and their indices in a window.", Uia, ByTarget),
        "desktop_screenshot" => read(
            "Capture a screen, monitor, window or region with optional element marks.",
            Vision,
            screen,
        ),
        "desktop_click_element" => (
            "Invoke an indexed control. Prefer this to a coordinate click.",
            Uia,
            vec![op("", ByArgs, ByTarget)],
        ),
        "desktop_set_value" => (
            "Replace an indexed field's entire value and verify it.",
            Uia,
            vec![OpSpec { idempotent: true, ..op("", ByArgs, ByTarget) }],
        ),
        "desktop_type_text" => (
            "Type into the target window, optionally focusing an element first.",
            Uia,
            vec![foreground(ByArgs)],
        ),
        "desktop_press_keys" => (
            "Press a key or chord such as ctrl+s in the target window.",
            Uia,
            vec![foreground(ByArgs)],
        ),
        "desktop_click" => {
            pointer("Click at physical screen coordinates in the target window.", ByArgs)
        }
        "desktop_scroll" => {
            pointer("Scroll at physical screen coordinates in the target window.", ByArgs)
        }
        "desktop_drag" => {
            pointer("Drag between two physical screen points in the target window.", ByArgs)
        }
        "desktop_window" => (
            "Focus, minimize, maximize, restore, move, snap, close or show a window.",
            AppApi,
            window_ops(),
        ),
        "desktop_launch_app" => (
            "Find an app by name. Launch a clear match or return candidates.",
            AppApi,
            vec![launch_op()],
        ),
        "desktop_wait_for" => {
            read("Wait up to 30 seconds for a window, focus or element.", Uia, ByTarget)
        }
        "desktop_selection" => read(
            "Read selected text. Allow clipboard fallback only when asked about copied text.",
            Uia,
            ObservesRule::Fixed(ObservedSource::Selection),
        ),
        "desktop_insert_text" => (
            "Insert text at the caret without replacing the entire field.",
            Uia,
            vec![OpSpec { inverse: Some("undo text insertion".to_owned()), ..foreground(ByArgs) }],
        ),
        "desktop_volume" => {
            ("Read or change the system volume or mute state.", AppApi, volume_ops())
        }
        _ => return Err(SpecError::Undeclared(name)),
    })
}

/// A read is a recipe check and safe to repeat. Writes opt in to retries individually.
fn op(tag: &str, tier: TierRule, observes: ObservesRule) -> OpSpec {
    let read_only = tier == OBSERVE;
    OpSpec {
        op: tag.to_owned(),
        tier,
        read_only,
        idempotent: read_only,
        artifact_only: false,
        needs_foreground: false,
        preview_before: false,
        inverse: None,
        output_schema: None,
        observes,
    }
}

/// Foreground input can read back a new focused element, title or value in its verification
/// hint even when the structured result only counts events (section 2.12).
fn foreground(tier: TierRule) -> OpSpec {
    OpSpec { needs_foreground: true, ..op("", tier, ByTarget) }
}

/// The result says whether the call opened the window, so undo never closes one it reused.
fn launch_op() -> OpSpec {
    OpSpec {
        inverse: Some(
            "close the window if newly opened, then restore previous foreground".to_owned(),
        ),
        ..op("", REVERSIBLE, ByTarget)
    }
}

fn window_ops() -> Vec<OpSpec> {
    // Geometry and show state alone disclose no text. Focus, Show and a close prompt can
    // expose the target's title. Close needs the app's unsaved-state check to decide its tier.
    let geometry = |tag, inverse: Option<&str>| OpSpec {
        idempotent: true,
        inverse: inverse.map(str::to_owned),
        ..op(tag, REVERSIBLE, ObservesRule::None)
    };
    let bring_forward = |tag| OpSpec {
        needs_foreground: true,
        inverse: Some("restore previous foreground".to_owned()),
        ..op(tag, REVERSIBLE, ByTarget)
    };
    // Each geometry result carries the previous state, and the frame where one changed.
    let state = Some("restore previous window state");
    let frame = Some("restore previous window rect and state");
    vec![
        bring_forward("focus"),
        geometry("minimize", state),
        geometry("maximize", frame),
        geometry("restore", state),
        geometry("move", frame),
        geometry("snap", frame),
        op("close", ByArgs, ByTarget),
        bring_forward("show"),
    ]
}

fn volume_ops() -> Vec<OpSpec> {
    let change = |tag| OpSpec {
        idempotent: tag != "step",
        inverse: Some("restore previous volume and mute state".to_owned()),
        ..op(tag, REVERSIBLE, ObservesRule::None)
    };
    vec![change("set"), change("step"), change("mute"), op("get", OBSERVE, ObservesRule::None)]
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fmt::Write as _;

    use eileen_contracts::jobs::{Tier, Toolset};
    use eileen_contracts::tools::{TierRule, desktop, input_schemas, toolset_members};

    use super::{MAX_WAIT_MS, tool_specs};

    #[test]
    fn every_section_2_6_tool_has_a_spec() {
        let build =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/BUILD.md"))
                .unwrap();
        // Every code span in the section that names a desktop tool, prose words excluded.
        let documented: BTreeSet<_> = build
            .lines()
            .skip_while(|line| !line.starts_with("### 2.6 "))
            .take_while(|line| !line.starts_with("### 2.7 "))
            .flat_map(|line| line.split('`').skip(1).step_by(2))
            .filter(|span| span.starts_with("desktop_"))
            .collect();
        let specs = tool_specs().unwrap();
        let names: BTreeSet<_> = specs.iter().map(|spec| spec.name.as_str()).collect();
        assert_eq!(documented.len(), 18, "tools in BUILD.md section 2.6");
        assert_eq!(names, documented, "desktop tools published by the sidecar");
        assert_eq!(specs.len(), names.len(), "one spec per name");
        let members = toolset_members(Toolset::Desktop);
        assert_eq!(names, members.iter().copied().collect(), "contract toolset");
    }

    #[test]
    fn schemas_match_every_contract() {
        let inputs = input_schemas();
        let outputs = desktop::output_schemas();
        let specs = tool_specs().unwrap();
        assert_eq!(specs.len(), outputs.len(), "one output table per tool");
        for spec in specs {
            let name = spec.name.as_str();
            assert_eq!(spec.connector.as_str(), "pc.desktop", "{name}");
            assert_eq!(spec.toolset, Toolset::Desktop, "{name}");
            assert!((1..=600).contains(&spec.description.chars().count()), "{name}");
            assert_eq!(spec.input_schema, inputs[name].schema, "{name} input");
            let expected = &outputs[name];
            let tags: BTreeSet<_> = spec.ops.iter().map(|op| op.op.as_str()).collect();
            assert_eq!(tags, expected.keys().copied().collect(), "{name} operations");
            assert_eq!(spec.ops.len(), tags.len(), "{name} duplicate operation");
            let selector = (!tags.contains("")).then_some("action");
            assert_eq!(spec.selector.as_deref(), selector, "{name} selector");
            let mut schemas = serde_json::json!([spec.input_schema, expected]);
            schemas.sort_all_objects();
            let digest = blake3::hash(schemas.to_string().as_bytes());
            assert_eq!(spec.schema_hash, digest.to_hex().as_str(), "{name} schema hash");
            for op in spec.ops {
                let tag = op.op.as_str();
                assert_eq!(op.output_schema.as_ref(), Some(&expected[tag]), "{name} {tag}");
                assert_eq!(op.read_only, op.tier == TierRule::Fixed(Tier::Observe), "{name} {tag}");
                assert!(!op.preview_before && !op.artifact_only, "{name} {tag}");
            }
        }
    }

    // Section 2.6 raises the tier of any input by its target (terminals, the Run dialog, the
    // registry editor, Task Manager, the security pages of Settings) and of flagged text, so no
    // op that sends input may declare a fixed tier. Reads stay tier 0 whatever they target.
    #[test]
    fn input_ops_take_their_tier_per_call() {
        let input = [
            "desktop_click_element",
            "desktop_set_value",
            "desktop_type_text",
            "desktop_press_keys",
            "desktop_click",
            "desktop_scroll",
            "desktop_drag",
            "desktop_insert_text",
        ];
        let reads = [
            "desktop_state",
            "desktop_look",
            "desktop_windows",
            "desktop_tree",
            "desktop_screenshot",
            "desktop_wait_for",
            "desktop_selection",
        ];
        for spec in tool_specs().unwrap() {
            let name = spec.name.as_str();
            for op in &spec.ops {
                let tag = op.op.as_str();
                if input.contains(&name) || (name, tag) == ("desktop_window", "close") {
                    assert_eq!(op.tier, TierRule::ByArgs, "{name} {tag}");
                } else if reads.contains(&name) || (name, tag) == ("desktop_volume", "get") {
                    assert_eq!(op.tier, TierRule::Fixed(Tier::Observe), "{name} {tag}");
                } else {
                    assert_eq!(op.tier, TierRule::Fixed(Tier::Reversible), "{name} {tag}");
                }
            }
            if name == "desktop_wait_for" {
                assert!(spec.timeout_ms > MAX_WAIT_MS, "a full wait returns before the deadline");
            }
        }
    }

    // The contracts already snapshot the full schemas. Pin their names and combined digest
    // here so that a change to a field or to the op that returns it also shows up in WP5.
    #[test]
    fn desktop_specs_match_snapshot() {
        let specs = tool_specs().unwrap();
        assert_eq!(specs.len(), 18, "desktop specs");
        let mut table = String::new();
        for spec in specs {
            writeln!(
                table,
                "{} {} {:?} {}ms{} {}\n  # {}",
                spec.name,
                spec.input_schema["title"].as_str().unwrap(),
                spec.rung,
                spec.timeout_ms,
                spec.selector.map_or_else(String::new, |field| format!(" selector={field}")),
                spec.schema_hash,
                spec.description
            )
            .unwrap();
            for op in spec.ops {
                let output = op.output_schema.unwrap();
                writeln!(
                    table,
                    "  {:?} {:?} {:?} {}{}{}{}",
                    op.op,
                    op.tier,
                    op.observes,
                    output["title"].as_str().unwrap(),
                    if op.needs_foreground { " foreground" } else { "" },
                    if op.idempotent { " idempotent" } else { "" },
                    op.inverse.map_or_else(String::new, |undo| format!(" undo={undo}"))
                )
                .unwrap();
            }
        }
        insta::assert_snapshot!(table);
    }
}
