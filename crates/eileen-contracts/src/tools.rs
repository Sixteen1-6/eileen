//! MCP tools (BUILD.md section 3.3.9): the tool specs every connector serves, the toolsets, and
//! one module of argument structs per toolset.
//!
//! One MCP server name, `eileen`, served by `eileen-shim` and forwarded to the core's
//! dispatcher, so Claude sees `mcp__eileen__<tool>`. The argument structs generate the input
//! schemas the dispatcher serves ([`input_schemas`]); path fields carry the `x-eileen-path`
//! extension and match-only fields `x-eileen-match`. Fields a model may leave out (lists,
//! flags) default when missing.
//!
//! The shim and the dispatcher talk over the named pipe `\\.\pipe\eileen-dispatch-<session>`
//! (`\\.\pipe\eileen-dispatch-owner` for the session role) in JSON lines of at most
//! [`DISPATCH_MAX_LINE_BYTES`]: the shim writes [`ShimLine`]s and the dispatcher answers with
//! [`DispatcherLine`]s. A shim of the session role finds that pipe through a [`SessionFile`].

use std::collections::BTreeMap;
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::core_io::{Content, Rung, ShimRole};
use crate::harness::SessionToken;
use crate::ids::{ConnectorId, ParseError, ToolName, Untrusted};
use crate::jobs::{ObservedSource, Tier, Toolset};
use crate::schema::Registry;

pub mod apps;
pub mod brain;
pub mod desktop;
pub mod dev;
pub mod learn;
pub mod mesh;
pub mod session;
pub mod worker;

/// The schema extension on a path field, so the runtime builds a `PathFact` for it.
pub const PATH_EXTENSION: &str = "x-eileen-path";

/// The schema extension on a match-only field (section 2.10 item 9).
pub const MATCH_EXTENSION: &str = "x-eileen-match";

/// The most text one result of a tool may hold, in tokens as [`ResultBudget::count`] counts them
/// (section 3.3.9, "Result budgets"). Claude Code replaces a longer result with the path of a
/// file, which the brain cannot read. A tool's handler keeps its results inside it with an
/// outline; `eileen-mcp` turns one that is over into an error and never cuts it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(try_from = "u16", into = "u16")]
#[schemars(extend("minimum" = 1, "maximum" = 20_000))]
pub struct ResultBudget(u16);

impl ResultBudget {
    /// The most any tool may declare: 20,000 tokens, which is 40,000 characters.
    pub const MAX: Self = Self(20_000);

    /// A budget of `tokens`, or `None` for zero or more than [`ResultBudget::MAX`].
    #[must_use]
    pub const fn new(tokens: u16) -> Option<Self> {
        if tokens == 0 || tokens > Self::MAX.0 { None } else { Some(Self(tokens)) }
    }

    /// The budget in tokens.
    #[must_use]
    pub const fn tokens(self) -> u16 {
        self.0
    }

    /// How many tokens `text` counts as. Eileen has no tokenizer, so this counts high: two ASCII
    /// characters to a token, about what JSON full of ids takes and less than prose gets, and
    /// one for every other character. So a text of N tokens has at most 2 N characters, and one
    /// number holds both of Claude Code's limits.
    #[must_use]
    pub fn count(text: &str) -> usize {
        let characters = text.chars().count();
        let ascii = text.chars().filter(char::is_ascii).count();
        characters.saturating_sub(ascii / 2)
    }

    /// Whether the text of a result fits. Its images have a bound of their own.
    #[must_use]
    pub fn holds(self, content: &[Content]) -> bool {
        Self::spent(content) <= usize::from(self.0)
    }

    /// How many tokens the text of a result counts as.
    #[must_use]
    pub fn spent(content: &[Content]) -> usize {
        let texts = content.iter().map(|block| match block {
            Content::Text(text) => Self::count(text.get()),
            Content::Image { .. } => 0,
        });
        texts.sum()
    }
}

impl TryFrom<u16> for ResultBudget {
    type Error = ParseError;

    fn try_from(tokens: u16) -> Result<Self, Self::Error> {
        Self::new(tokens)
            .ok_or(ParseError::Invalid { what: "ResultBudget", rule: "1 to 20,000 tokens" })
    }
}

impl From<ResultBudget> for u16 {
    fn from(budget: ResultBudget) -> Self {
        budget.0
    }
}

/// One tool, as a connector's manifest declares it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ToolSpec {
    /// Its name.
    pub name: ToolName,
    /// The connector that serves it.
    pub connector: ConnectorId,
    /// Its home toolset.
    pub toolset: Toolset,
    /// At most 600 characters, written for the model.
    pub description: String,
    /// One entry per op; one entry named `""` for tools without ops.
    pub ops: Vec<OpSpec>,
    /// `op` or `action`: the argument field whose enum variant is the op; `None` for tools
    /// without ops.
    pub selector: Option<String>,
    /// How long a call may take.
    pub timeout_ms: u32,
    /// The most text one result may hold.
    pub budget: ResultBudget,
    /// Generated by schemars from the argument struct.
    pub input_schema: Value,
    /// BLAKE3 of `input_schema` and every op's `output_schema`; recipes record it.
    pub schema_hash: String,
    /// The route this tool represents.
    pub rung: Rung,
}

