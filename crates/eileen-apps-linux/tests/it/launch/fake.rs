//! A fake of the user's systemd manager on the private bus, for `LinuxApps::launch` of apps that
//! are not D-Bus activatable and `open_path` with them or packaged ones: `StartTransientUnit`,
//! which records the unit it is asked for and ends its start job with `JobRemoved` as a test says,
//! `GetUnit` and `UnrefUnit`, and the unit's `ExecMainPID`. It starts no program, so the main
//! process it answers is a number of its own. It runs on the `apps` tests' runtime, for the launch
//! tests (`launch`, `launch::open_with`) and for the `Apps` conformance suite's stage whose apps
//! it starts (`apps::conformance`).

use std::collections::HashMap;

use eileen_dbus_linux::testing::{PrivateBus, round_trip};
use tokio::sync::mpsc;
use zbus::message::Header;
use zbus::{OwnedObjectPath, OwnedVariant};

use crate::apps::Fakes;

/// The manager's names.
const MANAGER: &str = "org.freedesktop.systemd1";
const MANAGER_PATH: &str = "/org/freedesktop/systemd1";
const MANAGER_INTERFACE: &str = "org.freedesktop.systemd1.Manager";
/// The job the fake starts every unit with, and another job whose end it announces first.
const JOB: &str = "/org/freedesktop/systemd1/job/7";
const OTHER_JOB: &str = "/org/freedesktop/systemd1/job/6";
/// The unit the fake's `GetUnit` names, and the main process it gives the unit, a number of its
/// own, since it starts no program.
const UNIT_PATH: &str = "/org/freedesktop/systemd1/unit/app";
pub(crate) const PID: u32 = 4242;

/// How the fake ends a start job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Job {
    /// `done`, after another job's `failed`, which the launch passes over.
    Done,
    /// `failed`, after an impostor's `done` for the same job, sent to the caller alone, which the
    /// launch passes over as it does every signal not from the manager.
    Failed,
    /// Never: no `JobRemoved` comes.
    Silent,
    /// `done`, as `Done`, but `GetUnit` never answers, so the unit cannot be read.
    Unread,
}

/// What the fake was asked.
#[derive(Debug)]
pub(crate) enum Call {
    Start { name: String, mode: String, properties: HashMap<String, OwnedVariant>, aux: usize },
    GetUnit(String),
    Unref(String),
}

/// The fake manager. It sends the job's `JobRemoved` before it replies, so a launch that
/// subscribed only after its call would miss it.
struct FakeManager {
    job: Job,
    calls: mpsc::Sender<Call>,
    /// Another connection on the bus, which owns none of the manager's names.
    impostor: zbus::Connection,
}

#[zbus::interface(name = "org.freedesktop.systemd1.Manager")]
impl FakeManager {
    #[expect(
        clippy::too_many_arguments,
        reason = "the method's four D-Bus arguments, and the header and connection zbus gives"
    )]
    async fn start_transient_unit(
        &self,
        name: String,
        mode: String,
        properties: Vec<(String, OwnedVariant)>,
        aux: Vec<(String, Vec<(String, OwnedVariant)>)>,
        #[zbus(header)] header: Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
    ) -> OwnedObjectPath {
        match self.job {
            Job::Done | Job::Unread => {
                job_removed(connection, None, OTHER_JOB, "other.service", "failed").await;
                job_removed(connection, None, JOB, &name, "done").await;
            }
            Job::Failed => {
                let caller = header.sender().unwrap().to_string();
                job_removed(&self.impostor, Some(&caller), JOB, &name, "done").await;
                // The bus has passed the impostor's signal on once it answers its next call, so
                // the caller has it before the manager's.
                round_trip(&self.impostor, None).await;
                job_removed(connection, None, JOB, &name, "failed").await;
            }
            Job::Silent => {}
        }
        let properties = properties.into_iter().collect();
        self.calls.send(Call::Start { name, mode, properties, aux: aux.len() }).await.unwrap();
        OwnedObjectPath::try_from(JOB).unwrap()
    }

    async fn get_unit(&self, name: String) -> OwnedObjectPath {
        self.calls.send(Call::GetUnit(name)).await.unwrap();
        if self.job == Job::Unread {
            std::future::pending::<()>().await;
        }
        OwnedObjectPath::try_from(UNIT_PATH).unwrap()
    }

    async fn unref_unit(&self, name: String) {
        self.calls.send(Call::Unref(name)).await.unwrap();
    }
}

/// The fake unit's service.
struct FakeService {
    pid: u32,
}

#[zbus::interface(name = "org.freedesktop.systemd1.Service")]
impl FakeService {
    #[zbus(property, name = "ExecMainPID")]
    fn exec_main_pid(&self) -> u32 {
        self.pid
    }
}

/// Emits `JobRemoved` for `job` from `connection`: broadcast without a `destination`, else
/// addressed to that connection, which the bus delivers whatever its match rules say.
async fn job_removed(
    connection: &zbus::Connection,
    destination: Option<&str>,
    job: &str,
    unit: &str,
    result: &str,
) {
    let body = (7_u32, OwnedObjectPath::try_from(job).unwrap(), unit, result);
    connection
        .emit_signal(destination, MANAGER_PATH, MANAGER_INTERFACE, "JobRemoved", &body)
        .await
        .unwrap();
}

/// Serves the fake manager on `bus` from `fakes`' runtime, ending jobs as `job` says, and returns
/// what it is asked.
pub(crate) fn manager(fakes: &mut Fakes, bus: &PrivateBus, job: Job) -> mpsc::Receiver<Call> {
    let (calls, seen) = mpsc::channel(16);
    let impostor = fakes.run(bus.connect());
    let fake = FakeManager { job, calls, impostor: impostor.clone() };
    let service = fakes.run(
        zbus::connection::Builder::address(bus.address())
            .name(MANAGER)
            .serve_at(MANAGER_PATH, fake)
            .serve_at(UNIT_PATH, FakeService { pid: PID })
            .build(),
    );
    fakes.keep(service.unwrap());
    fakes.keep(impostor);
    seen
}

/// The next call the fake took. No timer: nextest's slow-timeout ends a test that waits for good.
pub(crate) async fn next(seen: &mut mpsc::Receiver<Call>) -> Call {
    seen.recv().await.expect("the fake manager is still on the bus")
}

/// A started unit's name, mode and properties.
pub(crate) struct Started {
    pub(crate) name: String,
    pub(crate) mode: String,
    pub(crate) properties: HashMap<String, OwnedVariant>,
    pub(crate) aux: usize,
}

impl Started {
    /// The start the fake took in `call`.
    pub(crate) fn of(call: Call) -> Self {
        match call {
            Call::Start { name, mode, properties, aux } => Self { name, mode, properties, aux },
            other @ (Call::GetUnit(_) | Call::Unref(_)) => panic!("not a start: {other:?}"),
        }
    }

    /// The text property `key`.
    pub(crate) fn text(&self, key: &str) -> Option<String> {
        self.properties.get(key).map(|value| String::try_from(value.try_clone().unwrap()).unwrap())
    }

    /// `ExecStart`: each command's path, arguments and whether its failure is ignored.
    pub(crate) fn exec_start(&self) -> Vec<(String, Vec<String>, bool)> {
        Vec::try_from(self.properties["ExecStart"].try_clone().unwrap()).unwrap()
    }

    /// The properties' names, sorted.
    pub(crate) fn keys(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = self.properties.keys().map(String::as_str).collect();
        keys.sort_unstable();
        keys
    }
}
