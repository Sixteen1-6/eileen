//! Where Eileen's sockets are found in the session (`eileen-supervisor`'s `ipc` on Linux). A
//! client whose environment lacks `XDG_RUNTIME_DIR`, as a brain's shim or the speech process can,
//! looks in `/run/user/<euid>`, the runtime folder logind made for the session's user. So it
//! reaches a core that serves there, and misses one that serves from a runtime folder elsewhere,
//! as the lane's own `$XDG_RUNTIME_DIR` is (`.github/linux-desktop/session.sh` points it at a fresh
//! folder) and as `/mnt/wslg/runtime-dir` is under WSL, until it is given the core's variable.
//!
//! - The server and the clients are this test binary run again through `eileen_supervisor::spawn`,
//!   an environment variable naming the role, each from an empty environment
//!   (`ChildSpec::env_clear`) with only what the case gives it, since a test may not unset a
//!   variable of its own process. Each helper says what it saw on a line of its stdout and the
//!   test judges it: the server's pid the client read, and the client's pid the server read.
//! - Every wait is for something the test caused, with no timer of its own, as in the other
//!   session tests: the profile's slow-timeout ends one that never ends, and the helpers die with
//!   the test (the supervisor's parent-death signal).
//! - A guard removes what a server leaves in a runtime folder's `eileen` folder, however the test
//!   ends short of being killed (the slow-timeout's signal runs no `Drop`), and that folder too
//!   when the test made it. Each test skips, saying why, where `/run/user/<euid>` is missing or is
//!   not the user's own with mode 0700, as under WSL without systemd, unless logind made a session
//!   here, as it did for the lane's: there it fails. The second test also skips where
//!   `XDG_RUNTIME_DIR` names no other folder, as on a GNOME desktop, but fails so in the lane.

use std::env::{current_exe, var, var_os};
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::id;

use eileen_supervisor::ipc::{PipeConn, PipeServer};
use eileen_supervisor::{Child, ChildSpec, spawn};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader, Lines};
use tokio::process::ChildStdout;

/// Names the role a helper plays: `serve` or `connect`.
const ROLE: &str = "EILEEN_RUNTIME_DIR_TEST_ROLE";
/// Names the pipe a helper serves or connects to.
const PIPE: &str = "EILEEN_RUNTIME_DIR_TEST_PIPE";
/// The test a helper runs.
const HELPER: &str = "linux_session::runtime_dir::helper";
/// What starts each line a helper says, which the test finds among libtest's own.
const SAID: &str = "said: ";

#[tokio::test]
async fn a_client_without_xdg_runtime_dir_reaches_a_server_in_run_user() {
    let Some(run_user) = run_user() else { return };
    let name = pipe_name("reach");
    let _leftovers = Leftovers::new(&run_user, &name);
    let mut server = Helper::start("serve", &name, Some(&run_user));
    assert_eq!(server.said().await, "bound", "a server in {}", run_user.display());

    let mut client = Helper::start("connect", &name, None);
    let reached = format!("connected to {} and heard hello back", server.pid);
    assert_eq!(client.said().await, reached, "a client with no XDG_RUNTIME_DIR at all");
    assert_eq!(server.said().await, format!("served {}", client.pid));
    client.ends().await;
    server.ends().await;
}

#[tokio::test]
async fn a_client_without_the_variable_misses_a_server_in_another_runtime_folder() {
    let Some(run_user) = run_user() else { return };
    let Some(own) = elsewhere(&run_user) else { return };
    let name = pipe_name("miss");
    // In both folders, for a server that binds in the wrong one.
    let _leftovers = [Leftovers::new(&own, &name), Leftovers::new(&run_user, &name)];
    let mut server = Helper::start("serve", &name, Some(&own));
    assert_eq!(server.said().await, "bound", "a server in {}", own.display());

    let mut missed = Helper::start("connect", &name, None);
    let refused = format!("refused NoServer {{ name: {name:?} }}");
    assert_eq!(missed.said().await, refused, "a client with no XDG_RUNTIME_DIR at all");
    missed.ends().await;

    // The same client, given the server's variable, as a core gives it to the clients it starts.
    let mut given = Helper::start("connect", &name, Some(&own));
    let reached = format!("connected to {} and heard hello back", server.pid);
    assert_eq!(given.said().await, reached, "a client given XDG_RUNTIME_DIR={}", own.display());
    assert_eq!(server.said().await, format!("served {}", given.pid));
    given.ends().await;
    server.ends().await;
}

