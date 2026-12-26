//! A start that fails, the secret of one that works, and the folder it is told.

use std::env::{current_exe, temp_dir, var, var_os};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use eileen_contracts::connectors::SidecarCmd;
use eileen_contracts::harness::SessionToken;
use eileen_rt::channel;
use eileen_supervisor::ipc::Jobs;
use eileen_supervisor::{ChildSpec, spawn};
use eileen_trace::{EventRecord, Redactor, test_support::capture};
use tokio::time::timeout;

use super::{Heard, Options, SPEECH, Stand, nz, rig, run};
use crate::pipes::Image;
use crate::pipes::fakes::Door;
use crate::sessions::OsRandom;
use crate::speech::{Launch as _, Limits, OsLaunch, Setup};

#[test]
fn a_missing_executable_stops_nothing_and_is_said_once() {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = runtime.enable_all().start_paused(true).build().unwrap();
    let ((), log) = capture(|| {
        runtime.block_on(async {
            let (door, from_door) = channel::bounded("test.speech", nz(1));
            let launch = OsLaunch {
                program: temp_dir().join("eileen-not-installed").join("eileen-speech"),
                args: Vec::new(),
                pipe: "eileen-speech-test".to_owned(),
                data_dir: "data".into(),
                jobs: Jobs::new(),
            };
            let setup = Setup {
                image: Image::new(SPEECH.to_owned()),
                launch: Arc::new(launch),
                random: Arc::new(OsRandom),
                redactor: Arc::new(Redactor::new()),
                limits: Limits::default(),
            };
            let stand = Arc::<Stand>::default();
            let mut rig = run(Box::new(Door(from_door)), setup, 64, stand, door);
            for cmd in [SidecarCmd::Start, SidecarCmd::Restart, SidecarCmd::Restart] {
                rig.tell(cmd).await;
                assert_eq!(rig.heard().await, Heard::Exited(None), "the core hears each time");
            }
            rig.stop().await;
        });
    });
    let warned: Vec<&EventRecord> = log.events.iter().filter(|e| e.level == "WARN").collect();
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(!format!("{:?}", log.events).contains("eileen-not-installed"), "no path in the log");
}

#[tokio::test(start_paused = true)]
async fn a_process_s_token_is_a_secret_of_the_log_for_as_long_as_it_lives() {
    let redactor = Arc::new(Redactor::new());
    let mut rig = rig(Options { redactor: Arc::clone(&redactor), ..Options::default() });
    let process = rig.started(SidecarCmd::Start).await;
    let said = format!("started with {}", process.token.expose());
    assert!(!redactor.redact(&said).contains(process.token.expose()));
    process.end.send_replace(Some(0));
    assert_eq!(rig.heard().await, Heard::Exited(Some(0)));
    assert_eq!(redactor.literal_count(), 0, "a dead process's token opens nothing");
    rig.stop().await;
}

/// The file the process below writes in its data folder.
const FOUND: &str = "found";

/// How glibc is to give memory back, which the speech process is told on Linux alone.
const HEAP: [&str; 2] = ["MALLOC_MMAP_THRESHOLD_", "MALLOC_TRIM_THRESHOLD_"];

/// The speech process of the next tests: writes which of [`HEAP`] it has where it looks for its
/// models.
#[test]
fn speech_process_in_its_data_folder() {
    if var_os("EILEEN_SPEECH_TOKEN").is_none() {
        return;
    }
    let folder = var_os("EILEEN_DATA_DIR").expect("it is told no data folder");
    let heap = HEAP.map(|name| var(name).unwrap_or_else(|_| "none".to_owned()));
    fs::write(Path::new(&folder).join(FOUND), heap.join(" ")).unwrap();
}

/// Starts the process above with `data_dir`, and waits for its end.
async fn run_in(data_dir: &Path) -> Option<i32> {
    let child = "speech::tests::starting::speech_process_in_its_data_folder";
    let launch = OsLaunch {
        program: current_exe().unwrap(),
        args: [child, "--exact", "--nocapture", "--"].map(Into::into).to_vec(),
        pipe: "eileen-speech-test".to_owned(),
        data_dir: data_dir.to_owned(),
        jobs: Jobs::new(),
    };
    let mut process = launch.launch(&SessionToken::new("a-secret".to_owned())).unwrap();
    // A guard against a hang, never a measurement.
    timeout(Duration::from_secs(20), process.wait()).await.expect("a hang").unwrap()
}

#[tokio::test]
async fn the_speech_process_is_given_the_data_folder_of_its_run() {
    let data_dir = temp_dir().join(format!("eileen-speech-data-{}", std::process::id()));
    fs::create_dir_all(&data_dir).unwrap();
    let ended = run_in(&data_dir).await;
    let found = fs::read_to_string(data_dir.join(FOUND));
    fs::remove_dir_all(&data_dir).unwrap();
    assert_eq!(ended, Some(0));
    let heap = if cfg!(target_os = "linux") { "1048576 67108864" } else { "none none" };
    assert_eq!(found.expect("not whatever folder this process has"), heap);
}

/// The variable that names the data folder for the process of the next test.
const PERSON: &str = "EILEEN_TEST_OF_THE_PERSON_S_HEAP";

/// The Eileen of the next test: starts the speech process from the environment it is given.
#[tokio::test]
async fn eileen_with_a_heap_setting_of_the_person_s() {
    let Some(data_dir) = var_os(PERSON) else { return };
    assert_eq!(run_in(Path::new(&data_dir)).await, Some(0));
}

#[tokio::test]
async fn a_heap_setting_of_the_person_s_own_is_kept() {
    let data_dir = temp_dir().join(format!("eileen-speech-heap-{}", std::process::id()));
    fs::create_dir_all(&data_dir).unwrap();
    let test = "speech::tests::starting::eileen_with_a_heap_setting_of_the_person_s";
    let mut spec = ChildSpec::new("eileen", current_exe().unwrap())
        .args([test, "--exact"])
        .envs([(PERSON, data_dir.as_os_str()), (HEAP[0], "2097152".as_ref())]);
    spec.piped = false;
    let mut eileen = spawn(&spec).unwrap();
    // A guard against a hang, never a measurement.
    let ended = timeout(Duration::from_secs(30), eileen.wait()).await.expect("a hang").unwrap();
    let found = fs::read_to_string(data_dir.join(FOUND));
    fs::remove_dir_all(&data_dir).unwrap();
    assert!(ended.success(), "{ended:?}");
    let other = if cfg!(target_os = "linux") { "67108864" } else { "none" };
    assert_eq!(found.unwrap(), format!("2097152 {other}"));
}
