//! The `eileen-desktop` command line. `call` asks one tool once and prints what a model would read of
//! it. With no subcommand the program serves the `desktop` toolset over MCP on stdio, and `doctor` is
//! what `eileen doctor desktop` runs. Those two say that WP5 has not built them yet.

use std::fmt;
use std::io::{self, Write as _};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use eileen_contracts::core_io::Content;
use eileen_contracts::ids::{ConnectorId, ToolName, Untrusted};
use eileen_contracts::jobs::CallOrigin;
use eileen_rt::runtime::{self, DEFAULT_MAX_BLOCKING_THREADS};
use serde_json::Value;

use crate::backend;
use crate::server::{Call, Server, Setup};
use crate::specs::{CONNECTOR, specs};

/// Why a command of this crate failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CliError {
    /// The command exists, and WP5 has not built it yet, or not for this system.
    #[error("`{command}` is not built yet (WP5 builds it)")]
    NotBuilt {
        /// The command as the user typed it, without its arguments.
        command: &'static str,
    },
    /// There is no such tool.
    #[error("there is no tool `{name}`. The tools are {tools}")]
    NoTool {
        /// The name that was asked for.
        name: String,
        /// The names that there are.
        tools: String,
    },
    /// The tool's arguments are no JSON.
    #[error("the arguments are not JSON: {reason}")]
    Arguments {
        /// What is wrong with them.
        reason: String,
    },
    /// The tool answered that it could not do it. These are the words that a model would read.
    #[error("{0}")]
    Tool(String),
    /// Something that every call needs failed.
    #[error("eileen-desktop cannot start: {reason}")]
    Start {
        /// What went wrong.
        reason: String,
    },
    /// The answer could not be printed.
    #[error("the answer could not be printed: {reason}")]
    Print {
        /// What went wrong.
        reason: String,
    },
}

/// `eileen-desktop [doctor | call ...]`.
#[derive(Debug, Clone, PartialEq, Eq, Parser)]
#[command(name = "eileen-desktop", version, about = "Eileen's desktop control sidecar")]
pub struct DesktopCli {
    /// What to do instead of serving the desktop tools.
    #[command(subcommand)]
    pub command: Option<DesktopCommand>,
}

/// The subcommands of `eileen-desktop`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum DesktopCommand {
    /// Check desktop control on this computer.
    Doctor,
    /// Call one tool once and print what a model would read of its answer.
    ///
    /// The call counts as a program's and not as the user's own. What needs the user's yes says so
    /// and does nothing. So does what would get in their way, such as a window that comes forward
    /// while they type: `sleep 3;` in front of the command is time to leave the keyboard alone.
    Call {
        /// The tool, for example `desktop_state`.
        tool: String,
        /// Its arguments as a JSON object, for example `{"detail":"full"}`.
        #[arg(default_value = "{}")]
        args: String,
    },
}

/// Runs `eileen-desktop`.
///
/// # Errors
///
/// [`CliError`], which says why the command came to nothing.
pub fn run(cli: DesktopCli) -> Result<(), CliError> {
    let not_built = |command| Err(CliError::NotBuilt { command });
    let answer = match cli.command {
        None => not_built("eileen-desktop"),
        Some(DesktopCommand::Doctor) => not_built("eileen-desktop doctor"),
        Some(DesktopCommand::Call { tool, args }) => call(&tool, &args),
    }?;
    writeln!(io::stdout().lock(), "{answer}")
        .map_err(|error| CliError::Print { reason: error.to_string() })
}

/// What a model would read of a tool's answer on this computer.
fn call(tool: &str, args: &str) -> Result<String, CliError> {
    let tool = named(tool)?;
    let args = serde_json::from_str(args)
        .map_err(|error| CliError::Arguments { reason: error.to_string() })?;
    let mut first = [0; 4];
    getrandom::fill(&mut first).map_err(cannot_start)?;
    let setup = backend::setup(u32::from_ne_bytes(first))
        .ok_or(CliError::NotBuilt { command: "eileen-desktop call" })?
        .map_err(cannot_start)?;
    backend::run(|| ask(setup, tool, args)).map_err(cannot_start)?
}

