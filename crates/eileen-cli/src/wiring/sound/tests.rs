//! Which runs get a real device, that `--muted` holds nothing back here, and what a person is
//! told. The devices here are the tests' own: nothing in this file opens a real one, and the one
//! test that makes this system's never starts them.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use eileen_audio::{
    AudioError, AudioSink, AudioSource, AudioStream, CaptureCallback, Refusal, RenderCallback,
    SharedSink, SharedSource, StreamFormat, StreamHealth,
};
use eileen_contracts::ids::WallTime;
use eileen_runtime::cli::RunArgs;
use eileen_stdx::clock::{Clock, ManualClock};
use eileen_trace::names;
use eileen_trace::test_support::capture;

use super::super::platform;
use super::{
    ASKS, Asks, Devices, FIRST_BUFFER, MADE, Sound, asks, devices, heard_line, is_test, lock,
    shared,
};

/// This system's own devices, made on its own platform.
fn here() -> Devices {
    devices(&platform(&std::env::temp_dir()).unwrap())
}

/// A clock the test moves, as the run's.
fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(WallTime(0)))
}

/// [`super::of`] on `at`, for a run started in the `foreground` or not.
fn of_in(
    at: &Arc<ManualClock>,
    args: &RunArgs,
    foreground: bool,
    devices: impl FnOnce() -> Devices,
) -> Sound {
    let at: Arc<dyn Clock> = Arc::<ManualClock>::clone(at);
    super::of(args, Sound::default(), true, foreground, &at, devices)
}

/// [`super::of`] on `at`, for a run not started in the foreground.
fn of_at(
    at: &Arc<ManualClock>,
    args: &RunArgs,
    named: Sound,
    speech: bool,
    devices: impl FnOnce() -> Devices,
) -> Sound {
    let at: Arc<dyn Clock> = Arc::<ManualClock>::clone(at);
    super::of(args, named, speech, false, &at, devices)
}

/// [`super::of`] on a clock that stands still.
fn of(args: &RunArgs, named: Sound, speech: bool, devices: impl FnOnce() -> Devices) -> Sound {
    of_at(&clock(), args, named, speech, devices)
}

/// A device the test plays, as a source or a sink.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    opened: u32,
    open: bool,
    health: StreamHealth,
}

impl Fake {
    fn opens(&self) -> Box<dyn AudioStream> {
        let mut state = lock(&self.0);
        state.opened += 1;
        state.open = true;
        drop(state);
        Box::new(self.clone())
    }

    /// How often it was opened, and whether it is open now.
    fn opened(&self) -> (u32, bool) {
        let state = lock(&self.0);
        (state.opened, state.open)
    }

    fn does(&self, stalled: bool, devices: u32) {
        lock(&self.0).health = StreamHealth { stalled, devices, ..StreamHealth::default() };
    }

    /// The system keeps it from Eileen for `refusal`, so it is not open and gives nothing.
    fn refuses(&self, refusal: Refusal) {
        lock(&self.0).health = StreamHealth { refused: Some(refusal), ..StreamHealth::default() };
    }
}

const FORMAT: StreamFormat = StreamFormat { sample_rate_hz: 16_000, channels: 1 };

impl AudioSource for Fake {
    fn format(&self) -> StreamFormat {
        FORMAT
    }

    fn start(&mut self, _: CaptureCallback) -> Result<Box<dyn AudioStream>, AudioError> {
        Ok(self.opens())
    }
}

impl AudioSink for Fake {
    fn format(&self) -> StreamFormat {
        FORMAT
    }

    fn start(&mut self, _: RenderCallback) -> Result<Box<dyn AudioStream>, AudioError> {
        Ok(self.opens())
    }
}

impl AudioStream for Fake {
    fn stop(self: Box<Self>) {
        lock(&self.0).open = false;
    }

    fn health(&mut self) -> StreamHealth {
        lock(&self.0).health
    }
}

/// A system that asks the person for the microphone, as macOS does: what it says of it now, and
/// how often it asked. Nothing real is asked.
#[derive(Debug, Clone)]
struct Asker {
    access: Option<Refusal>,
    asked: Arc<AtomicU32>,
}

impl Asker {
    fn says(access: Option<Refusal>) -> Self {
        Self { access, asked: Arc::default() }
    }

