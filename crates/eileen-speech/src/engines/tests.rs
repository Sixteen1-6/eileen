//! The stub's engines on their threads, the end of the threads, the limit on a load and the
//! names of missing models.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::task::{Context, Waker};
use std::time::Duration;

use eileen_contracts::ids::TurnId;
use eileen_contracts::speech::LanguageSupport;
use eileen_stdx::clock::{Clock, SystemClock};

use super::*;
use crate::lane::LoadFailed;
use crate::listen::MintTurn;
use crate::smart_turn::{Network, NetworkError, SmartTurn};
use crate::speaking::Speaking;
use crate::stages::{Listening, Speech};
use crate::turn::TurnDetector;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);

fn clock() -> Arc<dyn Clock> {
    Arc::new(SystemClock::new())
}

#[tokio::test]
async fn the_stub_s_threads_end_with_the_process() {
    let Loaded { ears, voice, threads, .. } = stub(Script::default(), &clock()).unwrap();
    assert!(voice.is_ok() && threads.len() == 1);
    // What `Speaking` does as it goes: the voice's queue closes.
    drop(voice);
    assert!(ended(Some(ears.into_asr()), threads).await, "both threads came out at once");
}

/// The speaking half goes first, so the voice's queue closes and its thread comes out.
#[tokio::test]
async fn the_stages_give_back_their_engines_with_the_voice_let_go() {
    let Loaded { ears, detector, voice, judge, threads } =
        stub(Script::default(), &clock()).unwrap();
    let speaking = Speaking::new(voice, Instant::now());
    let stages = Speech::new(Listening::new(ears, detector, Turns), speaking, judge);
    assert!(ended(Some(stages.into_engines().into_asr()), threads).await);
}

/// Answers the warm-up at once, then holds the first vote in its model, and its session as it is
/// dropped, until it is let go, and says when it is gone.
struct Held {
    warm_ups: u32,
    began: SyncSender<()>,
    let_go: Receiver<()>,
    gone: Arc<AtomicBool>,
}

impl Network for Held {
    fn run(&mut self, _features: &[f32]) -> Result<f32, NetworkError> {
        if let Some(left) = self.warm_ups.checked_sub(1) {
            self.warm_ups = left;
            return Ok(0.0);
        }
        self.began.send(()).unwrap();
        // Let go when the test drops its end.
        let _let_go = self.let_go.recv();
        Ok(0.0)
    }
}

impl Drop for Held {
    /// A session that takes until it is let go to close.
    fn drop(&mut self) {
        let _let_go = self.let_go.recv();
        self.gone.store(true, Ordering::SeqCst);
    }
}

/// Smart Turn's session is gone before the end is over, also when a vote was in its model.
#[tokio::test]
async fn the_end_waits_for_smart_turn_s_thread_to_come_out_of_its_model() {
    let ((began, has_begun), (let_go, held)) = (sync_channel(1), sync_channel(1));
    let gone = Arc::new(AtomicBool::new(false));
    let network = Held { warm_ups: 2, began, let_go: held, gone: Arc::clone(&gone) };
    let starting = SmartTurn::spawn(move || Ok(network), LanguageSupport::Any, clock()).unwrap();
    let (mut detector, thread) = starting.wait(HANG).map_err(|(why, _)| why).unwrap();
    let ballot = detector.vote(&[], "open chrome");
    has_begun.recv_timeout(HANG).unwrap();
    // As the stages go: no more questions.
    drop((detector, ballot));
    let asr = Asr::spawn(|| Ok((Lines::new(Script::default()), None)), Stop::default(), clock());
    let asr = asr.unwrap().wait(HANG).map_err(|(why, _)| why).unwrap();
    let (ended, ()) = tokio::join!(ended(Some(asr), vec![thread]), async { drop(let_go) });
    assert!(ended, "the thread came out once its vote was over");
    assert!(gone.load(Ordering::SeqCst), "and its network was dropped before the end was over");
}

struct Turns;

impl MintTurn for Turns {
    fn mint(&mut self) -> TurnId {
        TurnId::from_parts(1, 1)
    }
}

#[test]
fn a_load_that_fails_names_its_engine_and_one_that_is_late_the_limit() {
    let failed = StartError::of(RECOGNIZER, LoadFailed::Failed("no such file".to_owned()));
    assert_eq!(failed.to_string(), "the recognizer did not load: no such file");
    let late = StartError::of(VOICE, LoadFailed::Late).to_string();
    assert_eq!(late, "the voice did not load within 100 s, so the speech process gives up");
    let gone = StartError::of(RECOGNIZER, LoadFailed::Gone).to_string();
    assert!(gone.contains("its thread ended"), "{gone}");
}

#[test]
fn a_thread_whose_load_never_answers_is_late_once_the_limit_is_spent() {
    let (gate, wait) = sync_channel::<()>(0);
    let load = move || {
        // Held until the test is over: a load that hangs.
        let _until_the_end = wait.recv();
        Ok((Lines::new(Script::default()), None))
    };
    let starting = Asr::spawn(load, Stop::default(), clock()).unwrap();
    // The whole limit is spent, so nothing is waited for.
    assert_eq!(starting.wait(Duration::ZERO).err().map(|(why, _)| why), Some(LoadFailed::Late));
    drop(gate);
}