/// A helper's side: nothing unless a test started this binary as one.
#[tokio::test]
async fn helper() {
    let Some(role) = var_os(ROLE) else { return };
    let name = var(PIPE).unwrap();
    let said = match role.to_str() {
        Some("serve") => serve(&name).await,
        Some("connect") => connect(&name).await,
        other => panic!("no role {other:?}"),
    };
    match said {
        Ok(said) | Err(said) => println!("{SAID}{said}"),
    }
}

/// The server's side: binds the pipe in the runtime folder its environment names and says so,
/// accepts one client, answers its line with the line and "back", and says which process the
/// client was.
async fn serve(name: &str) -> Result<String, String> {
    let mut server = PipeServer::bind(name).map_err(|error| format!("bind failed: {error:?}"))?;
    println!("{SAID}bound");
    let conn = server.accept().await.map_err(|error| format!("accept failed: {error:?}"))?;
    let client = conn.client_pid().map_err(|error| format!("no client pid: {error:?}"))?;
    let mut conn = BufReader::new(conn);
    let mut line = String::new();
    conn.read_line(&mut line).await.map_err(|error| format!("read failed: {error}"))?;
    let answer = format!("{} back\n", line.trim_end());
    let wrote = conn.get_mut().write_all(answer.as_bytes()).await;
    wrote.map_err(|error| format!("write failed: {error}"))?;
    Ok(format!("served {client}"))
}

/// The client's side: connects to the pipe in the folder its environment gives, says hello, and
/// says which process served it and what it answered, or why the connect was refused.
async fn connect(name: &str) -> Result<String, String> {
    let conn = PipeConn::connect(name).map_err(|error| format!("refused {error:?}"))?;
    let server = conn.server_pid().map_err(|error| format!("no server pid: {error:?}"))?;
    let mut conn = BufReader::new(conn);
    let wrote = conn.get_mut().write_all(b"hello\n").await;
    wrote.map_err(|error| format!("write failed: {error}"))?;
    let mut answer = String::new();
    conn.read_line(&mut answer).await.map_err(|error| format!("read failed: {error}"))?;
    Ok(format!("connected to {server} and heard {}", answer.trim_end()))
}

/// A pipe name of this test's own.
fn pipe_name(what: &str) -> String {
    format!("runtime-dir-test-{}-{what}", id())
}

/// `/run/user/<euid>`, where a client with no `XDG_RUNTIME_DIR` looks, or `None`, saying why,
/// where it is missing or is not the user's own folder with mode 0700. logind makes it for the
/// user of each session it registers, so in one (`XDG_SESSION_ID` set) its lack fails the test.
pub(super) fn run_user() -> Option<PathBuf> {
    let euid = rustix::process::geteuid().as_raw();
    let folder = PathBuf::from(format!("/run/user/{euid}"));
    let lack = match fs::symlink_metadata(&folder) {
        Err(error) => format!("{} is missing ({error})", folder.display()),
        Ok(found) if found.is_dir() && found.uid() == euid && found.mode() & 0o7777 == 0o700 => {
            return Some(folder);
        }
        Ok(found) => format!(
            "{} is not the user's own folder with mode 0700 (owner {}, mode {:o})",
            folder.display(),
            found.uid(),
            found.mode() & 0o7777,
        ),
    };
    let session = var_os("XDG_SESSION_ID");
    assert!(session.is_none(), "logind registered session {session:?} here, yet {lack}");
    println!("skipped: {lack}, and logind registered no session here");
    None
}

