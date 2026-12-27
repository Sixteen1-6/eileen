//! What `eileen run` hears with and speaks through (BUILD.md sections 2.8 and 4.7): this
//! computer's default microphone and speakers in a normal run, and never the microphone in a
//! test's.
//!
//! - **A normal run** gets both default devices from [`devices`], one small function for each
//!   operating system: both on Windows, on Linux and on a Mac with Apple silicon (Core Audio,
//!   through `eileen-audio-mac`), though nothing listens to the microphone until the speech
//!   process runs its models; none on any other system, an Intel Mac included. Making them opens
//!   nothing: the audio component does, when it starts. Where an end is missing the run says
//!   once, in plain words, what it cannot do.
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
//! - **Mute holds before the first sample.** The core takes its first step before any component
//!   starts, so in a run started with `--muted` the mute is waiting when the audio component
//!   starts, and it never starts capture; only an unmute opens the microphone
//!   (`tests/it/run.rs`, `a_run_started_muted_opens_the_real_microphone_only_once_it_is_unmuted`).
//!   So every start here opens the device. A mute that comes while the device opens is the audio
//!   component's to hold
//!   (`eileen_audio::device::tests::a_mute_while_the_microphone_opens_never_starts_it`).
//! - **In a person's words.** A device that is missing, refused, lost or back is a line of the
//!   log at the level the terminal shows, once for each change, saying what to do; what was told
//!   last is kept across a mute, so an unmute with the microphone still missing is no news. A
//!   device gets the device thread's 5 s for its first buffer before it counts as missing, as a
//!   Bluetooth headset needs. It names no device, since a device's name can hold a person's.
//! - **Refused is not missing.** A microphone the system keeps from Eileen
//!   (`StreamHealth::refused`, read by the device thread before each open, on macOS today) is told
//!   at the first look, not after the 5 s, with why (never asked, refused, or a rule the person
//!   cannot change) and where to allow it: on a Mac the switch of the app the run was started
//!   from, its terminal, since macOS holds that app responsible. It stays closed and opens within
//!   seconds of being allowed, and gets the 5 s for its first buffer from then.
//! - **Asked once, by a person at a terminal.** `docs/MACOS.md` section 3 asks when the person
//!   turns listening on, and a person who types `eileen run` at a terminal, not muted, does. So a
//!   run whose input and output are a terminal ([`foreground`]), not `--muted`, on a system that
//!   never asked them (`Refusal::NotAsked`, from [`Devices::asking`]), says in one line what it
//!   asks and why, and has the system ask, before the audio component opens the microphone
//!   ([`asks`] is the rule, tested in every case). A yes opens it within seconds with no restart;
//!   a no is told as refused. A background start, a muted run, a test and a microphone already
//!   allowed or refused never ask; macOS lists an app under its switch only once that app has
//!   asked, so such a run tells the person how to be asked. What it cannot say yet: whether a
//!   microphone
//!   that gives nothing but silence, as a switch on a headset makes it, is missing or refused on
//!   Windows and Linux, where the audio component gets one kind of failure for both. None of it
//!   reaches the HUD or a `UserError`, since no contract carries it.
//! - **Her own voice is taken out.** The audio component cancels the echo of what the speakers
//!   play in what the microphone hears (`eileen-audio`'s `echo`), against the system's loopback
//!   where [`devices`] gives one (Windows and Linux), and her own PCM where it does not (macOS,
//!   whose loopback, a Core Audio tap, needs a permission of its own, docs/MACOS.md section 3).
//!   The first line of a run with both real devices says what is taken out ([`heard_line`]):
//!   without a loopback, music or a video the computer plays still reaches her, so it suggests
//!   headphones while one plays. A test's recording never comes with the real loopback.
//! - **Other programs that use sound.** On a Mac a run with the real microphone also gets a look
//!   at who else captures or plays (`eileen_audio::elsewhere`), so a call in another app keeps
//!   Eileen quiet. Windows and Linux have no such look yet.
//!
//! Prior art read, ideas only: Handy (`src-tauri/src/managers/audio.rs` and `notices.rs`, commit
//! da0efb5e43), Zed (`crates/audio/src/audio_pipeline.rs` and
//! `crates/livekit_client/src/lib.rs`, commit 424843ec7f), `LiveKit`'s Rust SDK
//! (`livekit/src/platform_audio/mod.rs` and `livekit/tests/platform_audio_test.rs`, commit
//! 3e9c6ef265) and OBS Studio (`plugins/win-wasapi/win-wasapi.cpp`, commit 8057a2e642). For the
//! Mac's refusal: Handy (`src/components/onboarding/usePermissions.ts` and
//! `src-tauri/src/notices.rs`, commit cbde284ecd) and screenpipe
//! (`crates/screenpipe-core/src/permissions.rs`, commit 35d8627cb8).
//! docs/wp/WP2-runtime.md says what was taken and what is better here.

