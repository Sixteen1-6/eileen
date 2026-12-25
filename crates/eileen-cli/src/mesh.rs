//! `eileen mesh` (BUILD.md sections 3.5 and 6.13): agents on a person's other computers. WP12 owns
//! this module.
//!
//! A pairing code is never an argument. A shell keeps what was typed and any program may read
//! another's arguments, so `pair` shows the code and `join` asks for it in the terminal, and takes
//! nothing but a `HOST:PORT` on the command line.

pub mod agent;
mod client;
pub mod door;
pub mod folder;
pub mod hub;
pub mod paired;
pub mod pairing;
mod question;
pub mod serve;
pub mod starter;
pub mod talk;

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use clap::{Args, Subcommand};
use eileen_mesh::conn::End;
use eileen_mesh::roster::RosterError;
use eileen_mesh::serve::NodeError;
use eileen_runtime::cli::CliError;

/// Eileen's release, which other computers show to people.
const RELEASE: &str = env!("CARGO_PKG_VERSION");
/// Where other computers reach this one unless a person says otherwise: at each of its addresses.
/// Nobody has registered the port.
const USUAL: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 46370);

/// Why a form of `eileen mesh` failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MeshError {
    /// What any command of Eileen's that runs something can fail with.
    #[error(transparent)]
    Eileen(CliError),
    /// The pipe of this computer's person is taken. On Windows there is one for all that Eileen
    /// runs (`starter::owner_pipe`).
    #[error(
        "Eileen runs on this computer already. On Windows `eileen run` and `eileen mesh serve` \
         cannot run at the same time yet, so end the other one first."
    )]
    EileenRuns,
    /// Something with a file, the terminal or the network.
    #[error("Eileen could not {doing} ({why}).")]
    Cannot {
        /// What it could not do.
        doing: &'static str,
        /// What the OS said.
        why: io::ErrorKind,
    },
    /// What is kept about this computer cannot be used or changed so.
    #[error("Mesh cannot go on: {0}.{more}", more = more(*.0))]
    Roster(#[from] RosterError),
    /// Another program holds the folder.
    #[error(
        "Another `eileen mesh` command runs on this computer, most likely `eileen mesh serve`. \
         End it first, and start it again afterwards."
    )]
    Busy,
    /// The command asks something only a person may answer.
    #[error("`{0}` asks a question that only a person can answer. Run it in a terminal.")]
    NobodyThere(&'static str),
    /// No computer came with the code in time.
    #[error("No computer came with the code in time. Run the command again for a new one.")]
    NobodyCame,
    /// The two computers did not pair.
    #[error("{said}")]
    NotPaired {
        /// How it ended.
        end: End,
        /// What that means at this computer, and what to do about it.
        said: String,
    },
    /// They did, and this one could not store it.
    #[error(
        "You both said yes, but Eileen could not write its Mesh file ({0}). See with `eileen mesh \
         list` whether the other computer is there. If it is not, put that right and pair the two \
         once more."
    )]
    NotKept(io::ErrorKind),
    /// Another program listens on the port where a computer is to pair.
    #[error(
        "Another program on this computer uses port {0} already. Choose another one with \
         `--listen ADDRESS:PORT`."
    )]
    PortTaken(u16),
    /// Another program listens on the port where computers that are paired already are to come.
    #[error(
        "Another program on this computer uses port {0} already. End that program. Or choose \
         another port with `--listen ADDRESS:PORT` in both `eileen mesh pair` and `eileen mesh \
         serve`, and pair your other computers once more, since each keeps the address at which it \
         paired."
    )]
    TheirPortTaken(u16),
    /// This computer cannot give orders yet.
    #[error(
        "Your Claude cannot start agents from this system yet, so this computer can only join \
         another. Run `eileen mesh pair` on the other one."
    )]
    OnlyJoins,
    /// There is nobody to serve.
    #[error(
        "No computer is paired with this one yet. Run `eileen mesh pair` on the computer where \
         you work, and on the other one the command that it shows."
    )]
    Alone,
    /// No paired computer has the name.
    #[error("No paired computer is called {0:?}. `eileen mesh list` shows them.")]
    Unknown(String),
    /// More than one has it.
    #[error("Several computers are called {0:?}. Give the fingerprint of the one you mean.")]
    Several(String),
    /// A later Eileen paired it in a way of its own.
    #[error("A newer Eileen paired {0:?}. Update this one first.")]
    NoKey(String),
}