    fn asked(&self) -> u32 {
        self.asked.load(Ordering::SeqCst)
    }
}

impl Asks for Asker {
    fn access(&self) -> Option<Refusal> {
        self.access
    }

    fn ask(&self) {
        self.asked.fetch_add(1, Ordering::SeqCst);
    }
}

/// A machine whose system asks, saying `access` of its microphone.
fn asking(access: Option<Refusal>) -> (Fake, Asker, Devices) {
    let (microphone, _, mut devices) = machine();
    let asker = Asker::says(access);
    devices.asking = Some(Box::new(asker.clone()));
    (microphone, asker, devices)
}

/// A microphone and speakers, and the machine that has them.
fn machine() -> (Fake, Fake, Devices) {
    let (microphone, speakers) = (Fake::default(), Fake::default());
    let sound = Sound {
        capture: Some(shared(microphone.clone())),
        playback: Some(shared(speakers.clone())),
        ..Sound::default()
    };
    (microphone, speakers, Devices { sound, privacy: "Settings > Microphone", asking: None })
}

fn listen(source: &SharedSource) -> Box<dyn AudioStream> {
    lock(source).start(Box::new(|_, _| {})).unwrap()
}

fn speak(sink: &SharedSink) -> Box<dyn AudioStream> {
    lock(sink).start(Box::new(|_, _| {})).unwrap()
}

/// Each flag for tests alone.
fn tests() -> [(&'static str, RunArgs); 6] {
    let given = || Some("wav:said.wav".to_owned());
    let none = RunArgs::default;
    [
        ("--audio-source", RunArgs { audio_source: given(), ..none() }),
        ("--audio-sink", RunArgs { audio_sink: given(), ..none() }),
        ("--stub-speech", RunArgs { stub_speech: Some("said.txt".into()), ..none() }),
        ("--stub-harness", RunArgs { stub_harness: Some("script.ndjson".into()), ..none() }),
        ("--replay-models", RunArgs { replay_models: Some("models".into()), ..none() }),
        ("--test-harness", RunArgs { test_harness: true, ..none() }),
    ]
}

#[test]
fn a_normal_run_opens_the_default_devices_when_its_streams_start_and_not_before() {
    let normal = RunArgs {
        data_dir: Some("data".into()),
        no_hud: true,
        console: true,
        ..RunArgs::default()
    };
    let (microphone, speakers, devices) = machine();
    let (sound, log) = capture(|| of(&normal, Sound::default(), true, || devices));
    let (Some(source), Some(sink)) = (sound.capture, sound.playback) else { panic!("no sound") };
    assert_eq!((microphone.opened(), speakers.opened()), ((0, false), (0, false)));
    let (hears, speaks) = (listen(&source), speak(&sink));
    assert_eq!((microphone.opened(), speakers.opened()), ((1, true), (1, true)));
    hears.stop();
    speaks.stop();
    assert_eq!((microphone.opened(), speakers.opened()), ((1, false), (1, false)));

    let said = log.events_named(names::SOUND_DEVICE);
    assert_eq!(said.len(), 1, "once, at the start");
    assert_eq!(said[0].fields["message"].as_str().unwrap(), heard_line(false), "{said:?}");
    assert_eq!(log.events_named(names::TEST_ROUTE).len(), 0, "nothing of a test");
}

/// A system with a loopback gives it to a run with its real microphone, which says that other
/// sound is taken out too; a test's recording never comes with it.
#[test]
fn the_loopback_goes_with_the_real_microphone_alone_and_the_first_line_says_what_it_takes_out() {
    let with_loopback = || {
        let (_, _, mut devices) = machine();
        devices.sound.loopback = Some(shared(Fake::default()));
        devices
    };
    let (sound, log) = capture(|| of(&RunArgs::default(), Sound::default(), true, with_loopback));
    assert!(sound.loopback.is_some(), "a normal run takes it");
    let said = log.events_named(names::SOUND_DEVICE);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].fields["message"].as_str().unwrap(), heard_line(true));
    assert!(!heard_line(true).contains("headphones"), "nothing left for headphones to do");
    assert!(heard_line(false).contains("headphones"), "other sound still reaches her");

    let recording = Sound { capture: Some(shared(Fake::default())), ..Sound::default() };
    let args = RunArgs { audio_source: Some("wav:said.wav".to_owned()), ..RunArgs::default() };
    let sound = of(&args, recording, true, with_loopback);
    assert!(sound.loopback.is_none(), "not beside a recording");

    let muted_mic = RunArgs { muted: true, ..RunArgs::default() };
    let sound = of(&muted_mic, Sound::default(), false, with_loopback);
    assert!(sound.loopback.is_none(), "nor in a run with no speech process");
}

