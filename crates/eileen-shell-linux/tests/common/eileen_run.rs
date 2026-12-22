//! `eileen run` with the Linux shell and the runtime's servers, started and stopped in a helper
//! process: what `run_stop` in `tests/it` and the desktop lane's `linux_session::run` share. Each
//! test binary that runs it includes this file by `#[path]`, with `core_ports.rs` beside it.
//!
//! - **The helper** is the test binary run again through `eileen_supervisor::spawn`, from an empty
//!   environment (`ChildSpec::env_clear`) holding only a home of the test's own, [`ROLE`] and
//!   the session bus's address, and the runtime folder the case names, if any. Its `#[test]` is
//!   a plain one, since `eileen_runtime::cli::run` builds the process's runtime itself. It runs
//!   `cli::run` with a data folder in that home and [`wire`], and says on stdout, after [`SAID`],
//!   the sessions' pipe once the run is wired and how the run ended.
//! - **The wiring** is the Linux arm of `eileen_cli::wiring::wire` as the amendment #457
//!   composes it at 8edb4530 (`wiring.rs`, `wire`, `platform` and `platform_components`;
//!   `wiring/servers.rs`, `parts`): `LinuxPlatform::start` first, the servers on its path probe,
//!   the shell component on its bridge with `follow_hud`, then the servers' components. Only
//!   the owner's pipe differs, a name of the test's own ([`owner_pipe`]). The core takes
//!   `CoreConfig::default()` and the stand-in ports of `core_ports.rs`, without the models',
//!   audio's and learning's components, which are other crates': this crate cannot depend on
//!   `eileen-cli`. So the copy can drift from #457; a `linux_session` test of `eileen-cli`'s
//!   own binary would not, and waits for an amendment of that crate (WP10's record).
//! - **The test** reads the pipe's name and finds both pipes' sockets in the runtime folder,
//!   then waits until a connection of the helper's is on the session bus, which only the shell's
//!   thread makes in this run, and until the helper catches SIGINT (`SigCgt` in
//!   `/proc/<pid>/status`): the run's `ctrl_c` listens from the first poll of its stop, and a
//!   SIGINT before that would end the process at once. By then the run is wired and its
//!   components started, so the test connects to each pipe and shuts its writing half: the
//!   dispatcher, finding no hello, closes the connection, which a pipe whose server is not
//!   running would leave open. Then it sends SIGINT. The run must exit 0 within the driver's
//!   bound for the components to stop and the runtime's bound for its blocking tasks
//!   ([`STOP_WITHIN`]), with both sockets and their lock files gone (the `ipc` servers remove
//!   them as they drop) and the line the helper logged as the run was wired in the core's log
//!   under the data folder. Every step before the signal is bounded by one deadline,
//!   [`START_WITHIN`] from the helper's start, so a run that never wires, connects or serves
//!   fails with its reason within the default profile's slow-timeout.

use std::env::{current_exe, var_os};
use std::fs;
use std::os::fd::AsRawFd as _;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, id};
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::config::HotkeysConfig;
use eileen_core::{CoreConfig, CorePorts};
use eileen_dbus_linux::{OwnerChange, subscribe};
use eileen_runtime::cli::{
    CliError, NoOrigins, OWNER_PIPE, Root, RunArgs, ServerParts, Wired, run, servers, sessions_pipe,
};
use eileen_runtime::driver::Limits;
use eileen_shell_linux::{LinuxPlatform, ShellConfig, component};
use eileen_supervisor::{Child, ChildSpec, spawn};
use rustix::process::{Pid, Signal, getppid, kill_process};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::net::UnixStream;
use tokio::process::ChildStdout;
use tokio::time::{Instant, timeout, timeout_at};
use zbus::MatchRule;
use zbus::fdo::DBusProxy;
use zbus::names::BusName;

