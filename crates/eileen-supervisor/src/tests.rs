//! Process tests: this unit-test binary runs itself again as a helper child
//! (`tests::helper_entry --exact`, with `EILEEN_SV_HELPER` naming what to do; without it the
//! entry returns at once). Helpers that must stay alive block on `block.lock`, which the test
//! holds, instead of sleeping. A supervised helper says `ready ...` on its stdout, which the
//! test reads, and the test waits on process handles for exits, so nothing polls but the
//! `try_wait` test, which yields to the runtime between polls and never sleeps.

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eileen_trace::test_support::Captured;
use eileen_trace::{names, test_support};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::time::timeout;

use crate::qos::is_opted_out;
use crate::{ChildClass, ChildSpec, MAX_STDERR_LINE, spawn};

mod callers;
mod ipc;
mod jobs;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod user_launch;

/// The longest a test waits for a helper that writes a megabyte to stderr to exit, far above
/// what one whose stderr is drained needs.
pub(crate) const EXITS_WITHIN: Duration = Duration::from_secs(10);

/// The first line `stderr-hostile` writes, as forwarded, and its last.
pub(crate) const HOSTILE_FIRST: &str = "not utf-8: \u{fffd}\u{fffd} here";
pub(crate) const HOSTILE_LAST: &str = "after the long line";

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("eileen-supervisor-{}-{name}", std::process::id()));
        let _ignored = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ignored = std::fs::remove_dir_all(&self.0);
    }
}

fn lock_file(dir: &Path) -> File {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("block.lock"))
        .unwrap()
}

/// Holds `block.lock` so the blocking helpers stay alive until it is dropped.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn hold_block(dir: &Path) -> File {
    let file = lock_file(dir);
    file.try_lock().unwrap();
    file
}

fn helper(mode: &str, dir: &Path) -> ChildSpec {
    ChildSpec::new("test.helper", std::env::current_exe().unwrap())
        .args(["tests::helper_entry", "--exact", "--nocapture", "--quiet"])
        .envs([("EILEEN_SV_HELPER", mode.to_owned()), ("EILEEN_SV_DIR", dir.display().to_string())])
}

pub(crate) fn current_thread() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

/// Says `ready <text>` on stdout, which a supervised helper's parent reads.
fn say_ready(text: &str) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "ready {text}").unwrap();
    out.flush().unwrap();
}

/// Blocks until a supervised child writes its `ready ...` line, skipping the test harness's
/// own lines, and returns the rest of it with the reader, which the test keeps while the child
/// runs. A child that ends without one fails the test.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
async fn read_ready(
    child: &mut crate::Child,
) -> (String, tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>) {
    use tokio::io::AsyncBufReadExt as _;

    let mut lines = tokio::io::BufReader::new(child.take_stdout().unwrap()).lines();
    loop {
        let line = lines.next_line().await.unwrap().expect("the helper ended without ready");
        if let Some(rest) = line.trim_end().strip_prefix("ready") {
            return (rest.trim().to_owned(), lines);
        }
    }
}

/// Stderr a hostile tool writes: bytes that are not UTF-8, then a megabyte without a newline,
/// many times a pipe's buffer, then an ordinary line.
pub(crate) fn hostile_stderr() -> Vec<u8> {
    let mut bytes = b"not utf-8: \xff\xfe here\n".to_vec();
    bytes.extend(std::iter::repeat_n(b'x', 1024 * 1024));
    bytes.extend_from_slice(b"\nafter the long line\n");
    bytes
}

/// The text of every `child.stderr` event.
pub(crate) fn forwarded_lines(captured: &Captured) -> Vec<String> {
    captured
        .events_named(names::CHILD_STDERR)
        .iter()
        .map(|e| e.fields["pii.line"].as_str().unwrap().to_owned())
        .collect()
}

/// Awaits a stderr forwarding's handle, which ends once the pipe has closed and every line is
/// logged, within [`EXITS_WITHIN`].
async fn forwarded(forwarding: tokio::task::JoinHandle<()>) {
    timeout(EXITS_WITHIN, forwarding)
        .await
        .expect("the stderr forwarding ended once the pipe closed")
        .unwrap();
}