impl From<CliError> for MeshError {
    fn from(error: CliError) -> Self {
        if error == CliError::AlreadyRuns { Self::EileenRuns } else { Self::Eileen(error) }
    }
}

impl From<NodeError> for MeshError {
    fn from(error: NodeError) -> Self {
        match error {
            NodeError::NoRandom(error) => cannot("draw a key")(error),
            NodeError::Roster(error) => Self::Roster(error),
            NodeError::NotKept(error) => Self::NotKept(error.kind()),
            NodeError::NotPaired(end) => {
                Self::NotPaired { end, said: format!("The computers were not paired: {end}.") }
            }
        }
    }
}

/// Writing who is paired.
const KEEP: &str = "write its Mesh file";

/// What a person can do about it, where the error's own words do not say.
const fn more(error: RosterError) -> &'static str {
    match error {
        RosterError::Full => " `eileen mesh forget` does that.",
        RosterError::Damaged(_) => {
            " The file is `mesh/roster.json` in Eileen's data folder. If you move it away, this \
             computer begins anew, and every pairing has to be made again."
        }
        RosterError::Later(_)
        | RosterError::Itself
        | RosterError::Unknown
        | RosterError::NoPlace
        | RosterError::WrongMachine => "",
    }
}

/// The error of something that could not be done, without a path, which can name the person.
fn cannot(doing: &'static str) -> impl Fn(io::Error) -> MeshError {
    move |error| MeshError::Cannot { doing, why: error.kind() }
}

/// Where this computer listens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Args)]
pub struct Listen {
    /// The address and port where your other computers reach this one. Give one address to be
    /// reached on that network only.
    #[arg(long, value_name = "ADDRESS:PORT", default_value_t = USUAL, value_parser = listens)]
    listen: SocketAddr,
}

/// An `ADDRESS:PORT` of this computer, as it was typed.
fn listens(typed: &str) -> Result<SocketAddr, &'static str> {
    let at = typed.parse().ok().filter(|at: &SocketAddr| at.port() != 0);
    at.ok_or("give ADDRESS:PORT, such as 192.0.2.7:46370, or 0.0.0.0:46370 for every address")
}

/// The forms of `eileen mesh`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum MeshCommand {
    /// Run this computer's node: the agents your other computer starts here, and the tools for
    /// your own Claude to start agents there.
    Serve(Listen),
    /// Show a one-use code, and pair the computer it is typed into. That one runs agents for this
    /// one from then on.
    Pair(Listen),
    /// Pair with the computer that shows a code. Asks for the code.
    Join {
        /// Where that computer is reached, as `HOST:PORT`. Asked for when it is left out.
        #[arg(value_name = "HOST:PORT", value_parser = place)]
        place: Option<String>,
    },
    /// The computers paired with this one.
    List,
    /// Forget a paired computer.
    Forget {
        /// Its name or its fingerprint, as `eileen mesh list` shows them.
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
/// Why it failed, for a person to read.
pub fn run(command: MeshCommand) -> Result<(), MeshError> {
    match command {
        MeshCommand::Serve(Listen { listen }) => serve::serve(listen),
        MeshCommand::Pair(Listen { listen }) => pairing::pair(listen),
        MeshCommand::Join { place } => pairing::join(place),
        MeshCommand::List => paired::list(),
        MeshCommand::Forget { name } => paired::forget(&name),
        MeshCommand::Mcp => client::mcp(),
    }
}