/// One op of a tool. `op` is the selector variant's `snake_case` tag (`timeline_info`,
/// `status`, `snap`), the same tag recipes, checks and trajectories hold.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[expect(clippy::struct_excessive_bools, reason = "independent properties of one op")]
pub struct OpSpec {
    /// The op's tag.
    pub op: String,
    /// Its tier.
    pub tier: TierRule,
    /// Usable as a recipe check (tier 0 only).
    pub read_only: bool,
    /// A recipe may retry it once.
    pub idempotent: bool,
    /// It only writes new files into the job's temp folder, so an extra call does not break
    /// shadow agreement (section 2.10 item 7).
    pub artifact_only: bool,
    /// It takes the input lock and a lease.
    pub needs_foreground: bool,
    /// Show the target or crop and ask before running (hard-to-undo edits).
    pub preview_before: bool,
    /// How the journal reverses it; the op's output carries its inputs.
    pub inverse: Option<String>,
    /// From the op's result struct; required for any op a recipe may call or point into.
    pub output_schema: Option<Value>,
    /// The class of everything the op returns, its verification hint included.
    pub observes: ObservesRule,
}

/// How an op's tier is decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TierRule {
    /// Always this tier.
    Fixed(Tier),
    /// The server computes it per call.
    ByArgs,
}

/// The observed-source class of what an op returns (section 2.12's observed-read table).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ObservesRule {
    /// Nothing from outside Eileen.
    None,
    /// Always this source.
    Fixed(ObservedSource),
    /// By the window or app it targets.
    ByTarget,
    /// By its arguments.
    ByArgs,
    /// By the jobs it lists.
    ByJobs,
}

/// The arguments of a tool that takes none: an empty object.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[expect(
    clippy::empty_structs_with_brackets,
    reason = "MCP tool inputs are JSON objects; a unit struct would serialize as null"
)]
pub struct NoArgs {}

/// The dispatcher protocol's version: the `v` of a [`ShimHello`].
pub const DISPATCH_VERSION: u16 = 1;

/// The longest line either side of the dispatcher pipe may write, in bytes (16 MiB, for
/// images in results).
pub const DISPATCH_MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// A line `eileen-shim` writes to the dispatcher pipe (section 3.3.9): JSON, one per line. The
/// first is always a [`ShimHello`]; the dispatcher checks its token and the caller's process
/// before it answers, and closes the pipe on a wrong one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShimLine {
    /// Who is calling.
    Hello(ShimHello),
    /// A tool call.
    Call(CallLine),
}

/// A line the dispatcher writes back to a shim.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DispatcherLine {
    /// The answer to a hello: the tools for the role, which `tools/list` shows.
    Welcome(Welcome),
    /// A call's result.
    Result(ResultLine),
}

/// A shim's first line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ShimHello {
    /// The protocol version, [`DISPATCH_VERSION`].
    pub v: u16,
    /// The session's token, from the generated MCP config.
    pub token: SessionToken,
    /// The role the session was started with.
    pub role: ShimRole,
}

/// The format of the [`SessionFile`] this build writes, and the only one it reads.
pub const SESSION_FILE_FORMAT: u16 = 1;

/// The longest [`SessionFile`] that is read, in bytes. One of format 1 holds under 300.
pub const SESSION_FILE_MAX_BYTES: usize = 1024;

/// Where a running Eileen is, for the sessions the user starts (section 3.3.9): one small JSON
/// file, which that Eileen writes for this user alone and `eileen-shim --role session` reads
/// again at each try to connect. Any program of the user can write one too, so it is read only
/// through [`Self::read`] and nothing in it is believed: the shim sends the token to Eileen's
/// own process alone, which it asks the OS about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionFile {
    /// The file's format, [`SESSION_FILE_FORMAT`].
    pub format: u16,
    /// The bare name of the owner's pipe.
    pub pipe: String,
    /// The process id of the Eileen that serves it.
    pub pid: u32,
    /// The token that Eileen takes from the `session` role.
    pub token: SessionToken,
}