#[test]
fn this_system_s_devices_are_made_and_none_opened() {
    let Devices { sound, privacy, asking } = here();
    // Asking for a format could reach the device on some systems, and a start would open it.
    let made = (sound.capture.is_some(), sound.playback.is_some());
    assert_eq!(made, MADE, "what this system's own `devices` says it makes");
    let loopback = cfg!(any(windows, target_os = "linux"));
    assert_eq!(sound.loopback.is_some(), loopback, "a loopback where the system has one");
    let tells = cfg!(all(target_os = "macos", target_arch = "aarch64"));
    assert_eq!(sound.elsewhere.is_some(), tells, "a look at other programs where it tells");
    assert!(!made.0 || !privacy.is_empty(), "a microphone comes with where to allow it");
    // Only made: neither read nor asked, which could bring up the system's dialog.
    assert_eq!(asking.is_some(), ASKS, "whether this system asks the person for the microphone");
}

/// What else runs on this computer matters to a run with its real microphone, and to no test.
#[test]
fn other_programs_are_looked_at_with_the_real_microphone_alone() {
    let with_look = || {
        let (_, _, mut devices) = machine();
        devices.sound.elsewhere = Some(Arc::new(|| None));
        devices
    };
    let sound = of(&RunArgs::default(), Sound::default(), true, with_look);
    assert!(sound.elsewhere.is_some(), "a normal run looks");

    let recording = Sound { capture: Some(shared(Fake::default())), ..Sound::default() };
    let args = RunArgs { audio_source: Some("wav:said.wav".to_owned()), ..RunArgs::default() };
    let sound = of(&args, recording, true, with_look);
    assert!(sound.elsewhere.is_none(), "not beside a recording");

    let sound = of(&RunArgs::default(), Sound::default(), false, with_look);
    assert!(sound.elsewhere.is_none(), "nor in a run with no speech process");
}

/// Every case of the one rule: a person who starts a run at a terminal, not muted, is turning
/// listening on, so a system that never asked them asks now (docs/MACOS.md section 3).
#[test]
fn the_microphone_is_asked_for_only_in_the_foreground_unmuted_and_never_asked_before() {
    let access = [None, Some(Refusal::NotAsked), Some(Refusal::Denied), Some(Refusal::Restricted)];
    for foreground in [false, true] {
        for muted in [false, true] {
            for state in access {
                let expected = foreground && !muted && state == Some(Refusal::NotAsked);
                assert_eq!(
                    asks(foreground, muted, state),
                    expected,
                    "{foreground} {muted} {state:?}"
                );
            }
        }
    }
}

#[test]
fn a_run_started_at_a_terminal_asks_once_before_the_microphone_opens_and_says_why() {
    let (microphone, asker, devices) = asking(Some(Refusal::NotAsked));
    let at = clock();
    let (sound, log) = capture(|| of_in(&at, &RunArgs::default(), true, || devices));
    assert_eq!(asker.asked(), 1, "asked once");
    assert_eq!(microphone.opened(), (0, false), "asked before the microphone opens");
    let said = log.events_named(names::SOUND_DEVICE);
    let asking: Vec<_> =
        said.iter().filter(|event| event.fields.get("state") == Some(&"asking".into())).collect();
    assert_eq!(asking.len(), 1, "one line: {said:?}");
    let words = asking[0].fields["message"].to_string();
    assert!(words.contains("asking") && words.contains("so she can hear you"), "{words}");
    assert!(!words.contains('\n'), "one line: {words}");

    // While the person reads the question, the words say to answer it, not to go elsewhere; a
    // yes opens the microphone with no restart.
    let source = sound.capture.expect("a microphone");
    let ((), log) = capture(|| {
        let mut hears = listen(&source);
        microphone.refuses(Refusal::NotAsked);
        hears.health();
        microphone.does(false, 1);
        hears.health();
    });
    assert_eq!(asker.asked(), 1, "never again");
    let said = log.events_named(names::SOUND_DEVICE);
    let states: Vec<_> = said.iter().filter_map(|event| event.fields["state"].as_str()).collect();
    assert_eq!(states, ["refused", "works"], "{said:?}");
    let words = said[0].fields["message"].to_string();
    assert!(words.contains("Answer its question") && words.contains("with no restart"), "{words}");
    assert!(!words.contains("Start the run"), "{words}");
}