fn write_pids(dir: &Path, text: &str) {
    std::fs::write(dir.join("pids.tmp"), text).unwrap();
    std::fs::rename(dir.join("pids.tmp"), dir.join("pids")).unwrap();
}

#[test]
fn helper_entry() {
    let Some(mode) = std::env::var_os("EILEEN_SV_HELPER") else {
        return;
    };
    let dir = PathBuf::from(std::env::var_os("EILEEN_SV_DIR").unwrap());
    match mode.to_str().unwrap() {
        "stderr" => {
            eprintln!("eileen helper says hello");
            panic!("the helper exits with a failure on purpose");
        }
        "stderr-hostile" => {
            let mut err = std::io::stderr().lock();
            err.write_all(&hostile_stderr()).unwrap();
            err.flush().unwrap();
        }
        "block" => lock_file(&dir).lock().unwrap(),
        // A supervised child that starts a grandchild the plain way (the guard-style spawn,
        // which a supervised job refuses to let break away), says both, and waits.
        "grandparent" => {
            let grandchild = crate::spawn_detached(&helper("block", &dir)).unwrap();
            say_ready(&format!("{} {}", grandchild.pid, grandchild.broke_away));
            lock_file(&dir).lock().unwrap();
        }
        // A parent outside every kill-on-close job that starts the guard-style child, writes
        // its pid, and exits.
        "guard-parent" => {
            let guard = crate::spawn_detached(&helper("block", &dir)).unwrap();
            write_pids(&dir, &guard.pid.to_string());
        }
        name @ ("in-place" | "in-place-program") => helper_in_place(name, &dir),
        // Whether Windows may slow it down, which it asks first of all.
        "opted-out" => say_ready(&is_opted_out(std::process::id()).unwrap().to_string()),
        #[cfg(target_os = "linux")]
        name @ ("session" | "parent" | "parent-exits" | "core" | "echo" | "nice" | "ioprio"
        | "tree" | "tree-below" | "tree-unreaped" | "tree-left-in-group" | "tree-forks"
        | "tree-forks-below") => {
            linux::helper_entry(name, &dir);
        }
        // Blocks until released, then exits with 259, which is STILL_ACTIVE.
        #[cfg(windows)]
        "exit-259" => {
            lock_file(&dir).lock().unwrap();
            crate::ffi::process::exit_now(259)
        }
        // A client of the pipe its environment names, for the test of both ends' process ids.
        #[cfg(windows)]
        "pipe-client" => ipc::win::helper_client(),
        // A client of the loopback port its environment names, for the test of its owner.
        #[cfg(windows)]
        "tcp-client" => callers::win::helper_tcp_client(),
        // Commits more memory than its job allows.
        #[cfg(windows)]
        "allocate" => jobs::win::helper_allocate(),
        // The Linux pipe tests' helpers: a client, a server and client found through
        // `XDG_RUNTIME_DIR`, the folder they would use, and a server whose accepts run out of
        // descriptors.
        #[cfg(target_os = "linux")]
        name @ ("pipe-client" | "pipe-env" | "pipe-folder" | "pipe-out-of-fds") => {
            ipc::linux::helper_entry(name, &dir);
        }
        // The Linux caller checks' helpers: processes that leave their session or group, or are
        // not dumpable, a job's child with such grandchildren or an orphan, and a loopback client.
        #[cfg(target_os = "linux")]
        name @ ("peer-undumpable"
        | "peer-own-session"
        | "peer-own-group"
        | "peer-parent"
        | "peer-parent-exits"
        | "peer-orphans"
        | "peer-parent-undumpable"
        | "tcp-client-linux") => {
            callers::linux::helper_entry(name, &dir);
        }
        // The macOS pipe tests' helpers: a client, a server whose accepts run out of descriptors,
        // and both with the cache folder moved; and the caller checks', a client that runs
        // another program and a process that waits.
        #[cfg(target_os = "macos")]
        name @ ("pipe-client" | "pipe-out-of-fds" | "pipe-moved") => {
            ipc::macos::helper_entry(name, &dir);
        }
        #[cfg(target_os = "macos")]
        name @ ("peer-execs" | "peer-waits" | "tcp-client-macos") => {
            callers::macos::helper_entry(name, &dir);
        }
        // And its registry's: a job's child with descendants that leave its session or its tree,
        // and runs of Eileen that leave their marks, with what one of them starts.
        #[cfg(target_os = "macos")]
        name @ ("job-parent" | "job-leaves" | "job-orphans" | "job-execs" | "run-starts"
        | "run-session" | "run-judges" | "run-ends") => {
            jobs::macos::helper_entry(name, &dir);
        }
        // The macOS session tests' helpers: one that says its session, one with a grandchild.
        #[cfg(target_os = "macos")]
        name @ ("mac-session" | "mac-parent") => macos::helper_entry(name, &dir),
        // What asks the system to open something for the user and fails, and on a Mac a run of
        // Eileen that opens an app.
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        name @ ("fails-behind" | "opens-app") => user_launch::helper_entry(name, &dir),
        other => panic!("unknown helper {other}"),
    }
}

