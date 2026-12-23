//! What `eileen run` hears with and speaks through (BUILD.md sections 2.8 and 4.7): this
//! computer's default microphone and speakers in a normal run, and never the microphone in a
//! test's.
//!
//! - **A normal run** gets both default devices from [`devices`], one small function for each
//!   operating system: both on Windows, the speakers alone on Linux (WP10 left its microphone out
//!   until the speech process runs its models), none yet on macOS, where the default devices of
//!   `eileen_audio` join in that OS's own function and the test's expectation beside it, once
//!   that crate exports them on macOS too. Making them opens nothing: the audio component does,
//!   when it starts. Where an end is missing the run says once, in plain words, what it cannot do.
//! - **A test never listens to the room.** Any flag for tests ([`is_test`]) keeps the real
//!   microphone closed: `--audio-source` names what the run hears, and without it the run hears
//!   nothing and the log says so (`test.route` with `silent`). A recording beside the room's
//!   noise would hear both, and a test that forgot a flag would hear whoever sits there.
//!   [`is_test`] names every flag of the run, so a new one does not compile until someone has
//!   said which kind it is.
//! - **Only `--audio-sink` takes the speakers away.** Without it any run plays through the real
//!   ones, a test's too, as WP10's speakers on Linux first did: `--audio-source` alone is a
//!   recording heard and answered aloud, and a stub run with neither flag speaks aloud and hears
//!   nothing. So every test in this crate that starts `eileen` gives `--audio-sink`
//!   (`tests/it/support.rs` checks each command line), and a test of the whole wiring here never
//!   asks for the real [`devices`].
//! - **Nobody to hear.** A run with no speech process opens neither device: a microphone nobody
//!   listens to stays closed.
//! - **Mute holds before the first sample.** The audio component starts capture before the core's
//!   first step tells it otherwise. In a run started with `--muted` that first start therefore
//!   opens nothing, and only an unmute opens the microphone. A mute that comes while the device
//!   opens is the audio component's to hold
//!   (`eileen_audio::device::tests::a_mute_while_the_microphone_opens_never_starts_it`). When a
//!   run can resume a mute from a checkpoint, it has to say so here as `--muted` does.
//! - **In a person's words.** A device that is missing, refused, lost or back is a line of the
//!   log at the level the terminal shows, once for each change, saying what to do; what was told
//!   last is kept across a mute, so an unmute with the microphone still missing is no news. A
//!   device gets the device thread's 5 s for its first buffer before it counts as missing, as a
//!   Bluetooth headset needs. It names no device, since a device's name can hold a person's. What it cannot say yet: whether a
//!   microphone is missing or refused, since the audio component gets one kind of failure for
//!   both; and that one gives nothing but silence, as a switch on a headset makes it. Neither
//!   reaches the HUD, since no contract carries it.
//! - **Headphones for now.** Nothing takes Eileen's own voice out of what the microphone hears:
//!   the loopback of the speakers and the echo canceller are a later part. On open speakers she
//!   would hear her own answer, take it for the user and answer that, or be stopped by it. The
//!   first line of a run with both real devices says so.
//!
//! Prior art read, ideas only: Handy (`src-tauri/src/managers/audio.rs` and `notices.rs`, commit
//! da0efb5e43), Zed (`crates/audio/src/audio_pipeline.rs` and
//! `crates/livekit_client/src/lib.rs`, commit 424843ec7f), `LiveKit`'s Rust SDK
//! (`livekit/src/platform_audio/mod.rs` and `livekit/tests/platform_audio_test.rs`, commit
//! 3e9c6ef265) and OBS Studio (`plugins/win-wasapi/win-wasapi.cpp`, commit 8057a2e642).
//! docs/wp/WP2-runtime.md says what was taken and what is better here.

use std::fmt;
use std::mem;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_audio::{
    AudioError, AudioSink, AudioSource, AudioStream, CaptureCallback, RenderCallback, SharedSink,
    SharedSource, StreamFormat, StreamHealth,
};
use eileen_runtime::cli::RunArgs;
use eileen_stdx::clock::Clock;
use eileen_trace::names;

/// What a device's stream gets for its first buffer before a person is told it never worked: the
/// device thread's own allowance (`FIRST_BUFFER` in `eileen-audio`'s `device/keeper.rs`, which
/// that crate keeps to itself), since a Bluetooth headset changes profile when its microphone
/// opens. The stream counts as stalled after 2 s, before the device thread gives up on it.
const FIRST_BUFFER: Duration = Duration::from_secs(5);

