//! The MCP server the claude CLI starts as `eileen` (BUILD.md section 3.3.9): one shim per
//! session, which says hello on the dispatcher's pipe with its role and token and forwards every
//! call, so Claude sees `mcp__eileen__<tool>`. A lib whose [`main`] is the `eileen-shim` binary.
//!
//! # Owns
//!
//! - The process: its arguments and variables (`options`), stdin and stdout, and the one task
//!   that tells the bridge of each line, pipe event and deadline (`session`).
//! - Its end of the dispatcher's pipe (`pipe`): the check of who serves it, the hello, and
//!   connecting again; for a session the user started, also the file that says which Eileen runs
//!   (`session_file`, which lists what that protects and what not).
//! - Still to come: the `--notify <kind>` mode that posts to the loopback endpoint and always
//!   exits 0.
//!
//! # Does not own
//!
//! - MCP, what is answered without a pipe and which line goes where (`eileen-mcp`'s `bridge`),
//!   the dispatcher and caller verification (`eileen-runtime`), or the tools.
//!
//! # Invariants
//!
//! - Nothing is written to a pipe, the token least of all, before the OS says that the core's
//!   process serves it, running `eileen` from this shim's own folder, whatever a session file
//!   says (`pipe::tests::a_server_that_is_not_the_core_or_cannot_be_checked_is_told_nothing`,
//!   `it::core::the_shim_tells_a_server_that_is_not_the_core_nothing`,
//!   `it::core::a_session_file_that_names_another_process_gets_it_no_token`).
//! - A session the user started gets its tools each time Eileen starts, without starting again
//!   itself (`it::core::a_session_the_user_started_finds_eileen_each_time_it_starts`).
//! - It answers `initialize` within 100 ms once it is up, with or without a core
//!   (`it::process::the_binary_answers_initialize_within_100_ms`).
//! - Neither end can fill or hold this process: calls stop being read while the dispatcher does
//!   not read, and after 30 s of that it counts as gone
//!   (`pipe::tests::a_dispatcher_that_stops_reading_leaves_no_room_until_it_reads`,
//!   `pipe::tests::a_dispatcher_that_takes_nothing_for_30_s_is_left`).
//! - A shim started inside a worker's Job Object with the session token is refused (WP2
//!   acceptance 4). The dispatcher decides that by what the OS says of the shim's place
//!   (`it::core::the_os_says_that_the_same_shim_stands_in_a_job_when_eileen_started_it`), so the
//!   tests are its own, in `eileen-runtime`:
//!   `dispatch::tests::every_role_is_admitted_only_from_its_own_place` on every OS, and with real
//!   processes at the real pipes `cli::run::servers::tests::callers` on macOS and
//!   `eileen-shell-linux`'s `it::run_callers` on Linux. No test does that on Windows.
//!
//! # Boundaries
//!
//! - Started by the claude CLI from the generated `--mcp-config`, and with `--role session --file
//!   <path>` by the plugin's `.mcp.json` and in the place of `eileen mesh mcp`.
//! - May depend on `eileen-mcp`, `eileen-rt`, `eileen-contracts`, `eileen-stdx`, `eileen-trace`
//!   and, for its `ipc` and `qos` modules only, `eileen-supervisor`, which also starts it in tests.
//! - Must not depend on `eileen-core` or `eileen-runtime`, which it reaches only over the
//!   dispatcher's pipe, or on rmcp except through `eileen-mcp`, nor know vendor CLI flags
//!   (section 3.1); nor on a `-win` or `-linux` crate (check 15).
//! - Wire types: MCP's JSON-RPC on stdio; `tools::ShimLine` and `DispatcherLine` on the pipe;
//!   `tools::SessionFile`, which it only reads.
//!
//! # Testing
//!
//! - Fast command: `cargo xtask test -p eileen-shim`.
//! - Layers: unit tests of the pipe and the session over in-memory streams on paused time, and
//!   the binary end to end, on Windows, Linux and macOS against a real pipe (`it::core`).
//! - A bug here starts as a session whose `system/init` lists `eileen` as failed, or whose
//!   calls all answer that Eileen is not running.
//!
//! # Traps
//!
//! - The CLI reads only stdout for the protocol; anything else written there breaks the session.
//! - A read of stdin cannot be ended, so the runtime is left behind at the end, not joined.
//! - On Windows, a clock set back by more than the core has run makes the core look newer than
//!   its own pipe, so every shim refuses it until the clock catches up.
//!
//! # Logs and tracing
//!
//! - To stderr, which the CLI keeps in its own log: each welcome, and each new reason for having
//!   no pipe, once while it lasts. The token is redacted, a session file's too
//!   (`it::core::the_log_stays_calm_with_no_eileen_and_never_has_the_file_s_token`).
//!
//! # Do not change without a decision record
//!
//! - The hello's fields, the token rules and the server check (section 2.12).

#![forbid(unsafe_code)]

