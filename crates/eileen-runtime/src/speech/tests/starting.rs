//! A start that fails, and the secret of one that works.

use std::sync::Arc;

use eileen_contracts::connectors::SidecarCmd;
use eileen_rt::channel;
use eileen_supervisor::ipc::Jobs;
use eileen_trace::{EventRecord, Redactor, test_support::capture};

use super::{Heard, Options, SPEECH, Stand, nz, rig, run};
use crate::pipes::Image;
use crate::pipes::fakes::Door;
use crate::sessions::OsRandom;
use crate::speech::{Limits, OsLaunch, Setup};

#[test]
fn a_missing_executable_stops_nothing_and_is_said_once() {
    let mut runtime = tokio::runtime::Builder::new_current_thread();
    let runtime = runtime.enable_all().start_paused(true).build().unwrap();
    let ((), log) = capture(|| {
        runtime.block_on(async {
            let (door, from_door) = channel::bounded("test.speech", nz(1));
            let launch = OsLaunch {
                program: std::env::temp_dir().join("eileen-not-installed").join("eileen-speech"),
                args: Vec::new(),
                pipe: "eileen-speech-test".to_owned(),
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
