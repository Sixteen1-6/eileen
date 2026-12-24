//! A run's session file: written once the run can be reached, for the user alone, and removed at
//! its end unless it is another run's by then. On Linux there is none yet, and on Windows only the
//! run with the owner's pipe's one name has one. No test takes that name, which a developer's own
//! Eileen may have, so the tests that write a file start past that rule (`make_allowed`).

use std::env::temp_dir;
use std::fs;
use std::future::{Future, pending};
use std::path::PathBuf;
use std::pin::Pin;
use std::process::id;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eileen_contracts::harness::SessionToken;
use eileen_contracts::ids::SessionId;
#[cfg(any(windows, target_os = "macos"))]
use eileen_contracts::tools::{SESSION_FILE_FORMAT, SessionFile};
use eileen_supervisor::ipc::IpcError;
use eileen_trace::Redactor;

use super::parts;
use crate::cli::CliError;
#[cfg(any(windows, target_os = "macos"))]
use crate::cli::run::Root;
#[cfg(any(windows, target_os = "linux"))]
use crate::cli::run::servers::make;
use crate::cli::run::servers::session_file::{Announced, OtherRuns, allowed};
#[cfg(any(windows, target_os = "macos"))]
use crate::cli::run::servers::{Made, make_allowed};
use crate::cli::run::servers::{OWNER_PIPE, ServerParts};
use crate::cli::run::tests::with_root;
use crate::pipes::{Incoming, Listener};

/// A run with a folder and an owner's pipe of the test's own, both removed at the end.
struct Run {
    folder: PathBuf,
    owner_pipe: String,
}

impl Run {
    fn new(test: &str) -> Self {
        let folder = temp_dir().join(format!("e-session-file-{}-{test}", id()));
        let _left_by_a_crash = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self { folder, owner_pipe: format!("eileen-test-{test}-{}", id()) }
    }

    fn file(&self) -> PathBuf {
        self.folder.join("session.json")
    }

    fn parts(&self) -> ServerParts {
        ServerParts { session_file: Some(self.file()), ..parts(&self.owner_pipe) }
    }

    /// Makes the servers of the run whose session is number `n`.
    #[cfg(any(windows, target_os = "macos"))]
    fn starts(&self, n: u8) -> Result<Made, CliError> {
        with_root(session(n), |root| make_allowed(root, self.parts()))
    }
}

fn session(n: u8) -> SessionId {
    SessionId::from_parts(1_790_000_000_000 + u64::from(id()), u128::from(n))
}

impl Drop for Run {
    fn drop(&mut self) {
        let _best_effort = fs::remove_dir_all(&self.folder);
    }
}