#[test]
fn a_microphone_refused_at_the_question_is_told_as_refused() {
    let (microphone, asker, devices) = asking(Some(Refusal::NotAsked));
    let sound = of_in(&clock(), &RunArgs::default(), true, || devices);
    let mut hears = listen(&sound.capture.expect("a microphone"));
    let ((), log) = capture(|| {
        microphone.refuses(Refusal::Denied);
        hears.health();
    });
    assert_eq!(asker.asked(), 1);
    let said = log.events_named(names::SOUND_DEVICE);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].fields["state"].as_str(), Some("refused"));
    assert!(said[0].fields["message"].to_string().contains("does not let her"), "{said:?}");
}

#[test]
fn a_background_or_muted_run_or_a_microphone_already_decided_is_never_asked() {
    let muted = RunArgs { muted: true, ..RunArgs::default() };
    for (case, args, foreground, access) in [
        ("background", RunArgs::default(), false, Some(Refusal::NotAsked)),
        ("muted", muted, true, Some(Refusal::NotAsked)),
        ("allowed", RunArgs::default(), true, None),
        ("denied", RunArgs::default(), true, Some(Refusal::Denied)),
        ("restricted", RunArgs::default(), true, Some(Refusal::Restricted)),
    ] {
        let (_, asker, devices) = asking(access);
        let (sound, log) = capture(|| of_in(&clock(), &args, foreground, || devices));
        assert!(sound.capture.is_some(), "{case}");
        assert_eq!(asker.asked(), 0, "{case}");
        let said = log.events_named(names::SOUND_DEVICE);
        assert_eq!(said.len(), 1, "{case}: the headphones line alone: {said:?}");
    }
    // A test run wants no microphone, so its system is not asked either.
    for (flag, args) in tests().into_iter().filter(|(_, args)| args.audio_sink.is_none()) {
        let (_, asker, devices) = asking(Some(Refusal::NotAsked));
        let _sound = of_in(&clock(), &args, true, || devices);
        assert_eq!(asker.asked(), 0, "{flag}");
    }
}

/// A run that did not ask, started in the background or muted, says how to be asked.
#[test]
fn a_microphone_never_asked_for_in_a_run_that_did_not_ask_says_how_to_be_asked() {
    let (microphone, asker, devices) = asking(Some(Refusal::NotAsked));
    let sound = of_in(&clock(), &RunArgs::default(), false, || devices);
    let mut hears = listen(&sound.capture.expect("a microphone"));
    let ((), log) = capture(|| {
        microphone.refuses(Refusal::NotAsked);
        hears.health();
    });
    assert_eq!(asker.asked(), 0);
    let said = log.events_named(names::SOUND_DEVICE);
    let words = said[0].fields["message"].to_string();
    assert!(words.contains("never been asked") && words.contains("without --muted"), "{words}");
}

/// Eileen asks the audio server itself, so no portal or privacy switch is known to refuse her, and
/// a person is not sent to look for one. The words are this system's; the microphone is not.
#[cfg(target_os = "linux")]
#[test]
fn a_person_on_linux_is_sent_to_the_sound_settings_and_to_no_privacy_switch() {
    let (microphone, _, mut machine) = machine();
    machine.privacy = here().privacy;
    let at = clock();
    let sound = of_at(&at, &RunArgs::default(), Sound::default(), true, || machine);
    let mut hears = listen(&sound.capture.expect("a microphone"));
    let ((), log) = capture(|| {
        at.advance(FIRST_BUFFER);
        for (stalled, count) in [(true, 0), (true, 1)] {
            microphone.does(stalled, count);
            hears.health();
        }
    });
    let said = log.events_named(names::SOUND_DEVICE);
    let words: Vec<_> = said.iter().map(|event| event.fields["message"].to_string()).collect();
    assert_eq!(words.len(), 2, "missing, then lost: {words:?}");
    assert!(words[0].contains("or allow it in the desktop's sound settings."), "{words:?}");
    assert!(words[1].contains("look in the desktop's sound settings."), "{words:?}");
    assert!(words.iter().all(|said| !said.contains("privacy")), "{words:?}");
}