#[test]
fn stderr_lines_become_child_stderr_events() {
    let dir = TempDir::new("stderr");
    let ((), captured) = test_support::capture(|| {
        current_thread().block_on(async {
            let mut child = spawn(&helper("stderr", &dir.0)).unwrap();
            let forwarding = child.forward_stderr().unwrap();
            let status = timeout(EXITS_WITHIN, child.wait()).await.expect("it exited").unwrap();
            forwarded(forwarding).await;
            assert_eq!(status.code(), Some(101), "the helper's failure comes back");
        });
    });
    let lines = captured.events_named(names::CHILD_STDERR);
    assert!(
        lines.iter().any(|e| e.fields["pii.line"] == "eileen helper says hello"),
        "the line travels as pii.line, which the files reduce: {lines:?}"
    );
    assert!(lines.iter().all(|e| !e.fields.contains_key("line")), "no plain line field");
    assert_eq!(captured.events_named(names::CHILD_SPAWNED).len(), 1, "spawned");
    assert_eq!(captured.events_named(names::CHILD_EXITED).len(), 1, "exited");
}

#[test]
fn hostile_stderr_keeps_forwarding_with_lines_cut() {
    let dir = TempDir::new("stderr-hostile");
    let ((), captured) = test_support::capture(|| {
        current_thread().block_on(async {
            let mut child = spawn(&helper("stderr-hostile", &dir.0)).unwrap();
            let forwarding = child.forward_stderr().unwrap();
            let status = timeout(EXITS_WITHIN, child.wait()).await.expect("it exited").unwrap();
            forwarded(forwarding).await;
            assert!(status.success(), "every write reached the pipe: {status:?}");
        });
    });
    let lines = forwarded_lines(&captured);
    assert!(lines.iter().any(|l| l == HOSTILE_FIRST), "decoded with replacements");
    let long: Vec<&String> = lines.iter().filter(|l| l.starts_with("xxx")).collect();
    assert_eq!(long.len(), 1, "one long line");
    assert_eq!(long[0].len(), MAX_STDERR_LINE, "cut to the limit");
    assert!(lines.iter().any(|l| l == HOSTILE_LAST), "forwarding went on: {:?}", lines.last());
}

/// Checks that every line of `stderr-hostile`, the first and the last, became a
/// `child.stderr` event.
pub(crate) fn assert_hostile_lines_forwarded(captured: &Captured) {
    let lines = forwarded_lines(captured);
    assert_eq!(lines.first().map(String::as_str), Some(HOSTILE_FIRST), "spawn forwarded it");
    assert_eq!(lines.last().map(String::as_str), Some(HOSTILE_LAST), "to its end");
}

