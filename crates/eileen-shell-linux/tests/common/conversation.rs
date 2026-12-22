//! Slice S1's stub conversation with the real `eileen`, `eileen-speech` and `eileen-stub-harness`
//! (BUILD.md sections 4.7 and 6.4), started and stopped at SIGINT: what `run_stop::e2e` in
//! `tests/it` and the desktop lane's `linux_session::conversation` share. Each test binary that
//! runs it includes this file by `#[path]`. It is `eileen-cli`'s `run::e2e`
//! (`crates/eileen-cli/tests/it/run/e2e.rs`) with the same inputs, run from a folder outside any
//! `.claude` folder and stopped with a check of what the run leaves.
//!
//! - **The programs** are found in this test binary's target folder, the parent of its `deps`
//!   folder, where cargo puts them once their crates' tests are built: `cargo xtask test -p
//!   eileen-cli -p eileen-speech -p eileen-stub-harness -p eileen-shell-linux`, or a workspace
//!   run as CI's. A run of this crate's tests alone builds none of them. A program that is missing
//!   fails the test under `CI` or in the desktop lane (`EILEEN_SESSION_STEP`) and skips it
//!   elsewhere, saying what to build. So outside those, a run of this crate alone, as `pre-push`
//!   makes for a change to it, tests whatever programs were built last, maybe from another branch:
//!   to test a change to their crates (`eileen-runtime`, `eileen-supervisor` and the rest), build
//!   them with the command above. One older than this test binary is named on stdout, which
//!   nextest shows when the test fails; in one workspace build cargo can link this binary after
//!   the programs, so that alone fails nothing.
//! - **Its own folder.** Each program is hard-linked, or copied where a link fails, into a folder
//!   of the test's own under the OS's temporary folder, beside the run's home, data, recording and
//!   script: `eileen` finds the other two beside its own image, and `eileen-harness`'s model probe
//!   refuses a `claude` under any `.claude` folder (#295), where the stub is in a worktree under
//!   `.claude/worktrees/`.
//! - **The run** is `eileen run --no-hud --console` with a recording for the microphone, a file
//!   for the speakers, two scripted lines for what the speech process hears and
//!   `tests/harness-scripts/brain-two-turns.ndjson` for `claude`, started through
//!   `eileen_supervisor::spawn` from an empty environment holding only a home of its own and what
//!   the case gives. Its answers are e2e.rs's four console lines, in order, each within [`HANG`].
//! - **The stop.** A run mints its session id, so the test cannot name its pipes in advance: it
//!   finds the run's `eileen-speech` child in `/proc`, with its start time and the session its
//!   `--pipe` names. It lists the runtime folder's `eileen` folder before the start, and again
//!   once the run has answered, and takes the entries new since then that are that session's
//!   `sessions_pipe` or `speech::pipe_name`, or `OWNER_PIPE`, each socket with its lock file. Then
//!   SIGINT: the run must exit 0 with nothing on stderr, none of those files left (in the it case,
//!   whose runtime folder is its own, nothing at all in the `eileen` folder) and that process
//!   ended and reaped, and its capture must hold the spoken time.
//!   The test's process is a child subreaper, so a child the run leaves unreaped as it exits comes
//!   to the test, which never reaps it, rather than to init, which could reap it before the check.
//! - **A guard**, made before the run so that it drops after, removes the files it found however
//!   the test ends short of being killed, or, before it found them, the entries new since the
//!   start in a session pipe's form when they all name one session, and none when they name more,
//!   since another Eileen's run may have started then. It never removes an owner's pipe it did not
//!   find this run making, and removes the `eileen` folder only when the test made it and it is
//!   empty.

use std::collections::BTreeMap;
use std::env::{current_exe, temp_dir, var_os};
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{DirEntryExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::id;
use std::time::Duration;

use eileen_audio::{StreamFormat, WavClip};
use eileen_contracts::ids::SessionId;
use eileen_runtime::cli::{OWNER_PIPE, sessions_pipe};
use eileen_runtime::speech::pipe_name;
use eileen_supervisor::{Child, ChildSpec, spawn};
use rustix::process::{Pid, Signal, getpid, kill_process, set_child_subreaper};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, BufReader, Lines};
use tokio::process::{ChildStderr, ChildStdout};
use tokio::time::timeout;