/// Eileen is held responsible for nothing on a Mac: macOS asks the app a run was started from, so
/// that is the switch a person is sent to. The words are this system's; the microphone is not.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[test]
fn a_person_on_a_mac_is_sent_to_the_microphone_switch_of_the_app_that_started_the_run() {
    let (microphone, _, mut machine) = machine();
    machine.privacy = here().privacy;
    let sound = of(&RunArgs::default(), Sound::default(), true, || machine);
    let mut hears = listen(&sound.capture.expect("a microphone"));
    let ((), log) = capture(|| {
        microphone.refuses(Refusal::Denied);
        hears.health();
    });
    let said = log.events_named(names::SOUND_DEVICE);
    let words: Vec<_> = said.iter().map(|event| event.fields["message"].to_string()).collect();
    assert_eq!(words.len(), 1, "{words:?}");
    let pane = "System Settings > Privacy & Security > Microphone";
    assert!(words[0].contains(pane) && words[0].contains("terminal"), "{words:?}");
}

#[test]
fn a_refused_microphone_is_told_at_once_with_why_and_where_to_allow_it_and_never_as_missing() {
    let (microphone, _, devices) = machine();
    let at = clock();
    let sound = of_at(&at, &RunArgs::default(), Sound::default(), true, || devices);
    let source = sound.capture.expect("a microphone");
    let ((), log) = capture(|| {
        let mut hears = listen(&source);
        // Each refusal at its first look, before the first buffer's allowance, and only once.
        for refusal in [Refusal::NotAsked, Refusal::NotAsked, Refusal::Denied, Refusal::Restricted]
        {
            microphone.refuses(refusal);
            hears.health();
        }
        // Still refused long after: a refusal, not a missing microphone.
        at.advance(FIRST_BUFFER);
        lock(&microphone.0).health.stalled = true;
        hears.health();
        // A mute and an unmute with it still refused is no news.
        hears.stop();
        let mut hears = listen(&source);
        hears.health();
        // Allowed: it opens, and works.
        microphone.does(false, 1);
        hears.health();
    });
    let said = log.events_named(names::SOUND_DEVICE);
    assert_eq!(said.len(), log.events.len(), "{:?}", log.events);
    let states: Vec<_> = said.iter().filter_map(|event| event.fields["state"].as_str()).collect();
    assert_eq!(states, ["refused", "refused", "refused", "works"], "{said:?}");
    assert!(said.iter().all(|event| event.level == "WARN"), "the terminal shows each");
    let words: Vec<_> = said.iter().map(|event| event.fields["message"].to_string()).collect();
    // Never asked, in a run that did not ask: the system lists no switch to turn on yet, so the
    // words promise none, and say what does work: a run that asks.
    assert!(words[0].contains("never been asked") && words[0].contains("Start the run in a"));
    assert!(!words[0].contains("starts within seconds"), "{words:?}");
    assert!(words[1].contains("does not let her") && words[1].contains("in Settings > Microphone"));
    assert!(words[1].contains("and she starts within seconds, with no restart"), "{words:?}");
    assert!(words[2].contains("a rule on this computer"), "{words:?}");
    assert!(words[2].contains("If they allow it, she starts within seconds"), "{words:?}");
    assert!(words[3].contains("Eileen hears now"), "{words:?}");
}

/// A microphone allowed after a long refusal gets the first buffer's whole allowance from then:
/// the device thread opens it again, which can take seconds, and it is not missing meanwhile.
#[test]
fn a_microphone_allowed_after_a_long_refusal_is_not_told_as_missing_while_it_opens() {
    let (microphone, _, devices) = machine();
    let at = clock();
    let sound = of_at(&at, &RunArgs::default(), Sound::default(), true, || devices);
    let ((), log) = capture(|| {
        let mut hears = listen(&sound.capture.expect("a microphone"));
        microphone.refuses(Refusal::Denied);
        hears.health();
        at.advance(FIRST_BUFFER);
        hears.health();
        // Allowed, and opening: no buffer yet, and stalled since the stream started.
        microphone.does(true, 0);
        hears.health();
        at.advance(FIRST_BUFFER / 2);
        hears.health();
        microphone.does(false, 1);
        hears.health();
    });
    let said = log.events_named(names::SOUND_DEVICE);
    let states: Vec<_> = said.iter().filter_map(|event| event.fields["state"].as_str()).collect();
    assert_eq!(states, ["refused", "works"], "{said:?}");
}

