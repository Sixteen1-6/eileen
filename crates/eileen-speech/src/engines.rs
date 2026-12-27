//! The engines behind the stages, loaded and warmed up one at a time before the connection opens
//! (BUILD.md sections 2.8 and 6.6): Silero, Smart Turn, Nemotron and Phonon, or the stub's
//! stand-ins for them on the same threads.
//!
//! **Where each loads.** Each engine loads and warms up on the thread it runs on: Silero on the
//! connection's (the process's main thread, which `block_on` runs the connection on), Smart Turn
//! on `eileen-turn`, Nemotron on `eileen-asr` and Phonon on `eileen-voice`. A model's first runs
//! are its slowest, so the warm-up's time on that thread is the one the engine reports. One loads
//! after the other, never two at once, so the process's peak is that of the engines and not of
//! two loads, and the log tells which one took the time.
//!
//! **Missing models** are named all at once, with the command that fetches them, before anything
//! loads. A missing listening model ends the start; a missing voice does not, and replies are then
//! only shown, as for a voice that fails to load, and the core is told why. A missing ONNX Runtime
//! ends the start next. Each of the two has an exit code of its own, by which the core can say what
//! to do (`run::RunError::code`).
//!
//! **The limit.** Loading may take [`LOAD_WITHIN`], 100 s, of the 120 s the core allows a start.
//! A wait for a thread's engine ends there, and the start gives up with the engine's name. A load
//! on the main thread cannot be waited for, so a small thread, `eileen-load`, watches the same
//! limit and names the engine in the log; the start gives up naming it once it is back, or the
//! core ends the process at its own 120 s. A voice that is late is one that did not load. The judge
//! of unnamed speech loads after them all, and nothing waits for it ([`crate::judge`]).
//!
//! **The end.** [`ended`] stops the recognizer's run and waits for it and for the threads of Smart
//! Turn, the voice and the judge together, for [`END_WITHIN`] in all, so their sessions are gone
//! before `main` returns.
//! A start that gives up does the same for the threads it had started: its error,
//! [`NotLoaded`], carries them, a recognizer that failed or was late included, and
//! [`NotLoaded::given_up`] waits for them before the error goes out. A thread still in its model
//! is logged and left behind: `main` returns without it, and the exit handlers run while its
//! session is in use. A `lane::EngineThread` dropped without that wait is logged too.
//!
//! **Prior art.** `LiveKit` Agents' `ipc/supervised_proc.py` and `worker.py` (livekit/agents at
//! a1e3c415): the parent waits up to `initialize_process_timeout` (10 s) for a child's prewarm to
//! answer, with an error string or none, then dumps and kills it. Pipecat's `pipeline/worker.py`
//! (pipecat-ai/pipecat at 3a1ca191): every processor's setup under one 20 s limit, then the
//! `StartFrame` under another. Home Assistant's `wyoming_satellite/satellite.py`
//! (rhasspy/wyoming-satellite at 7a3ba2bc): starts each service as a task and retries it, with no
//! limit and no word that it is ready. Taken: a load that answers with its error as text, under
//! one limit for the whole start, and the time each took in the log. Better here: neither limit
//! says which part was slow, and here each wait and the watch name the engine; the parts load
//! one after another on their own threads instead of side by side, so the peak is never two
//! loads; and a voice that fails is no failed start.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::speech::VoiceLoss;
use eileen_stdx::clock::Clock;
use tokio::time::{Instant, timeout_at};

use crate::asr::{Asr, Stream};
use crate::judge::Judge;
use crate::lane::EngineThread;
use crate::lane::{LoadFailed, Unfit};
use crate::listen::VoiceActivity;
use crate::stages::Engines;
use crate::stub::{Lines, Loud, OnlySilence, Script, Tone};
use crate::synth::Stop;
use crate::voice::Voice;

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
mod real;

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
pub(crate) use real::load;

/// The longest that loading every engine may take: the core allows a start 120 s.
pub(crate) const LOAD_WITHIN: Duration = Duration::from_secs(100);

/// The longest that every engine's thread together may take to end.
pub(crate) const END_WITHIN: Duration = Duration::from_millis(1_500);

/// Why the engines did not start.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StartError {
    #[error(
        "a speech model is missing, which `eileen-speech setup` fetches: {}",
        listed(.0)
    )]
    Missing(Vec<PathBuf>),
    /// ONNX Runtime's library is not beside this program, in the words of
    /// `onnx::LibraryError::Missing`.
    #[cfg_attr(
        not(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64"))),
        expect(dead_code, reason = "a system without ONNX Runtime opens no library")
    )]
    #[error("{0}")]
    NoLibrary(String),
    #[error("{engine} did not load: {why}")]
    Failed { engine: &'static str, why: String },
    #[error("{engine} did not load within {} s, so the speech process gives up", LOAD_WITHIN.as_secs())]
    Late { engine: &'static str },
    #[error("the speech process could not start a thread: {0}")]
    Thread(io::Error),
    #[cfg_attr(
        any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")),
        expect(dead_code, reason = "only a system without ONNX Runtime says it")
    )]
    #[error(
        "no ONNX Runtime is pinned for this system, so it has no listening engines; only `--stub` runs here"
    )]
    NoEngines,
}

fn listed(files: &[PathBuf]) -> String {
    let files: Vec<String> = files.iter().map(|file| file.display().to_string()).collect();
    files.join(", ")
}

impl StartError {
    fn of(engine: &'static str, failed: LoadFailed) -> Self {
        match failed {
            LoadFailed::Late => Self::Late { engine },
            LoadFailed::Failed(why) => Self::Failed { engine, why },
            LoadFailed::Gone => Self::Failed { engine, why: failed.to_string() },
        }
    }
}

