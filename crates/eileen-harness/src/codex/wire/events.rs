//! What Codex tells, and the turns and items that it tells of.

use serde::Deserialize;
use serde_json::Value;

use super::{Form, Raw};

#[cfg(test)]
mod tests;

/// The events that Eileen asks Codex to leave out: each piece of a text, a plan, a patch or an
/// output, which come whole later, and the whole turn's patch after each change.
pub const MUTED: [&str; 9] = [
    "item/agentMessage/delta",
    "item/commandExecution/outputDelta",
    "item/fileChange/outputDelta",
    "item/fileChange/patchUpdated",
    "item/plan/delta",
    "item/reasoning/summaryPartAdded",
    "item/reasoning/summaryTextDelta",
    "item/reasoning/textDelta",
    "turn/diff/updated",
];

kinds! {
    /// What Codex tells.
    Event {
        /// A turn began.
        TurnStarted("turn/started") -> TurnEvent;
        /// A turn ended. Nothing says so a second time.
        TurnEnded("turn/completed") -> TurnEvent;
        /// The model wrote a plan or changed it.
        Plan("turn/plan/updated") -> PlanEvent;
        /// The model began to say something or to use a tool.
        ItemStarted("item/started") -> ItemEvent;
        /// What it said, or that a tool is done. Nothing says so a second time.
        ItemEnded("item/completed") -> ItemEvent;
        /// Something went wrong. It is never the turn's end: `TurnEnded` says that.
        Error("error") -> ErrorEvent;
        /// A hook ran.
        HookRan("hook/completed") -> HookEvent;
        /// How much of the person's plan is used.
        Limits("account/rateLimits/updated") -> LimitsEvent;
        /// How many tokens the thread has used.
        Tokens("thread/tokenUsage/updated") -> TokensEvent;
        /// Something in the person's settings that Codex goes on without.
        Warning("configWarning") -> WarningEvent;
    }
}

/// A turn that began or ended.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnEvent {
    /// The thread.
    pub thread_id: String,
    /// The turn.
    pub turn: Turn,
}

/// A turn: what a person's words, or the home's, make an agent do.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    /// Its id.
    pub id: String,
    /// How it stands.
    pub status: TurnStatus,
    /// Why it failed.
    pub error: Option<TurnError>,
    /// How long it took, in milliseconds.
    pub duration_ms: Option<i64>,
}

/// How a turn stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TurnStatus {
    /// It ended by itself.
    Completed,
    /// Somebody stopped it.
    Interrupted,
    /// It could not go on.
    Failed,
    /// It goes on, or something newer.
    #[serde(other)]
    Other,
}

/// What went wrong in a turn.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnError {
    /// Codex's words, which can be the vendor's.
    pub message: Raw<String>,
    /// More of them.
    pub additional_details: Option<Raw<String>>,
    /// What kind of error it is.
    #[serde(rename = "codexErrorInfo")]
    pub cause: Option<Form<Cause>>,
}

/// The kinds of error that have nothing to do with the task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Cause {
    /// The person's plan is used up, or does not have this.
    UsageLimitExceeded,
    /// The sign-in has ended.
    Unauthorized,
    /// The vendor refused the request, or was not reached.
    HttpConnectionFailed {
        /// The status of its answer, if there was one. 401 is a sign-in that has ended.
        http_status_code: Option<u16>,
    },
}

/// The model's plan, whole each time.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEvent {
    /// The thread.
    pub thread_id: String,
    /// The turn.
    pub turn_id: String,
    /// Its steps, in order.
    pub plan: Vec<PlanStep>,
}

/// A step of a plan.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PlanStep {
    /// What is to be done.
    pub step: Raw<String>,
    /// Whether it is.
    pub status: StepStatus,
}

/// How far a step of a plan is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    /// Not begun.
    Pending,
    /// Begun.
    InProgress,
    /// Done.
    Completed,
    /// Something newer.
    #[serde(other)]
    Other,
}

/// An item that began or ended.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemEvent {
    /// The thread.
    pub thread_id: String,
    /// The turn.
    pub turn_id: String,
    /// The item.
    pub item: Item,
}

