//! Slice S1 with no sound card, no models and no account (BUILD.md sections 4.7 and 6.4): the
//! real `eileen` and `eileen-speech`, with a recording for the microphone, a file for the
//! speakers, scripted words for the transcripts and `eileen-stub-harness` for `claude`.
//!
//! The recording holds two sounds, and what the speech process hears in them is the two lines of
//! its script. The answers come back as lines of `--console`, each waited for with a deadline,
//! so nothing here waits for a length of time. Between them the console says what she is doing.
//!
//! - **Its own folder.** Each run has an emptied environment and a folder of its own for its
//!   data, its home and, on Linux, its sockets, so it finds nothing of the user's: no `claude`,
//!   no settings, no conversations.
//! - **One at a time.** This is an `e2e` module, whose tests nextest runs one by one
//!   (`.config/nextest.toml`): off Linux the owner's pipe is one for the running Eileen, wherever
//!   its folders are. A run refused because another Eileen holds it says so.
//! - **The other programs** stand beside `eileen` once their crates' tests are built, as `cargo
//!   nextest run --workspace` does. When they are missing CI fails; elsewhere the test says so.
//! - **Where Eileen has no pipes** a run with scripted words must refuse to start. The day an OS
//!   has them and can check who calls, the conversation runs there with no change here.

use std::env::{temp_dir, var_os};
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
#[cfg(unix)]
use std::pin::pin;
use std::process::ExitStatus;
use std::time::Duration;

use eileen_audio::{StreamFormat, WavClip};
use eileen_cli::wiring;
use eileen_runtime::cli::{CliError, RunArgs, run, sessions_pipe};
use eileen_runtime::speech::pipe_name;
use eileen_supervisor::ipc::{IpcError, Jobs, Moment, Peer, PipeServer};
use eileen_supervisor::qos::is_opted_out;
use eileen_supervisor::{Child, ChildClass, ChildSpec, spawn};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader, Lines};
use tokio::process::{ChildStderr, ChildStdout};
use tokio::time::timeout;

use crate::support;

/// The longest any one step may take: a guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(40);
/// The recording's rate, the one the speech process hears.
const RATE: u32 = 16_000;
/// What the speech process hears, one line for each sound.
const HEARD: [&str; 2] = ["Eileen, what time is it?", "Eileen, when is my next meeting?"];
/// The first answer of the brain's script.
const BRAIN_SAYS: &str = "It is half past three.";
const SCRIPT: &str = include_str!("../../../../../tests/harness-scripts/brain-two-turns.ndjson");

const SOURCE: &str = "--audio-source";
const SINK: &str = "--audio-sink";
const SPEECH: &str = "--stub-speech";
const HARNESS: &str = "--stub-harness";