#[test]
fn a_chatty_child_exits_when_its_caller_waits() {
    let dir = TempDir::new("stderr-wait");
    let ((), captured) = test_support::capture(|| {
        current_thread().block_on(async {
            // Nobody takes or forwards its stderr: spawn does.
            let mut child = spawn(&helper("stderr-hostile", &dir.0)).unwrap();
            let status = timeout(EXITS_WITHIN, child.wait())
                .await
                .expect("the child blocked writing to a full stderr pipe")
                .unwrap();
            assert!(status.success(), "every write reached the pipe: {status:?}");
            assert!(child.take_stderr().is_none(), "spawn took the pipe for forwarding");
            forwarded(child.forward_stderr().unwrap()).await;
        });
    });
    assert_hostile_lines_forwarded(&captured);
}

#[test]
fn a_chatty_child_exits_when_its_caller_reads_stdout_first() {
    let dir = TempDir::new("stderr-stdout-first");
    let ((), captured) = test_support::capture(|| {
        current_thread().block_on(async {
            // Stdout ends only once the child has exited, so this caller reaches `wait` only
            // after a child that filled its stderr pipe was drained.
            let mut child = spawn(&helper("stderr-hostile", &dir.0)).unwrap();
            let mut stdout = child.take_stdout().unwrap();
            let mut out = Vec::new();
            timeout(EXITS_WITHIN, stdout.read_to_end(&mut out))
                .await
                .expect("the child blocked writing to a full stderr pipe, so stdout stayed open")
                .unwrap();
            let status = timeout(EXITS_WITHIN, child.wait()).await.expect("it exited").unwrap();
            assert!(status.success(), "every write reached the pipe: {status:?}");
            assert_eq!(child.id(), None, "reaped");
            forwarded(child.forward_stderr().unwrap()).await;
        });
    });
    assert_hostile_lines_forwarded(&captured);
}

#[test]
fn a_chatty_child_exits_when_its_caller_only_polls_try_wait() {
    let dir = TempDir::new("stderr-try-wait");
    let ((), captured) = test_support::capture(|| {
        current_thread().block_on(async {
            let mut child = spawn(&helper("stderr-hostile", &dir.0)).unwrap();
            let polling = async {
                loop {
                    if let Some(status) = child.try_wait().unwrap() {
                        return status;
                    }
                    // Lets the forwarding task and tokio's I/O driver run before the next poll.
                    tokio::task::yield_now().await;
                }
            };
            let status = timeout(EXITS_WITHIN, polling)
                .await
                .expect("try_wait never saw the child exit: it blocked on a full stderr pipe");
            assert!(status.success(), "every write reached the pipe: {status:?}");
            assert_eq!(child.id(), None, "reaped");
            forwarded(child.forward_stderr().unwrap()).await;
        });
    });
    assert_hostile_lines_forwarded(&captured);
}

/// Once `try_wait` has seen the exit nothing signals the child again: its id, and once its
/// group is empty the group's id, may belong to another process by then. With nothing left in
/// the group a `killpg` would fail with `ESRCH`, so an `Ok` shows none was sent.
#[cfg(unix)]
#[test]
fn killing_a_child_after_try_wait_saw_it_exit_signals_nothing() {
    let dir = TempDir::new("kill-after-reap");
    let ((), _captured) = test_support::capture(|| {
        current_thread().block_on(async {
            let mut child = spawn(&ChildSpec { piped: false, ..helper("stderr", &dir.0) }).unwrap();
            let polling = async {
                loop {
                    if let Some(status) = child.try_wait().unwrap() {
                        return status;
                    }
                    tokio::task::yield_now().await;
                }
            };
            let status = timeout(EXITS_WITHIN, polling).await.expect("the helper exits");
            assert_eq!(status.code(), Some(101), "the helper's failure comes back");
            assert_eq!(child.id(), None, "the freed id is forgotten");
            child.start_kill().expect("a reaped child is not signalled");
            assert_eq!(child.try_wait().unwrap(), Some(status), "the same status again");
            forwarded(child.forward_stderr().unwrap()).await;
        });
    });
}

