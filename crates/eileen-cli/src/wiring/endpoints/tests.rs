//! A session registers through the harness's trait with its own grounds and the run's, and each
//! refusal of the registry is the harness's own.

use std::ffi::OsString;
use std::sync::Arc;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::ids::WorkerSessionId;
use eileen_harness::{EndpointError, SessionEndpoints as _, SessionGrounds};
use eileen_platform::{FakePathProbe, FinalPath};
use eileen_runtime::paths::wide::RunWide;
use eileen_runtime::paths::{PathForm, PathProbe};
use eileen_runtime::sessions::{OsRandom, RandomFailed, Role, Sessions, TOKEN_BYTES, TokenSource};

use super::{Endpoints, Registry};

const DATA: &str = r"C:\Users\u\AppData\Local\eileen";

/// The final path a probe reads: `existing`, all of it there.
fn whole(existing: &str) -> FinalPath {
    FinalPath { existing: existing.to_owned(), missing: Vec::new() }
}

fn registry(random: Arc<dyn TokenSource>, probe: Arc<dyn PathProbe>) -> Registry {
    let sessions = Sessions::new(4242, "eileen-dispatch-run".to_owned(), random);
    Registry { sessions, probe }
}

fn endpoints() -> (Endpoints, Sessions, RunWide) {
    let probe = FakePathProbe::default();
    // Windows' folders register as written, whatever they lead to.
    probe.set_final_path(r"D:\work\job", Ok(whole(r"E:\job")));
    let registry = registry(Arc::new(OsRandom), Arc::new(probe));
    let sessions = registry.sessions.clone();
    let wide = RunWide::read(PathForm::Windows, |name| match name {
        "USERPROFILE" => Some(OsString::from(r"C:\Users\u")),
        "APPDATA" => Some(OsString::from(r"C:\Users\u\AppData\Roaming")),
        "LOCALAPPDATA" => Some(OsString::from(r"C:\Users\u\AppData\Local")),
        _ => None,
    });
    (Endpoints::new(registry, DATA.to_owned(), wide.clone()), sessions, wide)
}

fn grounds() -> SessionGrounds {
    SessionGrounds {
        cwd: format!(r"{DATA}\run\ws1\cwd"),
        env: vec![
            ("Path".to_owned(), r"C:\Windows".to_owned()),
            ("EILEEN_ROLE".to_owned(), "worker".to_owned()),
        ],
        job_folders: vec![r"D:\work\job".to_owned(), format!(r"{DATA}\run\ws1\cwd")],
        job_temp: vec![r"C:\Users\u\AppData\Local\Temp\job".to_owned()],
        git_dirs: vec![r"D:\work\job\.git".to_owned()],
        snapshot: Some(format!(r"{DATA}\run\ws1\plugin")),
    }
}

#[test]
fn a_session_registers_with_its_own_grounds_and_the_runs_folders() {
    let (endpoints, sessions, wide) = endpoints();
    let worker = WorkerSessionId::from_parts(1_790_000_000_000, 1);
    let (hook, shim) = endpoints.open(worker, ShimRole::Worker(worker), &grounds()).unwrap();
    assert_eq!(hook.port, 4242, "the run's loopback port");
    assert_eq!(shim.pipe, "eileen-dispatch-run", "the run's dispatcher pipe");

    let (role, placed) = sessions.hook_session(worker, hook.token.expose()).unwrap();
    assert_eq!(role, Role::Worker);
    assert_eq!(placed.cwd, grounds().cwd);
    let names: Vec<&str> = placed.env.keys().map(String::as_str).collect();
    assert_eq!(names, ["EILEEN_ROLE", "PATH"], "names in ASCII upper case");
    assert_eq!(placed.form, PathForm::Windows);
    let scope = &placed.scope;
    assert_eq!(scope.data_dirs, [DATA]);
    assert_eq!(scope.job_folders, grounds().job_folders);
    assert_eq!(scope.job_temp, grounds().job_temp);
    assert_eq!(scope.git_dirs, grounds().git_dirs);
    assert_eq!(scope.snapshot, grounds().snapshot);
    assert_eq!(scope.credentials, wide.credentials);
    assert_eq!(scope.browser_profiles, wide.browser_profiles);
    assert_eq!(scope.toolchains, wide.toolchains);
    assert!(!scope.credentials.is_empty() && scope.problem(PathForm::Windows).is_none());
}