/// A run's folder, removed at its end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        // Short, since a Linux socket's path under it holds 108 bytes.
        let dir = temp_dir().join(format!("e-run-{}-{name}", std::process::id()));
        let _left_by_a_crash = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("home")).unwrap();
        fs::create_dir_all(dir.join("run")).unwrap();
        #[cfg(unix)]
        fs::set_permissions(dir.join("run"), std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .unwrap();
        fs::write(dir.join("said.txt"), HEARD.join("\n")).unwrap();
        fs::write(dir.join("script.ndjson"), SCRIPT).unwrap();
        // Quiet while the processes start, then a sound, time for its answer, and the next sound.
        let mut samples = Vec::new();
        for (seconds, level) in [(3, 0.0), (1, 0.25), (6, 0.0), (1, 0.25)] {
            samples.extend((0..seconds * RATE).map(|at| if at % 32 < 16 { level } else { -level }));
        }
        let format = StreamFormat { sample_rate_hz: RATE, channels: 1 };
        WavClip::new(format, samples).unwrap().write(&dir.join("said.wav")).unwrap();
        Self(dir)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// The recording for the microphone.
    fn recording(&self) -> [String; 2] {
        [SOURCE.to_owned(), format!("wav:{}", self.file("said.wav").display())]
    }

    /// `eileen run` with its data here, the recording, the capture and `more`.
    fn starts(&self, more: &[&str]) -> Run {
        let capture = [SINK.to_owned(), format!("capture:{}", self.file("says.wav").display())];
        let more = more.iter().copied().map(str::to_owned);
        self.run(self.recording().into_iter().chain(capture).chain(more))
    }

    /// `eileen run` with its data here and `flags`.
    fn run(&self, flags: impl IntoIterator<Item = String>) -> Run {
        let mut args = ["run", "--no-hud", "--console", "--data-dir"].map(OsString::from).to_vec();
        args.push(self.file("data").into());
        args.extend(flags.into_iter().map(OsString::from));
        // As a terminal starts it: the supervisor does more for a sidecar.
        let mut spec = ChildSpec::new("eileen", env!("CARGO_BIN_EXE_eileen"))
            .class(ChildClass::Tool)
            .args(support::no_real_device(args))
            .envs([("XDG_RUNTIME_DIR", self.file("run"))])
            .envs(
                ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA"].map(|v| (v, self.file("home"))),
            );
        spec.env_clear = true;
        spec.raw_stderr = true;
        // What Windows itself needs of a process's environment.
        for name in ["SystemRoot", "SystemDrive", "windir", "TEMP", "TMP"] {
            spec = spec.envs(var_os(name).map(|value| (name, value)));
        }
        let mut child = spawn(&spec).unwrap();
        let lines = BufReader::new(child.take_stdout().unwrap()).lines();
        let stderr = child.take_stderr().unwrap();
        Run { child, lines, stderr }
    }

    /// Whether the run is at work, well after it began to listen for Ctrl+C: it has asked its
    /// `claude` for its models and opened a session with it, and its capture is growing.
    #[cfg(unix)]
    fn is_at_work(&self) -> bool {
        // The capture reaches its file 8 KiB at a time, so this is 40 ms of sound or more.
        const GROWING: u64 = 8 * 1024;
        self.has_a_session()
            && fs::metadata(self.file("says.wav")).is_ok_and(|says| says.len() >= GROWING)
    }

    /// Whether the run has opened a session with its `claude`, so all its components started.
    fn has_a_session(&self) -> bool {
        let session = |entry: std::io::Result<fs::DirEntry>| {
            entry.is_ok_and(|entry| entry.file_name().to_string_lossy().starts_with("ws_"))
        };
        fs::read_dir(self.file("data").join("run")).is_ok_and(|mut found| found.any(session))
    }

    /// Whether a line of the run's log has `field` yet. The log is written by a thread of its own,
    /// so a line can land after the session that a test waits for, and a kill throws away what
    /// it had not written.
    fn has_logged(&self, field: &str) -> bool {
        let key = format!("\"{field}\":");
        let says = |file: fs::DirEntry| {
            fs::read_to_string(file.path()).is_ok_and(|text| text.contains(&key))
        };
        fs::read_dir(self.file("data").join("logs")).is_ok_and(|files| files.flatten().any(says))
    }

    /// The run's log, one JSON object a line. A run that was killed can leave its last one cut.
    fn log(&self) -> Vec<Value> {
        let files = fs::read_dir(self.file("data").join("logs")).unwrap();
        let text: String =
            files.map(|file| fs::read_to_string(file.unwrap().path()).unwrap()).collect();
        text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect()
    }

    /// The `field` of each line of the run's log that has one, once it is sure that no line is
    /// about a real device: the audio component names each it opens, tries or loses in `device`.
    fn logged(&self, field: &str) -> Vec<String> {
        let log = self.log();
        let of = |field: &str| -> Vec<String> {
            let each = log.iter().filter_map(|line| line["fields"][field].as_str());
            each.map(str::to_owned).collect()
        };
        assert_eq!(of("device"), Vec::<String>::new(), "a test opened a real device");
        of(field)
    }

    /// The `flag` of each `test.route` line of the run's log.
    fn routes(&self) -> Vec<String> {
        self.logged("flag")
    }

    /// How many times the run started its child `name`. The log's lines do not name their event:
    /// a child's class is in the one of its start alone.
    fn starts_of(&self, name: &str) -> usize {
        let log = self.log();
        let fields = log.iter().map(|line| &line["fields"]);
        fields.filter(|fields| fields["child"] == name && fields["class"].is_string()).count()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _best_effort = fs::remove_dir_all(&self.0);
    }
}