#[test]
fn a_raw_stderr_pipe_nobody_took_is_forwarded_on_request() {
    let dir = TempDir::new("stderr-raw-forwarded");
    let ((), captured) = test_support::capture(|| {
        current_thread().block_on(async {
            let spec = ChildSpec { raw_stderr: true, ..helper("stderr", &dir.0) };
            let mut child = spawn(&spec).unwrap();
            let forwarding = child.forward_stderr().expect("the pipe was still here");
            assert!(child.take_stderr().is_none(), "forwarding took the pipe");
            let status = timeout(EXITS_WITHIN, child.wait()).await.expect("it exited").unwrap();
            forwarded(forwarding).await;
            assert_eq!(status.code(), Some(101), "the helper's failure comes back");
        });
    });
    let lines = forwarded_lines(&captured);
    assert!(lines.iter().any(|l| l == "eileen helper says hello"), "forwarded: {lines:?}");
}

#[test]
fn raw_stderr_hands_the_caller_every_byte() {
    let dir = TempDir::new("stderr-raw");
    let (read, captured) = test_support::capture(|| {
        current_thread().block_on(async {
            let spec = ChildSpec { raw_stderr: true, ..helper("stderr-hostile", &dir.0) };
            let mut child = spawn(&spec).unwrap();
            let mut stderr = child.take_stderr().expect("the raw pipe is the caller's");
            let mut read = Vec::new();
            timeout(EXITS_WITHIN, stderr.read_to_end(&mut read))
                .await
                .expect("the child wrote its stderr to the end")
                .unwrap();
            let status = timeout(EXITS_WITHIN, child.wait()).await.expect("it exited").unwrap();
            assert!(status.success(), "every write reached the pipe: {status:?}");
            assert!(child.forward_stderr().is_none(), "the caller has the pipe");
            read
        })
    });
    let expected = hostile_stderr();
    assert_eq!(read.len(), expected.len(), "every byte the child wrote");
    assert!(read == expected, "in order and unchanged");
    assert!(captured.events_named(names::CHILD_STDERR).is_empty(), "nothing forwarded it");
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
#[test]
fn a_quiet_child_leaves_the_blocking_pool_free() {
    let dir = TempDir::new("stderr-quiet");
    let block = hold_block(&dir.0);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        // No stdout to read, and a stderr that stays open and quiet while it waits for the lock.
        let mut child = spawn(&ChildSpec { piped: false, ..helper("block", &dir.0) }).unwrap();
        // Lets the forwarding start reading before the blocking call queues.
        tokio::task::yield_now().await;
        let ran = timeout(EXITS_WITHIN, eileen_rt::task::spawn_blocking("test.pool", || 7))
            .await
            .expect("the quiet child's stderr held the pool's only thread")
            .unwrap();
        assert_eq!(ran, 7, "the blocking call ran");
        child.start_kill().unwrap();
        timeout(EXITS_WITHIN, child.wait()).await.expect("killed").unwrap();
        forwarded(child.forward_stderr().unwrap()).await;
    });
    drop(block);
}

/// Windows slows down what works in the background, a voice ten times.
#[test]
fn a_sidecar_is_opted_out_of_being_slowed_down_before_it_starts() {
    // As the core is, which starts them.
    crate::qos::opt_out_of_ecoqos().unwrap();
    let dir = TempDir::new("opted-out");
    let others = cfg!(not(windows));
    current_thread().block_on(async {
        for (class, opted_out) in [
            (ChildClass::Sidecar, true),
            (ChildClass::Tool, others),
            (ChildClass::ClaudeSession, others),
        ] {
            let mut child = spawn(&helper("opted-out", &dir.0).class(class)).unwrap();
            let (said, _stdout) = read_ready(&mut child).await;
            assert_eq!(said, opted_out.to_string(), "{class:?}");
            timeout(EXITS_WITHIN, child.wait()).await.expect("it exited").unwrap();
        }
    });
}