#[test]
fn any_flag_for_tests_keeps_the_real_microphone_closed() {
    for (flag, args) in tests() {
        assert!(is_test(&args), "{flag}");
        let (speakers, plays) = (Fake::default(), args.audio_sink.is_none());
        let given = || {
            assert!(plays, "{flag} asked for the real devices");
            let (microphone, _, mut devices) = machine();
            microphone.does(true, 0);
            devices.sound.playback = Some(shared(speakers.clone()));
            devices
        };
        let (sound, log) = capture(|| of(&args, Sound::default(), true, given));
        assert!(sound.capture.is_none(), "{flag}");
        assert_eq!(sound.playback.is_some(), plays, "{flag}: only --audio-sink takes the speakers");
        let silent: Vec<_> = log
            .events_named(names::TEST_ROUTE)
            .iter()
            .filter_map(|event| event.fields["silent"].as_str().map(str::to_owned))
            .collect();
        assert_eq!(silent, ["microphone"], "{flag}: the log says what is silent");
        assert_eq!(log.events_named(names::SOUND_DEVICE).len(), 0, "{flag}: no headphones line");
    }
    assert!(!is_test(&RunArgs { muted: true, ..RunArgs::default() }), "a mute is no test");
}

#[test]
fn a_recording_alone_is_answered_aloud_and_a_capture_alone_hears_nothing() {
    for (flag, args) in &tests()[..2] {
        let (recording, file) = (Fake::default(), Fake::default());
        let named = if args.audio_source.is_some() {
            Sound { capture: Some(shared(recording.clone())), ..Sound::default() }
        } else {
            Sound { playback: Some(shared(file.clone())), ..Sound::default() }
        };
        let (_, speakers, devices) = machine();
        let given = || {
            assert!(args.audio_sink.is_none(), "{flag}: a capture alone wants no device");
            devices
        };
        let (sound, log) = capture(|| of(args, named, true, given));
        let (Some(source), Some(sink)) = (sound.capture, sound.playback) else {
            assert!(args.audio_sink.is_some(), "{flag}: the recording is answered");
            assert_eq!(log.events_named(names::TEST_ROUTE).len(), 1, "{flag}: the microphone");
            continue;
        };
        let (_hears, _speaks) = (listen(&source), speak(&sink));
        assert_eq!((recording.opened(), speakers.opened()), ((1, true), (1, true)), "{flag}");
        assert_eq!(log.events.len(), 0, "{flag}: nothing to say: {:?}", log.events);
    }
}

#[test]
fn a_run_without_devices_or_without_a_speech_process_says_once_that_it_has_no_sound() {
    let speakers_alone = || {
        let mut devices = machine().2;
        devices.sound.capture = None;
        devices
    };
    for (reason, speech, devices, words, plays) in [
        ("no_devices", true, Devices::default(), "no sound on this operating system yet", false),
        ("no_devices", false, Devices::default(), "no sound on this operating system yet", false),
        ("no_microphone", true, speakers_alone(), "cannot hear on this operating system", true),
        ("no_speech", false, machine().2, "stay closed", false),
        ("no_speech", false, speakers_alone(), "stay closed", false),
    ] {
        let (sound, log) =
            capture(|| of(&RunArgs::default(), Sound::default(), speech, || devices));
        assert!(sound.capture.is_none(), "{reason}");
        assert_eq!(sound.playback.is_some(), plays, "{reason}");
        let said = log.events_named(names::SOUND_UNSERVED);
        assert_eq!((said.len(), log.events.len()), (1, 1), "once: {:?}", log.events);
        assert_eq!((&*said[0].level, said[0].fields["reason"].as_str()), ("WARN", Some(reason)));
        assert!(said[0].fields["message"].to_string().contains(words), "{said:?}");
    }
    let recording = RunArgs { audio_source: Some("wav:said.wav".to_owned()), ..RunArgs::default() };
    let (sound, log) = capture(|| of(&recording, Sound::default(), true, Devices::default));
    assert!(sound.playback.is_none());
    let said = log.events_named(names::SOUND_UNSERVED);
    assert_eq!(said[0].fields["reason"].as_str(), Some("no_speakers"), "{said:?}");
}