/// Names the helper's role; a helper is started with it set to `run`.
pub(super) const ROLE: &str = "EILEEN_RUN_TEST_ROLE";
/// What starts each line a helper says, which the test finds among libtest's own.
const SAID: &str = "said: ";
/// The line the helper logs through the run's tracing once the run is wired.
const MARK: &str = "the run's test helper wired the run";
/// The data folder, in the helper's home.
const DATA: &str = "data";
/// How long the run may take from the helper's start to the end of every step of its start the
/// test waits for: a cold start of the test binary on a loaded runner, its wiring, the shell's
/// connection and the signal's handler. With [`STOP_WITHIN`] it stays under the default
/// profile's slow-timeout (`.config/nextest.toml`, 30 s), so a failure prints its reason.
const START_WITHIN: Duration = Duration::from_secs(15);
/// `eileen-runtime`'s `RUNTIME_STOP_WITHIN` (`src/cli/run.rs`), private there: how long the run
/// waits for blocking tasks still running once the driver has stopped.
const RUNTIME_STOP_WITHIN: Duration = Duration::from_secs(2);
/// How long the process may take beyond the run's two bounds to exit: libtest's end, on a
/// loaded runner.
const MARGIN: Duration = Duration::from_secs(5);
/// How long the run may take from SIGINT to the helper's exit.
const STOP_WITHIN: Duration =
    Limits::DEFAULT.stop_within.saturating_add(RUNTIME_STOP_WITHIN).saturating_add(MARGIN);
/// The bus's own name, interface and object.
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

/// The owner's pipe of a run the test with process `test` starts: a name of its own, so that it
/// meets neither the machine's `eileen-dispatch-owner` nor another test's.
pub(super) fn owner_pipe(test: u32) -> String {
    format!("{OWNER_PIPE}-test-{test}")
}

/// The helper's side, when [`ROLE`] is set, and nothing otherwise: runs `eileen run` with the
/// data folder in its home and [`wire`] on the core's `ports`, says how the run ended, and fails
/// when the run did.
pub(super) fn helper(ports: impl FnOnce() -> CorePorts) {
    if var_os(ROLE).is_none() {
        return;
    }
    let home = PathBuf::from(var_os("HOME").unwrap());
    let args = RunArgs { data_dir: Some(home.join(DATA)), ..RunArgs::default() };
    let ports = ports();
    let ran = run(&args, |_args, root| wire(root, ports));
    println!("{SAID}ran {ran:?}");
    assert_eq!(ran, Ok(()), "the run ended well");
}

/// The run as the Linux arm of `eileen_cli::wiring::wire` composes it, with `ports` for the
/// core's and the owner's pipe of [`owner_pipe`]: `LinuxPlatform::start` on the data folder
/// first, its error a `CliError::Wiring`; the servers with the platform's path probe and no
/// origins; the shell component on the platform's bridge with `follow_hud`, since nothing else
/// claims `Hud`, and the default configuration's mute chord; then the servers' components. The
/// platform drops here, as there, so the shell holds the bridge's last handle. Says the
/// sessions' pipe once the servers are made, and logs [`MARK`].
fn wire(root: &Root<'_>, ports: CorePorts) -> Result<Wired, CliError> {
    let platform = LinuxPlatform::start(root.data_dir).map_err(|error| {
        CliError::Wiring(format!("Linux's D-Bus bridge did not start ({error})"))
    })?;
    let test = getppid().map_or(0, |pid| pid.as_raw_nonzero().get().unsigned_abs());
    let made = servers(
        root,
        ServerParts {
            probe: platform.path_probe(),
            origins: Arc::new(NoOrigins),
            owner_pipe: owner_pipe(test),
        },
    )?;
    let shell = ShellConfig {
        follow_hud: true,
        mute_chord: HotkeysConfig::default().mute,
        ..platform.shell_config()
    };
    let mut components = vec![component(&shell)];
    components.extend(made.components);
    println!("{SAID}wired {}", sessions_pipe(root.session));
    tracing::info!("{MARK}");
    Ok(Wired { config: CoreConfig::default(), ports, components })
}

/// A folder of the test's own under the target's, the helper's home, removed when the test
/// ends short of being killed.
pub(super) struct Home(PathBuf);

impl Home {
    /// A fresh folder named for `test` and this process.
    pub(super) fn new(test: &str) -> Self {
        let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{test}-{}", id()));
        // A folder an earlier run of this process's id left could hold another run's log.
        if let Err(error) = fs::remove_dir_all(&home) {
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "{error}");
        }
        fs::create_dir_all(&home).unwrap();
        Self(home)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _gone = fs::remove_dir_all(&self.0);
    }
}

/// A helper running `eileen run`, and what it has printed that it did not say.
pub(super) struct Running {
    child: Child,
    pid: u32,
    lines: Lines<BufReader<ChildStdout>>,
    printed: Vec<String>,
    /// Its data folder.
    data: PathBuf,
    /// When every step of its start must be done: [`START_WITHIN`] after it was started.
    started_by: Instant,
}

