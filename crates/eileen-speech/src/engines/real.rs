//! The real engines, on the systems ONNX Runtime is pinned for.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_contracts::speech::{LanguageSupport, VoiceLoss};
use eileen_stdx::clock::Clock;
use eileen_stdx::thread::spawn_named;

use super::{Ears, LOAD_WITHIN, Loaded, NotLoaded, RECOGNIZER, StartError, VOICE};
use crate::asr::Asr;
use crate::decoder::Decoder;
use crate::judge::Judge;
use crate::lane::EngineThread;
use crate::models::{self, Model, ModelError, SILERO_VAD, SMART_TURN};
use crate::nemotron::{self, Nemotron};
use crate::onnx::{self, LibraryError};
use crate::phonon::{self, Options, Phonon};
use crate::silero::{OnnxSilero, Silero};
use crate::smart_turn::{self, Network, OnnxSmartTurn, SmartTurn};
use crate::synth::{Stop, Synth};
use crate::voice::Voice;

pub(super) const VOICE_ACTIVITY: &str = "voice activity (Silero)";
const END_OF_TURN: &str = "end of turn (Smart Turn)";

/// Checks the model files under `models`, the data folder's, and loads the engines one at a time,
/// each on its own thread, within [`LOAD_WITHIN`]. `clock` times them.
///
/// # Errors
///
/// When a listening model is missing (all of them are named), ONNX Runtime is, a listening engine
/// fails to load or is not loaded in time, or the OS gives no thread; with the threads already
/// started. A voice that is missing, fails or is late leaves replies to be shown only.
pub(crate) fn load(
    models: &Path,
    clock: &Arc<dyn Clock>,
) -> Result<Loaded<impl FnMut() -> Silero<OnnxSilero> + use<>, SmartTurn>, NotLoaded> {
    let (unheard, voice_files) = missing(models).map_err(|why| failed(VOICE_ACTIVITY, &why))?;
    if !unheard.is_empty() {
        let files = unheard.into_iter().chain(voice_files).collect();
        return Err(StartError::Missing(files).into());
    }
    let watch = Watch::start(Arc::clone(clock))?;

    watch.now(VOICE_ACTIVITY);
    // Every engine that listens runs on the library, so its absence beside this program is told
    // apart here, once. Any other fault of it, a named file that is gone among them, is kept, and
    // fails the first engine below.
    if let Err(why @ LibraryError::Missing(_)) = onnx::open_library() {
        return Err(StartError::NoLibrary(why.to_string()).into());
    }
    let silero = models::listed(SILERO_VAD).map_err(|why| failed(VOICE_ACTIVITY, &why))?;
    let checked = silero.read(models).map_err(|why| failed(VOICE_ACTIVITY, &why))?;
    let network = OnnxSilero::load(&checked).map_err(|why| failed(VOICE_ACTIVITY, &why))?;
    let silero =
        Silero::new(network, silero.languages).map_err(|why| failed(VOICE_ACTIVITY, &why))?;
    watch.loaded(VOICE_ACTIVITY, None);
    // On this thread the limit could not cut the load short: it is late if it took it all.
    watch.in_time(VOICE_ACTIVITY)?;

    let turn = models::listed(SMART_TURN).map_err(|why| failed(END_OF_TURN, &why))?;
    let (dir, languages) = (models.to_owned(), turn.languages.clone());
    let turn = move || {
        let checked =
            turn.read(&dir).map_err(|why| smart_turn::NetworkError::Failed(why.to_string()))?;
        OnnxSmartTurn::load(&checked)
    };
    let (dir, timer) = (models.to_owned(), Arc::clone(clock));
    let recognizer = move || {
        let nemotron = Nemotron::load(&dir, &*timer).map_err(|why| why.to_string())?;
        let cost = nemotron.measured_cost();
        Ok((nemotron, Some(cost)))
    };
    let (detector, asr, mut threads) = listening(turn, languages, recognizer, &watch)?;

    let dir = models.to_owned();
    let open = move |timer: &dyn Clock| Phonon::open(&dir, Options::default(), timer);
    let voice = match load_voice(&voice_files, open, &watch, &mut threads) {
        Ok(voice) => voice,
        Err(why) => return Err(NotLoaded::with(why, Some(Box::new(asr)), threads)),
    };
    watch.done();
    let ears = Ears { vad: move || silero.another(), asr };
    // None is adopted yet (BUILD.md section 4.2).
    Ok(Loaded { ears, detector, voice, judge: Judge::none(), threads })
}

/// Smart Turn's network, loaded with `turn` on its thread, then the recognizer with
/// `recognizer` on its own, in what is left of the watch's limit. A start that gives up keeps
/// every thread it started, and drops the vote's queue as it returns, so Smart Turn's thread
/// can end.
pub(super) fn listening<N: Network, D: Decoder>(
    turn: impl FnOnce() -> Result<N, smart_turn::NetworkError> + Send + 'static,
    languages: LanguageSupport,
    recognizer: impl FnOnce() -> Result<(D, Option<Duration>), String> + Send + 'static,
    watch: &Watch,
) -> Result<(SmartTurn, Asr, Vec<EngineThread>), NotLoaded> {
    watch.now(END_OF_TURN);
    let starting = SmartTurn::spawn(turn, languages, Arc::clone(&watch.clock))
        .map_err(|why| failed(END_OF_TURN, &why))?;
    let (detector, turn_thread) = starting.wait(watch.left()).map_err(|(why, thread)| {
        NotLoaded::with(StartError::of(END_OF_TURN, why), None, vec![thread])
    })?;
    let languages = crate::turn::TurnDetector::languages(&detector);
    tracing::info!(?languages, "the end of turn hears");
    watch.loaded(END_OF_TURN, crate::turn::TurnDetector::measured_cost(&detector));
    let threads = vec![turn_thread];

    watch.now(RECOGNIZER);
    let starting = match Asr::spawn(recognizer, Stop::default(), Arc::clone(&watch.clock)) {
        Ok(starting) => starting,
        Err(why) => return Err(NotLoaded::with(StartError::Thread(why), None, threads)),
    };
    let asr = match starting.wait(watch.left()) {
        Ok(asr) => asr,
        Err((why, asr)) => {
            return Err(NotLoaded::with(StartError::of(RECOGNIZER, why), Some(asr), threads));
        }
    };
    watch.loaded(RECOGNIZER, asr.cost());
    Ok((detector, asr, threads))
}

