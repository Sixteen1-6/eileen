//! Slice S1's stub conversation with the real `eileen`, `eileen-speech` and `eileen-stub-harness`
//! (BUILD.md sections 4.7 and 6.4), started and stopped at SIGINT: what `run_stop::e2e` in
//! `tests/it` and the desktop lane's `linux_session::conversation` share. Each test binary that
//! runs it includes this file by `#[path]`, with `on_bus.rs` beside it. It is `eileen-cli`'s
//! `run::e2e` (`crates/eileen-cli/tests/it/run/e2e.rs`) with the same inputs, run from a folder
//! outside any `.claude` folder and stopped with a check of what the run leaves. `run_job::e2e` in
//! `tests/it` starts and stops the same programs from the same folder for a job, with words,
//! scripts and a stand-in for `claude` of its own.
//!
//! - **The programs** are found in this test binary's target folder, the parent of its `deps`
//!   folder, where cargo puts them once their crates' tests are built: `cargo xtask test -p
//!   eileen-cli -p eileen-speech -p eileen-stub-harness -p eileen-shim -p eileen-shell-linux`, or a
//!   workspace run as CI's. A run of this crate's tests alone builds none of them. A program that
//!   is missing fails the test under `CI` or in the desktop lane (`EILEEN_SESSION_STEP`) and skips
//!   it elsewhere, saying what to build. So outside those, a run of this crate alone, as `pre-push`
//!   makes for a change to it, tests whatever programs were built last, maybe from another branch:
//!   to test a change to their crates (`eileen-runtime`, `eileen-supervisor` and the rest), build
//!   them with the command above. One older than this test binary is named on stdout, which nextest
//!   shows when the test fails; in one workspace build cargo can link this binary after the
//!   programs, so that alone fails nothing.
//! - **Its own folder.** Each program is hard-linked, or copied where a link fails, into a folder
//!   of the test's own under the OS's temporary folder, beside the run's home, data, recording and
//!   script: `eileen` finds the other three beside its own image, `eileen-shim` for a session's CLI
//!   to start, which the stub does not, and `eileen-harness`'s model probe
//!   refuses a `claude` under any `.claude` folder (#295), where the stub is in a worktree under
//!   `.claude/worktrees/`.
//! - **The run** is `eileen run --no-hud --console` with a recording for the microphone, a file
//!   for the speakers, two scripted lines for what the speech process hears and
//!   `tests/harness-scripts/brain-two-turns.ndjson` for `claude`, started through
//!   `eileen_supervisor::spawn` from an empty environment holding only a home of its own and what
//!   the case gives. Its answers are e2e.rs's four console lines, in order, all within [`HANG`].
//!   The console's other lines, such as what Eileen is doing, pass before and between them; one of
//!   what is heard or said that is not the next answer fails ([`answered`]).
//! - **The shell** is on the session bus: a connection of the run's own process is there, which
//!   only the Linux shell's thread makes in it.
//! - **The brain** is the run's `eileen-stub-harness` child, found in `/proc` as its speech
//!   process is. It is a job of the run's, which on Linux is its process and all that descends from
//!   it by living parents (LINUX.md section 5). The supervisor starts every child as the leader of
//!   a session of its own, so it must lead one.
//! - **An orphan.** What the run starts as `eileen-stub-harness` is a shell script ([`LEAVES`])
//!   that first does what a job's command can: it leaves a process in a session of its own whose
//!   parent has exited, which writes its id and exits. Then it becomes the stub, in the same
//!   process, by a second name ([`BRAIN`]) that tells it from the script and from the process left,
//!   which is a child of the run's with the script's name and command line until it has become
//!   `setsid`. The run adopts each such process and must have reaped it: were it not adopted it
//!   would come to the test's process, which reaps none, and were it not reaped it would be a
//!   zombie of the run's.
//! - **The pipes.** While the run serves, a connection to each dispatcher pipe that ends without a
//!   hello must be closed, as `eileen_run.rs` expects of the test's own copy of the wiring. It
//!   shows the pipe served, not a caller refused: the dispatcher checks a caller after its hello.
//! - **An outsider.** The test's process is in none of the run's jobs, so the brain's `Stop` hook,
//!   posted by the test, must be refused: 403 with the brain's own token, since the caller is outside
//!   its job, then 401 for the same bytes with only the token changed. The endpoint checks the host,
//!   the session header, the token and the caller in that order, so the first answer shows that
//!   the token alone earns the second. The URL comes from the settings file the brain's command
//!   line names, in the run's data folder, and the session and the token from its environment.
//!   The token is this run's own, dead once it stops, and nothing prints it. The run's log, read
//!   once it has stopped, must say that the caller is not inside the job, not that this cannot be
//!   shown, the same 403 to a caller: the run can tell only since it adopts its jobs' orphans. What
//!   each place a caller can stand is answered, the job's own among them, is `run_callers`' table
//!   in `tests/it`, and there too is an outsider whom the owner's pipe welcomes: no process but the
//!   run knows the owner's token, so none can be welcome here.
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
//!   The brain's process must have ended too, reaped or not: the harness kills it as it stops and
//!   does not wait for its exit, so on a busy machine the run can end first (point 49 of WP10's
//!   record).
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
use std::io;
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::{DirEntryExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::id;
use std::time::Duration;

use eileen_audio::{StreamFormat, WavClip};
use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::SessionId;
use eileen_runtime::cli::{CliError, OWNER_PIPE, sessions_pipe};
use eileen_runtime::speech::pipe_name;
use eileen_supervisor::{Child, ChildSpec, spawn};
use rustix::process::{Pid, Signal, getpid, kill_process, set_child_subreaper};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::net::{TcpStream, UnixStream};
use tokio::process::{ChildStderr, ChildStdout};
use tokio::time::{Instant, timeout, timeout_at};

use super::on_bus::on_bus;

/// The programs the run needs, `eileen` first.
const PROGRAMS: [&str; 4] = ["eileen", "eileen-speech", "eileen-shim", STUB];
/// The program that `eileen` starts for `claude`, beside it.
pub(super) const STUB: &str = "eileen-stub-harness";
/// The longest any one step may take: a guard against a hang, never a measurement.
pub(super) const HANG: Duration = Duration::from_secs(40);
/// How long the run has to reap what a job left, which has exited by then.
const REAPS_WITHIN: Duration = Duration::from_secs(10);
/// The recording's rate, the one the speech process hears.
const RATE: u32 = 16_000;
/// What the speech process hears, one line for each sound.
const HEARD: [&str; 2] = ["Eileen, what time is it?", "Eileen, when is my next meeting?"];
/// The first answer of the brain's script.
const BRAIN_SAYS: &str = "It is half past three.";
pub(super) const SCRIPT: &str =
    include_str!("../../../../tests/harness-scripts/brain-two-turns.ndjson");
/// The `comm` of the speech process, its executable's name.
const SPEECH: &str = "eileen-speech";
/// The name beside `eileen` of the stub itself, for [`LEAVES`] to become, and so the `comm` of the
/// brain. Linux keeps 15 bytes of one.
pub(super) const BRAIN: &str = "eileen-brain";
/// Where each process [`LEAVES`] leaves writes its id, on a line of its own.
const LEFT: &str = "bin/left";
/// Stands beside `eileen` for the stub (the module doc).
const LEAVES: &str = r#"#!/bin/sh
here="${0%/*}"
(/usr/bin/setsid /bin/sh -c 'echo $$ >>"$0"' "$here/left" &)
exec "$here/eileen-brain" "$@"
"#;
/// Why the hooks endpoint refuses a caller it knows is outside the session's job, in the log.
const OUTSIDE: &str = "the caller is not inside the session's job";
/// What starts the URL of each hook in a session's settings file.
const HOOKS: &str = "http://127.0.0.1:";
/// A `Stop` hook's body. Every answer here comes before the endpoint reads one.
const STOP: &str = r#"{"hook_event_name":"Stop","stop_hook_active":false}"#;
/// What ends a lock file's name.
const LOCK: &str = ".lock";

/// What starts each console line of the talk: what is heard, and what Eileen says.
const TALK: [&str; 2] = ["heard", "says"];

/// The lines of the talk the console prints, in order, as `expected` has them in `eileen-cli`'s
/// `run::e2e::eileen_answers_the_time_itself_and_a_question_through_the_brain`: `--console`'s
/// format is `eileen-cli`'s, so a change to it changes this array and that one alike.
fn answers() -> [fn(&str) -> bool; 4] {
    [
        |line| line == format!("heard  {}", HEARD[0]),
        |line| line.starts_with("says   It's ") && line.ends_with("m."),
        |line| line == format!("heard  {}", HEARD[1]),
        // The script's first answer, so the time took no turn of the brain's.
        |line| line == format!("says   {BRAIN_SAYS}"),
    ]
}

/// A line of the console's, or why there is none.
pub(super) type Line = Result<String, String>;

/// Reads the lines `next` gives until each of [`answers`] has come, in order, all within [`HANG`].
/// The console's other lines pass, but one of the talk ([`TALK`]) that is not the next answer does
/// not. Otherwise answers every line it read, the last being the one that is wrong or why there is
/// none.
pub(super) async fn answered(mut next: impl AsyncFnMut() -> Line) -> Result<(), Vec<Line>> {
    let deadline = Instant::now() + HANG;
    let mut lines = Vec::new();
    for is_expected in answers() {
        loop {
            // Lines that keep coming never let the timeout look at the clock.
            let line = if Instant::now() < deadline {
                timeout_at(deadline, next()).await.ok()
            } else {
                None
            };
            let line = line.unwrap_or_else(|| Err(format!("not every answer in {HANG:?}")));
            let right = line.as_deref().is_ok_and(is_expected);
            let passes = line.as_deref().is_ok_and(|line| !is_talk(line));
            lines.push(line);
            if right {
                break;
            }
            if !passes {
                return Err(lines);
            }
        }
    }
    Ok(())
}

/// Whether the console prints `line` for what is heard or what Eileen says.
pub(super) fn is_talk(line: &str) -> bool {
    TALK.iter().any(|label| line.starts_with(label))
}

/// What a run wrote to stderr that ended before any talk because another Eileen runs, from the
/// lines [`answered`] read; `None` when they fail otherwise.
pub(super) fn refused(lines: &[Line]) -> Option<&str> {
    let (Err(complaint), before) = lines.split_last()? else { return None };
    let at_start = !before.iter().flatten().any(|line| is_talk(line));
    let runs = CliError::AlreadyRuns.to_string();
    (at_start && complaint.contains(&runs)).then_some(complaint)
}

/// The folder the programs are in, or `None`, saying what to build, where one is missing outside
/// `CI` and the desktop lane, which fail.
pub(super) fn programs() -> Option<PathBuf> {
    let exe = current_exe().unwrap();
    let folder = exe.parent().and_then(Path::parent).unwrap().to_path_buf();
    let missing: Vec<&str> = PROGRAMS.into_iter().filter(|p| !folder.join(p).is_file()).collect();
    let build = "build them with their crates' tests: cargo xtask test -p eileen-cli -p \
                 eileen-speech -p eileen-stub-harness -p eileen-shim -p eileen-shell-linux";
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
        let bin = dir.join("bin");
        for part in [&bin, &dir.join("home"), &dir.join("run")] {
            fs::create_dir_all(part).unwrap();
        }
        fs::set_permissions(dir.join("run"), fs::Permissions::from_mode(0o700)).unwrap();
        for program in PROGRAMS {
            let name = if program == STUB { BRAIN } else { program };
            let (from, to) = (programs.join(program), bin.join(name));
            if fs::hard_link(&from, &to).is_err() {
                fs::copy(&from, &to).unwrap();
            }
        }
        fs::write(bin.join(STUB), LEAVES).unwrap();
        fs::set_permissions(bin.join(STUB), fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(dir.join("script.ndjson"), SCRIPT).unwrap();
        let folder = Self(dir);
        folder.hears(&HEARD);
        folder
    }

    /// Has the speech process of a run not yet started hear `lines`, one for each sound.
    pub(super) fn hears(&self, lines: &[&str]) {
        fs::write(self.file("said.txt"), lines.join("\n")).unwrap();
        // Quiet while the processes start, then a sound, time for its answer, and the next sound.
        let mut samples = Vec::new();
        for quiet in std::iter::once(3).chain(std::iter::repeat(6)).take(lines.len()) {
            for (seconds, level) in [(quiet, 0.0), (1, 0.25)] {
                let wave = |at| if at % 32 < 16 { level } else { -level };
                samples.extend((0..seconds * RATE).map(wave));
            }
        }
        let format = StreamFormat { sample_rate_hz: RATE, channels: 1 };
        WavClip::new(format, samples).unwrap().write(&self.file("said.wav")).unwrap();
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

    /// Expects the log of a run that has stopped, which completes it, to say of `hooks` callers
    /// that each was outside the session's job, and of none that it cannot be shown.
    pub(super) fn knew_outsiders(&self, hooks: usize) {
        let logs = fs::read_dir(self.file("data").join("logs")).unwrap();
        let log: String =
            logs.map(|file| fs::read_to_string(file.unwrap().path()).unwrap()).collect();
        let refused: Vec<&str> =
            log.lines().filter(|line| line.contains("outside its session's job")).collect();
        let known = refused.iter().filter(|line| line.contains(OUTSIDE)).count();
        assert_eq!((known, refused.len()), (hooks, hooks), "the run's refusals: {refused:#?}");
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
        let Err(lines) = answered(async || self.line().await).await else { return Ok(()) };
        let refusal = refused(&lines).map(str::to_owned);
        Err(refusal.unwrap_or_else(|| panic!("the run's answers: {lines:#?}")))
    }

    /// The next line the console view prints, or why there is none.
    pub(super) async fn line(&mut self) -> Line {
        match self.lines.next_line().await.unwrap() {
            Some(line) => Ok(line),
            None => Err(format!("eileen ended: {}", self.complaint().await)),
        }
    }

    /// Everything it writes to stderr until it ends.
    async fn complaint(&mut self) -> String {
        let mut said = String::new();
        let read = timeout(HANG, self.stderr.read_to_string(&mut said)).await;
        read.unwrap_or_else(|_| panic!("stderr did not end in {HANG:?}")).unwrap();
        said
    }

    /// Waits until a connection of the run's process is on `bus` (the module doc).
    pub(super) async fn on_bus(&self, bus: &zbus::Connection) {
        on_bus(bus, self.pid, Instant::now() + HANG).await;
    }

    /// The run's `eileen-speech` children, each with the session its `--pipe` names, once it has
    /// one.
    pub(super) async fn speech(&self) -> Vec<Process> {
        self.children_given(SPEECH, "--pipe").await
    }

    /// The run's children that have become the stub, the brain's process among them, once it has
    /// one: the harness's model probe, which can come first, is given no `--settings`. Expects each
    /// to lead a session of its own, as every child of the supervisor's does (the module doc).
    pub(super) async fn brains(&self) -> Vec<Process> {
        let brains = self.children_given(BRAIN, "--settings").await;
        for Process { pid, leader, .. } in &brains {
            assert_eq!(leader, pid, "{BRAIN} {pid} is in the session {leader} leads, not its own");
        }
        brains
    }

    /// Expects the run to have reaped, or to reap, what each start of its stub left behind: one
    /// process at least (the module doc).
    pub(super) async fn reaps_orphans(&self, folder: &Folder) {
        let left = fs::read_to_string(folder.file(LEFT)).unwrap();
        assert!(!left.is_empty(), "the stub left no process");
        for pid in left.lines().map(|pid| pid.parse().unwrap()) {
            let gone = async {
                while Stat::of(pid).is_some() {
                    tokio::task::yield_now().await;
                }
            };
            if timeout(REAPS_WITHIN, gone).await.is_err() {
                let stat = Stat::of(pid).map(|stat| (stat.state, stat.parent));
                panic!("{pid} is left, state and parent {stat:?}, the run being {}", self.pid);
            }
        }
    }

    /// The run's children whose `comm` is `comm`, once one of them is given `flag`. The run starts
    /// each as it starts, so one that has not answered yet can still be starting it.
    async fn children_given(&self, comm: &'static str, flag: &str) -> Vec<Process> {
        let given =
            |children: &[Process]| children.iter().any(|child| argument(child.pid, flag).is_some());
        let started = async {
            while !given(&self.children(comm)) {
                tokio::task::yield_now().await;
            }
        };
        let started = timeout(HANG, started).await;
        assert!(started.is_ok(), "the run {} has no {comm} child given {flag}", self.pid);
        // Listed again, since a child can get its name before its command line can be read, and
        // checked again, since the child can have ended between the two listings.
        let children = self.children(comm);
        assert!(given(&children), "the run {} lost its {comm} child given {flag}", self.pid);
        children
    }

    /// The processes whose parent is the run and whose `comm` is `comm`.
    fn children(&self, comm: &'static str) -> Vec<Process> {
        let mut found = Vec::new();
        for entry in fs::read_dir("/proc").unwrap() {
            let name = entry.unwrap().file_name();
            let Some(pid) = name.to_str().and_then(|name| name.parse().ok()) else { continue };
            // A process can end between the listing and the read.
            if let Some(stat) = Stat::of(pid)
                && stat.comm == comm
                && stat.parent == self.pid
            {
                let session = argument(pid, "--pipe").as_deref().and_then(session_of);
                found.push(Process { comm, pid, start: stat.start, leader: stat.leader, session });
            }
        }
        found
    }

    /// Stops it as Ctrl+C in its terminal does, and expects it to end well: exit 0 with nothing
    /// on stderr. Answers the console's lines that nobody had read.
    pub(super) async fn stops(mut self) -> Vec<String> {
        let pid = Pid::from_raw(i32::try_from(self.pid).unwrap()).unwrap();
        kill_process(pid, Signal::INT).unwrap();
        let complaint = self.complaint().await;
        let ended = timeout(HANG, self.child.wait()).await;
        let status = ended.unwrap_or_else(|_| panic!("eileen did not end in {HANG:?}")).unwrap();
        assert!(status.success() && complaint.is_empty(), "{status:?}: {complaint}");
        let mut lines = Vec::new();
        while let Some(line) = self.lines.next_line().await.unwrap() {
            lines.push(line);
        }
        lines
    }
}

/// A process, by its id and its start time, which tells it from a later one with the same id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Process {
    comm: &'static str,
    pid: u32,
    start: u64,
    /// The process that leads the kernel's session it is in.
    leader: u32,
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
                "{} {} is left, state {}",
                self.comm, self.pid, stat.state
            );
        }
    }

    /// Expects the process ended now that the run has: gone, or a zombie nobody has reaped. It may
    /// still be on its way out, killed by the run or by the kernel as the run's threads ended, so
    /// this waits for its end.
    pub(super) async fn has_ended(self) {
        // FIXME(point 49 of WP10's record): `is_gone`, once the harness waits for its brain's exit.
        let mut state = String::new();
        let ended = async {
            while let Some(stat) = Stat::of(self.pid)
                && stat.start == self.start
                && stat.state != "Z"
            {
                state = stat.state;
                tokio::task::yield_now().await;
            }
        };
        let ended = timeout(HANG, ended).await;
        assert!(ended.is_ok(), "{} {} runs on without its run, state {state}", self.comm, self.pid);
    }

    /// Expects the run to refuse this brain's `Stop` hook from the test's process, which is outside
    /// the brain's job: 403 with the brain's own token, then 401 with another (the module doc).
    pub(super) async fn refuses_an_outsiders_hook(&self, folder: &Folder) {
        let hook = StopHook::of(self.pid, folder);
        let token = hook.token.expose();
        // Of the same length, so that nothing else in the request changes.
        let first = if token.starts_with('0') { '1' } else { '0' };
        let other: String = std::iter::once(first).chain(token.chars().skip(1)).collect();
        let answers = [hook.post(token).await, hook.post(&other).await];
        assert_eq!(
            answers,
            ["403", "401"],
            "an outsider's Stop hook at {}/{}, with the brain's token and with another",
            hook.host,
            hook.path
        );
    }
}