impl Running {
    /// Starts the helper `helper` of this binary with `home` as its home and data folder's
    /// parent, `bus` as its session bus's address and `runtime_dir`, when given, as its
    /// `XDG_RUNTIME_DIR`, from an environment of nothing else.
    pub(super) fn start(helper: &str, home: &Path, bus: &str, runtime_dir: Option<&Path>) -> Self {
        let mut spec = ChildSpec::new("test.eileen_run", current_exe().unwrap())
            .args([helper, "--exact", "--nocapture"])
            .envs([
                (ROLE, Path::new("run")),
                ("HOME", home),
                ("DBUS_SESSION_BUS_ADDRESS", Path::new(bus)),
            ]);
        spec.env_clear = true;
        if let Some(dir) = runtime_dir {
            spec = spec.envs([("XDG_RUNTIME_DIR", dir)]);
        }
        let started_by = Instant::now() + START_WITHIN;
        let mut child = spawn(&spec).unwrap();
        let pid = child.id().unwrap();
        let lines = BufReader::new(child.take_stdout().unwrap()).lines();
        Self { child, pid, lines, printed: Vec::new(), data: home.join(DATA), started_by }
    }

    /// The next line the helper says, or, when its stdout ends first, what it printed.
    async fn said(&mut self) -> String {
        while let Some(line) = self.lines.next_line().await.unwrap() {
            if let Some((_, said)) = line.split_once(SAID) {
                return said.to_owned();
            }
            self.printed.push(line);
        }
        format!("nothing more, having printed {:?}", self.printed)
    }

    /// Waits until the run is wired, and answers its two pipes, the sessions' and the owner's,
    /// once their sockets and lock files are in `runtime_dir`'s `eileen` folder.
    pub(super) async fn wired(&mut self, runtime_dir: &Path) -> [String; 2] {
        let said = timeout_at(self.started_by, self.said()).await;
        let said = said.unwrap_or_else(|_| panic!("the run said nothing in {START_WITHIN:?}"));
        let Some(sessions) = said.strip_prefix("wired ") else {
            panic!("the run was not wired: {said}");
        };
        let pipes = [sessions.to_owned(), owner_pipe(id())];
        for file in files(runtime_dir, &pipes) {
            assert!(file.exists(), "the run made {} as it was wired", file.display());
        }
        pipes
    }

    /// Waits until a connection of the helper's process is on `bus`, subscribing to the bus's
    /// owner changes before it lists the connections there, so none that comes between the two
    /// goes unseen. In this run only the shell's thread connects to the session bus.
    pub(super) async fn on_bus(&self, bus: &zbus::Connection) {
        let rule = MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .sender(BUS)
            .path(BUS_PATH)
            .interface(BUS)
            .member("NameOwnerChanged")
            .build();
        let found = async {
            let mut joins = subscribe(bus, rule, "owner changes").await.unwrap();
            let proxy = DBusProxy::new(bus).await.unwrap();
            for name in proxy.list_names().await.unwrap() {
                if helpers(&proxy, name.inner(), self.pid).await {
                    return;
                }
            }
            while let Some(message) = joins.next().await {
                let Some(OwnerChange { name, new: Some(_), .. }) = OwnerChange::of(&message) else {
                    continue;
                };
                if helpers(&proxy, name.inner(), self.pid).await {
                    return;
                }
            }
            panic!("the test's connection to the bus ended");
        };
        let failed =
            || format!("no connection of the helper's {} on the bus in {START_WITHIN:?}", self.pid);
        timeout_at(self.started_by, found).await.unwrap_or_else(|_| panic!("{}", failed()));
    }

    /// Waits until the helper catches SIGINT and serves `pipes` in `runtime_dir`, sends it
    /// SIGINT, and expects the run to end well within [`STOP_WITHIN`], leaving neither of
    /// `pipes`' sockets or lock files, and its log under the data folder.
    pub(super) async fn stops_at_sigint(mut self, runtime_dir: &Path, pipes: &[String; 2]) {
        self.catching_sigint().await;
        self.serving(runtime_dir, pipes).await;
        let pid = Pid::from_raw(i32::try_from(self.pid).unwrap()).unwrap();
        kill_process(pid, Signal::INT).unwrap();
        let ended = timeout(STOP_WITHIN, self.ends()).await;
        let (status, said) =
            ended.unwrap_or_else(|_| panic!("the run did not end in {STOP_WITHIN:?} of SIGINT"));
        let printed = &self.printed;
        assert!(status.success(), "SIGINT stops the run, not the process: {status:?} {printed:?}");
        assert_eq!(said, "ran Ok(())", "the run ended well, having printed {printed:?}");
        for file in files(runtime_dir, pipes) {
            assert!(!file.exists(), "the run left {}", file.display());
        }
        let logs = self.data.join("logs");
        let mut lines = String::new();
        for file in fs::read_dir(&logs).unwrap() {
            lines.push_str(&fs::read_to_string(file.unwrap().path()).unwrap());
        }
        assert!(
            lines.contains(MARK),
            "the run's log in {} holds its line: {lines}",
            logs.display()
        );
    }