/// The voice, loaded with `open` on its thread, which goes to `threads`; or why there is none, when
/// a file of it is `missing`, or it fails or is late: a voice costs only speech, and replies are
/// then only shown.
pub(super) fn load_voice<S: Synth, E: std::fmt::Display>(
    missing: &[PathBuf],
    open: impl FnOnce(&dyn Clock) -> Result<S, E> + Send + 'static,
    watch: &Watch,
    threads: &mut Vec<EngineThread>,
) -> Result<Result<Voice, VoiceLoss>, StartError> {
    if !missing.is_empty() {
        tracing::warn!(
            missing = super::listed(missing),
            "the voice's model is missing, which `eileen-speech setup` fetches; replies are only shown"
        );
        return Ok(Err(VoiceLoss::FilesMissing));
    }
    watch.now(VOICE);
    let timer = Arc::clone(&watch.clock);
    let open = move || open(&*timer).map_err(|why| why.to_string());
    let starting = Voice::spawn(open, Arc::clone(&watch.clock)).map_err(StartError::Thread)?;
    match starting.wait(watch.left()) {
        Ok((voice, thread)) => {
            watch.loaded(VOICE, voice.cost);
            threads.push(thread);
            Ok(Ok(voice))
        }
        Err((why, thread)) => {
            tracing::warn!(%why, "the voice did not load, so replies are only shown");
            threads.push(thread);
            Ok(Err(VoiceLoss::NotLoaded))
        }
    }
}

fn failed(engine: &'static str, why: &impl std::fmt::Display) -> StartError {
    StartError::Failed { engine, why: why.to_string() }
}

/// The files that are not there under `models`: the listening engines', and the voice's.
fn missing(models: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>), ModelError> {
    let absent = |model: Model| Some(models.join(model.file)).filter(|file| !file.is_file());
    let listening = [models::listed(SILERO_VAD)?, models::listed(SMART_TURN)?]
        .into_iter()
        .chain(nemotron::pins()?.into_values());
    let voice = phonon::pins()?.into_values();
    Ok((listening.filter_map(absent).collect(), voice.filter_map(absent).collect()))
}

/// The limit on the whole load, and the thread that names the engine it found loading at the end.
pub(super) struct Watch {
    clock: Arc<dyn Clock>,
    /// The clock's time when loading began.
    began: u64,
    loading: Arc<Loading>,
}

#[derive(Default)]
struct Loading {
    /// The engine loading now; `None` once all are done.
    engine: Mutex<Option<&'static str>>,
    done: Condvar,
}

impl Loading {
    fn lock(&self) -> MutexGuard<'_, Option<&'static str>> {
        self.engine.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Watch {
    pub(super) fn start(clock: Arc<dyn Clock>) -> Result<Self, StartError> {
        let loading = Arc::new(Loading::default());
        let watched = Arc::clone(&loading);
        *loading.lock() = Some("the speech engines");
        let began = clock.mono().0;
        spawn_named("eileen-load", move || {
            let (engine, waited) = watched
                .done
                .wait_timeout_while(watched.lock(), LOAD_WITHIN, |engine| engine.is_some())
                .unwrap_or_else(PoisonError::into_inner);
            let late = *engine;
            drop(engine);
            if let (Some(engine), true) = (late, waited.timed_out()) {
                tracing::error!(
                    engine,
                    within_s = LOAD_WITHIN.as_secs(),
                    "an engine did not load in time; the start gives up once it is back, or the core ends it"
                );
            }
        })
        .map_err(StartError::Thread)?;
        Ok(Self { clock, began, loading })
    }

    /// Late when `engine`, which has just loaded, took all of the limit.
    pub(super) fn in_time(&self, engine: &'static str) -> Result<(), StartError> {
        if self.left().is_zero() { Err(StartError::Late { engine }) } else { Ok(()) }
    }

    /// What is left of the limit.
    fn left(&self) -> Duration {
        let taken = Duration::from_nanos(self.clock.mono().0.saturating_sub(self.began));
        LOAD_WITHIN.saturating_sub(taken)
    }

    fn now(&self, engine: &'static str) {
        *self.loading.lock() = Some(engine);
        tracing::info!(engine, "loading");
    }

    fn loaded(&self, engine: &'static str, cost: Option<Duration>) {
        let taken = LOAD_WITHIN.saturating_sub(self.left());
        let taken_ms = u64::try_from(taken.as_millis()).unwrap_or(u64::MAX);
        let cost_ms = cost.map(|cost| u64::try_from(cost.as_millis()).unwrap_or(u64::MAX));
        tracing::info!(
            engine,
            since_start_ms = taken_ms,
            warm_run_ms = cost_ms,
            "loaded and warmed up"
        );
    }

    fn done(&self) {
        *self.loading.lock() = None;
        self.loading.done.notify_one();
    }
}

impl Drop for Watch {
    /// A start that gives up ends the watch too.
    fn drop(&mut self) {
        self.done();
    }
}
