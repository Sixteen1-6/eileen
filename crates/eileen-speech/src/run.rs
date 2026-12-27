//! The speech process as the core starts it: it reads what it was given, loads its engines, or the
//! stub's stand-ins with `--stub`, connects to the core, and serves that one connection until it
//! ends.
//!
//! It ends when the core closes the connection: the core sees the process go and decides whether
//! another starts (BUILD.md section 6.6). Closing one itself to make another, around a reload of
//! the models, comes with them. However the connection ends, the engines' threads are stopped and
//! waited for before the process returns ([`engines::ended`]), and so are those of a start that
//! gives up ([`NotLoaded::given_up`]). The runtime that waits for them is built before any
//! engine's thread starts, so that a runtime that cannot be built leaves none behind.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::{env, io};

use eileen_contracts::ids::TurnId;
use eileen_contracts::speech::{EXIT_LIBRARY_MISSING, EXIT_MODELS_MISSING};
use eileen_stdx::clock::Clock;
use eileen_trace::{Console, ProcessKind, TraceConfig, TraceError};
use tokio::time::Instant;

use crate::connect::{Core, NoCore, NotStarted, OsPipe, connect};
use crate::engines::{self, Loaded, NotLoaded, StartError};
use crate::listen::{MintTurn, VoiceActivity};
use crate::pipe::{PipeError, serve};
use crate::setup::data_folder;
use crate::speaking::Speaking;
use crate::stages::{Listening, Speech};
use crate::stub::Script;
use crate::turn::TurnDetector;

/// Why the speech process ended, other than the core closing its connection.
#[derive(Debug, thiserror::Error)]
pub(crate) enum RunError {
    #[error("{0}")]
    NotStarted(#[from] NotStarted),
    #[error("the stub's file could not be read: {0}")]
    Stub(io::Error),
    #[error("cannot find Eileen's data folder, which holds the speech models: set EILEEN_DATA_DIR")]
    NoDataFolder,
    #[error("the log could not start: {0}")]
    Trace(#[from] TraceError),
    #[error("the OS gave no random bytes")]
    Random,
    #[error("the process could not start its threads: {0}")]
    Runtime(io::Error),
    #[error("{0}")]
    Engines(#[from] StartError),
    #[error("{0}")]
    NoCore(#[from] NoCore),
    #[error("{0}")]
    Pipe(#[from] PipeError),
}

impl RunError {
    /// The process's exit code: one of its own for each cause the person can put right, which the
    /// core reads, and 1 for every other.
    pub(crate) const fn code(&self) -> u8 {
        let Self::Engines(why) = self else { return 1 };
        match why {
            StartError::Missing(_) => EXIT_MODELS_MISSING,
            StartError::NoLibrary(_) => EXIT_LIBRARY_MISSING,
            StartError::Failed { .. }
            | StartError::Late { .. }
            | StartError::Thread(_)
            | StartError::NoEngines => 1,
        }
    }
}

/// Runs the speech process on the pipe `pipe`, with the script `stub` for its models when there is
/// one, until the core closes the connection.
pub(crate) fn run(pipe: String, stub: Option<&Path>) -> Result<(), RunError> {
    let core = Core::read(|name| env::var(name).ok())?;
    let script = stub.map(Script::load).transpose().map_err(RunError::Stub)?;
    let models =
        if script.is_some() { None } else { Some(models_folder(|name| env::var_os(name))?) };
    let turns = Turns::new()?;
    // The core's supervisor takes what a child says on stderr into the core's own log.
    let config = TraceConfig {
        console: Console::Always,
        console_filter: "info".to_owned(),
        ..TraceConfig::new(None)
    };
    let trace = eileen_trace::init(ProcessKind::Speech, &config)?;
    let secret = trace.redactor().add_literal(core.token.expose());
    let clock: Arc<dyn Clock> = Arc::new(eileen_stdx::clock::SystemClock::new());
    // Nothing here waits on a blocking thread but the question about the pipe's server.
    let runtime =
        eileen_rt::runtime::build("eileen-spch", Some(1), 1).map_err(RunError::Runtime)?;
    let ended = match (script, models) {
        (Some(script), _) => match engines::stub(script, &clock) {
            Ok(loaded) => connected(&runtime, pipe, &core, loaded, turns),
            Err(not) => Err(runtime.block_on(not.given_up()).into()),
        },
        (None, Some(models)) => match real(&models, &clock) {
            Ok(loaded) => connected(&runtime, pipe, &core, loaded, turns),
            Err(not) => Err(runtime.block_on(not.given_up()).into()),
        },
        (None, None) => Err(RunError::NoDataFolder),
    };
    // That question can still be waiting for a file system that does not answer.
    runtime.shutdown_background();
    drop(secret);
    ended
}

/// The data folder's `models`, where `eileen-speech setup` put them.
fn models_folder(var: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, RunError> {
    Ok(data_folder(var).ok_or(RunError::NoDataFolder)?.join("models"))
}

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
fn real(
    models: &Path,
    clock: &Arc<dyn Clock>,
) -> Result<
    Loaded<
        impl FnMut() -> crate::silero::Silero<crate::silero::OnnxSilero> + use<>,
        crate::smart_turn::SmartTurn,
    >,
    NotLoaded,
> {
    engines::load(models, clock)
}

#[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64"))))]
fn real(_models: &Path, _clock: &Arc<dyn Clock>) -> Result<Stubbed, NotLoaded> {
    Err(StartError::NoEngines.into())
}

/// The engines of a system without listening engines: never there.
#[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64"))))]
type Stubbed = Loaded<fn() -> crate::stub::Loud, crate::stub::OnlySilence>;

/// Connects to the core and serves it on `loaded` on `runtime`, then ends the engines' threads.
fn connected<F, V, D>(
    runtime: &tokio::runtime::Runtime,
    pipe: String,
    core: &Core,
    loaded: Loaded<F, D>,
    turns: Turns,
) -> Result<(), RunError>
where
    F: FnMut() -> V,
    V: VoiceActivity,
    D: TurnDetector,
{
    let Loaded { ears, detector, voice, judge, threads } = loaded;
    runtime.block_on(async {
        let speaking = Speaking::new(voice, Instant::now());
        let mut stages = Speech::new(Listening::new(ears, detector, turns), speaking, judge);
        let served = async {
            let (from_core, to_core) = tokio::io::split(connect(&OsPipe(pipe), core).await?);
            tracing::info!("connected to the core");
            Ok::<_, RunError>(serve(from_core, to_core, &core.token, &mut stages).await?)
        }
        .await;
        let asr = stages.into_engines().into_asr();
        if !engines::ended(Some(asr), threads).await {
            tracing::warn!("an engine's thread is still in its model as the process ends");
        }
        served
    })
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