/// The programs the run needs, `eileen` first.
const PROGRAMS: [&str; 3] = ["eileen", "eileen-speech", "eileen-stub-harness"];
/// The longest any one step may take: a guard against a hang, never a measurement.
const HANG: Duration = Duration::from_secs(40);
/// The recording's rate, the one the speech process hears.
const RATE: u32 = 16_000;
/// What the speech process hears, one line for each sound.
const HEARD: [&str; 2] = ["Eileen, what time is it?", "Eileen, when is my next meeting?"];
/// The first answer of the brain's script.
const BRAIN_SAYS: &str = "It is half past three.";
const SCRIPT: &str = include_str!("../../../../tests/harness-scripts/brain-two-turns.ndjson");
/// The name of the speech process's executable, which its `comm` is.
const SPEECH: &str = "eileen-speech";
/// What ends a lock file's name.
const LOCK: &str = ".lock";

/// The console lines the run prints, in order, as `eileen-cli`'s `run::e2e` expects them
/// (`crates/eileen-cli/tests/it/run/e2e.rs`:243-249): `--console`'s format is `eileen-cli`'s, so
/// a change to it changes this array and that one alike.
fn answers() -> [fn(&str) -> bool; 4] {
    [
        |line| line == format!("heard  {}", HEARD[0]),
        |line| line.starts_with("says   It's ") && line.ends_with("m."),
        |line| line == format!("heard  {}", HEARD[1]),
        // The script's first answer, so the time took no turn of the brain's.
        |line| line == format!("says   {BRAIN_SAYS}"),
    ]
}

/// The folder the programs are in, or `None`, saying what to build, where one is missing outside
/// `CI` and the desktop lane, which fail.
pub(super) fn programs() -> Option<PathBuf> {
    let exe = current_exe().unwrap();
    let folder = exe.parent().and_then(Path::parent).unwrap().to_path_buf();
    let missing: Vec<&str> = PROGRAMS.into_iter().filter(|p| !folder.join(p).is_file()).collect();
    let build = "build them with their crates' tests: cargo xtask test -p eileen-cli -p \
                 eileen-speech -p eileen-stub-harness -p eileen-shell-linux";
    let strict = var_os("CI").or_else(|| var_os("EILEEN_SESSION_STEP"));
    assert!(
        missing.is_empty() || strict.is_none(),
        "not in {}: {missing:?}; {build}",
        folder.display()
    );
    if !missing.is_empty() {
        println!("skipped: {missing:?} not in {}; {build}", folder.display());
        return None;
    }
    let modified = |path: &Path| fs::metadata(path).and_then(|found| found.modified()).unwrap();
    for program in PROGRAMS.into_iter().filter(|p| modified(&folder.join(p)) < modified(&exe)) {
        println!("{program} is older than this test binary: if its crates changed since, {build}");
    }
    Some(folder)
}

/// A run's folder under the OS's temporary folder, removed at its end: the programs, the home,
/// the data, the runtime folder a case may give, the recording, the heard lines and the script.
pub(super) struct Folder(PathBuf);

