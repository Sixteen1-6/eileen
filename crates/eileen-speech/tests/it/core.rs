//! The speech process against a real pipe and the OS's own word on who serves it. This test's
//! executable is copied beside the binary, once as `eileen` and once under another name, and the
//! copy plays the core: it serves the pipe, starts the process and speaks the frames.

use std::env::{consts::EXE_SUFFIX, current_exe, temp_dir, var_os};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::id;
use std::time::Duration;

use eileen_contracts::ids::{SpeakId, TraceCtx};
use eileen_contracts::speech::{
    AUDIO_FRAME_SAMPLES, Frame, FrameBody, FrameReader, SpeechCmd, SpeechCommandFrame, VoiceEvent,
};
use eileen_supervisor::ipc::{PipeConn, PipeServer};
use eileen_supervisor::qos::is_opted_out;
use eileen_supervisor::{Child, ChildSpec, spawn};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::timeout;

/// A guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(20);
/// Names the folder of the copies, for the copy that runs as the core.
const FOLDER: &str = "EILEEN_SPEECH_TEST_FOLDER";
/// Where Linux's sockets go, in that folder.
const RUN: &str = "run";
const TOKEN: &str = "the-token-of-this-process";

/// A folder with `eileen-speech`, a file for its stub and this test's executable as `name`,
/// removed at the end.
struct Install(PathBuf);

