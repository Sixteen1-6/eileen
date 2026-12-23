//! What the audio session tests of this crate and of `eileen-audio-linux`, whose
//! `tests/session/main.rs` includes this file and `tone.rs` by `#[path]`, share: the session's
//! audio server, found as the product finds it and checked to be the lane's before anything is
//! played or recorded; `pactl` as a second client to see and change what the server has; guards
//! that put back what a test changes; and an ear for the tone. It knows no stream's type, since
//! each crate opens its own.
//!
//! - A test skips, saying why, where there is no audio server, or where its default sink and source
//!   are not the lane's speakers and microphone: on a desktop they are the user's own. In the lane
//!   (`EILEEN_SESSION_STEP` set, which only `session.sh` sets) that lack fails the test.
//! - Every wait has a deadline of [`WAIT`], and none is a sleep: a test waits for audio or an event
//!   on a channel, for `pactl` to exit, or for the server's answer to a question it asks again.
//! - `pactl` starts through `eileen_supervisor::spawn`, so it dies with the test. It is told the
//!   socket, so libpulse starts no server of its own.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use eileen_audioserver_linux::{AudioServer, AudioServerError, socket_path};
use eileen_platform::Deadline;
use eileen_stdx::clock::{self, Clock as _};
use eileen_supervisor::watch::with_deadline;
use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;

use crate::tone::{Heard, Tone, steady};

/// The lane's default sink (`session.sh`), a null sink that stands for Eileen's speakers.
pub(crate) const SPEAKERS: &str = "eileen-null-sink";
/// The lane's other null sink: what plays there comes in on [`MICROPHONE`].
pub(crate) const MIC_FEED: &str = "eileen-mic-feed";
/// The lane's default source, which `session.sh` remaps from the feed's monitor. The monitor itself
/// is not taken for it, though it has the same sound: Eileen's microphone refuses a monitor.
const MICROPHONE: &str = "eileen-microphone";

/// The longest any one wait lasts, and the deadline of each call to the server.
pub(crate) const WAIT: Duration = Duration::from_secs(10);
pub(crate) const DEADLINE: Deadline = Deadline::after(WAIT);

/// How many windows in a row have to hold the tone at its level, each going on where the one before
/// ended: half a second with no gap. A gap starts the count again.
const STEADY: usize = 5;
/// The least a sample is that counts as sound, a hundredth of the tone's quieter peak.
const AUDIBLE: f32 = 0.001_25;

/// Which of the server's two default devices.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Device {
    Sink,
    Source,
}

/// The session's audio server, with a connection of the test's own to it.
pub(crate) struct Session {
    server: AudioServer,
    /// `pactl`'s option that names the same server.
    option: String,
    /// What `pactl` runs in.
    runtime: tokio::runtime::Runtime,
}

impl Session {
    /// The lane's audio server; `None`, saying why, where there is another or none, which in the
    /// lane fails the test.
    pub(crate) fn find() -> Option<Self> {
        let lack = match Self::connect() {
            Ok(session) => return Some(session),
            Err(lack) => lack,
        };
        let lane = std::env::var_os("EILEEN_SESSION_STEP");
        assert!(lane.is_none(), "session.sh's step {lane:?} runs an audio server, yet {lack}");
        println!("skipped: {lack}");
        None
    }

    fn connect() -> Result<Self, String> {
        let (server, runtime) =
            (std::env::var_os("PULSE_SERVER"), std::env::var_os("XDG_RUNTIME_DIR"));
        let socket: PathBuf = socket_path(server.as_deref(), runtime.as_deref())
            .ok_or("neither PULSE_SERVER nor XDG_RUNTIME_DIR names a socket")?;
        let failed = |error| format!("the audio server at {}: {error}", socket.display());
        let server = AudioServer::connect_to(&socket, DEADLINE).map_err(failed)?;
        let defaults = server.server_info(DEADLINE).map_err(failed)?;
        let (sink, source) = (defaults.default_sink.as_deref(), defaults.default_source.as_deref());
        if (sink, source) != (Some(SPEAKERS), Some(MICROPHONE)) {
            return Err(format!(
                "its default sink is {sink:?} and its source {source:?}, not the lane's"
            ));
        }
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        Ok(Self { server, option: format!("--server=unix:{}", socket.display()), runtime })
    }