impl Folder {
    /// A fresh folder named for `name` and this process, with the programs of `programs` in it.
    pub(super) fn new(name: &str, programs: &Path) -> Self {
        // Short, since a Linux socket's path under it holds 108 bytes.
        let dir = temp_dir().join(format!("e-talk-{}-{name}", id()));
        // In any case, as `eileen-harness`'s `under_claude_folder` reads it.
        let claude = dir.components().any(|part| {
            part.as_os_str().to_str().is_some_and(|name| name.eq_ignore_ascii_case(".claude"))
        });
        assert!(
            !claude,
            "{} is under a .claude folder, which the model probe refuses",
            dir.display()
        );
        let _left_by_a_crash = fs::remove_dir_all(&dir);
        for part in ["bin", "home", "run"] {
            fs::create_dir_all(dir.join(part)).unwrap();
        }
        fs::set_permissions(dir.join("run"), fs::Permissions::from_mode(0o700)).unwrap();
        for program in PROGRAMS {
            let (from, to) = (programs.join(program), dir.join("bin").join(program));
            if fs::hard_link(&from, &to).is_err() {
                fs::copy(&from, &to).unwrap();
            }
        }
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

    /// The path of `name` in the folder.
    pub(super) fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Expects the time spoken in the capture of a run that has stopped, which completes it: the
    /// scripted voice sounds for a fifteenth of a second for each character, so more than half a
    /// second of it, as e2e.rs counts it.
    pub(super) fn spoke(&self) {
        let says = WavClip::read(&self.file("says.wav")).unwrap();
        let voiced = says.samples().iter().filter(|sample| sample.abs() > 0.01).count();
        let least = usize::try_from(says.format().sample_rate_hz / 2).unwrap();
        assert!(voiced > least, "the time was spoken: {voiced} samples");
    }

    /// Starts the folder's `eileen run` with the stubs, from an environment of nothing but its
    /// home and `envs`.
    pub(super) fn starts(&self, envs: &[(&str, &OsStr)]) -> Run {
        // What the run leaves unreaped comes here (the module doc).
        set_child_subreaper(Some(getpid())).unwrap();
        let arg = |form: &str, name| format!("{form}{}", self.file(name).display());
        let mut spec = ChildSpec::new("test.eileen", self.file("bin").join("eileen"))
            .args(["run", "--no-hud", "--console", "--data-dir"])
            .args([self.file("data")])
            .args(["--audio-source".to_owned(), arg("wav:", "said.wav")])
            .args(["--audio-sink".to_owned(), arg("capture:", "says.wav")])
            .args(["--stub-speech".to_owned(), arg("", "said.txt")])
            .args(["--stub-harness".to_owned(), arg("", "script.ndjson")])
            .envs([("HOME", self.file("home"))])
            .envs(envs.iter().copied());
        spec.env_clear = true;
        spec.raw_stderr = true;
        let mut child = spawn(&spec).unwrap();
        let pid = child.id().unwrap();
        let lines = BufReader::new(child.take_stdout().unwrap()).lines();
        let stderr = child.take_stderr().unwrap();
        Run { child, pid, lines, stderr }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _best_effort = fs::remove_dir_all(&self.0);
    }
}

/// `eileen`, running. Dropping it kills it, and its children die with it (the supervisor's
/// parent-death signal).
pub(super) struct Run {
    child: Child,
    pid: u32,
    lines: Lines<BufReader<ChildStdout>>,
    stderr: ChildStderr,
}

impl Run {
    /// Expects the run's four answers, in order. Answers what the run wrote to stderr when it
    /// ended at its start naming the owner's pipe, which another Eileen holds.
    pub(super) async fn answers(&mut self) -> Result<(), String> {
        let mut lines = Vec::new();
        for is_expected in answers() {
            let line = self.line().await;
            if lines.is_empty()
                && let Err(complaint) = &line
                && complaint.contains(OWNER_PIPE)
            {
                return Err(complaint.clone());
            }
            let right = line.as_deref().is_ok_and(is_expected);
            lines.push(line);
            assert!(right, "the run's answers: {lines:#?}");
        }
        Ok(())
    }

    /// The next line the console view prints, or why there is none.
    async fn line(&mut self) -> Result<String, String> {
        let Ok(line) = timeout(HANG, self.lines.next_line()).await else {
            return Err(format!("no line in {HANG:?}"));
        };
        if let Some(line) = line.unwrap() {
            return Ok(line);
        }
        Err(format!("eileen ended: {}", self.complaint().await))
    }

    /// Everything it writes to stderr until it ends.
    async fn complaint(&mut self) -> String {
        let mut said = String::new();
        let read = timeout(HANG, self.stderr.read_to_string(&mut said)).await;
        read.unwrap_or_else(|_| panic!("stderr did not end in {HANG:?}")).unwrap();
        said
    }

