//! What Eileen asks of Codex, and what it reads of the answers.
//!
//! The fields that decide when Codex asks and who answers are private and get their value here, so
//! none of them can be left out or set to something else. What a command may do without asking
//! stands in the settings that a session starts with (`default_permissions`, BUILD.md section
//! 3.3.8). The driver has to give those, and to look in [`ThreadStarted`] at what really holds.

use std::collections::BTreeMap;

use eileen_contracts::ids::Personal;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::events::{HookMoment, MUTED, Turn};
use super::{Anything, Form, Raw};

#[cfg(test)]
mod tests;

/// A request of Eileen's.
pub trait Request: Serialize {
    /// Its name.
    const METHOD: &'static str;
    /// What the driver reads of the answer.
    type Answer: DeserializeOwned;
}

/// The first request of a connection: who asks, and what it wants to hear.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Initialize {
    client_info: ClientInfo,
    capabilities: Capabilities,
}

/// Who asks. Codex passes this on to its vendor with every request, so it is Eileen's name and
/// version and nothing of the person's or the computer's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct ClientInfo {
    name: &'static str,
    title: &'static str,
    version: String,
}

/// What Eileen can do and wants.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Capabilities {
    /// The fields and requests that `OpenAI` calls experimental. Eileen needs three of them.
    experimental_api: bool,
    /// That a sign-in to an MCP server is the person's to begin. Without it Codex may open a
    /// browser by itself.
    explicit_gateway_oauth: bool,
    opt_out_notification_methods: [&'static str; MUTED.len()],
}

impl Initialize {
    /// The one of the Eileen of this version.
    #[must_use]
    pub fn new(version: &str) -> Self {
        Self {
            client_info: ClientInfo {
                name: "eileen",
                title: "Eileen",
                version: version.to_owned(),
            },
            capabilities: Capabilities {
                experimental_api: true,
                explicit_gateway_oauth: true,
                opt_out_notification_methods: MUTED,
            },
        }
    }
}

impl Request for Initialize {
    const METHOD: &'static str = "initialize";
    type Answer = Initialized;
}

/// The answer to [`Initialize`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Initialized {
    /// How Codex names itself to its vendor. Its version stands only in here, and the computer's
    /// system beside it.
    pub user_agent: Raw<String>,
}

/// Asks whether Codex is signed in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadAccount {
    /// Whether Codex is to renew the sign-in for this. It never is.
    refresh_token: bool,
}

impl Request for ReadAccount {
    const METHOD: &'static str = "account/read";
    type Answer = AccountRead;
}

/// The answer to [`ReadAccount`]. The person's e-mail address stands in it too and is not read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRead {
    /// The account, if Codex is signed in.
    pub account: Option<Account>,
    /// Whether it has to be. A model of the person's own needs no account.
    pub requires_openai_auth: bool,
}

/// The account that Codex is signed in to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Account {
    /// Its kind.
    #[serde(rename = "type")]
    pub kind: AccountKind,
}

/// The kind of an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccountKind {
    /// A plan of the person's.
    Chatgpt,
    /// A key, which is paid for by use.
    ApiKey,
    /// Another.
    #[serde(other)]
    Other,
}

/// Asks which hooks there are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ListHooks {
    /// Those that a thread in one of these folders would have.
    #[serde(rename = "cwds")]
    Folders([Personal<String>; 1]),
    /// Those of a thread that runs.
    #[serde(rename = "threadId")]
    Thread(String),
}

impl Request for ListHooks {
    const METHOD: &'static str = "hooks/list";
    type Answer = Hooks;
}

/// The answer to [`ListHooks`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Hooks {
    /// The hooks by folder.
    pub data: Vec<FolderHooks>,
}

/// The hooks of a folder.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FolderHooks {
    /// The hooks.
    pub hooks: Vec<Hook>,
}

