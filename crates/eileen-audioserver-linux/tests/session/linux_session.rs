//! What the audio tests (`audio`) share: the session's audio server, found as the product finds it
//! and checked to be the lane's before anything is played or recorded, `pactl` as a second client
//! to see and change what the server has, and guards that put back what a test adds.
//!
//! - A test skips, saying why, where there is no audio server, or where its default sink and source
//!   are not the lane's null sinks: on a desktop they are the user's speakers and microphone. In
//!   the lane (`EILEEN_SESSION_STEP` set, which only `session.sh` sets) that lack fails the test.
//! - Every wait has a deadline of [`WAIT`], and none is a sleep: a test waits for audio or an event
//!   on a channel, for `pactl` to exit, or for the server's answer to a question it asks again.
//! - `pactl` starts through `eileen_supervisor::spawn`, so it dies with the test. It is told the
//!   socket, so libpulse starts no server of its own.

use std::io::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use eileen_audioserver_linux::{AudioServer, socket_path};
use eileen_platform::Deadline;
use eileen_stdx::clock::{self, Clock as _};
use eileen_supervisor::watch::with_deadline;
use eileen_supervisor::{ChildClass, ChildSpec, spawn};
use tokio::io::AsyncReadExt as _;

mod audio;

/// The lane's two null sinks (`session.sh`): Eileen's speakers, which are the default sink, and
/// the feed whose monitor stands for the microphone.
const SPEAKERS: &str = "eileen-null-sink";
const MIC_FEED: &str = "eileen-mic-feed";
/// The lane's default source: the feed's monitor, or the source `session.sh` remaps from it where
/// the server takes no monitor.
const MICROPHONES: [&str; 2] = ["eileen-mic-feed.monitor", "eileen-microphone"];

/// The longest any one wait lasts, and the deadline of each call to the server.
const WAIT: Duration = Duration::from_secs(10);
const DEADLINE: Deadline = Deadline::after(WAIT);

/// The session's audio server, with a connection of the test's own to it.
struct Session {
    server: AudioServer,
    /// `pactl`'s option that names the same server.
    option: String,
    /// What `pactl` runs in.
    runtime: tokio::runtime::Runtime,
}

impl Session {
    /// The lane's audio server; `None`, saying why, where there is another or none, which in the
    /// lane fails the test.
    fn find() -> Option<Self> {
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
        if sink != Some(SPEAKERS) || !source.is_some_and(|name| MICROPHONES.contains(&name)) {
            return Err(format!(
                "its default sink is {sink:?} and its source {source:?}, not the lane's"
            ));
        }
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        Ok(Self { server, option: format!("--server=unix:{}", socket.display()), runtime })
    }

    /// What `pactl` with `arguments` prints, or why it failed.
    fn pactl(&self, arguments: &[&str]) -> Result<String, String> {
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

    /// The indexes of the server's source outputs, its clients' record streams.
    fn source_outputs(&self) -> Vec<String> {
        let list = self.pactl(&["list", "short", "source-outputs"]).unwrap();
        list.lines().filter_map(|line| line.split('\t').next()).map(str::to_owned).collect()
    }

    /// Asks the server for `sink` as its default, and asks what the default is until it is that.
    fn set_default_sink(&self, sink: &str) -> Result<(), String> {
        self.pactl(&["set-default-sink", sink])?;
        let until = now() + WAIT;
        while now() < until {
            // A round trip each time, which paces the loop.
            let info = self.server.server_info(DEADLINE).map_err(|error| error.to_string())?;
            if info.default_sink.as_deref() == Some(sink) {
                return Ok(());
            }
        }
        Err(format!("the default sink did not become {sink} within {WAIT:?}"))
    }
}

/// A null sink of the test's own, which it unloads when it drops.
struct NullSink<'s> {
    session: &'s Session,
    name: &'static str,
    module: String,
}

impl<'s> NullSink<'s> {
    fn load(session: &'s Session, name: &'static str) -> Self {
        let named = format!("sink_name={name}");
        let module = session.pactl(&["load-module", "module-null-sink", &named]).unwrap();
        Self { session, name, module: module.trim().to_owned() }
    }
}

impl Drop for NullSink<'_> {
    fn drop(&mut self) {
        let _ignored = self.session.pactl(&["unload-module", &self.module]);
    }
}

/// The lane's default sink, which it sets back when it drops. Make it after the sink that takes
/// its place, so that it drops first.
struct DefaultBack<'s>(&'s Session);

impl Drop for DefaultBack<'_> {
    fn drop(&mut self) {
        // A failure shows in the next test, which finds another default sink than the lane's.
        let _ignored = self.0.set_default_sink(SPEAKERS);
    }
}

/// The time since the process first asked.
fn now() -> Duration {
    Duration::from_nanos(clock::system().mono().0)
}

/// Prints `line`, and appends it to the run's step summary when CI names one (`session.sh` passes
/// `GITHUB_STEP_SUMMARY` into the session), so a passing run keeps what a test measured too, as
/// `eileen-shell-linux`'s machine tests keep theirs.
fn measured(line: &str) {
    println!("{line}");
    let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") else { return };
    let file = std::fs::OpenOptions::new().append(true).open(path);
    let _ignored = file.and_then(|mut file| writeln!(file, "\n{line}"));
}