/// `eileen`, running. Dropping it kills it and everything it started.
struct Run {
    child: Child,
    lines: Lines<BufReader<ChildStdout>>,
    stderr: ChildStderr,
}

impl Run {
    /// The next line the console view prints, or why there is none.
    async fn line(&mut self) -> Result<String, String> {
        let Ok(line) = timeout(HANG, self.lines.next_line()).await else {
            return Err("no line in time".to_owned());
        };
        if let Some(line) = line.unwrap() {
            return Ok(line);
        }
        let said = self.complaint().await;
        Err(format!("eileen ended: {said}"))
    }

    /// Every line of the run in `folder` until its talk was what `expected` says, line by line. What
    /// she is doing is told in between; only the talk has an order.
    async fn talks(&mut self, folder: &Folder, expected: &[&dyn Fn(&str) -> bool]) -> Vec<String> {
        let mut lines = Vec::new();
        for is_expected in expected {
            loop {
                let line = self.line().await;
                let is_talk = |line: &str| line.starts_with("heard") || line.starts_with("says");
                let ends = !line.as_deref().is_ok_and(|line| !is_talk(line));
                let right = !ends || line.as_deref().is_ok_and(is_expected);
                lines.push(line.unwrap_or_else(|why| why));
                // A process started again hears the script from its first line, so on a machine that
                // stood still for seconds a turn can get the wrong words: more than one start tells
                // that apart.
                assert!(
                    right,
                    "{lines:#?}\neileen-speech was started {} times",
                    folder.starts_of("eileen-speech")
                );
                if ends {
                    break;
                }
            }
        }
        lines
    }

    /// Everything it writes to stderr until it ends.
    async fn complaint(&mut self) -> String {
        let mut said = String::new();
        timeout(HANG, self.stderr.read_to_string(&mut said)).await.expect("a hang").unwrap();
        said
    }

    async fn ended(&mut self) -> ExitStatus {
        timeout(HANG, self.child.wait()).await.expect("eileen did not end").unwrap()
    }

    /// Stops it as Ctrl+C in its terminal does, and expects it to end well.
    #[cfg(unix)]
    async fn stops(mut self) {
        use rustix::process::{Pid, Signal, kill_process};
        let pid = self.child.id().and_then(|id| Pid::from_raw(id.try_into().unwrap())).unwrap();
        kill_process(pid, Signal::INT).unwrap();
        let complaint = self.complaint().await;
        let status = self.ended().await;
        assert!(status.success() && complaint.is_empty(), "{status:?}: {complaint}");
    }

    /// Kills it: Windows sends Ctrl+C to a whole console, the test runner's processes included,
    /// so a clean stop cannot be tested here until another process can ask a run to end.
    #[cfg(windows)]
    async fn stops(mut self) {
        self.child.start_kill().unwrap();
        let _killed = self.ended().await;
    }
}

/// How many samples of the capture hold a voice.
#[cfg(unix)]
fn voiced(says: &WavClip) -> usize {
    says.samples().iter().filter(|sample| sample.abs() > 0.01).count()
}

