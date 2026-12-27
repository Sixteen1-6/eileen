//! A connector's list of tools (BUILD.md section 3.3.9). The connector declares a [`Tool`] beside
//! the code that answers it, and only what the contracts do not say already; [`specs`] reads the
//! rest from them, so a tool's schema, selector, ops and toolset cannot drift from its argument
//! struct. [`within_budget`] is the backstop on what a tool answers.

use std::collections::BTreeMap;

use eileen_contracts::core_io::{Content, Rung};
use eileen_contracts::ids::{ConnectorId, ToolName};
use eileen_contracts::jobs::{Tier, Toolset};
use eileen_contracts::tools::{
    ObservesRule, OpSpec, ResultBudget, TierRule, ToolInput, ToolSpec, input_schemas,
    output_schemas, toolset_members,
};
use serde_json::{Map, Value};

/// The longest description a tool may have, in characters.
pub const DESCRIPTION_MAX: usize = 600;

/// What a connector says of one tool.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    /// Its name, as the contracts have it.
    pub name: &'static str,
    /// What the model reads. Its first sentence says what the tool does, for a CLI that shows
    /// the model only that.
    pub description: &'static str,
    /// Every op its argument struct has, in any order, or one named `""`.
    pub ops: Vec<Op>,
    /// The longest a call may take, a wait for the user included.
    pub timeout_ms: u32,
    /// The most text one result may hold, in tokens.
    pub budget: u16,
    /// The route it represents.
    pub rung: Rung,
}

/// What a connector says of one op. `tag` is [`OpSpec::op`] and every other field the one of the
/// same name there; the output schema comes from the contracts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent properties of one op")]
#[expect(missing_docs, reason = "each is a field of `OpSpec`, which documents it")]
pub struct Op {
    pub tag: &'static str,
    pub tier: TierRule,
    pub observes: ObservesRule,
    pub read_only: bool,
    pub idempotent: bool,
    pub artifact_only: bool,
    pub needs_foreground: bool,
    pub preview_before: bool,
    pub inverse: Option<&'static str>,
}

impl Op {
    /// An op with none of the optional properties.
    #[must_use]
    pub const fn new(tag: &'static str, tier: TierRule, observes: ObservesRule) -> Self {
        Self {
            tag,
            tier,
            observes,
            read_only: false,
            idempotent: false,
            artifact_only: false,
            needs_foreground: false,
            preview_before: false,
            inverse: None,
        }
    }
}

/// A tool declared wrongly: a mistake in Eileen's own code, which the connector's own test of its
/// list finds.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the tool {tool}: {mistake}")]
pub struct CatalogueError {
    /// The tool.
    pub tool: String,
    /// What is wrong with it.
    pub mistake: Mistake,
}

/// What is wrong with a declared tool.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Mistake {
    /// No argument struct or no toolset of the contracts has its name.
    #[error("the contracts have no such tool")]
    Unknown,
    /// The list has it already.
    #[error("it is declared twice")]
    Twice,
    /// Its description is empty or too long.
    #[error("its description is empty or over {DESCRIPTION_MAX} characters")]
    Description,
    /// Its ops are not the ones its arguments choose from.
    #[error("its ops are {declared:?} and its arguments choose from {chosen:?}")]
    Ops {
        /// The ops declared.
        declared: Vec<String>,
        /// The ops its argument struct has.
        chosen: Vec<String>,
    },
    /// An op that only reads has a tier above 0, or one the server works out.
    #[error("its op {0:?} is read-only and not tier 0")]
    ReadOnly(&'static str),
    /// It has no time to answer in.
    #[error("it declares no time")]
    Timeout,
    /// Its budget is zero or more than a tool may have.
    #[error("its budget is not 1 to 20,000 tokens")]
    Budget,
}

/// The specs of a connector's `tools`, in their order.
///
/// # Errors
///
/// [`CatalogueError`] for the first tool that does not match its contract.
pub fn specs(connector: &ConnectorId, tools: Vec<Tool>) -> Result<Vec<ToolSpec>, CatalogueError> {
    let (inputs, mut outputs) = (input_schemas(), output_schemas());
    let mut out: Vec<ToolSpec> = Vec::with_capacity(tools.len());
    for tool in tools {
        let name = tool.name;
        let mistake = |mistake| CatalogueError { tool: name.to_owned(), mistake };
        if out.iter().any(|spec| spec.name.as_str() == name) {
            return Err(mistake(Mistake::Twice));
        }
        let input = inputs.get(name).ok_or_else(|| mistake(Mistake::Unknown))?;
        let outputs = outputs.remove(name).unwrap_or_default();
        out.push(spec(connector, tool, input, outputs).map_err(mistake)?);
    }
    Ok(out)
}