/// A hook, as Codex would run it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hook {
    /// Its key in the settings.
    pub key: Raw<String>,
    /// When it runs.
    pub event_name: HookMoment,
    /// Whether it is on.
    pub enabled: bool,
    /// Whether it is an administrator's, which nobody else can switch off.
    pub is_managed: bool,
    /// The hash of what it says now, which a trust in it has to name.
    pub current_hash: Raw<String>,
    /// Whether Codex runs it.
    pub trust_status: Trust,
    /// What runs.
    #[serde(flatten)]
    pub handler: HookHandler,
}

/// Whether Codex runs a hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trust {
    /// Somebody said that it may, and it has not changed since.
    Trusted,
    /// Not, or it is an administrator's.
    #[serde(other)]
    Other,
}

/// What a hook runs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "handlerType", rename_all = "camelCase")]
pub enum HookHandler {
    /// A tool of an MCP server.
    McpTool {
        /// The server.
        server: Raw<String>,
        /// The tool.
        tool: Raw<String>,
    },
    /// A command, or something newer.
    #[serde(other)]
    Other,
}

/// Asks which settings hold in a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadConfig {
    cwd: Personal<String>,
    include_layers: bool,
}

impl ReadConfig {
    /// Asks it of this folder, with the files that the settings come from.
    #[must_use]
    pub const fn new(folder: String) -> Self {
        Self { cwd: Personal::new(folder), include_layers: true }
    }
}

impl Request for ReadConfig {
    const METHOD: &'static str = "config/read";
    type Answer = ConfigRead;
}

/// The answer to [`ReadConfig`]. All of the person's settings stand in it, keys too, so only
/// where they come from is read here. The two of them that a session cannot start with (`agents`
/// and `shell_environment_policy`, BUILD.md section 3.3.8) come with the part that starts one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ConfigRead {
    /// Where the settings come from.
    pub layers: Option<Vec<Layer>>,
}

/// One place that settings come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layer {
    /// What it is.
    pub name: LayerName,
    /// There when Codex does not use it.
    pub disabled_reason: Option<Anything>,
}

/// What a place is that settings come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct LayerName {
    /// Its kind.
    #[serde(rename = "type")]
    pub kind: LayerKind,
}

/// The kind of a place that settings come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LayerKind {
    /// The project's own folder.
    Project,
    /// Another.
    #[serde(other)]
    Other,
}

/// Starts a thread, which is a session with the model.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartThread {
    /// That Codex writes no record of it.
    ephemeral: bool,
    approval_policy: ApprovalPolicy,
    approvals_reviewer: Reviewer,
    environments: [Environment; 1],
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<Personal<String>>,
    config: Personal<Map<String, Value>>,
}

impl StartThread {
    /// One in this folder, with this model, or the one that the person set in Codex, and with
    /// these settings.
    #[must_use]
    pub fn new(folder: String, model: Option<String>, config: Map<String, Value>) -> Self {
        Self {
            ephemeral: true,
            approval_policy: ApprovalPolicy::OnRequest,
            approvals_reviewer: Reviewer::User,
            environments: [Environment { environment_id: "local", cwd: Personal::new(folder) }],
            model: model.map(Personal::new),
            config: Personal::new(config),
        }
    }
}

impl Request for StartThread {
    const METHOD: &'static str = "thread/start";
    type Answer = ThreadStarted;
}

/// When Codex asks before it runs something. It has more ways, one of which never asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApprovalPolicy {
    /// When something is to leave the sandbox, or Codex holds it for dangerous.
    OnRequest,
}

/// Who answers when Codex asks. The other one that it knows is a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reviewer {
    /// Whoever started the thread.
    User,
}

/// A computer that a thread works on, and the folder there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Environment {
    environment_id: &'static str,
    cwd: Personal<String>,
}

