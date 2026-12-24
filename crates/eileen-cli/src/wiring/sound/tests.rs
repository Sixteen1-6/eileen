//! Which runs get a real device, that `--muted` holds nothing back here, and what a person is
//! told. The devices here are the tests' own: nothing in this file opens a real one, and the one
//! test that makes this system's never starts them.

use std::sync::{Arc, Mutex};

use eileen_audio::{
    AudioError, AudioSink, AudioSource, AudioStream, CaptureCallback, RenderCallback, SharedSink,
    SharedSource, StreamFormat, StreamHealth,
};
use eileen_contracts::ids::WallTime;
use eileen_runtime::cli::RunArgs;
use eileen_stdx::clock::{Clock, ManualClock};
use eileen_trace::names;
use eileen_trace::test_support::capture;

use super::{Devices, FIRST_BUFFER, MADE, Sound, devices, is_test, lock, shared};

/// A clock the test moves, as the run's.
fn clock() -> Arc<ManualClock> {
    Arc::new(ManualClock::new(WallTime(0)))
}

/// [`super::of`] on `at`.
fn of_at(
    at: &Arc<ManualClock>,
    args: &RunArgs,
    named: Sound,
    speech: bool,
    devices: impl FnOnce() -> Devices,
) -> Sound {
    let at: Arc<dyn Clock> = Arc::<ManualClock>::clone(at);
    super::of(args, named, speech, &at, devices)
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

/// A microphone and speakers, and the machine that has them.
fn machine() -> (Fake, Fake, Devices) {
    let (microphone, speakers) = (Fake::default(), Fake::default());
    let sound = Sound {
        capture: Some(shared(microphone.clone())),
        playback: Some(shared(speakers.clone())),
    };
    (microphone, speakers, Devices { sound, privacy: "Settings > Microphone" })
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
    assert!(said[0].fields["message"].to_string().contains("headphones"), "{said:?}");
    assert_eq!(log.events_named(names::TEST_ROUTE).len(), 0, "nothing of a test");
}

#[test]
fn this_system_s_devices_are_made_and_none_opened() {
    let Devices { sound, privacy } = devices();
    // Asking for a format could reach the device on some systems, and a start would open it.
    let made = (sound.capture.is_some(), sound.playback.is_some());
    assert_eq!(made, MADE, "what this system's own `devices` says it makes");
    assert!(!made.0 || !privacy.is_empty(), "a microphone comes with where to allow it");
}

/// Eileen asks the audio server itself, so no portal or privacy switch is known to refuse her, and
/// a person is not sent to look for one. The words are this system's; the microphone is not.
#[cfg(target_os = "linux")]
#[test]
fn a_person_on_linux_is_sent_to_the_sound_settings_and_to_no_privacy_switch() {
    let (microphone, _, mut machine) = machine();
    machine.privacy = devices().privacy;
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
            Sound { capture: Some(shared(recording.clone())), playback: None }
        } else {
            Sound { capture: None, playback: Some(shared(file.clone())) }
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