/// A brain's `Stop` hook, as its CLI would find it.
struct StopHook {
    /// The endpoint's own address, which the request's `Host` must be.
    host: String,
    path: String,
    session: String,
    token: SessionToken,
}

impl StopHook {
    /// The hook of the brain `pid`: its URL in the settings file the command line names, which must
    /// be in `folder`'s data folder, and the session and the token in the environment.
    fn of(pid: u32, folder: &Folder) -> Self {
        let named = argument(pid, "--settings").unwrap();
        let settings = fs::canonicalize(&named).unwrap();
        let data = fs::canonicalize(folder.file("data")).unwrap();
        assert!(settings.starts_with(&data), "{named} is not in {}", data.display());
        let text = fs::read_to_string(&settings).unwrap();
        // By its text: the URL is one string, with nothing to escape.
        let url = text.split('"').find(|text| text.starts_with(HOOKS) && text.ends_with("/stop"));
        let url = url.unwrap_or_else(|| panic!("{named} has no Stop hook: {text}"));
        let (host, path) = url.trim_start_matches("http://").split_once('/').unwrap();
        let environ = fs::read(format!("/proc/{pid}/environ")).unwrap();
        // A failure names the variable alone: the environment holds the brain's tokens.
        let var = |name: &str| {
            let mut vars = environ.split(|byte| *byte == 0);
            let value = vars.find_map(|var| var.strip_prefix(name.as_bytes())?.strip_prefix(b"="));
            let value = value.and_then(|value| std::str::from_utf8(value).ok());
            value.unwrap_or_else(|| panic!("the brain {pid} has no {name}")).to_owned()
        };
        Self {
            host: host.to_owned(),
            path: path.to_owned(),
            session: var("EILEEN_SESSION_ID"),
            token: SessionToken::new(var("EILEEN_HOOK_TOKEN")),
        }
    }