    /// The run's `eileen-speech` children, each with its start time and the session its `--pipe`
    /// names: the processes whose parent is the run and whose `comm` is the program's name.
    pub(super) fn speech(&self) -> Vec<Process> {
        let mut found = Vec::new();
        for entry in fs::read_dir("/proc").unwrap() {
            let name = entry.unwrap().file_name();
            let Some(pid) = name.to_str().and_then(|name| name.parse().ok()) else { continue };
            // A process can end between the listing and the read.
            if let Some(stat) = Stat::of(pid)
                && stat.comm == SPEECH
                && stat.parent == self.pid
            {
                let session = piped(pid).as_deref().and_then(session_of);
                found.push(Process { pid, start: stat.start, session });
            }
        }
        assert!(!found.is_empty(), "the run {} has no {SPEECH} child", self.pid);
        found
    }

    /// Stops it as Ctrl+C in its terminal does, and expects it to end well: exit 0 with nothing
    /// on stderr.
    pub(super) async fn stops(mut self) {
        let pid = Pid::from_raw(i32::try_from(self.pid).unwrap()).unwrap();
        kill_process(pid, Signal::INT).unwrap();
        let complaint = self.complaint().await;
        let ended = timeout(HANG, self.child.wait()).await;
        let status = ended.unwrap_or_else(|_| panic!("eileen did not end in {HANG:?}")).unwrap();
        assert!(status.success() && complaint.is_empty(), "{status:?}: {complaint}");
    }
}

/// A process, by its id and its start time, which tells it from a later one with the same id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Process {
    pid: u32,
    start: u64,
    /// The session of the pipe it was given, or `None` where its command line names none.
    session: Option<SessionId>,
}

impl Process {
    /// Expects the process gone and reaped by the run: no process with its id, or one that started
    /// later.
    pub(super) fn is_gone(self) {
        if let Some(stat) = Stat::of(self.pid) {
            assert_ne!(
                stat.start, self.start,
                "{SPEECH} {} is left, state {}",
                self.pid, stat.state
            );
        }
    }
}

/// The argument after `--pipe` on the process `pid`'s command line, which the run gives its
/// speech process (`eileen-runtime`'s `speech::process`), or `None`.
fn piped(pid: u32) -> Option<String> {
    let line = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let mut args = line.split(|byte| *byte == 0).skip_while(|arg| *arg != b"--pipe");
    let pipe = args.nth(1)?;
    String::from_utf8(pipe.to_vec()).ok()
}

/// What `/proc/<pid>/stat` says of a process.
struct Stat {
    comm: String,
    state: String,
    parent: u32,
    /// When it started, in clock ticks since boot.
    start: u64,
}

impl Stat {
    /// The process `pid`'s, or `None` when there is no such process.
    fn of(pid: u32) -> Option<Self> {
        let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        // The name, in parentheses, can hold spaces and parentheses itself.
        let (head, rest) = text.rsplit_once(") ")?;
        let comm = head.split_once(" (")?.1.to_owned();
        // The fields after the name, from the third: the state, the parent's id, and the start
        // time 19 fields on.
        let fields: Vec<&str> = rest.split_whitespace().collect();
        let (state, parent, start) = (fields.first()?, fields.get(1)?, fields.get(19)?);
        Some(Self {
            comm,
            state: (*state).to_owned(),
            parent: parent.parse().ok()?,
            start: start.parse().ok()?,
        })
    }
}

/// What a run makes in the `eileen` folder of a runtime folder, found by listing it before the
/// run and again while it runs, and removed when the guard drops (the module doc).
pub(super) struct Sockets {
    eileen: PathBuf,
    /// Each entry the folder held before the run, by name, with its inode number.
    before: BTreeMap<String, u64>,
    /// Whether the test made the folder.
    made: bool,
    /// The files of the run's pipes, once found.
    found: Vec<String>,
    /// Whether the runtime folder is the test's own, so that all in it is the run's.
    own: bool,
}

impl Sockets {
    /// Lists `runtime_dir`'s `eileen` folder before the run. Make it before the run.
    pub(super) fn before(runtime_dir: &Path) -> Self {
        let eileen = runtime_dir.join("eileen");
        let made = fs::symlink_metadata(&eileen).is_err();
        Self { before: entries(&eileen), eileen, made, found: Vec::new(), own: false }
    }