/// One whose place a program takes, and that program, which says what it was given and fails.
fn helper_in_place(mode: &str, dir: &Path) {
    if mode == "in-place" {
        let program = helper("in-place-program", dir);
        let spec = ChildSpec { cwd: Some(dir.into()), env_clear: cfg!(unix), ..program };
        let ended = crate::run_in_place(&spec).unwrap();
        // Only Windows comes back, and ends as the program did.
        #[cfg(windows)]
        crate::ffi::process::exit_now(ended.code().unwrap().try_into().unwrap());
        #[cfg(not(windows))]
        panic!("it came back: {ended}");
    }
    let mut typed = String::new();
    std::io::stdin().read_line(&mut typed).unwrap();
    let here = Path::new("here").exists();
    let theirs = std::env::var_os("EILEEN_SV_THEIRS").is_some();
    say_ready(&format!("{} {here} {theirs} {typed}", std::process::id()));
    panic!("the program fails on purpose");
}

#[test]
fn a_program_run_in_place_is_the_process_to_whoever_started_that() {
    let dir = TempDir::new("in-place");
    std::fs::write(dir.0.join("here"), "").unwrap();
    current_thread().block_on(async {
        let command = helper("in-place", &dir.0).envs([("EILEEN_SV_THEIRS", "set")]);
        let mut child = spawn(&ChildSpec { raw_stderr: true, ..command }).unwrap();
        let pid = child.id().unwrap();
        child.take_stdin().unwrap().write_all(b"typed\n").await.unwrap();
        let (ready, _stdout) = read_ready(&mut child).await;
        let said: Vec<&str> = ready.split(' ').collect();
        let [program, here, theirs, typed] = said[..] else { panic!("{ready}") };
        assert_eq!(typed, "typed", "it has the input and the output");
        assert_eq!(program == pid.to_string(), cfg!(unix), "and on Unix the id");
        assert_eq!(here, "true", "it runs in the folder of its spec");
        assert_eq!(theirs == "true", cfg!(windows), "and with the environment of that");

        let mut errors = String::new();
        let mut stderr = child.take_stderr().unwrap();
        timeout(EXITS_WITHIN, stderr.read_to_string(&mut errors)).await.expect("it ends").unwrap();
        assert!(errors.contains("the program fails on purpose"), "it has the errors: {errors}");
        let status = timeout(EXITS_WITHIN, child.wait()).await.expect("it exited").unwrap();
        assert_eq!(status.code(), Some(101), "and its end is the end of whoever it replaced");
    });
}

#[test]
fn a_program_that_cannot_run_in_place_says_so() {
    let dir = TempDir::new("in-place-none");
    let none = dir.0.join("none");
    let ran = crate::run_in_place(&ChildSpec::new("test.none", &none));
    let Err(crate::SupervisorError::Spawn { program, source }) = ran else { panic!("{ran:?}") };
    assert_eq!(program, none.display().to_string(), "it names the program");
    assert_eq!(source.kind(), std::io::ErrorKind::NotFound, "and says why");
}

#[test]
fn spawning_outside_a_runtime_is_an_error() {
    let dir = TempDir::new("no-runtime");
    let spawned = spawn(&helper("stderr", &dir.0));
    assert!(
        matches!(spawned, Err(crate::SupervisorError::Spawn { .. })),
        "an error, not a panic: {spawned:?}"
    );
}

#[test]
fn forwarding_outside_a_runtime_leaves_the_pipe() {
    let dir = TempDir::new("stderr-no-runtime");
    let runtime = current_thread();
    let spec = ChildSpec { raw_stderr: true, ..helper("stderr", &dir.0) };
    let mut child = runtime.block_on(async { spawn(&spec).unwrap() });
    assert!(child.forward_stderr().is_none(), "no runtime here, so nothing forwards it");
    let read = runtime.block_on(async {
        let mut stderr = child.take_stderr().expect("the pipe stayed");
        let mut read = Vec::new();
        timeout(EXITS_WITHIN, stderr.read_to_end(&mut read)).await.expect("it ended").unwrap();
        timeout(EXITS_WITHIN, child.wait()).await.expect("it exited").unwrap();
        read
    });
    let read = String::from_utf8_lossy(&read);
    assert!(read.contains("eileen helper says hello"), "every byte reached the caller: {read}");
}