#[tokio::test]
async fn eileen_answers_the_time_itself_and_a_question_through_the_brain() {
    let folder = Folder::new("talk");
    let (said, script) = (folder.file("said.txt"), folder.file("script.ndjson"));
    let stubs = [SPEECH, said.to_str().unwrap(), HARNESS, script.to_str().unwrap()];
    if !support::beside_eileen(&["eileen-speech", "eileen-stub-harness"]) {
        return;
    }
    // The speech process reaches the core only where the core can say who a caller is.
    let me = Peer::open(std::process::id(), Moment::now());
    if let Err(error) = me.and_then(|me| me.facts(&Jobs::new())) {
        let has_them = ["windows", "linux"].contains(&std::env::consts::OS);
        assert!(!has_them, "no caller can be checked: {error}");
        eprintln!("no conversation on this OS yet: {error}");
        if matches!(error, IpcError::Unsupported) {
            let mut run = folder.starts(&stubs);
            let complaint = run.complaint().await;
            assert!(!run.ended().await.success(), "no words can reach this run");
            assert!(complaint.contains("--stub-speech: this OS has no pipes"), "{complaint}");
            assert!(!folder.file("says.wav").exists(), "a refused run leaves no capture");
        }
        return;
    }

    let mut run = folder.starts(&stubs);
    let lines = run
        .talks(
            &folder,
            &[
                &|line| line == format!("heard  {}", HEARD[0]),
                &|line| line.starts_with("says   It's ") && line.ends_with("m."),
                &|line| line == format!("heard  {}", HEARD[1]),
                // The script's first answer, so the time took no turn of the brain's.
                &|line| line == format!("says   {BRAIN_SAYS}"),
            ],
        )
        .await;
    let told = |start: &str| lines.iter().position(|line| line.starts_with(start));
    assert_eq!(told("eileen starting"), Some(0), "{lines:#?}");
    let listening = told("mic    listening").expect("she says when she listens");
    assert!(told("heard").is_some_and(|heard| listening < heard), "{lines:#?}");
    assert!(told("brain  ready").is_some(), "{lines:#?}");
    assert_eq!(is_opted_out(run.child.id().unwrap()), Ok(true), "Windows may not slow it down");
    run.stops().await;

    assert_eq!(folder.routes(), [SOURCE, SINK, SPEECH, HARNESS]);
    #[cfg(unix)]
    {
        let says = WavClip::read(&folder.file("says.wav")).unwrap();
        // The scripted voice sounds for a fifteenth of a second for each character.
        let least = says.format().sample_rate_hz as usize / 2;
        assert!(voiced(&says) > least, "the time was spoken: {} samples", voiced(&says));
    }
}

/// What nobody addressed goes by the judge of unnamed speech, which the script speaks for: its no
/// stays here, and its yes goes to the brain. The test above says what an OS needs for it.
#[tokio::test]
async fn words_without_her_name_go_to_the_brain_only_when_the_judge_lets_them() {
    let folder = Folder::new("unnamed");
    fs::write(folder.file("said.txt"), "@no we need milk\n@yes and the one after lunch").unwrap();
    let (said, script) = (folder.file("said.txt"), folder.file("script.ndjson"));
    let me = Peer::open(std::process::id(), Moment::now());
    if !support::beside_eileen(&["eileen-speech", "eileen-stub-harness"])
        || me.and_then(|me| me.facts(&Jobs::new())).is_err()
    {
        return;
    }
    let stubs = [SPEECH, said.to_str().unwrap(), HARNESS, script.to_str().unwrap()];
    let mut run = folder.starts(&stubs);
    let nameless = "heard  3 words without her name, so she does not answer: say her name first";
    run.talks(
        &folder,
        &[&|line| line == nameless, &|line| line == "heard  and the one after lunch", &|line| {
            line == format!("says   {BRAIN_SAYS}")
        }],
    )
    .await;
    run.stops().await;
}

