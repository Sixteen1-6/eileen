//! What Codex asks, and what Eileen can say to it.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::{Anything, Form, Id, Object, Out, Raw, Refusal};

#[cfg(test)]
mod tests;

/// JSON-RPC's code for a method that is not there. Codex takes an error for a no, and goes on as
/// after an answer that grants nothing.
const NO_SUCH_METHOD: i64 = -32601;

kinds! {
    /// What Codex asks. Only these kinds can get a yes, and of them only one about a single call
    /// ([`Question::takes_a_yes`]).
    Question {
        /// Whether a command may run.
        Command("item/commandExecution/requestApproval") -> CommandQuestion;
        /// Whether a patch may change files.
        Patch("item/fileChange/requestApproval") -> PatchQuestion;
        /// A question of an MCP server's, or Codex's own about one of its tools.
        Server("mcpServer/elicitation/request") -> ServerQuestion;
    }
}

/// What Eileen says to a question. Codex knows more words, for as long as the session runs, for
/// every command of a kind, for a host. None of them is here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    /// Yes, once.
    Accept,
    /// No.
    Decline,
}

/// The answer about a command or a patch.
#[derive(Serialize)]
struct Decided {
    decision: Decision,
}

/// The answer to an MCP server's question. It has room for what the person filled in, and for how
/// long a yes to a tool holds; without the latter that is once.
#[derive(Serialize)]
struct Acted {
    action: Decision,
}

impl Question {
    /// Whether a yes to this would allow one call that Eileen can name, and nothing more. One that
    /// lets a command reach a host, or takes rights beside its own, says more than that, and one to
    /// a form with something to fill in would leave that out. The driver has to ask itself besides
    /// whether that call may run.
    #[must_use]
    pub const fn takes_a_yes(&self) -> bool {
        match self {
            Self::Command(Some(asked)) => {
                matches!(asked.kind, CommandAsk::Command)
                    && asked.network_approval_context.is_none()
                    && asked.additional_permissions.is_none()
            }
            Self::Patch(Some(asked)) => asked.grant_root.is_none(),
            Self::Server(Some(asked)) => {
                matches!(asked.mode, Mode::Form { about: Some(Form::Known(_)), to_fill_in: false })
            }
            Self::Command(None) | Self::Patch(None) | Self::Server(None) | Self::Unknown(_) => {
                false
            }
        }
    }

    /// The line that answers this question, which Codex asked under `id`. A yes becomes a no where
    /// it would be for more than one call, or for something else than a call. A question that
    /// Eileen does not know or could not read is refused, whatever the decision.
    #[must_use]
    pub fn reply(&self, id: &Id, decision: Decision) -> String {
        let decision = if self.takes_a_yes() { decision } else { Decision::Decline };
        match self {
            Self::Command(Some(_)) | Self::Patch(Some(_)) => {
                Out::Answer { id, result: Decided { decision } }.line()
            }
            Self::Server(Some(_)) => Out::Answer { id, result: Acted { action: decision } }.line(),
            Self::Command(None) | Self::Patch(None) | Self::Server(None) | Self::Unknown(_) => {
                let message = "Eileen does not answer this";
                let error = Refusal { code: NO_SUCH_METHOD, message };
                Out::<()>::Refusal { id, error }.line()
            }
        }
    }
}

/// Whether a command may run: one that wants to leave its sandbox, or that Codex holds for
/// dangerous.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandQuestion {
    /// The thread.
    pub thread_id: String,
    /// The turn.
    pub turn_id: String,
    /// The command's item, which has the id that the guard saw.
    pub item_id: String,
    /// What it is about.
    #[serde(default)]
    pub kind: CommandAsk,
    /// There when it is about another try of a command that its sandbox stopped.
    pub approval_id: Option<Anything>,
    /// There when it is about a host that the command wants to reach.
    pub network_approval_context: Option<Anything>,
    /// There when the command wants more than its sandbox gives.
    pub additional_permissions: Option<Anything>,
}

/// What a question about a command is about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandAsk {
    /// Running it.
    #[default]
    Command,
    /// Something else, such as typing into it.
    #[serde(other)]
    Other,
}

/// Whether a patch may change files.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchQuestion {
    /// The thread.
    pub thread_id: String,
    /// The turn.
    pub turn_id: String,
    /// The patch's item.
    pub item_id: String,
    /// There when a yes would hold for a folder and as long as the session runs.
    pub grant_root: Option<Anything>,
}

/// A question that came through an MCP server.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerQuestion {
    /// The thread.
    pub thread_id: String,
    /// The server.
    pub server_name: Raw<String>,
    /// How the person is to answer it.
    #[serde(flatten)]
    pub mode: Mode,
}

/// How the person is to answer a question that came through an MCP server.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase")]
pub enum Mode {
    /// By filling in a form.
    Form {
        /// The call that it is about, when it is Codex that asks, whether a tool may run. In a
        /// server's own question this place has what the server likes, so Codex's schema does not
        /// say what stands here, and a server can write what Codex does. The driver has to know the
        /// call.
        #[serde(rename = "_meta", default, deserialize_with = "about")]
        about: Option<Form<ToolCall>>,
        /// Whether the form has something to fill in. One about a call has nothing.
        #[serde(rename = "requestedSchema", deserialize_with = "has_fields")]
        to_fill_in: bool,
    },
    /// In another way, such as on a web page.
    #[serde(other)]
    Other,
}

/// What a form is about.
fn about<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Form<ToolCall>>, D::Error> {
    let about = Option::<Form<Object<ToolCall>>>::deserialize(from)?;
    Ok(about.map(|about| match about {
        Form::Known(Object(call)) => Form::Known(call),
        Form::Other(other) => Form::Other(other),
    }))
}

/// Whether the schema of a form names something to fill in.
fn has_fields<'de, D: Deserializer<'de>>(from: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    struct Schema {
        #[serde(default)]
        #[expect(clippy::zero_sized_map_values, reason = "only whether there is one is looked at")]
        properties: BTreeMap<String, Anything>,
    }
    Object::<Schema>::deserialize(from).map(|Object(schema)| !schema.properties.is_empty())
}

/// A call of an MCP tool that a question is about. It does not say the call's id.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ToolCall {
    /// What makes a question one about a call.
    #[serde(rename = "codex_approval_kind")]
    mark: ToolCallMark,
    /// The tool, by its name at the server.
    pub tool_name: Raw<String>,
    /// What it is called with; null when that is nothing.
    #[serde(default)]
    pub tool_params: Raw<Value>,
}

/// The mark of a question about a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
enum ToolCallMark {
    #[serde(rename = "mcp_tool_call")]
    McpToolCall,
}