    /// Waits until `SigCgt` in the helper's `/proc/<pid>/status`, the mask of the signals it
    /// catches, holds SIGINT, as it does from the run's first poll of `ctrl_c`. Not quite from
    /// the moment it listens: tokio 1.53's `signal_with_handle` installs the handler
    /// (`signal_enable`) a few instructions before it subscribes the listener
    /// (`register_listener`), and a SIGINT broadcast between the two is lost, so the run never
    /// stops. A failure at [`STOP_WITHIN`] can be that, though very rarely; sending SIGINT again
    /// is no cure, since a second `ctrl_c` ends `until_stopped` at once and would hide a run that
    /// does not stop.
    async fn catching_sigint(&mut self) {
        let started_by = self.started_by;
        let status = PathBuf::from(format!("/proc/{}/status", self.pid));
        let bit = 1_u64 << (Signal::INT.as_raw() - 1);
        let catching = async {
            loop {
                assert_eq!(self.child.try_wait().unwrap(), None, "the run ended before SIGINT");
                if caught(&fs::read_to_string(&status).unwrap()) & bit != 0 {
                    return;
                }
                tokio::task::yield_now().await;
            }
        };
        let caught = timeout_at(started_by, catching).await;
        caught.unwrap_or_else(|_| panic!("the run did not catch SIGINT in {START_WITHIN:?}"));
    }

    /// Expects both of `pipes` in `runtime_dir` served: each one's lock file still there, and a
    /// connection to its socket that sends nothing closed by the far end, as the dispatcher
    /// closes one whose hello never comes. A server dropped unstarted has removed its files; one
    /// bound but not accepting would leave the connection open.
    async fn serving(&self, runtime_dir: &Path, pipes: &[String; 2]) {
        for file in files(runtime_dir, pipes) {
            assert!(file.exists(), "the run no longer holds {} as it runs", file.display());
        }
        // Through the folder's descriptor, as `ipc` does, since the path can be longer than a
        // socket address holds.
        let folder = fs::File::open(runtime_dir.join("eileen")).unwrap();
        for pipe in pipes {
            let socket = format!("/proc/self/fd/{}/{pipe}", folder.as_raw_fd());
            let heard = async {
                let mut conn = UnixStream::connect(&socket).await?;
                conn.shutdown().await?;
                conn.read_to_end(&mut Vec::new()).await
            };
            let heard = timeout_at(self.started_by, heard).await;
            let heard =
                heard.unwrap_or_else(|_| panic!("{pipe} was not served in {START_WITHIN:?}"));
            heard.unwrap_or_else(|error| panic!("{pipe} was not served: {error}"));
        }
    }

    /// Reads the rest of the helper's stdout, waits for it to exit, and answers how it exited
    /// and the last line it said.
    async fn ends(&mut self) -> (ExitStatus, String) {
        let said = self.said().await;
        while let Some(line) = self.lines.next_line().await.unwrap() {
            self.printed.push(line);
        }
        (self.child.wait().await.unwrap(), said)
    }
}

/// Whether the connection `name` is a process's own, `pid`'s. A connection that has left, or a
/// well-known name, is not.
async fn helpers(proxy: &DBusProxy<'_>, name: &BusName<'_>, pid: u32) -> bool {
    matches!(name, BusName::Unique(_))
        && proxy.get_connection_unix_process_id(name.clone()).await.is_ok_and(|of| of == pid)
}

/// The mask on `status`'s `SigCgt` line, or none when it has none.
fn caught(status: &str) -> u64 {
    let mask = status.lines().find_map(|line| line.strip_prefix("SigCgt:"));
    mask.and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok()).unwrap_or_default()
}

/// The socket and the lock file of each of `pipes` in `runtime_dir`'s `eileen` folder.
fn files(runtime_dir: &Path, pipes: &[String; 2]) -> Vec<PathBuf> {
    let eileen = runtime_dir.join("eileen");
    let names = pipes.iter().flat_map(|pipe| [pipe.clone(), format!("{pipe}.lock")]);
    names.map(|name| eileen.join(name)).collect()
}