impl Install {
    fn new(name: &str) -> Self {
        // Short, since a Linux socket's path under it holds 108 bytes.
        let dir = temp_dir().join(format!("e-sp-{}-{name}", id()));
        let _left_by_a_crash = fs::remove_dir_all(&dir);
        // Linux's sockets go in a folder named `eileen` too, so not beside the executables, and
        // in one that is the user's alone.
        fs::create_dir_all(dir.join(RUN)).unwrap();
        #[cfg(unix)]
        fs::set_permissions(dir.join(RUN), std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .unwrap();
        let put = |from: &Path, name: &str| {
            fs::copy(from, dir.join(format!("{name}{EXE_SUFFIX}"))).unwrap();
        };
        put(Path::new(env!("CARGO_BIN_EXE_eileen-speech")), "eileen-speech");
        put(&current_exe().unwrap(), name);
        fs::write(dir.join("said.txt"), "what time is it\n").unwrap();
        Self(dir)
    }

    /// Runs the copy `name` as the core, through the test `entry`, and expects it to pass.
    async fn runs(&self, name: &str, entry: &str) {
        self.runs_within(name, entry, HANG * 2).await;
    }

    /// [`Install::runs`], with `limit` as the guard against a hang.
    async fn runs_within(&self, name: &str, entry: &str, limit: Duration) {
        let spec = ChildSpec::new("test.core", self.0.join(format!("{name}{EXE_SUFFIX}")))
            .args([entry, "--exact", "--nocapture"])
            .envs([(FOLDER, &self.0), ("XDG_RUNTIME_DIR", &self.0.join(RUN))]);
        let mut child = spawn(&spec).unwrap();
        let mut said = String::new();
        let mut stdout = child.take_stdout().unwrap();
        timeout(limit, stdout.read_to_string(&mut said)).await.expect("a hang").unwrap();
        let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
        assert!(status.success() && said.contains("1 passed"), "{status:?}: {said}");
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        let _best_effort = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn the_speech_process_hears_and_speaks_for_the_core_that_started_it() {
    Install::new("eileen").runs("eileen", "core::as_the_core").await;
}

#[tokio::test]
async fn the_speech_process_tells_a_server_that_is_not_the_core_nothing() {
    Install::new("other").runs("other", "core::as_another_program").await;
}

/// The pipe of this copy, and the `eileen-speech` beside it, told that this process is the core,
/// on the stub.
fn start(folder: &Path) -> (PipeServer, Child) {
    let said = folder.join("said.txt").into_os_string();
    start_with(folder, vec!["--stub".into(), said], &[])
}

/// [`start`] with `args` after the pipe's and the variables `envs`.
fn start_with(
    folder: &Path,
    args: Vec<OsString>,
    envs: &[(&str, OsString)],
) -> (PipeServer, Child) {
    let name = format!("eileen-speech-test-{}", id());
    let server = PipeServer::bind(&name).unwrap();
    let program = folder.join(format!("eileen-speech{EXE_SUFFIX}"));
    let spec = ChildSpec::new("eileen-speech", program)
        .args([OsString::from("--pipe"), name.into()].into_iter().chain(args))
        .envs([("EILEEN_SPEECH_TOKEN", TOKEN.to_owned()), ("EILEEN_CORE_PID", id().to_string())])
        .envs(envs.iter().cloned());
    (server, spawn(&ChildSpec { raw_stderr: true, ..spec }).unwrap())
}

/// The core's end of the connection.
struct Core {
    pipe: PipeConn,
    reader: FrameReader,
    unread: Vec<u8>,
}

impl Core {
    async fn say(&mut self, body: FrameBody, seq: u64) {
        let mut bytes = Vec::new();
        Frame { seq, ..Frame::new(body) }.encode_into(&mut bytes).unwrap();
        timeout(HANG, self.pipe.write_all(&bytes)).await.expect("a hang").unwrap();
    }

    /// The next frame that is neither a `Ping` nor a `Pong`.
    async fn next(&mut self) -> FrameBody {
        loop {
            while !self.unread.is_empty() {
                let (taken, frame) = self.reader.feed(&self.unread).unwrap();
                self.unread.drain(..taken);
                match frame.map(|frame| frame.body) {
                    Some(FrameBody::Ping | FrameBody::Pong) | None => {}
                    Some(body) => return body,
                }
            }
            let mut chunk = vec![0; 64 * 1024];
            let read = timeout(HANG, self.pipe.read(&mut chunk)).await.expect("a hang").unwrap();
            assert!(read > 0, "the speech process closed the connection");
            self.unread.extend(&chunk[..read]);
        }
    }

    async fn event(&mut self) -> VoiceEvent {
        let FrameBody::Event(frame) = self.next().await else { panic!("not an event") };
        frame.event
    }
}

/// The core's side of the first test; nothing unless that test started it.
#[tokio::test]
async fn as_the_core() {
    let Some(folder) = var_os(FOLDER) else { return };
    let (mut server, mut child) = start(Path::new(&folder));
    let pipe = timeout(HANG, server.accept()).await.expect("a hang").unwrap();
    let mut core = Core { pipe, reader: FrameReader::for_core(), unread: Vec::new() };
    let FrameBody::Hello(hello) = core.next().await else { panic!("not a hello") };
    assert_eq!(hello.token.expose(), TOKEN);
    assert_eq!(is_opted_out(child.id().unwrap()), Ok(true), "Windows may not slow it down");

    // Someone speaks for 0.8 s and stops.
    for seq in 1..=75 {
        let level = if seq <= 25 { 3_000 } else { 0 };
        core.say(FrameBody::Audio(Box::new([level; AUDIO_FRAME_SAMPLES])), seq).await;
    }
    let text = loop {
        if let VoiceEvent::EndOfTurn { text, .. } = core.event().await {
            break text;
        }
    };
    assert_eq!(text.get(), "what time is it");

    let speak = SpeakId::from_parts(1, 1);
    let clauses = vec!["It is nine.".to_owned()];
    let cmd = SpeechCmd::Speak { speak, voice: String::new(), clauses, whole_line: String::new() };
    core.say(FrameBody::Command(SpeechCommandFrame { ctx: TraceCtx::default(), span: 0, cmd }), 0)
        .await;
    let FrameBody::Pcm { header, samples } = core.next().await else { panic!("not sound") };
    assert_eq!((header.speak, header.clause), (speak, 0));
    assert_eq!(samples.len(), 11 * 1_600, "a tone as long as the clause");
    assert!(matches!(core.event().await, VoiceEvent::ClauseReady { clause: 0, .. }));
    assert_eq!(core.event().await, VoiceEvent::SpeakDone { speak });

    drop(core);
    let mut log = String::new();
    let mut stderr = child.take_stderr().unwrap();
    timeout(HANG, stderr.read_to_string(&mut log)).await.expect("a hang").unwrap();
    let status = timeout(HANG, child.wait()).await.expect("a hang").unwrap();
    assert!(status.success(), "it ends with its connection: {status:?}: {log}");
    assert!(log.contains("connected to the core"), "the core's log is told: {log}");
    assert!(!log.contains(TOKEN), "{log}");
}

/// The other program's side of the second test; nothing unless that test started it.
#[tokio::test]
async fn as_another_program() {
    let Some(folder) = var_os(FOLDER) else { return };
    let (mut server, _child) = start(Path::new(&folder));
    for _ in 0..2 {
        let mut pipe = timeout(HANG, server.accept()).await.expect("a hang").unwrap();
        let mut heard = Vec::new();
        let _closed = timeout(HANG, pipe.read_to_end(&mut heard)).await.expect("a hang");
        assert_eq!(heard.len(), 0, "bytes came");
    }
}

#[cfg(any(windows, target_os = "macos", all(target_os = "linux", target_arch = "x86_64")))]
mod owner_pc;