/// The tool of this name.
fn named(name: &str) -> Result<ToolName, CliError> {
    let connector = ConnectorId::new(CONNECTOR).map_err(cannot_start)?;
    let tools: Vec<_> =
        specs(&connector).map_err(cannot_start)?.into_iter().map(|spec| spec.name).collect();
    let list = || tools.iter().map(ToolName::as_str).collect::<Vec<_>>().join(", ");
    let tool = tools.iter().find(|tool| tool.as_str() == name);
    tool.cloned().ok_or_else(|| CliError::NoTool { name: name.to_owned(), tools: list() })
}

/// Asks a server that works with `setup` once.
fn ask(setup: Setup, tool: ToolName, args: Value) -> Result<String, CliError> {
    let server = Server::new(setup).map_err(cannot_start)?;
    let runtime =
        runtime::build("desktop", Some(1), DEFAULT_MAX_BLOCKING_THREADS).map_err(cannot_start)?;
    let args = Untrusted::new(args);
    let answer =
        runtime.block_on(server.call(Call { caller: CallOrigin::Session, tool, args, yes: None }));
    // An app that hangs can still keep a thread waiting, and nobody waits for that one.
    runtime.shutdown_background();
    let texts = answer.result.content.iter().filter_map(|content| match content {
        Content::Text(text) => Some(text.get().trim_end()),
        Content::Image { .. } => None,
    });
    let text = texts.collect::<Vec<_>>().join("\n");
    if answer.result.is_error { Err(CliError::Tool(text)) } else { Ok(text) }
}

fn cannot_start(error: impl fmt::Display) -> CliError {
    CliError::Start { reason: error.to_string() }
}

/// The `eileen-desktop` binary: parses its command line, runs it, and reports a failure on
/// standard error. Returns the process's exit code, so no destructor or log flush is skipped.
#[must_use]
pub fn main() -> ExitCode {
    match DesktopCli::try_parse() {
        Ok(cli) => match run(cli) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => failure(&error),
        },
        Err(error) => usage_exit(&error),
    }
}

/// Prints clap's help, version or usage error and returns its exit code: 0 for help and
/// version, 2 for a usage error.
fn usage_exit(error: &clap::Error) -> ExitCode {
    let printed = error.print();
    if error.use_stderr() || printed.is_err() { ExitCode::from(2) } else { ExitCode::SUCCESS }
}

