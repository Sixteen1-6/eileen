//! `eileen mesh` (BUILD.md sections 3.5 and 6.13): agents on a person's other computers. WP12 owns
//! this module, and a form it has not built yet says so.
//!
//! A pairing code is never an argument. A shell keeps what was typed and any program may read
//! another's arguments, so `pair` shows the code and `join` asks for it in the terminal, and takes
//! nothing but a `HOST:PORT` on the command line.

pub mod agent;
pub mod hub;
mod question;
pub mod starter;

use clap::Subcommand;

/// Why a form of `eileen mesh` failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MeshError {
    /// The command exists, and WP12 has not built it yet.
    #[error("`{command}` is not built yet (WP12 builds it)")]
    NotBuilt {
        /// The command as the user typed it, without its arguments.
        command: &'static str,
    },
}

/// The forms of `eileen mesh`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum MeshCommand {
    /// Run this computer's node, so that your other computers can start agents here.
    Serve,
    /// Show a one-use code, and pair the computer it is typed into.
    Pair,
    /// Pair with the computer that shows a code. Asks for the code.
    Join {
        /// Where that computer is reached, as `HOST:PORT`, when the code does not say.
        #[arg(value_name = "HOST:PORT", value_parser = place)]
        place: Option<String>,
    },
    /// The computers paired with this one.
    List,
    /// Forget a paired computer.
    Forget {
        /// Its name, as `eileen mesh list` shows it.
        name: String,
    },
    /// Give an agent Mesh's tools, as an MCP server over standard input and output.
    Mcp,
}

/// A `HOST:PORT` as it was typed. A pairing code is none.
fn place(typed: &str) -> Result<String, &'static str> {
    let port = typed.rsplit_once(':').filter(|(host, _)| !host.is_empty());
    match port.map(|(_, port)| port.parse::<u16>()) {
        Some(Ok(1..)) => Ok(typed.to_owned()),
        Some(Ok(0) | Err(_)) | None => {
            Err("give HOST:PORT, and type a pairing code only when you are asked for it")
        }
    }
}

/// Runs `eileen mesh <command>`.
///
/// # Errors
///
/// [`MeshError::NotBuilt`] for a form WP12 has not built yet, which is each of them.
pub const fn run(command: &MeshCommand) -> Result<(), MeshError> {
    let command = match command {
        MeshCommand::Serve => "eileen mesh serve",
        MeshCommand::Pair => "eileen mesh pair",
        MeshCommand::Join { place: _ } => "eileen mesh join",
        MeshCommand::List => "eileen mesh list",
        MeshCommand::Forget { name: _ } => "eileen mesh forget",
        MeshCommand::Mcp => "eileen mesh mcp",
    };
    Err(MeshError::NotBuilt { command })
}