use std::env;
use std::io::{self, Read, Write};
use std::num::NonZeroUsize;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use eileen_mcp::bridge::{self, Bridge};
use eileen_mcp::dispatch::Lines;
use eileen_mcp::handshake;
use eileen_rt::channel::{Receiver, Sender, bounded};
use eileen_rt::task::spawn_blocking;
use eileen_supervisor::qos::opt_out_of_ecoqos;
use eileen_trace::{Console, ProcessKind, TraceConfig, names};
use tokio::runtime::Handle;
use tokio::time::timeout;

use crate::options::Options;
use crate::pipe::{Ends, Known, Limits, OsPipes, Pipe};

mod options;
mod pipe;
mod session;
mod session_file;

/// The `eileen-shim` process: reads its arguments, then serves the CLI on stdin and stdout
/// until it closes them.
#[must_use]
pub fn main() -> ExitCode {
    let started = Options::read(env::args_os().skip(1), |name| env::var(name).ok())
        .map_err(|error| error.to_string())
        .and_then(|options| serve(options).map_err(|error| error.to_string()));
    match started {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // The CLI keeps a server's stderr in its own log. Nothing else can be told.
            let _unheard = writeln!(io::stderr(), "eileen-shim: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Runs the session. The log goes to stderr: stdout is the protocol's.
fn serve(options: Options) -> io::Result<()> {
    let config = TraceConfig {
        console: Console::Always,
        console_filter: "info".to_owned(),
        ..TraceConfig::new(None)
    };
    let trace = eileen_trace::init(ProcessKind::Shim, &config).map_err(io::Error::other)?;
    if let Err(error) = opt_out_of_ecoqos() {
        tracing::warn!(name: names::QOS_REFUSED, error = %error);
    }
    let redactor = trace.redactor();
    let bridge = Bridge::new(bridge::Limits::default());
    let (core, secret, bridge) = match options {
        Options::Given(core) => {
            let secret = redactor.add_literal(core.hello.token.expose());
            (Known::Given(core), Some(secret), bridge)
        }
        Options::SessionFile(path) => {
            let core = Known::File { path, redactor: Arc::clone(redactor) };
            (core, None, bridge.instructed(handshake::USER_SESSION))
        }
    };
    // One thread each for stdin, stdout and the one look at the OS at a time (the session file,
    // the pipe's server), and one to spare.
    let runtime = eileen_rt::runtime::build("eileen-shim", Some(1), 4)?;
    runtime.block_on(async {
        let (lines, taken) = bounded("shim.lines", QUEUED);
        let (replies, given) = bounded("shim.replies", QUEUED);
        let _reading = spawn_blocking("shim.stdin", move || read_lines(io::stdin().lock(), &lines));
        let writing =
            spawn_blocking("shim.stdout", move || write_lines(given, &mut io::stdout().lock()));
        let pipe = Pipe::new(Ends { core, connect: Box::new(OsPipes), limits: Limits::default() });
        session::run(bridge, pipe, taken, replies).await;
        // Every reply is out before the process ends, unless the client does not read them.
        if timeout(LAST_REPLIES_WITHIN, writing).await.is_err() {
            tracing::warn!("the client left its last replies unread");
        }
    });
    // A read of stdin cannot be ended from here, and when stdout closed first one still waits.
    runtime.shutdown_background();
    drop(secret);
    Ok(())
}

/// How long the last replies may take to write once the session is over.
const LAST_REPLIES_WITHIN: Duration = Duration::from_secs(5);

/// How many lines each way may wait between a blocking thread and the session.
const QUEUED: NonZeroUsize = NonZeroUsize::new(16).expect("16 is not zero");

/// Passes on each line the client writes until `input` ends, without blank ones. A line that is
/// not UTF-8 is read lossily (bad bytes become U+FFFD), so it is still answered, with a parse
/// error when it is then not JSON, instead of ending the session. One longer than any the
/// dispatcher takes ends it, since no reply could name it.
fn read_lines(mut input: impl Read, lines: &Sender<String>) {
    let runtime = Handle::current();
    let (mut cut, mut chunk) = (Lines::default(), vec![0; 16 * 1024]);
    cut.admit();
    loop {
        loop {
            match cut.next_line() {
                Ok(Some(line)) => {
                    let line = String::from_utf8_lossy(&line);
                    let line = line.trim();
                    if !line.is_empty() && runtime.block_on(lines.send(line.to_owned())).is_err() {
                        return;
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    tracing::warn!(%error, "the client's line was not read and the session ends");
                    return;
                }
            }
        }
        match input.read(&mut chunk) {
            Ok(0) => return,
            Ok(read) => cut.push(chunk.get(..read).unwrap_or_default()),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

/// Writes each reply as one line until there are no more or the client stops reading.
fn write_lines(mut replies: Receiver<String>, output: &mut impl Write) {
    let runtime = Handle::current();
    while let Some(reply) = runtime.block_on(replies.recv()) {
        if writeln!(output, "{reply}").and_then(|()| output.flush()).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