#[test]
fn a_run_started_muted_holds_nothing_back_here() {
    // The audio component of a muted run never starts capture before the unmute
    // (`tests/it/run.rs`), so the first start here is the unmute's and opens the microphone.
    let (microphone, speakers, devices) = machine();
    let muted = RunArgs { muted: true, ..RunArgs::default() };
    let sound = of(&muted, Sound::default(), true, || devices);
    let source = sound.capture.expect("a microphone");
    let unmuted = listen(&source);
    assert_eq!(microphone.opened(), (1, true), "the user unmuted");
    unmuted.stop();
    let _again = listen(&source);
    assert_eq!(microphone.opened(), (2, true), "a later mute holds nothing back");
    assert_eq!(speakers.opened(), (0, false));
}

#[test]
fn a_missing_or_lost_device_is_told_once_for_each_change_with_what_to_do() {
    let (microphone, speakers, devices) = machine();
    let at = clock();
    let sound = of_at(&at, &RunArgs::default(), Sound::default(), true, || devices);
    let mut hears = listen(&sound.capture.expect("a microphone"));
    let mut speaks = speak(&sound.playback.expect("speakers"));
    let ((), log) = capture(|| {
        // Not there, then connected, unplugged, and connected again; each looked at twice.
        for (stalled, count) in [(false, 0), (true, 0), (false, 1), (true, 1), (false, 2)] {
            for device in [&microphone, &speakers] {
                device.does(stalled, count);
            }
            for _ in 0..2 {
                let health = StreamHealth { stalled, devices: count, ..StreamHealth::default() };
                assert_eq!((hears.health(), speaks.health()), (health, health), "passed on");
            }
            at.advance(FIRST_BUFFER);
        }
    });
    let said = log.events_named(names::SOUND_DEVICE);
    assert_eq!(said.len(), log.events.len());
    for (device, never, now) in [
        ("microphone", "allow it in Settings > Microphone", "Eileen hears now"),
        ("speakers", "no speakers or headphones are connected", "Eileen can be heard now"),
    ] {
        let of_it: Vec<_> = said.iter().filter(|event| event.fields["device"] == device).collect();
        let states: Vec<_> =
            of_it.iter().filter_map(|event| event.fields["state"].as_str()).collect();
        assert_eq!(states, ["never_worked", "works", "stopped", "works"], "{device}");
        assert!(of_it.iter().all(|event| event.level == "WARN"), "the terminal shows each");
        let words: Vec<_> = of_it.iter().map(|event| event.fields["message"].to_string()).collect();
        assert!(words[0].contains(never), "{words:?}");
        assert!(words[1].contains(now) && !words[1].contains("again"), "never before: {words:?}");
        assert!(words[3].contains("again"), "{words:?}");
    }
}

#[test]
fn a_device_slow_to_give_its_first_buffer_is_not_told_as_missing() {
    let (microphone, _, devices) = machine();
    let at = clock();
    let sound = of_at(&at, &RunArgs::default(), Sound::default(), true, || devices);
    let source = sound.capture.expect("a microphone");
    let ((), log) = capture(|| {
        // A Bluetooth headset changes profile, three times over: muted and unmuted between.
        for _ in 0..3 {
            let mut hears = listen(&source);
            microphone.does(true, 0);
            for _ in 0..3 {
                at.advance(FIRST_BUFFER / 5);
                hears.health();
            }
            at.advance(FIRST_BUFFER / 5);
            microphone.does(false, 1);
            hears.health();
            hears.stop();
            microphone.does(false, 0);
        }
    });
    assert_eq!(log.events.len(), 0, "nothing was wrong: {:?}", log.events);
}

#[test]
fn a_microphone_still_missing_after_an_unmute_is_not_told_again() {
    let (microphone, _, devices) = machine();
    let at = clock();
    let sound = of_at(&at, &RunArgs::default(), Sound::default(), true, || devices);
    let source = sound.capture.expect("a microphone");
    let ((), log) = capture(|| {
        for works in [false, false, true] {
            let mut hears = listen(&source);
            microphone.does(false, 0);
            hears.health();
            microphone.does(!works, u32::from(works));
            at.advance(FIRST_BUFFER);
            hears.health();
            hears.stop();
        }
    });
    let said = log.events_named(names::SOUND_DEVICE);
    let states: Vec<_> = said.iter().filter_map(|event| event.fields["state"].as_str()).collect();
    assert_eq!(states, ["never_worked", "works"], "once each: {said:?}");
}