/// In this process, which starts nothing: it holds one of the run's own pipes, so the run is
/// refused once its flags are read. Where the OS has no pipes the scripted words refuse it.
#[test]
fn a_run_refused_for_a_pipe_makes_no_capture_and_no_copy() {
    let folder = Folder::new("held");
    let file = |form: &str, name| Some(format!("{form}{}", folder.file(name).display()));
    let args = RunArgs {
        data_dir: Some(folder.file("data")),
        audio_source: file("wav:", "said.wav"),
        audio_sink: file("capture:", "says.wav"),
        stub_speech: Some(folder.file("said.txt")),
        ..RunArgs::default()
    };
    let checked = CliError::NotBuilt { command: "what this test does not start" };
    let ended = run(&args, |args, root| {
        for pipe in [sessions_pipe(root.session), pipe_name(root.session)] {
            let _held = PipeServer::bind(&pipe);
            let refused = wiring::wire(args, root).unwrap_err();
            assert!(!folder.file("says.wav").exists(), "{refused}");
            // The Eileen that holds the pipe may be playing copies of its own there.
            assert!(!folder.file("data").join("run").exists(), "{refused}");
        }
        Err(checked.clone())
    });
    assert_eq!(ended.unwrap_err(), checked);
}

/// Every part that needs no pipe, so this runs on every Unix.
#[cfg(unix)]
#[tokio::test]
async fn a_muted_run_starts_the_scripted_claude_and_completes_its_capture_when_stopped() {
    let folder = Folder::new("muted");
    let script = folder.file("script.ndjson");
    if !support::beside_eileen(&["eileen-stub-harness"]) {
        return;
    }
    let mut run = folder.starts(&["--muted", HARNESS, script.to_str().unwrap()]);
    let mut at_work = pin!(async {
        while !folder.is_at_work() {
            tokio::task::yield_now().await;
        }
    });
    let (mut works, mut told) = (false, Vec::<String>::new());
    // The console says at once that she starts, and that she is muted once the core runs. Where
    // the brain cannot start, as on an OS with no pipes, it says that too.
    while !works || !told.iter().any(|line| line.starts_with("mic    muted: ")) {
        tokio::select! {
            () = &mut at_work, if !works => works = true,
            line = run.line() => match line {
                Ok(line) => told.push(line),
                Err(why) => panic!("the run is not at work: {why}, after {told:#?}"),
            },
        }
    }
    run.stops().await;
    assert!(told[0].starts_with("eileen starting: "), "{told:#?}");
    assert_eq!(folder.routes(), [SOURCE, SINK, HARNESS]);
    let log = folder.log();
    assert!(log.iter().any(|line| line["fields"]["child"] == "claude.model_probe"), "it started");
    let says = WavClip::read(&folder.file("says.wav")).unwrap();
    assert_eq!((says.format().sample_rate_hz, voiced(&says)), (48_000, 0), "nothing was said");
    assert!(!says.samples().is_empty(), "the silence was captured");
}

/// A capture alone hears nothing, in the real program: a test never listens to the room.
#[tokio::test]
async fn a_capture_alone_hears_nobody() {
    let folder = Folder::new("alone");
    let script = folder.file("script.ndjson");
    if !support::beside_eileen(&["eileen-stub-harness"]) {
        return;
    }
    let capture = [SINK.to_owned(), format!("capture:{}", folder.file("says.wav").display())];
    let stub = [HARNESS.to_owned(), script.display().to_string()];
    let mut run = folder.run(capture.into_iter().chain(stub));
    // It waits for the line it checks as well as the session: on Windows the run is killed, which
    // throws away a line its log's thread had not written yet.
    let mut started = std::pin::pin!(timeout(HANG, async {
        while !(folder.has_a_session() && folder.has_logged("silent")) {
            tokio::task::yield_now().await;
        }
    }));
    // The console's lines, such as that she starts, are no failure; only the end of the run is.
    loop {
        tokio::select! {
            waited = &mut started => break waited.expect("no session, or no word of the silence"),
            line = run.line() => if let Err(why) = line {
                panic!("the run did not start: {why}");
            },
        }
    }
    run.stops().await;
    assert_eq!(folder.routes(), [SINK, HARNESS]);
    assert_eq!(folder.logged("silent"), ["microphone"], "the log says that nothing is heard");
}