impl SessionFile {
    /// Reads a file's bytes, which are bounded by [`SESSION_FILE_MAX_BYTES`]. Its format is read
    /// before anything else, so a file of another format is refused as one, whatever it holds. A
    /// field this build does not know is passed over: a later build may add one within a format.
    pub fn read(bytes: &[u8]) -> Result<Self, SessionFileError> {
        /// The part every format has.
        #[derive(Deserialize)]
        struct Header {
            format: u64,
        }
        if bytes.len() > SESSION_FILE_MAX_BYTES {
            return Err(SessionFileError::TooLong);
        }
        // serde_json's own words could quote the file, and with it the token.
        let Header { format } =
            serde_json::from_slice(bytes).map_err(|_| SessionFileError::Damaged)?;
        if format != u64::from(SESSION_FILE_FORMAT) {
            return Err(SessionFileError::Format(format));
        }
        serde_json::from_slice(bytes).map_err(|_| SessionFileError::Damaged)
    }
}

/// Why [`SessionFile::read`] refused a file. The words never quote it, since it holds a token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionFileError {
    /// It is longer than [`SESSION_FILE_MAX_BYTES`].
    TooLong,
    /// It is of this format, which this build does not know.
    Format(u64),
    /// It is no session file, or a part of it is missing or wrong.
    Damaged,
}

impl fmt::Display for SessionFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => {
                write!(f, "the session file is longer than {SESSION_FILE_MAX_BYTES} bytes")
            }
            Self::Format(format) => write!(
                f,
                "the session file is of format {format}, and this build of Eileen reads only \
                 format {SESSION_FILE_FORMAT}"
            ),
            Self::Damaged => f.write_str("the session file is damaged"),
        }
    }
}

impl std::error::Error for SessionFileError {}

/// The tools the dispatcher serves to one role.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Welcome {
    /// The role's tools.
    pub tools: Vec<ToolSpec>,
}

/// A tool call, as the shim forwards it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CallLine {
    /// The shim's number for the call; its result carries the same.
    pub id: u64,
    /// The tool.
    pub tool: ToolName,
    /// Its arguments, as the model sent them.
    pub args: Untrusted<Value>,
    /// What the shim passes on from the request's `_meta`.
    pub meta: CallMeta,
}

/// The part of an MCP request's `_meta` the shim passes on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CallMeta {
    /// The caller's W3C `traceparent`, when it sent one.
    pub traceparent: Option<String>,
    /// The vendor's own id for the tool use, when its program sent one: from the claude CLI
    /// `_meta["claudecode/toolUseId"]`, the id of a `tool_use` block on its output; from Codex
    /// `_meta.callId`, which it puts on every call a model makes and on none its hook makes. The
    /// shim passes it on unchecked, so it can only take an origin from a call, never give one,
    /// and a call of [`GUARD`] that has one is refused. A call without one need not be a hook's:
    /// any program that has the session's token can leave it out.
    pub tool_use_id: Option<String>,
}

/// A call's result, as the shim returns it to the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ResultLine {
    /// The call's number.
    pub id: u64,
    /// What the model sees.
    pub content: Vec<Content>,
    /// Whether the call failed.
    pub is_error: bool,
}

/// One tool's input schema, as the dispatcher serves it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolInput {
    /// The contracts module that holds its argument struct.
    pub module: &'static str,
    /// The schema, self-contained (its definitions under `$defs`).
    pub schema: Value,
}

/// Every tool's input schema, by tool name.
#[must_use]
pub fn input_schemas() -> BTreeMap<&'static str, ToolInput> {
    let mut out = BTreeMap::new();
    brain::inputs(&mut out);
    worker::inputs(&mut out);
    desktop::inputs(&mut out);
    apps::inputs(&mut out);
    learn::inputs(&mut out);
    session::inputs(&mut out);
    mesh::inputs(&mut out);
    dev::inputs(&mut out);
    out
}

/// The result schema of each op of the brain, desktop and mesh tools that has a result struct, by
/// tool and op; the empty tag for a tool without ops, as in [`OpSpec::op`]. `apps` joins when its
/// module gives its table, before any of its tools is served.
#[must_use]
pub fn output_schemas() -> BTreeMap<&'static str, BTreeMap<&'static str, Value>> {
    let mut out = brain::output_schemas();
    out.extend(desktop::output_schemas());
    out.extend(mesh::output_schemas());
    out
}

/// Adds the input schema of the argument struct `T` for one tool.
fn input<T: JsonSchema>(
    out: &mut BTreeMap<&'static str, ToolInput>,
    module: &'static str,
    name: &'static str,
) {
    out.insert(name, ToolInput { module, schema: tool_schema::<T>() });
}

/// The self-contained schema hashed for a tool input or an operation result.
fn tool_schema<T: JsonSchema>() -> Value {
    crate::schema::settings().into_generator().into_root_schema_for::<T>().to_value()
}