/// Every source's voice activity and recognizer: `vad` makes each source's own, and one thread's
/// recognizer serves them all.
pub(crate) struct Ears<F> {
    vad: F,
    asr: Asr,
}

impl<F, V> Engines for Ears<F>
where
    F: FnMut() -> V,
    V: VoiceActivity,
{
    type Vad = V;
    type Asr = Stream;

    fn streams(&mut self, source: u16) -> (V, Stream) {
        ((self.vad)(), self.asr.stream(source))
    }

    fn ready(&self) -> impl Future<Output = ()> {
        self.asr.ready()
    }

    fn fit(&self) -> Result<(), Unfit> {
        self.asr.fit()
    }
}

impl<F> Ears<F> {
    pub(crate) fn into_asr(self) -> Asr {
        self.asr
    }
}

/// The engines, loaded and warmed up.
pub(crate) struct Loaded<F, D> {
    pub(crate) ears: Ears<F>,
    pub(crate) detector: D,
    /// Or why there is none: replies are then only shown.
    pub(crate) voice: Result<Voice, VoiceLoss>,
    pub(crate) judge: Judge,
    /// The threads that hold a model, also a voice's that did not load, for the end to wait for.
    pub(crate) threads: Vec<EngineThread>,
}

/// A start that gave up, with the engines' threads it had already started, so that they are
/// waited for too (ruling 2): [`NotLoaded::given_up`].
pub(crate) struct NotLoaded {
    why: StartError,
    asr: Option<Box<Asr>>,
    threads: Vec<EngineThread>,
}

impl std::fmt::Debug for NotLoaded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let threads = self.threads.len() + usize::from(self.asr.is_some());
        f.debug_struct("NotLoaded").field("why", &self.why).field("threads", &threads).finish()
    }
}

impl From<StartError> for NotLoaded {
    /// A start that gave up before any engine's thread.
    fn from(why: StartError) -> Self {
        Self { why, asr: None, threads: Vec::new() }
    }
}

impl NotLoaded {
    const fn with(why: StartError, asr: Option<Box<Asr>>, threads: Vec<EngineThread>) -> Self {
        Self { why, asr, threads }
    }

    /// Ends the threads it started as [`ended`] does, within [`END_WITHIN`], and says why the
    /// start gave up. Whatever fed them is gone by now: the start dropped it as it gave up.
    pub(crate) async fn given_up(self) -> StartError {
        let Self { why, asr, threads } = self;
        if !ended(asr.map(|asr| *asr), threads).await {
            tracing::warn!(
                "a thread of an engine that loaded is left behind as the start gives up"
            );
        }
        why
    }
}

/// The stub's engines (`--stub`): the script as the recognizer and the tone as the voice, on
/// their real threads.
pub(crate) fn stub(
    script: Script,
    clock: &Arc<dyn Clock>,
) -> Result<Loaded<impl FnMut() -> Loud + use<>, OnlySilence>, NotLoaded> {
    let marked = script.marked();
    let load = move || Ok((Lines::new(script), None));
    let asr = Asr::spawn(load, Stop::default(), Arc::clone(clock)).map_err(StartError::Thread)?;
    let asr = asr.wait(LOAD_WITHIN).map_err(|(why, asr)| {
        NotLoaded::with(StartError::of(RECOGNIZER, why), Some(asr), Vec::new())
    })?;
    let voice = match Voice::spawn(|| Ok(Tone), Arc::clone(clock)) {
        Ok(voice) => voice,
        Err(why) => {
            let asr = Some(Box::new(asr));
            return Err(NotLoaded::with(StartError::Thread(why), asr, Vec::new()));
        }
    };
    let (voice, thread) = match voice.wait(LOAD_WITHIN) {
        Ok(loaded) => loaded,
        Err((why, thread)) => {
            return Err(NotLoaded::with(
                StartError::of(VOICE, why),
                Some(Box::new(asr)),
                vec![thread],
            ));
        }
    };
    let mut threads = vec![thread];
    let judge = match marked.map(|marked| Judge::spawn(|| Ok(marked), Arc::clone(clock))) {
        None => Judge::none(),
        Some(Ok((judge, thread))) => {
            threads.push(thread);
            judge
        }
        Some(Err(why)) => {
            let asr = Some(Box::new(asr));
            return Err(NotLoaded::with(StartError::Thread(why), asr, threads));
        }
    };
    let ears = Ears { vad: || Loud, asr };
    Ok(Loaded { ears, detector: OnlySilence, voice: Ok(voice), judge, threads })
}

/// The engines as the log names them.
const RECOGNIZER: &str = "the recognizer";
const VOICE: &str = "the voice";

/// Stops the recognizer's run, when there is one, and waits for its thread and the others
/// together, for [`END_WITHIN`] at most; the stages have to be gone first, which closes the
/// others' queues. False, and logged, when a thread is left in its model.
pub(crate) async fn ended(asr: Option<Asr>, threads: Vec<EngineThread>) -> bool {
    let by = Instant::now() + END_WITHIN;
    let asr = async {
        let Some(asr) = asr else { return true };
        let ended = timeout_at(by, asr.ended()).await.is_ok();
        if !ended {
            tracing::warn!(
                "the recognizer's thread does not come out of its model; leaving without it"
            );
        }
        ended
    };
    // One after the other, since all of them were stopped and they share `by`.
    let others = async {
        let mut all = true;
        for thread in threads {
            all &= thread.join_by(by).await;
        }
        all
    };
    let (asr, others) = tokio::join!(asr, others);
    asr && others
}

#[cfg(test)]
mod tests;