/// Where the audio component captures and plays; an end that is not there is silent.
#[derive(Default)]
pub struct Sound {
    /// The microphone, or the recording that stands in for it.
    pub capture: Option<SharedSource>,
    /// The speakers, or the file that stands in for them.
    pub playback: Option<SharedSink>,
}

impl fmt::Debug for Sound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sound")
            .field("capture", &self.capture.is_some())
            .field("playback", &self.playback.is_some())
            .finish()
    }
}

/// An operating system's default devices, made and not opened.
#[derive(Debug, Default)]
pub struct Devices {
    /// The default microphone and speakers, each missing where Eileen has none here yet.
    pub sound: Sound,
    /// Where a person lets programs use the microphone, as this system's settings name it.
    pub privacy: &'static str,
}

/// Which ends [`devices`] makes here, the microphone's and the speakers', for its test.
#[cfg(all(test, windows))]
const MADE: (bool, bool) = (true, true);

/// Windows' default microphone and speakers.
#[cfg(windows)]
#[must_use]
pub fn devices() -> Devices {
    let (capture, playback) = (eileen_audio::microphone(), eileen_audio::speakers());
    Devices {
        sound: Sound { capture: Some(capture), playback: Some(playback) },
        privacy: "Settings > Privacy & security > Microphone, desktop apps included",
    }
}

#[cfg(all(test, target_os = "linux"))]
const MADE: (bool, bool) = (false, true);

/// Linux's default speakers. Its microphone is `Some(eileen_audio::microphone())` in place of
/// `None`, and `true` first in its `MADE`, once WP10 wants it opened.
#[cfg(target_os = "linux")]
#[must_use]
pub fn devices() -> Devices {
    Devices {
        sound: Sound { capture: None, playback: Some(eileen_audio::speakers()) },
        privacy: "the desktop's privacy settings",
    }
}

#[cfg(all(test, target_os = "macos"))]
const MADE: (bool, bool) = (false, false);

/// macOS': none until `eileen_audio` has its `microphone` and `speakers`, which go here as on
/// Windows, with `(true, true)` in its `MADE`. That crate's root exports them on Windows and Linux
/// alone today, so the Mac's part has to add macOS to that `cfg`.
#[cfg(target_os = "macos")]
#[must_use]
pub fn devices() -> Devices {
    Devices {
        sound: Sound::default(),
        privacy: "System Settings > Privacy & Security > Microphone",
    }
}

#[cfg(all(test, not(any(windows, target_os = "linux", target_os = "macos"))))]
const MADE: (bool, bool) = (false, false);

/// Any other system's: none.
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
#[must_use]
pub fn devices() -> Devices {
    Devices::default()
}

/// Whether `args` make the run a test, which opens no real device.
#[must_use]
pub const fn is_test(args: &RunArgs) -> bool {
    // Every flag by its name, so a new one does not compile until it is on one side or the other.
    let RunArgs {
        audio_source,
        audio_sink,
        stub_speech,
        stub_harness,
        replay_models,
        test_harness,
        data_dir: _,
        muted: _,
        no_hud: _,
        console: _,
    } = args;
    audio_source.is_some()
        || audio_sink.is_some()
        || stub_speech.is_some()
        || stub_harness.is_some()
        || replay_models.is_some()
        || *test_harness
}

/// The sound of a run with `args`: what its flags `named`, and in place of an end they do not
/// name the real one `devices` gives, when the run has a speech process (`speech`). The
/// microphone is never a test's, and `devices` is not called when no end wants it.
#[must_use]
pub fn of(
    args: &RunArgs,
    named: Sound,
    speech: bool,
    clock: &Arc<dyn Clock>,
    devices: impl FnOnce() -> Devices,
) -> Sound {
    let wants = Wants { microphone: !is_test(args), speakers: args.audio_sink.is_none() };
    if !wants.microphone && named.capture.is_none() {
        tracing::warn!(
            name: names::TEST_ROUTE,
            silent = "microphone",
            "this run is a test with no recording, so it hears nothing: a test never listens to \
             the room",
        );
    }
    // A run that wants the microphone has no `--audio-sink`, so it wants the speakers too.
    let real = if wants.speakers {
        real(wants, speech, args.muted, clock, devices())
    } else {
        Sound::default()
    };
    Sound { capture: named.capture.or(real.capture), playback: named.playback.or(real.playback) }
}