/// The tools of a toolset (the table of section 3.3.9). Two of the worker toolset are for the
/// vendor's program and never for a model: `approve`, the permission-prompt tool WP3's contract
/// test picked, which the claude CLI keeps out of the model's tool list, and [`GUARD`], which
/// Codex's hook calls and no list shows. `session_skills` is in the session toolset only with
/// `claude_plugin.share_skills` on. The dispatcher applies both conditions.
#[must_use]
pub const fn toolset_members(toolset: Toolset) -> &'static [&'static str] {
    match toolset {
        Toolset::Brain => BRAIN_TOOLS,
        Toolset::Act => ACT_TOOLS,
        Toolset::Worker => WORKER_TOOLS,
        Toolset::Desktop => DESKTOP_TOOLS,
        Toolset::Apps => APPS_TOOLS,
        Toolset::Learn => LEARN_TOOLS,
        Toolset::Session => SESSION_TOOLS,
        Toolset::Mesh => MESH_TOOLS,
        Toolset::Dev => DEV_TOOLS,
    }
}

/// The `brain` toolset.
const BRAIN_TOOLS: &[&str] = &[
    "jobs_dispatch",
    "jobs_status",
    "jobs_control",
    "desktop_state",
    "desktop_look",
    "capabilities",
    "settings_get",
    "settings_propose",
    "settings_apply",
    "settings_undo",
    "learned_query",
    "learned_forget",
    "learned_correct",
    "ledger_search",
    "scenario_save",
    "ask_user",
    "hud_show",
];

/// The `act` toolset.
const ACT_TOOLS: &[&str] = &[
    "desktop_launch_app",
    "desktop_window",
    "desktop_volume",
    "apps_open_url",
    "apps_open_uri",
    "apps_open_path",
    "apps_media",
    "apps_recent",
    "apps_resolve",
];

/// `guard`, the tool with which Codex asks before it runs a call (decision D110). Codex's own
/// hook calls it, never a model: no list shows it, and the dispatcher refuses a model's own call
/// of it. Its arguments are [`worker::Guard`].
pub const GUARD: &str = "guard";

/// The `worker` toolset.
const WORKER_TOOLS: &[&str] =
    &["ask_user", "report", "routes_lookup", "routes_propose", "approve", GUARD];

/// The `desktop` toolset.
const DESKTOP_TOOLS: &[&str] = &[
    "desktop_state",
    "desktop_look",
    "desktop_windows",
    "desktop_tree",
    "desktop_screenshot",
    "desktop_click_element",
    "desktop_set_value",
    "desktop_type_text",
    "desktop_press_keys",
    "desktop_click",
    "desktop_scroll",
    "desktop_drag",
    "desktop_window",
    "desktop_launch_app",
    "desktop_wait_for",
    "desktop_selection",
    "desktop_insert_text",
    "desktop_volume",
];

/// The `apps` toolset.
const APPS_TOOLS: &[&str] = &[
    "apps_media",
    "apps_open_url",
    "apps_open_uri",
    "apps_open_path",
    "apps_resolve",
    "apps_office",
    "apps_explorer",
    "apps_recent",
    "apps_image",
    "apps_photoshop",
];

/// The `learn` toolset.
const LEARN_TOOLS: &[&str] = &[
    "learn_trajectory_read",
    "learn_skill_list",
    "learn_skill_read",
    "learn_skill_history",
    "learn_skill_propose",
    "learn_fact_propose",
];

/// The `session` toolset.
const SESSION_TOOLS: &[&str] = &[
    "session_status",
    "session_jobs",
    "session_say",
    "session_mute",
    "session_handoff",
    "session_ask",
    "session_skills",
];

/// The `mesh` toolset.
const MESH_TOOLS: &[&str] = &[
    "mesh_list",
    "mesh_start",
    "mesh_tell",
    "mesh_answer",
    "mesh_wait",
    "mesh_recap",
    "mesh_read",
    "mesh_interrupt",
    "mesh_stop",
];

/// The `dev` toolset.
const DEV_TOOLS: &[&str] = &[
    "dev_codemap",
    "dev_crate_doc",
    "dev_event_map",
    "dev_trace_get",
    "dev_logs_query",
    "dev_incident_list",
    "dev_incident_read",
    "dev_replay_core",
    "dev_scenario_list",
];

/// The tools an ambient brain turn may call (section 3.3.9).
pub const AMBIENT_BRAIN_TOOLS: &[&str] =
    &["jobs_status", "desktop_state", "hud_show", "learned_query"];

pub(crate) fn register(r: &mut Registry) {
    r.add::<ToolSpec>();
    r.add::<ResultBudget>();
    r.add::<OpSpec>();
    r.add::<TierRule>();
    r.add::<ObservesRule>();
    r.add::<NoArgs>();
    r.add::<ShimLine>();
    r.add::<DispatcherLine>();
    r.add::<ShimHello>();
    r.add::<SessionFile>();
    r.add::<Welcome>();
    r.add::<CallLine>();
    r.add::<CallMeta>();
    r.add::<ResultLine>();
}

#[cfg(test)]
mod tests;
