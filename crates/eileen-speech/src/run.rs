//! The speech process as the core starts it: it reads what it was given, connects to the core,
//! and serves that one connection until it ends.
//!
//! It ends when the core closes the connection: the core sees the process go and decides whether
//! another starts (BUILD.md section 6.6). Closing one itself to make another, around a reload of
//! the models, comes with them.

use std::path::Path;
use std::{env, io};

use eileen_contracts::ids::TurnId;
use eileen_stdx::clock::Clock as _;
use eileen_trace::{Console, ProcessKind, TraceConfig, TraceError};

use crate::connect::{Core, NoCore, NotStarted, OsPipe, connect};
use crate::listen::MintTurn;
use crate::pipe::{PipeError, serve};
use crate::stub::{Script, Stub};

/// Why the speech process ended, other than the core closing its connection.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RunError {
    #[error("{0}")]
    NotStarted(#[from] NotStarted),
    #[error("the stub's file could not be read: {0}")]
    Stub(io::Error),
    #[error("the log could not start: {0}")]
    Trace(#[from] TraceError),
    #[error("the OS gave no random bytes")]
    Random,
    #[error("the process could not start its threads: {0}")]
    Runtime(io::Error),
    #[error("{0}")]
    NoCore(#[from] NoCore),
    #[error("{0}")]
    Pipe(#[from] PipeError),
}

/// Runs the speech process on the pipe `pipe` with the script `stub` for its models, until the
/// core closes the connection.
pub(crate) fn run(pipe: String, stub: &Path) -> Result<(), RunError> {
    let core = Core::read(|name| env::var(name).ok())?;
    let script = Script::load(stub).map_err(RunError::Stub)?;
    let turns = Turns::new()?;
    // The core's supervisor takes what a child says on stderr into the core's own log.
    let config = TraceConfig {
        console: Console::Always,
        console_filter: "info".to_owned(),
        ..TraceConfig::new(None)
    };
    let trace = eileen_trace::init(ProcessKind::Speech, &config)?;
    let secret = trace.redactor().add_literal(core.token.expose());
    // Nothing here waits on a blocking thread but the question about the pipe's server.
    let runtime =
        eileen_rt::runtime::build("eileen-spch", Some(1), 1).map_err(RunError::Runtime)?;
    let ended = runtime.block_on(async {
        let (from_core, to_core) = tokio::io::split(connect(&OsPipe(pipe), &core).await?);
        tracing::info!("connected to the core");
        Ok(serve(from_core, to_core, &core.token, &mut Stub::new(script, turns)).await?)
    });
    // That question can still be waiting for a file system that does not answer.
    runtime.shutdown_background();
    drop(secret);
    ended
}

/// Mints turn IDs: the time, and a number that starts at random and goes up by one, so no two of
/// a process are the same and two processes' do not meet.
struct Turns(u128);

impl Turns {
    fn new() -> Result<Self, RunError> {
        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(|_| RunError::Random)?;
        Ok(Self(u128::from_le_bytes(random)))
    }
}

impl MintTurn for Turns {
    fn mint(&mut self) -> TurnId {
        self.0 = self.0.wrapping_add(1);
        let now = eileen_stdx::clock::system().wall().0;
        TurnId::from_parts(u64::try_from(now / 1_000).unwrap_or_default(), self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{MintTurn as _, Turns};

    #[test]
    fn turn_ids_are_new_each_time_and_sort_by_their_time() {
        let mut turns = Turns(u128::MAX);
        let ids = [turns.mint(), turns.mint(), turns.mint()];
        assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2], "{ids:?}");
        assert!(ids.iter().all(|id| id.ulid().timestamp_ms() > 1_700_000_000_000), "{ids:?}");
        assert_ne!(Turns::new().unwrap().mint(), Turns::new().unwrap().mint());
    }
}