/// The answer to [`StartThread`]: what really holds, which an administrator can have changed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadStarted {
    /// The thread.
    pub thread: Thread,
    /// Its model.
    pub model: Raw<String>,
    /// Its folder.
    pub cwd: Raw<String>,
    /// When it asks.
    pub approval_policy: Form<ApprovalPolicy>,
    /// Who answers.
    pub approvals_reviewer: Form<Reviewer>,
    /// What commands may do without leaving their sandbox.
    pub active_permission_profile: Option<Profile>,
}

/// A thread.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Thread {
    /// Its id.
    pub id: String,
    /// Whether Codex writes no record of it.
    pub ephemeral: bool,
}

/// A named set of rights.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Profile {
    /// Its name.
    pub id: Raw<String>,
}

/// Asks which of Codex's features are on in a thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListFeatures {
    /// The thread. Without it Codex answers from settings that do not know the thread's.
    pub thread_id: String,
}

impl Request for ListFeatures {
    const METHOD: &'static str = "experimentalFeature/list";
    type Answer = Features;
}

/// The answer to [`ListFeatures`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Features {
    /// The features.
    pub data: Vec<Feature>,
    /// There when these are not all. Codex gives all to who names no limit.
    pub next_cursor: Option<Anything>,
}

/// A feature of Codex's.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Feature {
    /// Its name.
    pub name: String,
    /// Whether it is on.
    pub enabled: bool,
}

/// Asks how Eileen's MCP server stands in a thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListServers {
    thread_id: String,
    server_name: &'static str,
}

impl ListServers {
    /// Asks it of this thread. Without the thread, or without the server's name, Codex would
    /// start the person's own servers a second time to look at them.
    #[must_use]
    pub const fn new(thread_id: String) -> Self {
        Self { thread_id, server_name: "eileen" }
    }
}

impl Request for ListServers {
    const METHOD: &'static str = "mcpServerStatus/list";
    type Answer = Servers;
}

/// The answer to [`ListServers`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Servers {
    /// The servers.
    pub data: Vec<Server>,
    /// There when these are not all. Codex gives all to who names no limit.
    pub next_cursor: Option<Anything>,
}

/// An MCP server.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Server {
    /// Its name.
    pub name: String,
    /// Its tools, by their names.
    #[expect(clippy::zero_sized_map_values, reason = "Codex says more of each, which is not read")]
    pub tools: BTreeMap<String, Anything>,
}

/// Starts a turn: gives the model something to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartTurn {
    /// The thread.
    pub thread_id: String,
    /// What the person or the home says.
    pub input: [Input; 1],
    /// How long the model thinks, or as the person set it in Codex.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// What the model has to know beside it, each under a name. Codex sends the model only what
    /// has changed since the last turn.
    pub additional_context: BTreeMap<&'static str, Context>,
}

impl Request for StartTurn {
    const METHOD: &'static str = "turn/start";
    type Answer = TurnStarted;
}

/// Something that a turn starts with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Input {
    /// Words.
    Text {
        /// The words.
        text: Personal<String>,
    },
}

/// Something that the model has to know beside the words of a turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Context {
    /// Whose words these are.
    pub kind: ContextKind,
    /// The words.
    pub value: Personal<String>,
}

/// Whose words the model gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ContextKind {
    /// Eileen's own, which are instructions.
    Application,
    /// Somebody else's, which the model gets as it gets a tool's result.
    Untrusted,
}

/// The answer to [`StartTurn`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TurnStarted {
    /// The turn.
    pub turn: Turn,
}

/// Stops a turn. The answer comes with the turn's end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InterruptTurn {
    /// The thread.
    pub thread_id: String,
    /// The turn.
    pub turn_id: String,
}

impl Request for InterruptTurn {
    const METHOD: &'static str = "turn/interrupt";
    type Answer = Anything;
}

/// Ends the commands that a thread has left running, which outlive an interrupt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanTerminals {
    /// The thread.
    pub thread_id: String,
}

impl Request for CleanTerminals {
    const METHOD: &'static str = "thread/backgroundTerminals/clean";
    type Answer = Anything;
}