    /// What `pactl` with `arguments` prints, or why it failed.
    pub(crate) fn pactl(&self, arguments: &[&str]) -> Result<String, String> {
        let mut spec = ChildSpec::new("test.pactl", "pactl")
            .args([self.option.as_str()].iter().chain(arguments).copied())
            .envs([("LC_ALL", "C")]);
        spec.class = ChildClass::Tool;
        // Its reason for a failure, which this puts in the error: no test here logs.
        spec.raw_stderr = true;
        let run = async {
            let mut child = spawn(&spec).map_err(|error| error.to_string())?;
            let mut stdout = child.take_stdout().ok_or("pactl has no stdout")?;
            let mut stderr = child.take_stderr().ok_or("pactl has no stderr")?;
            let (mut said, mut why) = (String::new(), String::new());
            // Both at once, so that neither pipe fills while the other is read.
            tokio::try_join!(stdout.read_to_string(&mut said), stderr.read_to_string(&mut why))
                .map_err(|error| error.to_string())?;
            let status = child.wait().await.map_err(|error| error.to_string())?;
            if status.success() {
                Ok(said)
            } else {
                Err(format!("pactl {arguments:?} ended with {status}: {}", why.trim()))
            }
        };
        self.runtime
            .block_on(async { with_deadline("pactl", WAIT, run).await })
            .map_err(|error| error.to_string())?
    }

    /// The indexes of the server's streams of one `kind`, as `pactl` names it: `source-outputs`,
    /// its clients' record streams, or `sink-inputs`, their playback streams.
    pub(crate) fn streams(&self, kind: &str) -> Vec<String> {
        let list = self.pactl(&["list", "short", kind]).unwrap();
        list.lines().filter_map(|line| line.split('\t').next()).map(str::to_owned).collect()
    }

    /// The name the server gives the monitor of `sink`.
    pub(crate) fn monitor_of(&self, sink: &str) -> String {
        let monitor = self.server.sink_by_name(sink, DEADLINE).unwrap().monitor_source_name;
        monitor.unwrap_or_else(|| panic!("{sink} has no monitor"))
    }

    /// Asks the server for `name` as its default, and asks what the default is until it is that.
    pub(crate) fn set_default(&self, which: Device, name: &str) -> Result<(), String> {
        let command = match which {
            Device::Sink => "set-default-sink",
            Device::Source => "set-default-source",
        };
        self.pactl(&[command, name])?;
        let until = now() + WAIT;
        while now() < until {
            // A round trip each time, which paces the loop.
            let info = self.server.server_info(DEADLINE).map_err(|error| error.to_string())?;
            let is = match which {
                Device::Sink => info.default_sink,
                Device::Source => info.default_source,
            };
            if is.as_deref() == Some(name) {
                return Ok(());
            }
        }
        Err(format!("the default {which:?} did not become {name} within {WAIT:?}"))
    }
}

/// A null sink of the test's own, which it unloads when it drops.
pub(crate) struct NullSink<'s> {
    session: &'s Session,
    pub(crate) name: &'static str,
    module: String,
}

impl<'s> NullSink<'s> {
    /// Loads the sink, and waits until the session's own connection sees it. `pipewire-pulse` keeps
    /// a view of the sinks for each client, so `pactl` can have its answer before that one has it.
    pub(crate) fn load(session: &'s Session, name: &'static str) -> Self {
        let named = format!("sink_name={name}");
        let module = session.pactl(&["load-module", "module-null-sink", &named]).unwrap();
        // Made first, so that a panic below unloads it too.
        let made = Self { session, name, module: module.trim().to_owned() };
        let until = now() + WAIT;
        // A round trip each time, which paces the loop.
        while let Err(error) = session.server.sink_by_name(name, DEADLINE) {
            let waiting = matches!(error, AudioServerError::NotFound { .. }) && now() < until;
            assert!(waiting, "{name} is loaded, but not on the server: {error}");
        }
        made
    }
}

impl Drop for NullSink<'_> {
    fn drop(&mut self) {
        let _ignored = self.session.pactl(&["unload-module", &self.module]);
    }
}

/// The lane's default sink and source, which it sets back when it drops, a panicking test's
/// included. Make it after the sink that takes the place of one, so that it drops first.
pub(crate) struct DefaultsBack<'s>(pub(crate) &'s Session);