#[test]
fn a_linux_session_keeps_its_variables_case_and_registers_its_folders_final_paths() {
    let probe = FakePathProbe::new(PathForm::Linux);
    probe.set_final_path("/home/u/job", Ok(whole("/var/home/u/job")));
    probe.set_final_path("/home/u/job/.git", Ok(whole("/srv/job.git")));
    let registry = registry(Arc::new(OsRandom), Arc::new(probe));
    let sessions = registry.sessions.clone();
    let wide = RunWide::read(PathForm::Linux, |name| {
        (name == "HOME").then(|| OsString::from("/var/home/u"))
    });
    let data = "/var/home/u/.local/share/eileen";
    let own = format!("{data}/run/ws1/cwd");
    let endpoints = Endpoints::new(registry, data.to_owned(), wide.clone());
    let pairs = [("http_proxy", "a"), ("HTTP_PROXY", "b"), ("Path", "c")];
    let env: Vec<_> =
        pairs.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
    let grounds = SessionGrounds {
        cwd: own.clone(),
        env: env.clone(),
        job_folders: vec![own.clone(), "/home/u/job".to_owned()],
        job_temp: Vec::new(),
        git_dirs: vec!["/home/u/job/.git".to_owned()],
        snapshot: Some(format!("{data}/run/ws1/plugin")),
    };
    let worker = WorkerSessionId::from_parts(1_790_000_000_000, 5);
    let (hook, _) = endpoints.open(worker, ShimRole::Worker(worker), &grounds).unwrap();

    let (_, placed) = sessions.hook_session(worker, hook.token.expose()).unwrap();
    assert_eq!((placed.form, &placed.cwd), (PathForm::Linux, &own));
    assert_eq!(placed.env, env.into_iter().collect(), "every name in its own case");
    let scope = &placed.scope;
    assert_eq!(scope.job_folders, [own, "/var/home/u/job".to_owned()], "a job behind a link");
    assert_eq!(scope.git_dirs, ["/srv/job.git"]);
    assert_eq!(scope.snapshot, grounds.snapshot, "Eileen's own folder, as it was made");
    assert_eq!(scope.data_dirs, [data]);
    assert_eq!(scope.credentials, wide.credentials);
    assert!(!scope.credentials.is_empty() && scope.problem(PathForm::Linux).is_none());
}

#[test]
fn the_registrys_refusals_are_the_harnesss_and_a_closed_session_opens_again() {
    let (endpoints, sessions, _) = endpoints();
    let worker = WorkerSessionId::from_parts(1_790_000_000_000, 2);
    let other = WorkerSessionId::from_parts(1_790_000_000_000, 3);
    assert_eq!(endpoints.open(worker, ShimRole::Session, &grounds()), Err(EndpointError::Role));
    assert_eq!(
        endpoints.open(worker, ShimRole::Worker(other), &grounds()),
        Err(EndpointError::Role)
    );
    assert!(sessions.is_empty(), "a refused open holds nothing");

    endpoints.open(worker, ShimRole::Worker(worker), &grounds()).unwrap();
    assert!(!endpoints.let_through(worker, "call_1"), "nobody asked the guard about it");
    let again = endpoints.open(worker, ShimRole::Brain, &grounds());
    assert_eq!(again, Err(EndpointError::AlreadyOpen));
    endpoints.close(worker);
    assert!(sessions.is_empty(), "closed");
    endpoints.open(worker, ShimRole::Brain, &grounds()).unwrap();
    assert_eq!(sessions.len(), 1, "the id opens again once closed");
}

/// A generator that never gives a byte.
struct NoRandom;

impl TokenSource for NoRandom {
    fn fill(&self, _: &mut [u8; TOKEN_BYTES]) -> Result<(), RandomFailed> {
        Err(RandomFailed)
    }
}

#[test]
fn a_failed_random_generator_is_the_harnesss_random_refusal() {
    let registry = registry(Arc::new(NoRandom), Arc::new(FakePathProbe::default()));
    let sessions = registry.sessions.clone();
    let endpoints = Endpoints::new(registry, DATA.to_owned(), RunWide::default());
    let worker = WorkerSessionId::from_parts(1_790_000_000_000, 4);
    let opened = endpoints.open(worker, ShimRole::Worker(worker), &grounds());
    assert_eq!(opened, Err(EndpointError::Random));
    assert!(sessions.is_empty(), "nothing held");
}