use std::fmt;
use std::io::IsTerminal;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use eileen_audio::elsewhere::Look;
use eileen_audio::{
    AudioError, AudioSink, AudioSource, AudioStream, CaptureCallback, Refusal, RenderCallback,
    SharedSink, SharedSource, StreamFormat, StreamHealth,
};
use eileen_runtime::cli::RunArgs;
use eileen_stdx::clock::Clock;
use eileen_trace::names;

use super::Platform;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub(crate) mod check;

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
    /// What the speakers play, echo cancellation's reference of all this computer sounds: the
    /// real loopback where the system has one (Windows and Linux), taken only with the real
    /// microphone. Without it, as on macOS, Eileen's own PCM is the reference.
    pub loopback: Option<SharedSource>,
    /// What other programs do with sound, where this system tells (macOS), taken only with the
    /// real microphone: a call there keeps Eileen quiet, and a test must not depend on what else
    /// runs on the computer.
    pub elsewhere: Option<Look>,
}

impl fmt::Debug for Sound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sound")
            .field("capture", &self.capture.is_some())
            .field("playback", &self.playback.is_some())
            .field("loopback", &self.loopback.is_some())
            .field("elsewhere", &self.elsewhere.is_some())
            .finish()
    }
}

/// An operating system's default devices, made and not opened.
#[derive(Debug, Default)]
pub struct Devices {
    /// The default microphone and speakers, each missing where Eileen has none here yet.
    pub sound: Sound,
    /// Where a person sees to a microphone that does not work: where this system's settings let
    /// programs use it, by their own name, or its sound settings where no such switch is known.
    pub privacy: &'static str,
    /// How this system asks the person whether Eileen may use the microphone, where it asks
    /// before a program may: macOS. Neither read nor called until a run wants the microphone.
    pub asking: Option<Box<dyn Asks>>,
}

/// A system that asks the person before a program may use the microphone, as macOS does.
pub trait Asks: fmt::Debug + Send {
    /// Why the system keeps the microphone from Eileen now, or `None` where it lets her. It never
    /// asks the person.
    fn access(&self) -> Option<Refusal>;

    /// Has the system ask the person, if they were never asked, and returns at once. A yes
    /// reaches the device thread, which reads the state before each open and opens the
    /// microphone within seconds, with no restart.
    fn ask(&self);
}

/// Whether a run asks the person for the microphone before it opens: only one started in the
/// `foreground`, by a person at a terminal, and not `muted`, which is that person turning
/// listening on (docs/MACOS.md section 3), and only while the system never asked them (`access`).
/// A background start, a muted one and a microphone already allowed or refused never ask.
#[must_use]
pub const fn asks(foreground: bool, muted: bool, access: Option<Refusal>) -> bool {
    foreground && !muted && matches!(access, Some(Refusal::NotAsked))
}