/// One thing that the model says or does in a turn. The id of a tool's use is the one that the
/// guard saw before it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Item {
    /// It says something.
    AgentMessage {
        /// The words. There are none yet when it begins.
        text: Raw<String>,
    },
    /// It runs a command.
    CommandExecution {
        /// The item's id.
        id: String,
        /// The command, with the shell that runs it.
        command: Raw<String>,
        /// The folder it runs in.
        cwd: Raw<String>,
        /// How it stands.
        status: ItemStatus,
    },
    /// It changes files by a patch.
    FileChange {
        /// The item's id.
        id: String,
        /// The files.
        changes: Vec<FileChange>,
        /// How it stands.
        status: ItemStatus,
    },
    /// It uses a tool of an MCP server.
    McpToolCall {
        /// The item's id.
        id: String,
        /// The server.
        server: Raw<String>,
        /// The tool, by its name at the server.
        tool: Raw<String>,
        /// What it is called with; null when that is nothing.
        arguments: Raw<Value>,
        /// How it stands.
        status: ItemStatus,
    },
    /// It looks at an image.
    ImageView {
        /// The item's id.
        id: String,
        /// The file.
        path: Raw<String>,
    },
    /// Something that the home is not told: the model's thoughts, what the person said, or a kind
    /// that this version of Eileen does not know.
    #[serde(other)]
    Other,
}

/// How the use of a tool stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemStatus {
    /// It did what it was to do.
    Completed,
    /// It goes on, failed, was refused, or something newer.
    #[serde(other)]
    Other,
}

/// A file that a patch changes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FileChange {
    /// The file.
    pub path: Raw<String>,
}

/// Something went wrong in a turn.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorEvent {
    /// The thread.
    pub thread_id: String,
    /// The turn.
    pub turn_id: String,
    /// What.
    pub error: TurnError,
    /// Whether Codex tries again. Without a network it does so for ever.
    pub will_retry: bool,
}

/// A hook that ran.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookEvent {
    /// The thread.
    pub thread_id: String,
    /// The turn, if it ran in one.
    pub turn_id: Option<String>,
    /// How it went.
    pub run: HookRun,
}

/// How a hook went.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HookRun {
    /// The run's id. That of a hook before a tool's use ends with a colon and the use's id. In
    /// front stands the file that the hook is from.
    pub id: Raw<String>,
    /// When it runs.
    pub event_name: HookMoment,
    /// What came of it.
    pub status: HookStatus,
    /// What it said.
    pub entries: Vec<HookEntry>,
}

/// When a hook runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HookMoment {
    /// Before the model uses a tool.
    PreToolUse,
    /// At another moment.
    #[serde(other)]
    Other,
}

/// What came of a hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HookStatus {
    /// It refused what it was asked about.
    Blocked,
    /// It gave no answer, or one that Codex cannot use.
    Failed,
    /// It let it pass, or something newer.
    #[serde(other)]
    Other,
}

/// Something that a hook said.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct HookEntry {
    /// What it is.
    pub kind: HookEntryKind,
    /// The words.
    pub text: Raw<String>,
}

/// What a hook's words are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HookEntryKind {
    /// Why it refused, for the model.
    Feedback,
    /// Why it failed, in Codex's words.
    Error,
    /// Something else.
    #[serde(other)]
    Other,
}

/// How much of the person's plan is used.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitsEvent {
    /// The limits.
    pub rate_limits: Limits,
}

/// One set of limits. A person can have several.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    /// Which one. The plan's own has none, or `codex`.
    pub limit_id: Option<String>,
    /// A window of it.
    pub primary: Option<LimitWindow>,
    /// Another. Their lengths tell them apart, not their order.
    pub secondary: Option<LimitWindow>,
}

/// How much of a limit is used in a window of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitWindow {
    /// How much, in percent.
    pub used_percent: i64,
    /// How long the window is, in minutes.
    pub window_duration_mins: Option<i64>,
    /// When it begins again, in seconds since 1970.
    pub resets_at: Option<i64>,
}

/// How many tokens a thread has used.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokensEvent {
    /// The thread.
    pub thread_id: String,
    /// The turn.
    pub turn_id: String,
    /// The tokens.
    pub token_usage: TokenUsage,
}

/// The tokens of a thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct TokenUsage {
    /// Those of all its turns, this one's included.
    pub total: Tokens,
}

/// Numbers of tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Tokens {
    /// What the model read, from the cache or not.
    #[serde(rename = "inputTokens")]
    pub input: i64,
    /// What of that came from the cache.
    #[serde(rename = "cachedInputTokens")]
    pub cached_input: i64,
    /// What it wrote.
    #[serde(rename = "outputTokens")]
    pub output: i64,
}

/// Something in the person's settings that Codex goes on without.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WarningEvent {
    /// What.
    pub summary: Raw<String>,
}