/// The ends no flag names, which a run takes from its devices.
#[derive(Clone, Copy)]
struct Wants {
    microphone: bool,
    speakers: bool,
}

/// The real `devices` a run `wants`, for a run with a speech process, and nothing without one.
/// The microphone of a run started `muted` opens only once it is unmuted.
fn real(
    wants: Wants,
    speech: bool,
    muted: bool,
    clock: &Arc<dyn Clock>,
    devices: Devices,
) -> Sound {
    let Devices { sound: Sound { capture, playback }, privacy } = devices;
    let capture = capture.filter(|_| wants.microphone);
    let playback = playback.filter(|_| wants.speakers);
    if !speech && (capture.is_some() || playback.is_some()) {
        tracing::warn!(
            name: names::SOUND_UNSERVED,
            reason = "no_speech",
            "Eileen neither hears nor speaks in this run, since it has no speech process: the \
             microphone and the speakers stay closed.",
        );
        return Sound::default();
    }
    let missing = match (
        wants.microphone && capture.is_none(),
        wants.speakers && playback.is_none(),
    ) {
        (true, true) => Some((
            "no_devices",
            "There is no sound on this operating system yet: Eileen cannot use its microphone or \
             its speakers, so she neither hears nor speaks.",
        )),
        (true, false) => Some((
            "no_microphone",
            "Eileen cannot hear on this operating system yet: she speaks through the speakers, \
             and has no microphone here.",
        )),
        (false, true) => Some((
            "no_speakers",
            "Eileen cannot speak aloud on this operating system yet: she has no speakers here.",
        )),
        (false, false) => None,
    };
    if let Some((reason, said)) = missing {
        tracing::warn!(name: names::SOUND_UNSERVED, reason, "{said}");
    }
    if capture.is_some() && playback.is_some() {
        tracing::warn!(
            name: names::SOUND_DEVICE,
            "Eileen listens to the default microphone and speaks through the default speakers. \
             Wear headphones for now: on open speakers she would hear herself.",
        );
    }
    let microphone = Words {
        device: "microphone",
        never: format!(
            "Eileen hears nothing: no microphone is connected, or this computer does not let her \
             use it. Connect one, or allow it in {privacy}. She listens as soon as it works."
        ),
        stopped: format!(
            "Eileen stopped hearing: the microphone was unplugged, turned off or refused. She \
             listens again as soon as one works. If it is connected, look in {privacy}."
        ),
        now: "Eileen hears now: the microphone works.",
        back: "Eileen hears again: the microphone works.",
        told: Mutex::new(None),
    };
    let speakers = Words {
        device: "speakers",
        never: "Eileen cannot be heard: no speakers or headphones are connected that work. She \
                speaks aloud as soon as some do."
            .to_owned(),
        stopped: "Eileen cannot be heard any more: the speakers or headphones were unplugged or \
                  turned off. She speaks aloud again as soon as some work."
            .to_owned(),
        now: "Eileen can be heard now: the speakers or headphones work.",
        back: "Eileen can be heard again: the speakers or headphones work.",
        told: Mutex::new(None),
    };
    let (microphone, speakers) = (Arc::new(microphone), Arc::new(speakers));
    let heard = |end| -> SharedSource {
        shared(Told { end, words: Arc::clone(&microphone), clock: Arc::clone(clock) })
    };
    Sound {
        capture: capture.map(heard).map(|source| -> SharedSource {
            if muted { shared(Held { source, muted }) } else { source }
        }),
        playback: playback.map(|end| -> SharedSink {
            shared(Told { end, words: speakers, clock: Arc::clone(clock) })
        }),
    }
}

fn shared<T>(end: T) -> Arc<Mutex<T>> {
    Arc::new(Mutex::new(end))
}

fn lock<T: ?Sized>(end: &Mutex<T>) -> MutexGuard<'_, T> {
    end.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The microphone of a run started muted: its first start, the one the core's first step takes
/// back, opens nothing.
struct Held {
    source: SharedSource,
    muted: bool,
}

impl AudioSource for Held {
    fn format(&self) -> StreamFormat {
        lock(&self.source).format()
    }