/// Whether this run was started by a person at a terminal: its input and its output both are
/// one. A start at sign-in, by a service or through a pipe has neither, and so never asks.
#[must_use]
pub fn foreground() -> bool {
    std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// Which ends [`devices`] makes here, the microphone's and the speakers', for its test.
#[cfg(all(test, windows))]
const MADE: (bool, bool) = (true, true);

/// Windows' default microphone and speakers.
#[cfg(windows)]
#[must_use]
pub fn devices(_platform: &Platform) -> Devices {
    let (capture, playback) = (eileen_audio::microphone(), eileen_audio::speakers());
    let loopback = Some(eileen_audio::loopback());
    Devices {
        sound: Sound {
            capture: Some(capture),
            playback: Some(playback),
            loopback,
            elsewhere: None,
        },
        privacy: "Settings > Privacy & security > Microphone, desktop apps included",
        asking: None,
    }
}

#[cfg(all(test, target_os = "linux"))]
const MADE: (bool, bool) = (true, true);

/// Linux's default microphone and speakers. Eileen reaches both at the audio server's own socket,
/// so no portal or privacy switch is known to refuse her, and a person is sent to the sound
/// settings. Whether GNOME's microphone switch governs a program outside a sandbox is not checked.
/// Their streams' threads ask `RealtimeKit` for real time over `platform`'s bridge, the process's
/// one, as they open; on Windows and on a Mac the system's own calls need nothing from here.
#[cfg(target_os = "linux")]
#[must_use]
pub fn devices(platform: &Platform) -> Devices {
    let threads = eileen_audio::AudioThreads::on(platform.bridge());
    let capture = eileen_audio::microphone(&threads);
    let playback = eileen_audio::speakers(&threads);
    let loopback = Some(eileen_audio::loopback(&threads));
    Devices {
        sound: Sound {
            capture: Some(capture),
            playback: Some(playback),
            loopback,
            elsewhere: None,
        },
        privacy: "the desktop's sound settings",
        asking: None,
    }
}

#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
const MADE: (bool, bool) = (true, true);

/// Whether [`devices`] here comes with a way to ask the person for the microphone, for its test.
#[cfg(all(test, target_os = "macos", target_arch = "aarch64"))]
const ASKS: bool = true;

#[cfg(all(test, not(all(target_os = "macos", target_arch = "aarch64"))))]
const ASKS: bool = false;

/// The Mac's default microphone and speakers, through Core Audio (`eileen-audio-mac`), on Apple
/// silicon, the only Mac Eileen supports. macOS lets the app it holds responsible use the
/// microphone, not Eileen: the terminal a run was started from, until Eileen is an app of her own,
/// so that is the switch a person is sent to.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[must_use]
pub fn devices(_platform: &Platform) -> Devices {
    let (capture, playback) = (eileen_audio::microphone(), eileen_audio::speakers());
    Devices {
        // No loopback: macOS' Core Audio tap is not built, and needs its own permission
        // (docs/MACOS.md section 3), so her own PCM is the reference.
        sound: Sound {
            capture: Some(capture),
            playback: Some(playback),
            loopback: None,
            elsewhere: Some(eileen_audio::elsewhere::programs()),
        },
        privacy: "System Settings > Privacy & Security > Microphone, under the app this run was \
                  started from, such as its terminal",
        asking: Some(Box::new(Mac)),
    }
}

/// macOS' question for the microphone (`AVCaptureDevice` audio access), through
/// `eileen-audio-mac`.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[derive(Debug)]
struct Mac;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
impl Asks for Mac {
    fn access(&self) -> Option<Refusal> {
        refusal(eileen_audio_mac::microphone_access())
    }

    fn ask(&self) {
        // What the state was is read again by the device thread before it opens.
        let _was = eileen_audio_mac::ask_for_microphone();
    }
}

/// Why macOS keeps the microphone from Eileen, as `eileen-audio`'s Core Audio devices say it.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const fn refusal(access: eileen_audio_mac::MicrophoneAccess) -> Option<Refusal> {
    use eileen_audio_mac::MicrophoneAccess;
    match access {
        MicrophoneAccess::Allowed => None,
        MicrophoneAccess::Undecided => Some(Refusal::NotAsked),
        MicrophoneAccess::Denied => Some(Refusal::Denied),
        MicrophoneAccess::Restricted => Some(Refusal::Restricted),
    }
}

#[cfg(all(
    test,
    not(any(windows, target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))
))]
const MADE: (bool, bool) = (false, false);