/// Reports a failed command on standard error and returns exit code 1.
fn failure(error: &impl fmt::Display) -> ExitCode {
    match writeln!(io::stderr().lock(), "Error: {error}") {
        Ok(()) | Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use clap::Parser as _;
    use eileen_contracts::desktop::{Rect, Selector, WindowInfo};
    use eileen_contracts::ids::Untrusted;
    use eileen_platform::{
        Deadline, FakeGrounding, FakeInput, FakeSystemVolume, FakeWindow, FakeWindowControl,
        PlatformError, VolumeState,
    };
    use serde_json::{Value, json};

    use super::{CliError, DesktopCli, DesktopCommand, ask, named, run};
    use crate::backend::{setup, with};

    const FRAME: Rect = Rect { x: 0, y: 25, w: 800, h: 600 };

    fn parsed(line: &str) -> DesktopCli {
        DesktopCli::try_parse_from(line.split(' ')).unwrap()
    }

    /// What comes of a call on a desktop where one window is open and in front, on a computer that is
    /// muted and that the user has not touched for this many milliseconds.
    fn called_after(idle_ms: u32, tool: &str, args: Value) -> Result<String, CliError> {
        let window = WindowInfo {
            hwnd: 12,
            pid: 340,
            process: "Notes".to_owned(),
            exe_version: None,
            title: Untrusted::new("Shopping".to_owned()),
            class: String::new(),
            monitor_ordinal: None,
            frame_rect: FRAME,
            z_order: 0,
            is_minimized: false,
            is_cloaked: false,
            is_foreground: true,
            is_eileen: false,
            is_private: false,
            url_host: None,
        };
        let (desktop, control) = (FakeGrounding::default(), FakeWindowControl::default());
        desktop.windows.lock().unwrap().push(window);
        control.windows.lock().unwrap().insert(12, FakeWindow::new(FRAME));
        let volume = FakeSystemVolume::new(VolumeState { percent: 40, muted: true });
        let input = FakeInput { idle_ms: idle_ms.into(), ..FakeInput::default() };
        let (desktop, control) = (Arc::new(desktop), Arc::new(control));
        let setup = with(desktop, control, Arc::new(volume), Arc::new(input), 7);
        ask(setup, named(tool)?, args)
    }

    fn called(tool: &str, args: Value) -> Result<String, CliError> {
        called_after(60_000, tool, args)
    }

    #[test]
    fn a_call_prints_what_a_model_would_read() {
        let told = called("desktop_windows", json!({})).unwrap();
        assert!(told.contains("hwnd 12") && told.contains("\"Shopping\""), "{told}");
        // The part of a backend that is not built yet says so.
        let tree = called("desktop_tree", json!({ "hwnd": 12 })).unwrap_err();
        assert_eq!(tree, CliError::Tool("what is in a window is not available here".to_owned()));
    }

    #[test]
    fn a_call_changes_a_window_and_the_volume() {
        let away = called("desktop_window", json!({ "hwnd": 12, "action": "minimize" }));
        assert_eq!(away, Ok("hwnd 12 is minimized.".to_owned()));
        let quieter = called("desktop_volume", json!({ "action": { "set": { "pct": 30 } } }));
        let told = "The volume is at 30 percent, and it is muted.";
        assert_eq!(quieter, Ok(told.to_owned()));
    }

    /// Any program can start this one, so nobody knows that the user did.
    #[test]
    fn a_call_is_not_the_users_own() {
        let refused =
            |idle_ms, tool, args| called_after(idle_ms, tool, args).unwrap_err().to_string();
        let away = json!({ "hwnd": 12, "action": "minimize" });
        let busy = refused(300, "desktop_window", away);
        assert!(busy.starts_with("the user is at the keyboard or the mouse"), "{busy}");
        let close = json!({ "hwnd": 12, "action": "close" });
        let asks = refused(60_000, "desktop_window", close);
        assert!(asks.contains("the user has to say yes first, so nothing was done"), "{asks}");
        let sounds = refused(60_000, "desktop_volume", json!({ "action": { "mute": false } }));
        assert!(sounds.contains("only the user has it sound again"), "{sounds}");
    }

    #[test]
    fn a_wrong_call_says_what_is_wrong() {
        let wrong = |line| run(parsed(line)).unwrap_err().to_string();
        let no_tool = wrong("eileen-desktop call desktop_click");
        assert!(
            no_tool.starts_with("there is no tool `desktop_click`. The tools are"),
            "{no_tool}"
        );
        assert!(no_tool.contains("desktop_state, desktop_windows"), "{no_tool}");
        let no_json = wrong("eileen-desktop call desktop_state detail=full");
        assert!(no_json.starts_with("the arguments are not JSON: "), "{no_json}");
        let args = called("desktop_state", json!({ "detail": "all" })).unwrap_err().to_string();
        assert!(args.starts_with("the arguments do not fit the tool: "), "{args}");
    }

    #[test]
    fn a_call_needs_no_arguments() {
        for (line, args) in [("call desktop_volume", "{}"), ("call desktop_volume []", "[]")] {
            let (tool, args) = ("desktop_volume".to_owned(), args.to_owned());
            let call = DesktopCommand::Call { tool, args };
            assert_eq!(parsed(&format!("eileen-desktop {line}")).command, Some(call), "{line}");
        }
    }

    #[test]
    fn what_is_not_built_says_so() {
        for command in ["eileen-desktop", "eileen-desktop doctor"] {
            assert_eq!(run(parsed(command)), Err(CliError::NotBuilt { command }));
        }
        if cfg!(target_os = "linux") {
            // The call itself would read the desktop of whoever runs the tests.
            let Some(Ok(setup)) = setup(7) else { panic!("no server for Linux") };
            // Nor does it ask a desktop for this, which says whose part looks into a window.
            let nothing: Selector = serde_json::from_value(json!({ "process": "" })).unwrap();
            let refused = setup.automation.find(12, &nothing, Deadline::UIA).unwrap_err();
            assert_eq!(
                refused,
                PlatformError::Unavailable { what: "searching a window for a control" }
            );
            return;
        }
        let call = run(parsed("eileen-desktop call desktop_state"));
        let is_mac = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        assert_eq!(call == Err(CliError::NotBuilt { command: "eileen-desktop call" }), !is_mac);
    }
}