    /// Posts the hook with `token` on a connection of its own, and answers its status code.
    async fn post(&self, token: &str) -> String {
        let Self { host, path, session, .. } = self;
        let request = format!(
            "POST /{path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\n\
             X-Eileen-Session: {session}\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\n\r\n{STOP}",
            STOP.len()
        );
        let answer = async {
            let mut conn = TcpStream::connect(host).await?;
            conn.write_all(request.as_bytes()).await?;
            let mut answer = String::new();
            conn.read_to_string(&mut answer).await?;
            io::Result::Ok(answer)
        };
        let answer = timeout(HANG, answer).await;
        let answer = answer.unwrap_or_else(|_| panic!("{host} did not answer in {HANG:?}"));
        let answer = answer.unwrap_or_else(|error| panic!("{host} did not answer: {error}"));
        answer.split(' ').nth(1).unwrap_or(&answer).to_owned()
    }
}

/// The argument after `flag` on the process `pid`'s command line, or `None`.
fn argument(pid: u32, flag: &str) -> Option<String> {
    let line = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let mut args = line.split(|byte| *byte == 0).skip_while(|arg| *arg != flag.as_bytes());
    let value = args.nth(1)?;
    String::from_utf8(value.to_vec()).ok()
}

/// What `/proc/<pid>/stat` says of a process.
struct Stat {
    comm: String,
    state: String,
    parent: u32,
    /// The kernel's session it is in, by its leader's id.
    leader: u32,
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
        // The fields after the name, from the third: the state, the parent's id, the session two
        // fields on, and the start time 16 after that.
        let fields: Vec<&str> = rest.split_whitespace().collect();
        let (state, parent) = (fields.first()?, fields.get(1)?);
        let (leader, start) = (fields.get(3)?, fields.get(19)?);
        Some(Self {
            comm,
            state: (*state).to_owned(),
            parent: parent.parse().ok()?,
            leader: leader.parse().ok()?,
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
        let session = given(speech);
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

    /// Expects each of the run's two dispatcher pipes, the sessions' one of the session that
    /// `speech` was given and the owner's, to close a connection of this process's that ends
    /// without a hello, and to say nothing on it. A pipe bound and not served would leave it open.
    pub(super) async fn close_a_silent_caller(&self, speech: &[Process]) {
        // Through the folder's descriptor, as `ipc` does, since the path can be longer than a
        // socket address holds.
        let folder = fs::File::open(&self.eileen).unwrap();
        for pipe in [sessions_pipe(given(speech)), OWNER_PIPE.to_owned()] {
            let socket = format!("/proc/self/fd/{}/{pipe}", folder.as_raw_fd());
            let heard = async {
                let mut conn = UnixStream::connect(&socket).await?;
                conn.shutdown().await?;
                let mut heard = Vec::new();
                conn.read_to_end(&mut heard).await?;
                io::Result::Ok(heard)
            };
            let heard = timeout(HANG, heard).await;
            let heard = heard.unwrap_or_else(|_| panic!("{pipe} left it open for {HANG:?}"));
            let heard = heard.unwrap_or_else(|error| panic!("{pipe} did not close it: {error}"));
            assert!(heard.is_empty(), "{pipe} said {}", String::from_utf8_lossy(&heard));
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

/// The session whose pipe the run's speech process, of `speech`, was given: the run's own.
fn given(speech: &[Process]) -> SessionId {
    let session = speech.iter().find_map(|process| process.session);
    session.unwrap_or_else(|| panic!("no {SPEECH} names a pipe: {speech:?}"))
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