/// The mode bits of `run`'s file, which say who may open it.
#[cfg(target_os = "macos")]
fn may_open(run: &Run) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    fs::metadata(run.file()).unwrap().permissions().mode()
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn the_file_says_where_a_run_is_reached_and_goes_with_it() {
    use eileen_supervisor::ipc::PipeConn;

    let run = Run::new("names");
    fs::write(run.file(), "what a crash left, for anybody to read").unwrap();
    let start = |root: &Root<'_>| (make_allowed(root, run.parts()), Arc::clone(root.redactor));
    let (made, log) = with_root(session(1), start);
    let made = made.unwrap();
    let said = SessionFile::read(&fs::read(run.file()).unwrap()).unwrap();
    assert_eq!((said.format, said.pid), (SESSION_FILE_FORMAT, id()));
    assert_eq!(said.pipe, run.owner_pipe);
    let token = said.token.expose();
    assert!(!log.redact(token).contains(token), "the run's log never shows it");
    let _conn = PipeConn::connect(&said.pipe).expect("it can be reached already");
    #[cfg(target_os = "macos")]
    assert_eq!(may_open(&run) & 0o777, 0o600, "only the user can open it");
    drop(made);
    assert!(!run.file().exists(), "the run is over");
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn a_run_that_cannot_have_the_owner_s_pipe_leaves_the_file_of_the_one_that_has_it() {
    let run = Run::new("second");
    let _first = run.starts(1).unwrap();
    let said = fs::read(run.file()).unwrap();
    let Err(CliError::Wiring(why)) = run.starts(2) else { panic!("the first run has the pipe") };
    assert!(why.starts_with("the owner's dispatcher pipe"), "{why}");
    assert_eq!(fs::read(run.file()).unwrap(), said);
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn a_file_that_is_another_run_s_by_the_end_stays() {
    let run = Run::new("later");
    let made = run.starts(1).unwrap();
    let mut later = SessionFile::read(&fs::read(run.file()).unwrap()).unwrap();
    later.token = SessionToken::new("the-token-of-a-later-run".to_owned());
    let later = serde_json::to_vec(&later).unwrap();
    fs::write(run.file(), &later).unwrap();
    drop(made);
    assert_eq!(fs::read(run.file()).unwrap(), later);
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn a_run_that_cannot_write_its_file_does_not_start() {
    let run = Run::new("no-folder");
    fs::create_dir_all(run.file()).unwrap();
    let a_folder_at_the_path = run.starts(1);
    fs::remove_dir_all(&run.folder).unwrap();
    for made in [a_folder_at_the_path, run.starts(1)] {
        let Err(CliError::Wiring(why)) = made else { panic!("it has no file") };
        assert!(why.starts_with("the session file: "), "{why}");
    }
}

/// On Linux no run may have one yet, and on Windows none with an owner's pipe of its own.
#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn a_run_beside_another_is_refused_a_file_and_told_why() {
    let run = Run::new("beside");
    let made = with_root(session(1), |root| make(root, run.parts()));
    let Err(CliError::Wiring(why)) = made else { panic!("a path is refused") };
    assert!(why.starts_with("the session file: on this OS"), "{why}");
    assert!(!run.file().exists());
}

#[test]
fn a_file_is_allowed_only_where_what_another_run_started_is_kept_out() {
    let of_its_own = "eileen-dispatch-another";
    for (others, owner_pipe, may) in [
        (OtherRuns::Refused, OWNER_PIPE, true),
        (OtherRuns::Refused, of_its_own, true),
        (OtherRuns::KeptOutByTheName, OWNER_PIPE, true),
        (OtherRuns::KeptOutByTheName, of_its_own, false),
        (OtherRuns::LetIn, OWNER_PIPE, false),
        (OtherRuns::LetIn, of_its_own, false),
    ] {
        let allowed = allowed(owner_pipe, others);
        assert_eq!(allowed.is_ok(), may, "{others:?} as {owner_pipe}: {allowed:?}");
    }
}

/// A pipe that sees, as its name becomes free, whether the file still says that it is served.
struct Name {
    file: PathBuf,
    named_to_the_end: Arc<AtomicBool>,
}

impl Listener for Name {
    fn accept(&mut self) -> Pin<Box<dyn Future<Output = Result<Incoming, IpcError>> + Send + '_>> {
        Box::pin(pending())
    }
}

impl Drop for Name {
    fn drop(&mut self) {
        self.named_to_the_end.store(self.file.exists(), Ordering::Relaxed);
    }
}

const TOKEN: &str = "the-token-of-this-run";

/// `run`'s owner's pipe with its file, and whether the file outlived it once it is dropped.
fn announced(run: &Run, redactor: &Arc<Redactor>) -> (Announced<Name>, Arc<AtomicBool>) {
    let named_to_the_end = Arc::new(AtomicBool::new(true));
    let name = Name { file: run.file(), named_to_the_end: Arc::clone(&named_to_the_end) };
    let token = SessionToken::new(TOKEN.to_owned());
    let pipe = run.owner_pipe.clone();
    (Announced::new(name, pipe, token, run.file(), redactor).unwrap(), named_to_the_end)
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
#[test]
fn the_file_is_gone_before_the_pipe_s_name_is_free_and_its_token_is_never_logged() {
    let (run, redactor) = (Run::new("order"), Arc::new(Redactor::new()));
    let (door, named_to_the_end) = announced(&run, &redactor);
    assert!(run.file().exists());
    let line = format!("a worker read {TOKEN}");
    assert!(!redactor.redact(&line).contains(TOKEN), "while it is served");
    drop(door);
    assert!(!run.file().exists());
    assert!(!named_to_the_end.load(Ordering::Relaxed), "the next run could have written it");
}

/// Opening a named pipe waits for its other end, and a file of this length would need more memory
/// than there is; neither may keep a run from ending. Both systems keep such a file without room
/// for it on the disk.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn nothing_in_the_file_s_place_holds_the_end() {
    use std::time::Duration;

    use eileen_supervisor::{ChildSpec, spawn};
    use tokio::time::timeout;

    const HANG: Duration = Duration::from_secs(20);

    let run = Run::new("place");
    for instead in ["a named pipe", "a file without an end"] {
        let (door, _) = announced(&run, &Arc::new(Redactor::new()));
        fs::remove_file(run.file()).unwrap();
        if instead == "a named pipe" {
            let mkfifo = ChildSpec::new("test.mkfifo", "/usr/bin/mkfifo").args([run.file()]);
            let mut mkfifo = spawn(&mkfifo).unwrap();
            assert!(timeout(HANG, mkfifo.wait()).await.unwrap().unwrap().success());
        } else {
            fs::File::create(run.file()).unwrap().set_len(1 << 43).unwrap();
        }
        let ended = eileen_rt::task::spawn_blocking("test.end", move || drop(door));
        timeout(HANG, ended).await.unwrap_or_else(|_| panic!("{instead} holds it")).unwrap();
        assert!(run.file().exists(), "{instead} is not this run's");
        fs::remove_file(run.file()).unwrap();
    }
}