/// Any other system's, an Intel Mac's included: none.
#[cfg(not(any(windows, target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))))]
#[must_use]
pub fn devices(_platform: &Platform) -> Devices {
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
        show_unnamed: _,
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
/// microphone is never a test's, and `devices` is not called when no end wants it. A run started
/// in the `foreground` ([`foreground`]) asks for the microphone first where [`asks`] says so.
#[must_use]
pub fn of(
    args: &RunArgs,
    named: Sound,
    speech: bool,
    foreground: bool,
    clock: &Arc<dyn Clock>,
    devices: impl FnOnce() -> Devices,
) -> Sound {
    let wants = Wants {
        microphone: !is_test(args),
        speakers: args.audio_sink.is_none(),
        start: Start { foreground, muted: args.muted },
    };
    if !wants.microphone && named.capture.is_none() {
        tracing::warn!(
            name: names::TEST_ROUTE,
            silent = "microphone",
            "this run is a test with no recording, so it hears nothing: a test never listens to \
             the room",
        );
    }
    // A run that wants the microphone has no `--audio-sink`, so it wants the speakers too.
    let real =
        if wants.speakers { real(wants, speech, clock, devices()) } else { Sound::default() };
    // The real loopback goes only with the real microphone, never beside a test's recording.
    let (loopback, elsewhere) =
        if named.capture.is_none() { (real.loopback, real.elsewhere) } else { (None, None) };
    Sound {
        capture: named.capture.or(real.capture),
        playback: named.playback.or(real.playback),
        loopback,
        elsewhere,
    }
}

/// The ends no flag names, which a run takes from its devices.
#[derive(Clone, Copy)]
struct Wants {
    microphone: bool,
    speakers: bool,
    start: Start,
}

/// How a run was started, which says whether it may ask for the microphone.
#[derive(Clone, Copy)]
struct Start {
    /// By a person at a terminal.
    foreground: bool,
    /// With `--muted`.
    muted: bool,
}

/// The real `devices` a run `wants`, for a run with a speech process, and nothing without one.
fn real(wants: Wants, speech: bool, clock: &Arc<dyn Clock>, devices: Devices) -> Sound {
    let Devices { sound: Sound { capture, playback, loopback, elsewhere }, privacy, asking } =
        devices;
    let capture = capture.filter(|_| wants.microphone);
    let loopback = loopback.filter(|_| capture.is_some());
    let elsewhere = elsewhere.filter(|_| capture.is_some());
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
    missing(wants.microphone && capture.is_none(), wants.speakers && playback.is_none());
    if capture.is_some() && playback.is_some() {
        tracing::warn!(name: names::SOUND_DEVICE, "{}", heard_line(loopback.is_some()));
    }
    // Before the audio component opens the microphone, so the question is up when it first looks.
    let asked = capture.is_some() && asking.is_some_and(|system| ask(wants.start, &*system));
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
        privacy,
        asked,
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
        privacy,
        asked: false,
        told: Mutex::new(None),
    };
    let (microphone, speakers) = (Arc::new(microphone), Arc::new(speakers));
    let heard = |end| -> SharedSource {
        shared(Told { end, words: Arc::clone(&microphone), clock: Arc::clone(clock) })
    };
    Sound {
        capture: capture.map(heard),
        playback: playback.map(|end| -> SharedSink {
            shared(Told { end, words: speakers, clock: Arc::clone(clock) })
        }),
        loopback,
        elsewhere,
    }
}

/// The first line of a run that hears and speaks through real devices: what echo cancellation
/// takes out of what she hears, with the `loopback` (everything this computer plays) or without
/// it (her own voice alone).
#[must_use]
pub const fn heard_line(loopback: bool) -> &'static str {
    if loopback {
        "Eileen listens to the default microphone and speaks through the default speakers. She \
         takes her own voice and whatever else this computer plays out of what she hears, once \
         she has spoken for a few seconds and learned the room."
    } else {
        "Eileen listens to the default microphone and speaks through the default speakers. She \
         takes her own voice out of what she hears, once she has spoken for a few seconds and \
         learned the room. Other sound this computer plays still reaches her: wear headphones \
         while music or a video plays."
    }
}

