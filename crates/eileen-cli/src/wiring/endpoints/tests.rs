//! A session registers through the harness's trait with its own grounds and the run's, and each
//! refusal of the registry is the harness's own.

use std::ffi::OsString;
use std::sync::Arc;

use eileen_contracts::core_io::ShimRole;
use eileen_contracts::ids::WorkerSessionId;
use eileen_harness::{EndpointError, SessionEndpoints as _, SessionGrounds};
use eileen_runtime::paths::PathForm;
use eileen_runtime::paths::wide::RunWide;
use eileen_runtime::sessions::{OsRandom, RandomFailed, Role, Sessions, TOKEN_BYTES, TokenSource};

use super::Endpoints;

const DATA: &str = r"C:\Users\u\AppData\Local\eileen";

fn endpoints() -> (Endpoints, Sessions, RunWide) {
    let sessions = Sessions::new(4242, "eileen-dispatch-run".to_owned(), Arc::new(OsRandom));
    let wide = RunWide::read(|name| match name {
        "USERPROFILE" => Some(OsString::from(r"C:\Users\u")),
        "APPDATA" => Some(OsString::from(r"C:\Users\u\AppData\Roaming")),
        "LOCALAPPDATA" => Some(OsString::from(r"C:\Users\u\AppData\Local")),
        _ => None,
    });
    (Endpoints::new(sessions.clone(), DATA.to_owned(), wide.clone()), sessions, wide)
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
    let sessions = Sessions::new(4242, "eileen-dispatch-run".to_owned(), Arc::new(NoRandom));
    let endpoints = Endpoints::new(sessions.clone(), DATA.to_owned(), RunWide::default());
    let worker = WorkerSessionId::from_parts(1_790_000_000_000, 4);
    let opened = endpoints.open(worker, ShimRole::Worker(worker), &grounds());
    assert_eq!(opened, Err(EndpointError::Random));
    assert!(sessions.is_empty(), "nothing held");
}