/// This process's own runtime folder, when `XDG_RUNTIME_DIR` names one other than `run_user`,
/// as the lane's does, or `None`, saying why. In the lane (`EILEEN_SESSION_STEP` set, which only
/// `session.sh` sets) the variable names a folder of the lane's own, so a skip there fails the
/// test. `XDG_SESSION_ID` alone would not tell: a GNOME desktop has it too, with this folder.
fn elsewhere(run_user: &Path) -> Option<PathBuf> {
    let own = var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|dir| dir.is_absolute());
    let file = |dir: &Path| fs::metadata(dir).map(|found| (found.dev(), found.ino())).ok();
    let lack = match own {
        None => format!(
            "XDG_RUNTIME_DIR is not an absolute path, so this process's folder is {} too",
            run_user.display()
        ),
        Some(own) if file(&own).is_some() && file(&own) == file(run_user) => {
            format!("XDG_RUNTIME_DIR is {}, the folder a client without it takes", own.display())
        }
        Some(own) => return Some(own),
    };
    let lane = var_os("EILEEN_SESSION_STEP");
    assert!(lane.is_none(), "session.sh's step {lane:?} gives a folder of its own, yet {lack}");
    println!("skipped: {lack}");
    None
}

/// A run of this binary as a helper, and what it has printed that it did not say.
struct Helper {
    child: Child,
    pid: u32,
    lines: Lines<BufReader<ChildStdout>>,
    printed: Vec<String>,
}

impl Helper {
    /// Starts a helper in `role` for the pipe `name`, from an empty environment, with
    /// `XDG_RUNTIME_DIR` set to `runtime_dir` when one is given.
    fn start(role: &str, name: &str, runtime_dir: Option<&Path>) -> Self {
        let mut spec = ChildSpec::new("test.runtime_dir", current_exe().unwrap())
            .args([HELPER, "--exact", "--nocapture"])
            .envs([(ROLE, role), (PIPE, name)]);
        spec.env_clear = true;
        if let Some(dir) = runtime_dir {
            spec = spec.envs([("XDG_RUNTIME_DIR", dir)]);
        }
        let mut child = spawn(&spec).unwrap();
        let pid = child.id().unwrap();
        let lines = BufReader::new(child.take_stdout().unwrap()).lines();
        Self { child, pid, lines, printed: Vec::new() }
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

    /// Reads the rest of the helper's stdout and expects it to exit with its test passed.
    async fn ends(mut self) {
        while let Some(line) = self.lines.next_line().await.unwrap() {
            self.printed.push(line);
        }
        let status = self.child.wait().await.unwrap();
        assert!(status.success(), "the helper ended with {status:?}: {:?}", self.printed);
    }
}

/// Removes, however the test ends short of being killed, what a server of the pipe `name` leaves
/// in a runtime folder's `eileen` folder, its socket and lock file, and that folder too when the
/// test made it and nothing else is in it. A server removes both as it ends, but not one the test
/// kills. A run the slow-timeout kills can leave them. Make it before the server, so that it drops
/// after.
pub(super) struct Leftovers {
    eileen: PathBuf,
    name: String,
    made: bool,
}

impl Leftovers {
    pub(super) fn new(runtime_dir: &Path, name: &str) -> Self {
        let eileen = runtime_dir.join("eileen");
        let made = fs::symlink_metadata(&eileen).is_err();
        Self { eileen, name: name.to_owned(), made }
    }
}

impl Drop for Leftovers {
    fn drop(&mut self) {
        let _gone = fs::remove_file(self.eileen.join(&self.name));
        let _gone = fs::remove_file(self.eileen.join(format!("{}.lock", self.name)));
        if self.made {
            // Fails, and leaves it, when anything else is in it.
            let _gone = fs::remove_dir(&self.eileen);
        }
    }
}
