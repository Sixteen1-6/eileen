//! How the stub's script reaches each process that plays it, and what the harness is given.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use eileen_contracts::config::RoutingConfig;
use eileen_contracts::core_io::ShimRole;
use eileen_contracts::ids::WorkerSessionId;
use eileen_harness::models::PROBE_FOLDER;
use eileen_harness::{Doing, EndpointError, SessionEndpoints as _, SessionGrounds};
use eileen_runtime::cli::NoProbe;
use eileen_runtime::paths::wide::RunWide;
use eileen_runtime::sessions::{OsRandom, Sessions};
use eileen_supervisor::ipc::Jobs;
use eileen_trace::names;
use eileen_trace::test_support::capture;

use super::super::tests::{Folder, SCRIPT};
use super::{HARNESS, SCRIPT_VAR, Scripted, Stub};
use crate::wiring::endpoints::{Endpoints, Registry};
use crate::wiring::harness;

fn stub(folder: &Folder) -> Stub {
    Stub::prepare(&folder.file("script.ndjson"), &folder.data(), || Ok(folder.file("eileen")))
        .unwrap()
}

/// Where the model probe's process looks for its script.
fn probe_copy(folder: &Folder) -> PathBuf {
    folder.data().join("run").join(PROBE_FOLDER).join("cwd").join("stub.ndjson")
}

#[test]
fn the_model_probe_finds_its_script_before_the_run_starts() {
    let folder = Folder::new("probe");
    let stub = stub(&folder);
    stub.place(PROBE_FOLDER).unwrap();
    assert_eq!(fs::read_to_string(probe_copy(&folder)).unwrap(), SCRIPT);
    let shown = format!("{stub:?}");
    assert!(!shown.contains("eileen-routes-"), "no path in its debug form: {shown}");
}

#[test]
fn a_session_opened_gets_the_script_of_the_start_in_its_own_scratch_folder_only() {
    let folder = Folder::new("session");
    let sessions = Sessions::new(0, "eileen-dispatch-test".to_owned(), Arc::new(OsRandom));
    let data = folder.data().to_string_lossy().into_owned();
    let registry = Registry { sessions: sessions.clone(), probe: Arc::new(NoProbe) };
    let endpoints = Endpoints::new(registry, data, RunWide::default());
    let scripted = Scripted { endpoints, stub: stub(&folder) };
    fs::write(folder.file("script.ndjson"), "changed since").unwrap();

    let repository = folder.file("repository");
    fs::create_dir_all(&repository).unwrap();
    let grounds =
        SessionGrounds { cwd: repository.display().to_string(), ..SessionGrounds::default() };
    let session = WorkerSessionId::from_parts(1_790_000_000_000, 1);
    scripted.open(session, ShimRole::Worker(session), &grounds).unwrap();
    let scratch = |of: WorkerSessionId| folder.data().join("run").join(of.to_string());
    let copy = scratch(session).join("cwd").join("stub.ndjson");
    assert_eq!(fs::read_to_string(copy).unwrap(), SCRIPT, "as it was at the start");
    assert!(fs::read_dir(repository).unwrap().next().is_none(), "never in a repository");

    let other = WorkerSessionId::from_parts(1_790_000_000_000, 2);
    let refused = scripted.open(other, ShimRole::Session, &grounds);
    assert_eq!(refused, Err(EndpointError::Role), "the registry's own refusal");
    assert!(!scratch(other).exists(), "a refused session gets no script");
    scripted.close(session);
    assert!(sessions.is_empty(), "the registry closed it");
}

#[test]
fn a_session_whose_script_cannot_be_written_still_opens_and_the_log_says_so() {
    let folder = Folder::new("unwritten");
    let sessions = Sessions::new(0, "eileen-dispatch-test".to_owned(), Arc::new(OsRandom));
    let data = folder.data().to_string_lossy().into_owned();
    let registry = Registry { sessions, probe: Arc::new(NoProbe) };
    let endpoints = Endpoints::new(registry, data, RunWide::default());
    let scripted = Scripted { endpoints, stub: stub(&folder) };
    let session = WorkerSessionId::from_parts(1_790_000_000_000, 1);
    fs::create_dir_all(folder.data()).unwrap();
    fs::write(folder.data().join("run"), "in the way").unwrap();
    let grounds = SessionGrounds::default();
    let (opened, log) = capture(|| scripted.open(session, ShimRole::Brain, &grounds));
    assert!(opened.is_ok(), "the stub itself says it has no script");
    let logged = log.events_named(names::TEST_ROUTE);
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0].fields["flag"], HARNESS);
    assert!(logged[0].fields.contains_key("error"));
}

#[test]
fn the_harness_starts_the_stub_in_place_of_claude_only_when_the_run_has_one() {
    let folder = Folder::new("config");
    let stub = stub(&folder);
    let config = |stub: Option<&Stub>| {
        // Left in the user's environment by a test, it is no route by itself.
        let vars = [("PATH", ""), (SCRIPT_VAR, "left-behind.ndjson")]
            .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        let (routing, jobs, doing) = (RoutingConfig::default(), Jobs::new(), Doing::default());
        harness::config(folder.data(), vars, &routing, &jobs, &doing, stub)
    };
    let scripted = config(Some(&stub));
    assert_eq!(scripted.claude_exe, folder.stub());
    assert_eq!(scripted.search, None, "no search finds the installed CLI in its place");
    assert_eq!(scripted.claude_version, None, "so no model id of the stub's is kept");
    let last = scripted.host.vars.iter().rfind(|(name, _)| name == SCRIPT_VAR);
    let copy = probe_copy(&folder).display().to_string();
    assert_eq!(last.map(|(_, value)| value), Some(&copy), "the last one a worker is given");
    let real = config(None);
    assert!(real.claude_exe.as_os_str().is_empty(), "no claude on an empty PATH");
    assert!(real.search.is_some(), "one installed later is found");
}