#[test]
fn a_spec_never_shows_its_environment_values_in_debug() {
    let spec = ChildSpec::new("claude.worker", "claude")
        .envs([("EILEEN_SESSION_TOKEN", "tok-canary-4f7q2zk"), ("EILEEN_JOB_ID", "job_canary")]);
    let shown = format!("{spec:?}");
    assert!(shown.contains("EILEEN_SESSION_TOKEN"), "the names are listed: {shown}");
    assert!(
        !shown.contains("tok-canary") && !shown.contains("job_canary"),
        "the values are not: {shown}"
    );
}

#[cfg(windows)]
#[test]
fn a_helper_that_exits_with_259_is_not_alive() {
    use crate::ffi::process::{alive, exit_code, open_for_wait, wait_exit};

    let dir = TempDir::new("exit-259");
    let block = hold_block(&dir.0);
    let exiting = crate::spawn_detached(&helper("exit-259", &dir.0)).unwrap();
    // Opened while it waits for the lock, so the ended process can still be read.
    let process = open_for_wait(exiting.pid).unwrap();
    assert!(alive(exiting.pid), "running while it waits for the lock");
    drop(block);
    assert!(wait_exit(&process, Duration::from_secs(30)), "it ended once released");
    assert_eq!(exit_code(&process), Some(259), "with 259, which is STILL_ACTIVE");
    assert!(!alive(exiting.pid), "an ended process is not alive, whatever its exit code");
}

#[cfg(windows)]
#[test]
fn killing_the_job_kills_the_grandchild() {
    use crate::ffi::process::{alive, open_for_wait, wait_exit};

    let dir = TempDir::new("grandchild");
    let block = hold_block(&dir.0);
    current_thread().block_on(async {
        let mut child = spawn(&helper("grandparent", &dir.0)).unwrap();
        let child_pid = child.id().unwrap();
        let (ready, stdout) = read_ready(&mut child).await;
        let said: Vec<&str> = ready.split_whitespace().collect();
        let grandchild: u32 = said[0].parse().unwrap();
        assert_eq!(said[1], "false", "a supervised job lets nothing break away");
        assert!(alive(child_pid) && alive(grandchild), "both run");
        // Opened while it runs, so its end is waited on rather than polled for.
        let grandchild_handle = open_for_wait(grandchild).unwrap();
        child.start_kill().unwrap();
        child.wait().await.unwrap();
        assert!(!alive(child_pid), "the child is gone");
        assert!(
            wait_exit(&grandchild_handle, Duration::from_secs(10)),
            "the job took the grandchild with it"
        );
        drop(stdout);
    });
    drop(block);
}

#[cfg(windows)]
#[test]
fn the_guard_spawn_outlives_its_parent() {
    use crate::ffi::process::{alive, open_for_wait, terminate, wait_exit};

    let dir = TempDir::new("guard");
    let block = hold_block(&dir.0);
    let parent = crate::spawn_detached(&helper("guard-parent", &dir.0)).unwrap();
    // A parent that has already exited cannot be opened, which is what this waits for anyway.
    if let Some(parent) = open_for_wait(parent.pid) {
        assert!(wait_exit(&parent, Duration::from_secs(30)), "the parent exited");
    }
    // The parent wrote the pid before it exited.
    let pids = std::fs::read_to_string(dir.0.join("pids")).unwrap();
    let guard: u32 = pids.trim().parse().unwrap();
    assert!(alive(guard), "the guard-style child outlived its parent");
    assert_eq!(is_opted_out(guard), Ok(true), "Windows may not slow it down");
    let guard_handle = open_for_wait(guard).unwrap();
    assert!(terminate(guard), "killed at the end of the test");
    assert!(wait_exit(&guard_handle, Duration::from_secs(10)), "gone");
    drop(block);
}