    /// Lists the folder again while the run serves and keeps the files of its pipes: the entries
    /// new since [`Sockets::before`], or replaced, that are the pipes of the session that `speech`,
    /// the run's speech process, was given, or the owner's pipe. Expects its speech pipe and its
    /// sessions' pipe among them, each with its lock file. When `own`, the runtime folder is the
    /// test's own: the owner's pipe is expected too, and [`Sockets::none_left`] expects nothing at
    /// all left in the folder.
    pub(super) fn found(&mut self, own: bool, speech: &[Process]) {
        self.own = own;
        let session = speech.iter().find_map(|process| process.session);
        let session = session.unwrap_or_else(|| panic!("no {SPEECH} names a pipe: {speech:?}"));
        let ours = |name: &String| match pipe_of(name) {
            Some(Pipe::Session(of)) => of == session,
            Some(Pipe::Owner) => true,
            None => false,
        };
        self.found = self.added().into_iter().filter(ours).collect();
        let found = &self.found;
        let mut pipes = vec![pipe_name(session), sessions_pipe(session)];
        if own {
            pipes.push(OWNER_PIPE.to_owned());
        }
        for pipe in pipes {
            for file in [format!("{pipe}{LOCK}"), pipe] {
                assert!(
                    found.contains(&file),
                    "the run made {file} in {}: {found:?}",
                    self.eileen.display()
                );
            }
        }
    }

    /// Expects none of the files found left in the folder, and nothing at all, or no folder, when
    /// the runtime folder is the test's own.
    pub(super) fn none_left(&self) {
        let left: Vec<&String> =
            self.found.iter().filter(|name| self.eileen.join(name).exists()).collect();
        assert!(left.is_empty(), "the run left {left:?} in {}", self.eileen.display());
        let all = entries(&self.eileen);
        assert!(!self.own || all.is_empty(), "the run left {all:?} in {}", self.eileen.display());
    }

    /// The names of the entries new since [`Sockets::before`], or replaced.
    fn added(&self) -> Vec<String> {
        let now = entries(&self.eileen).into_iter();
        now.filter(|(name, ino)| self.before.get(name) != Some(ino)).map(|(name, _)| name).collect()
    }
}

impl Drop for Sockets {
    fn drop(&mut self) {
        let names = if self.found.is_empty() {
            // Only when they all name one session, which is then the run's.
            let new: Vec<String> =
                self.added().into_iter().filter(|name| session_of(name).is_some()).collect();
            let first = new.first().and_then(|name| session_of(name));
            if new.iter().all(|name| session_of(name) == first) { new } else { Vec::new() }
        } else {
            std::mem::take(&mut self.found)
        };
        for name in names {
            let _gone = fs::remove_file(self.eileen.join(name));
        }
        if self.made {
            // Fails, and leaves it, when anything else is in it.
            let _gone = fs::remove_dir(&self.eileen);
        }
    }
}

/// The entries of `eileen`, by name, with their inode numbers: none when it is missing.
fn entries(eileen: &Path) -> BTreeMap<String, u64> {
    let Ok(listing) = fs::read_dir(eileen) else { return BTreeMap::new() };
    let entries = listing.map(|entry| entry.unwrap());
    entries.map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.ino())).collect()
}

/// Which of a run's pipes a socket or lock file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pipe {
    /// The owner's pipe.
    Owner,
    /// The speech pipe or the sessions' pipe of this session.
    Session(SessionId),
}

/// Which pipe `name` is the socket or lock file of, or `None` when it is no pipe's.
fn pipe_of(name: &str) -> Option<Pipe> {
    let pipe = name.strip_suffix(LOCK).unwrap_or(name);
    if pipe == OWNER_PIPE {
        return Some(Pipe::Owner);
    }
    let session: SessionId = pipe.rsplit_once('-')?.1.parse().ok()?;
    (pipe == pipe_name(session) || pipe == sessions_pipe(session)).then_some(Pipe::Session(session))
}

/// The session of a session pipe's file `name`.
fn session_of(name: &str) -> Option<SessionId> {
    match pipe_of(name)? {
        Pipe::Session(session) => Some(session),
        Pipe::Owner => None,
    }
}