fn spec(
    connector: &ConnectorId,
    tool: Tool,
    input: &ToolInput,
    mut outputs: BTreeMap<&'static str, Value>,
) -> Result<ToolSpec, Mistake> {
    let Tool { name, description, ops, timeout_ms, budget, rung } = tool;
    if description.is_empty() || description.chars().count() > DESCRIPTION_MAX {
        return Err(Mistake::Description);
    }
    if timeout_ms == 0 {
        return Err(Mistake::Timeout);
    }
    let (selector, chosen) = match selector(&input.schema) {
        Some((field, tags)) => (Some(field.to_owned()), tags),
        None => (None, vec![""]),
    };
    // The contract's order, whatever the declaration's, so the hash follows the schemas alone.
    let in_order: Vec<Op> =
        chosen.iter().filter_map(|tag| ops.iter().find(|op| op.tag == *tag).copied()).collect();
    if in_order.len() != chosen.len() || ops.len() != chosen.len() {
        return Err(Mistake::Ops {
            declared: ops.iter().map(|op| op.tag.to_owned()).collect(),
            chosen: chosen.into_iter().map(str::to_owned).collect(),
        });
    }
    let observes = TierRule::Fixed(Tier::Observe);
    if let Some(op) = in_order.iter().find(|op| op.read_only && op.tier != observes) {
        return Err(Mistake::ReadOnly(op.tag));
    }
    let ops: Vec<OpSpec> = in_order
        .into_iter()
        .map(|op| OpSpec {
            op: op.tag.to_owned(),
            tier: op.tier,
            read_only: op.read_only,
            idempotent: op.idempotent,
            artifact_only: op.artifact_only,
            needs_foreground: op.needs_foreground,
            preview_before: op.preview_before,
            inverse: op.inverse.map(str::to_owned),
            output_schema: outputs.remove(op.tag),
            observes: op.observes,
        })
        .collect();
    Ok(ToolSpec {
        name: ToolName::new(name).map_err(|_| Mistake::Unknown)?,
        connector: connector.clone(),
        toolset: home(name).ok_or(Mistake::Unknown)?,
        description: description.to_owned(),
        selector,
        timeout_ms,
        budget: ResultBudget::new(budget).ok_or(Mistake::Budget)?,
        schema_hash: schema_hash(&input.schema, &ops),
        input_schema: input.schema.clone(),
        ops,
        rung,
    })
}

/// The toolset whose module holds the tool's argument struct. `act` has none of its own: it
/// lends the brain tools of `desktop` and `apps`.
fn home(tool: &str) -> Option<Toolset> {
    let homes = [
        Toolset::Brain,
        Toolset::Worker,
        Toolset::Desktop,
        Toolset::Apps,
        Toolset::Learn,
        Toolset::Session,
        Toolset::Mesh,
        Toolset::Dev,
    ];
    homes.into_iter().find(|set| toolset_members(*set).contains(&tool))
}

/// The argument field that chooses the op, with the tags it chooses from.
fn selector(input: &Value) -> Option<(&'static str, Vec<&str>)> {
    ["op", "action"].into_iter().find_map(|field| {
        let choice = input.pointer("/properties")?.get(field)?.get("$ref")?.as_str()?;
        let variants = input.pointer(choice.strip_prefix('#')?)?.get("oneOf")?.as_array()?;
        Some((field, variants.iter().map(tag).collect::<Option<_>>()?))
    })
}

/// serde's tag of an enum's variant: the string itself when it is one, and the one key of an
/// object.
fn tag(variant: &Value) -> Option<&str> {
    match variant.get("const") {
        Some(tag) => tag.as_str(),
        None => variant.pointer("/required/0")?.as_str(),
    }
}

/// BLAKE3 of the input schema and of every op's output schema, as one JSON array whose objects
/// have their keys in order, so the hash is the same in every build.
fn schema_hash(input: &Value, ops: &[OpSpec]) -> String {
    let outputs = ops.iter().map(|op| {
        Value::Array(vec![op.op.clone().into(), op.output_schema.clone().unwrap_or_default()])
    });
    let all = Value::Array(std::iter::once(input.clone()).chain(outputs).collect());
    blake3::hash(sorted(all).to_string().as_bytes()).to_hex().to_string()
}

fn sorted(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(sorted).collect(),
        Value::Object(fields) => {
            let fields: BTreeMap<_, _> = fields.into_iter().collect();
            let fields: Map<_, _> = fields.into_iter().map(|(k, v)| (k, sorted(v))).collect();
            Value::Object(fields)
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => value,
    }
}

/// A tool answered with more text than it declared: a mistake in its handler, which should have
/// left things out and said so. The text is what the model reads instead of the answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "{tool} answered with about {tokens} tokens of text and may send {}, so the answer is not \
     shown. Ask it for less, and do not repeat a call that changes something.",
    .budget.tokens()
)]
pub struct OverBudget {
    /// The tool.
    pub tool: ToolName,
    /// What its answer counted as.
    pub tokens: usize,
    /// What it may send.
    pub budget: ResultBudget,
}

/// Checks an answer of `tool` against its budget. An answer over it is never cut: half a JSON
/// document tells the model something false.
///
/// # Errors
///
/// [`OverBudget`], to give the model in the answer's place.
pub fn within_budget(tool: &ToolSpec, answer: &[Content]) -> Result<(), OverBudget> {
    if tool.budget.holds(answer) {
        return Ok(());
    }
    let tokens = ResultBudget::spent(answer);
    Err(OverBudget { tool: tool.name.clone(), tokens, budget: tool.budget })
}

#[cfg(test)]
mod tests;