impl Drop for DefaultsBack<'_> {
    fn drop(&mut self) {
        // A failure shows in the next test, which finds other defaults than the lane's.
        let _ignored = self.0.set_default(Device::Sink, SPEAKERS);
        let _ignored = self.0.set_default(Device::Source, MICROPHONE);
    }
}

/// What a stream records, and what of the tone is in it.
pub(crate) struct Ear {
    /// Each buffer that came and no window has taken, and when it came.
    pub(crate) audio: Receiver<(Duration, Vec<f32>)>,
    channels: usize,
    rate: u32,
    /// What came after the last window's end.
    pub(crate) held: Vec<f32>,
    /// When the first buffer with sound in it came.
    pub(crate) sound_at: Option<Duration>,
}

impl Ear {
    /// An ear for a stream of `channels` at `rate`, and the callback that hands it the audio.
    pub(crate) fn listening(
        channels: u16,
        rate: u32,
    ) -> (impl FnMut(&[f32]) + Send + 'static, Self) {
        // Forty seconds of buffers of 10 ms, more than a test leaves waiting.
        let (heard, audio) = sync_channel(4096);
        let on_audio = move |samples: &[f32]| {
            let _ignored = heard.try_send((now(), samples.to_vec()));
        };
        let channels = usize::from(channels);
        (on_audio, Self { audio, channels, rate, held: Vec::new(), sound_at: None })
    }

    /// The tone on each channel in the next window.
    fn window(&mut self) -> Vec<Heard> {
        let samples = Heard::frames(self.rate) * self.channels;
        while self.held.len() < samples {
            let (at, came) = self.audio.recv_timeout(WAIT).expect("the stream's audio");
            if came.iter().any(|sample| sample.abs() > AUDIBLE) {
                self.sound_at.get_or_insert(at);
            }
            self.held.extend(came);
        }
        let rest = self.held.split_off(samples);
        let window = std::mem::replace(&mut self.held, rest);
        Heard::each(&window, self.channels, self.rate)
    }

    /// Listens for a window and expects no sound in it, nor before it.
    pub(crate) fn hears_nothing(&mut self) {
        let window = self.window();
        assert_eq!(self.sound_at, None, "nothing plays yet, but the tone is {window:?}");
    }

    /// Listens until [`STEADY`] windows in a row hold the tone at `peaks`, one for each channel,
    /// with no gap. Panics with what every window held when they do not come in time.
    pub(crate) fn hears_the_tone(&mut self, peaks: &[f64]) {
        let until = now() + WAIT;
        let mut heard = Vec::new();
        while steady(&heard, peaks) < STEADY {
            assert!(now() < until, "no steady tone at {peaks:?} but {heard:.4?}");
            heard.push(self.window());
        }
        println!("steady after {} windows: {heard:.4?}", heard.len());
    }

    /// How long after `filled`, a voice's first fill, the first sound came, in ms.
    pub(crate) fn heard_after(&self, filled: &FirstFill) -> f64 {
        self.sound_at.unwrap().saturating_sub(filled.at).as_secs_f64() * 1000.0
    }
}

/// A playback stream's first fill: when it was asked for, and its frames.
#[derive(Debug)]
pub(crate) struct FirstFill {
    pub(crate) at: Duration,
    pub(crate) frames: usize,
}

/// A stereo fill that plays the tone from its start, and the channel its first fill comes on.
pub(crate) fn voice() -> (impl FnMut(&mut [f32]) + Send + 'static, Receiver<FirstFill>) {
    // One place, so the channel keeps the first fill alone.
    let (fills, first) = sync_channel(1);
    let mut tone = Tone::default();
    let fill = move |samples: &mut [f32]| {
        let _ignored = fills.try_send(FirstFill { at: now(), frames: samples.len() / 2 });
        tone.fill(samples);
    };
    (fill, first)
}

/// The time since the process first asked.
pub(crate) fn now() -> Duration {
    Duration::from_nanos(clock::system().mono().0)
}

/// Prints `line`, and appends it to the run's step summary when CI names one (`session.sh` passes
/// `GITHUB_STEP_SUMMARY` into the session), so a passing run keeps what a test measured too, as
/// `eileen-shell-linux`'s machine tests keep theirs.
pub(crate) fn measured(line: &str) {
    println!("{line}");
    let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") else { return };
    let file = std::fs::OpenOptions::new().append(true).open(path);
    let _ignored = file.and_then(|mut file| writeln!(file, "\n{line}"));
}