    fn start(&mut self, on_buffer: CaptureCallback) -> Result<Box<dyn AudioStream>, AudioError> {
        if mem::take(&mut self.muted) {
            return Ok(Box::new(Nothing));
        }
        lock(&self.source).start(on_buffer)
    }
}

/// A stream that gives nothing.
struct Nothing;

impl AudioStream for Nothing {
    fn stop(self: Box<Self>) {}
}

/// What a person is told of one end's device, and what they were told last.
struct Words {
    device: &'static str,
    /// None has worked since the stream started.
    never: String,
    /// The one that worked is gone.
    stopped: String,
    /// One works, after none had.
    now: &'static str,
    /// One works again, after one had stopped.
    back: &'static str,
    /// What the person was told last, kept across this end's streams: a mute ends the
    /// microphone's, and an unmute with it still missing is no news.
    told: Mutex<Option<State>>,
}

/// How a device does, as a person is told.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    NeverWorked,
    Stopped,
    Works,
}

impl Words {
    /// Tells the person of `state` if it is news to them.
    fn tell(&self, state: State) {
        let mut told = lock(&self.told);
        let before = *told;
        let (name, said) = match (before, state) {
            (None | Some(State::Works), State::Works)
            | (Some(State::NeverWorked), State::NeverWorked)
            // After a stop, a stream that has never had a device is still news to nobody: an
            // unmute makes a fresh stream, but it is the same missing device, and its return is
            // told as "again".
            | (Some(State::Stopped), State::Stopped | State::NeverWorked) => return,
            (None | Some(State::Works), State::NeverWorked) => {
                ("never_worked", self.never.as_str())
            }
            (None | Some(State::Works | State::NeverWorked), State::Stopped) => {
                ("stopped", self.stopped.as_str())
            }
            (Some(State::NeverWorked), State::Works) => ("works", self.now),
            (Some(State::Stopped), State::Works) => ("works", self.back),
        };
        *told = Some(state);
        drop(told);
        // A warning when it works again too: the terminal shows no less, and it told the rest.
        tracing::warn!(name: names::SOUND_DEVICE, device = self.device, state = name, "{said}");
    }
}

/// An end whose streams tell a person how their device does.
struct Told<T: ?Sized> {
    words: Arc<Words>,
    clock: Arc<dyn Clock>,
    end: Arc<Mutex<T>>,
}

impl<T: ?Sized> Told<T> {
    fn stream(&self, stream: Box<dyn AudioStream>) -> Box<dyn AudioStream> {
        let (words, clock) = (Arc::clone(&self.words), Arc::clone(&self.clock));
        let started = mono(&*clock);
        Box::new(ToldStream { stream, words, clock, started })
    }
}

impl AudioSource for Told<dyn AudioSource> {
    fn format(&self) -> StreamFormat {
        lock(&self.end).format()
    }

    fn start(&mut self, on_buffer: CaptureCallback) -> Result<Box<dyn AudioStream>, AudioError> {
        let started = lock(&self.end).start(on_buffer)?;
        Ok(self.stream(started))
    }
}

impl AudioSink for Told<dyn AudioSink> {
    fn format(&self) -> StreamFormat {
        lock(&self.end).format()
    }

    fn start(&mut self, fill: RenderCallback) -> Result<Box<dyn AudioStream>, AudioError> {
        let started = lock(&self.end).start(fill)?;
        Ok(self.stream(started))
    }
}

fn mono(clock: &dyn Clock) -> Duration {
    Duration::from_nanos(clock.mono().0)
}

/// A device's stream. The audio component asks for its health at least once a second while it
/// runs, so what changed since the last time is said then.
struct ToldStream {
    stream: Box<dyn AudioStream>,
    words: Arc<Words>,
    clock: Arc<dyn Clock>,
    started: Duration,
}

impl AudioStream for ToldStream {
    fn stop(self: Box<Self>) {
        self.stream.stop();
    }

    fn health(&mut self) -> StreamHealth {
        let health = self.stream.health();
        let state = match (health.stalled, health.devices) {
            // Not a buffer yet, and not long enough to say it is missing.
            (false, 0) => None,
            (true, 0) => (mono(&*self.clock).saturating_sub(self.started) >= FIRST_BUFFER)
                .then_some(State::NeverWorked),
            (true, _) => Some(State::Stopped),
            (false, _) => Some(State::Works),
        };
        if let Some(state) = state {
            self.words.tell(state);
        }
        health
    }
}

#[cfg(test)]
mod tests;