/// Says once which ends a run wants that this system has no device for: the `microphone`, the
/// `speakers`, or both.
fn missing(microphone: bool, speakers: bool) {
    let missing = match (microphone, speakers) {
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
}

/// Has `system` ask the person for the microphone, saying so in one line first, when [`asks`]
/// says a run started so (`start`) should; whether it asked.
fn ask(start: Start, system: &dyn Asks) -> bool {
    let asked = asks(start.foreground, start.muted, system.access());
    if asked {
        tracing::warn!(
            name: names::SOUND_DEVICE,
            device = "microphone",
            state = "asking",
            "Eileen is asking this computer to let her use the microphone, so she can hear you: \
             answer its question, and she listens at once. Without it, typed requests still work.",
        );
        system.ask();
    }
    asked
}

fn shared<T>(end: T) -> Arc<Mutex<T>> {
    Arc::new(Mutex::new(end))
}

fn lock<T: ?Sized>(end: &Mutex<T>) -> MutexGuard<'_, T> {
    end.lock().unwrap_or_else(PoisonError::into_inner)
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
    /// Where a person allows a device this system keeps from Eileen.
    privacy: &'static str,
    /// This run asked the person for it, so a question is up until they answer.
    asked: bool,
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
    /// The system keeps it from Eileen, so it stays closed until the person allows it.
    Refused(Refusal),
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
            (Some(State::Refused(was)), State::Refused(is)) if was == is => return,
            (None | Some(State::Works | State::Refused(_)), State::NeverWorked) => {
                ("never_worked", self.never.clone())
            }
            (None | Some(State::Works | State::NeverWorked | State::Refused(_)), State::Stopped) => {
                ("stopped", self.stopped.clone())
            }
            (Some(State::NeverWorked | State::Refused(_)), State::Works) => {
                ("works", self.now.to_owned())
            }
            (Some(State::Stopped), State::Works) => ("works", self.back.to_owned()),
            (
                None | Some(State::NeverWorked | State::Stopped | State::Works | State::Refused(_)),
                State::Refused(refusal),
            ) => ("refused", self.refused(refusal)),
        };
        *told = Some(state);
        drop(told);
        // A warning when it works again too: the terminal shows no less, and it told the rest.
        tracing::warn!(name: names::SOUND_DEVICE, device = self.device, state = name, "{said}");
    }

    /// Why this system keeps the device from Eileen, and what the person can do about it. Only a
    /// run a person starts at a terminal, not muted, asks them ([`asks`]); here they are told.
    fn refused(&self, refusal: Refusal) -> String {
        let (device, privacy) = (self.device, self.privacy);
        let soon = "she starts within seconds, with no restart";
        let why = match refusal {
            // This run asked: the question is up until the person answers it.
            Refusal::NotAsked if self.asked => format!(
                "this computer is asking you whether she may use the {device}. Answer its \
                 question, and if you allow it, {soon}"
            ),
            // The system lists an app where it is allowed only once that app has asked, and only
            // a run a person starts at a terminal, not muted, asks, so that is the one way in.
            Refusal::NotAsked => format!(
                "the app this run was started from has never been asked whether she may use the \
                 {device}, and only a run started in a terminal without --muted asks, so there is \
                 no switch for it to turn on yet. Start the run in a terminal, without --muted, \
                 and answer the question this computer asks"
            ),
            Refusal::Denied => format!(
                "this computer does not let her use the {device}. Allow it in {privacy}, and \
                 {soon}"
            ),
            Refusal::Restricted => format!(
                "a rule on this computer, such as an employer's, does not let her use the \
                 {device}, and only whoever set it can change that. If they allow it, {soon}"
            ),
        };
        format!("Eileen cannot use the {device}: {why}.")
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
        let state = match (health.refused, health.stalled, health.devices) {
            // The cause before what follows from it: a refused device gives no buffers either.
            // The first buffer's allowance starts again when it is allowed, as the device thread
            // opens it only then.
            (Some(refusal), _, _) => {
                self.started = mono(&*self.clock);
                Some(State::Refused(refusal))
            }
            // Not a buffer yet, and not long enough to say it is missing.
            (None, false, 0) => None,
            (None, true, 0) => (mono(&*self.clock).saturating_sub(self.started) >= FIRST_BUFFER)
                .then_some(State::NeverWorked),
            (None, true, _) => Some(State::Stopped),
            (None, false, _) => Some(State::Works),
        };
        if let Some(state) = state {
            self.words.tell(state);
        }
        health
    }
}

#[cfg(test)]
mod tests;