#[test]
fn a_thread_whose_load_failed_says_why() {
    let load = || Err::<(Lines, _), _>("the model file is not there".to_owned());
    let starting = Asr::spawn(load, Stop::default(), clock()).unwrap();
    let why = starting.wait(Duration::from_secs(20)).err().map(|(why, _)| why);
    assert_eq!(why, Some(LoadFailed::Failed("the model file is not there".to_owned())));
    let starting = Voice::spawn(|| Err::<Tone, _>("no voice".to_owned()), clock()).unwrap();
    let Err((why, thread)) = starting.wait(Duration::from_secs(20)) else { panic!("it loaded") };
    assert_eq!(why, LoadFailed::Failed("no voice".to_owned()));
    drop(thread);
}

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
mod real {
    use std::path::PathBuf;

    use eileen_contracts::ids::WallTime;
    use eileen_contracts::speech::VoiceLoss;
    use eileen_stdx::clock::ManualClock;

    use super::super::real::{VOICE_ACTIVITY, Watch, listening, load_voice};
    use super::*;

    /// A watch whose limit is spent, and its clock.
    fn spent() -> Watch {
        let manual = Arc::new(ManualClock::new(WallTime(0)));
        let watch = Watch::start(Arc::<ManualClock>::clone(&manual)).unwrap();
        assert!(watch.in_time(VOICE_ACTIVITY).is_ok());
        manual.advance(LOAD_WITHIN);
        watch
    }

    #[test]
    fn a_load_on_the_main_thread_that_took_the_whole_limit_is_named_late() {
        let Err(StartError::Late { engine }) = spent().in_time(VOICE_ACTIVITY) else {
            panic!("it went on with no time left")
        };
        assert_eq!(engine, VOICE_ACTIVITY);
    }

    #[test]
    fn a_missing_voice_costs_only_speech() {
        let mut threads = Vec::new();
        let missing = [PathBuf::from("tts/phonon-31m-en/model.q8.gguf")];
        let open = |_: &dyn Clock| -> Result<Tone, String> { panic!("it was opened") };
        let voice = load_voice(&missing, open, &spent(), &mut threads).unwrap();
        assert_eq!(voice.err(), Some(VoiceLoss::FilesMissing));
        assert!(threads.is_empty(), "no thread");
    }

    /// The listening engines took the limit: a voice that cannot load in what is left is no
    /// failed start, and its thread is still waited for at the end.
    #[tokio::test]
    async fn a_voice_late_to_load_costs_only_speech() {
        let (let_go, held) = sync_channel::<()>(0);
        let open = move |_: &dyn Clock| -> Result<Tone, String> {
            let _let_go = held.recv();
            Err("let go".to_owned())
        };
        let mut threads = Vec::new();
        let voice = load_voice(&[], open, &spent(), &mut threads).unwrap();
        assert_eq!(voice.err(), Some(VoiceLoss::NotLoaded), "replies are only shown");
        drop(let_go);
        let thread = threads.pop().unwrap();
        assert!(thread.join_by(Instant::now() + HANG).await, "its thread ends once let go");
    }

    /// A start that gives up once Smart Turn's thread holds its network waits for that thread to
    /// end, network and all, before it says why (ruling 2).
    #[tokio::test]
    async fn a_start_that_gives_up_waits_for_the_threads_it_started() {
        let ((began, _has_begun), (let_go, held)) = (sync_channel(1), sync_channel(1));
        let gone = Arc::new(AtomicBool::new(false));
        let network = Held { warm_ups: 2, began, let_go: held, gone: Arc::clone(&gone) };
        let fails = || Err::<(Lines, Option<Duration>), _>("no encoder".to_owned());
        let watch = Watch::start(clock()).unwrap();
        let Err(not) = listening(move || Ok(network), LanguageSupport::Any, fails, &watch) else {
            panic!("it started without its recognizer")
        };
        let mut given_up = Box::pin(not.given_up());
        let first = given_up.as_mut().poll(&mut Context::from_waker(Waker::noop()));
        assert!(first.is_pending(), "it said why while Smart Turn's session was still open");
        drop(let_go);
        let why = given_up.await;
        assert_eq!(why.to_string(), "the recognizer did not load: no encoder");
        assert!(gone.load(Ordering::SeqCst), "Smart Turn's network was dropped before the error");
    }

    #[test]
    fn missing_models_are_all_named_with_the_command_that_fetches_them_before_any_loads() {
        let models = std::env::temp_dir().join(format!("eileen-no-models-{}", std::process::id()));
        let manual: Arc<dyn Clock> = Arc::new(ManualClock::new(WallTime(0)));
        let Err(NotLoaded { why: StartError::Missing(files), .. }) = load(&models, &manual) else {
            panic!("it went on without its models")
        };
        let names: Vec<String> = files
            .iter()
            .map(|file| {
                file.strip_prefix(&models).unwrap().display().to_string().replace('\\', "/")
            })
            .collect();
        assert_eq!(names.len(), 10, "every listening and voice file: {names:?}");
        for name in [
            "vad/silero_vad.onnx",
            "turn/smart-turn-v3.2-cpu.onnx",
            "asr/nemotron-speech-streaming-en-0.6b-560ms/encoder.int8.onnx",
            "tts/phonon-31m-en/model.q8.gguf",
        ] {
            assert!(names.iter().any(|named| named == name), "{name}: {names:?}");
        }
        let said = StartError::Missing(files).to_string();
        assert!(said.contains("`eileen-speech setup` fetches"), "{said}");
        assert!(!models.exists(), "nothing was made");
    }
}