#[test]
fn a_microphone_lost_before_a_mute_is_not_told_again_as_missing_after_the_unmute() {
    let (microphone, _, devices) = machine();
    let at = clock();
    let sound = of_at(&at, &RunArgs::default(), Sound::default(), true, || devices);
    let source = sound.capture.expect("a microphone");
    let ((), log) = capture(|| {
        // It works, then is unplugged.
        let mut hears = listen(&source);
        microphone.does(false, 1);
        hears.health();
        microphone.does(true, 1);
        hears.health();
        hears.stop();
        // Muted and unmuted with it still unplugged: the new stream has never had a device.
        let mut hears = listen(&source);
        microphone.does(true, 0);
        at.advance(FIRST_BUFFER);
        hears.health();
        // Plugged in again.
        microphone.does(false, 1);
        hears.health();
        hears.stop();
    });
    let said = log.events_named(names::SOUND_DEVICE);
    let states: Vec<_> = said.iter().filter_map(|event| event.fields["state"].as_str()).collect();
    assert_eq!(states, ["stopped", "works"], "once each: {said:?}");
    let back = said.last().map(|event| event.fields["message"].to_string()).unwrap_or_default();
    assert!(back.contains("again"), "it had worked before: {back}");
}

/// A normal run's own devices on this Mac, by `cargo xtask test --owner`, which holds
/// `desktop.lock`. The speakers play exact silence, and the microphone's samples are counted in
/// memory and kept nowhere.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod owner_pc {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::thread;
    use std::time::Duration;

    use eileen_audio::StreamHealth;
    use eileen_runtime::cli::RunArgs;
    use eileen_stdx::clock::{Clock, SystemClock};
    use eileen_trace::names;
    use eileen_trace::test_support::capture;

    use super::super::{Sound, lock, of};
    use super::here;

    /// Run: `cargo xtask test --owner -p eileen-cli owner_pc::a_normal_run_on_a_mac`. Two seconds
    /// of silence; nobody has to be there. A microphone this Mac keeps from the terminal it runs
    /// in is told as refused and never opened, and the test says so.
    #[test]
    fn a_normal_run_on_a_mac_opens_its_default_devices_or_says_why_not() {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let (samples_in, samples_out) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let (counted_in, counted_out) = (Arc::clone(&samples_in), Arc::clone(&samples_out));
        let (health, log) = capture(|| {
            let sound = of(&RunArgs::default(), Sound::default(), true, false, &clock, here);
            let (Some(source), Some(sink)) = (sound.capture, sound.playback) else {
                panic!("a Mac has both")
            };
            let mut hears = lock(&source)
                .start(Box::new(move |buffer, _| {
                    counted_in.fetch_add(u64::try_from(buffer.len()).unwrap(), Ordering::Relaxed);
                }))
                .unwrap();
            let mut speaks = lock(&sink)
                .start(Box::new(move |out, _| {
                    out.fill(0.0);
                    counted_out.fetch_add(u64::try_from(out.len()).unwrap(), Ordering::Relaxed);
                }))
                .unwrap();
            for _ in 0..200 {
                thread::park_timeout(Duration::from_millis(10));
            }
            let health = (hears.health(), speaks.health());
            hears.stop();
            speaks.stop();
            health
        });
        let (microphone, speakers): (StreamHealth, StreamHealth) = health;
        assert!(samples_out.load(Ordering::Relaxed) > 0 && speakers.devices == 1, "{speakers:?}");
        let told: Vec<_> = log
            .events_named(names::SOUND_DEVICE)
            .iter()
            .filter_map(|event| event.fields.get("state").and_then(|state| state.as_str()))
            .map(str::to_owned)
            .collect();
        if microphone.refused.is_some() {
            assert_eq!(samples_in.load(Ordering::Relaxed), 0, "a refused microphone stays closed");
            assert!(told.iter().any(|state| state == "refused"), "{told:?}");
        } else {
            assert!(samples_in.load(Ordering::Relaxed) > 0, "{microphone:?}");
        }
    }
}
