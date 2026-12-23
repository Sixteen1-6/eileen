//! Exercise the same ring dump an incident captures, including fields recorded after open.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::PathBuf;

use eileen_contracts::ids::{IncidentId, TurnId};
use eileen_trace::{Console, ProcessKind, TraceConfig, names};
use serde_json::json;

use super::{
    CliError, MANIFEST, MAX_MANIFEST_BYTES, data_dir, data_dirs, manifest_trigger, summary,
};

const ID: IncidentId = IncidentId::from_parts(1, 1);

fn manifest(id: IncidentId, trigger: &str) -> String {
    format!(
        r#"id = "{id}"
trigger = "{trigger}"
note = "private note"
at = 0
session = "sess_00000000000000000000000000"
turns = []
jobs = []
eileen_version = "0.1.0"
recorded_at_commit = "3108de0"
build_profile = "debug"
os = "test"
cpu_load_pct = 0
free_ram_mb = 0
processes = []
contains_personal = true
contains_audio = false
redactions = 0
dumps = []
"#
    )
}

/// A case's label, its environment by name and value, and the data folder it gives off Windows
/// and on Windows, `None` for [`CliError::NoDataDir`] (BUILD.md 2.15).
type Case = (
    &'static str,
    &'static [(&'static str, &'static str)],
    Option<&'static str>,
    Option<&'static str>,
);

const CASES: &[Case] = &[
    (
        "EILEEN_DATA_DIR comes first",
        &[
            ("EILEEN_DATA_DIR", "test"),
            ("LOCALAPPDATA", "local"),
            ("XDG_DATA_HOME", "/data"),
            ("XDG_STATE_HOME", "/state"),
            ("HOME", "/home/sam"),
        ],
        Some("test"),
        Some("test"),
    ),
    (
        "an empty EILEEN_DATA_DIR counts as unset",
        &[("EILEEN_DATA_DIR", ""), ("LOCALAPPDATA", "local"), ("XDG_DATA_HOME", "/data")],
        Some("/data/eileen"),
        Some("local/eileen"),
    ),
    (
        "an absolute XDG_DATA_HOME before HOME, and never the state folder",
        &[("XDG_DATA_HOME", "/data"), ("XDG_STATE_HOME", "/state"), ("HOME", "/home/sam")],
        Some("/data/eileen"),
        None,
    ),
    (
        "a relative XDG_DATA_HOME is ignored",
        &[("XDG_DATA_HOME", "data"), ("HOME", "/home/sam")],
        Some("/home/sam/.local/share/eileen"),
        None,
    ),
    (
        "an empty XDG_DATA_HOME is ignored",
        &[("XDG_DATA_HOME", ""), ("HOME", "/home/sam")],
        Some("/home/sam/.local/share/eileen"),
        None,
    ),
    (
        "XDG_STATE_HOME is not the data folder",
        &[("XDG_STATE_HOME", "/state"), ("HOME", "/home/sam")],
        Some("/home/sam/.local/share/eileen"),
        None,
    ),
    (
        "LOCALAPPDATA is read on Windows only",
        &[("LOCALAPPDATA", "local"), ("HOME", "/home/sam")],
        Some("/home/sam/.local/share/eileen"),
        Some("local/eileen"),
    ),
    ("LOCALAPPDATA alone", &[("LOCALAPPDATA", "local")], None, Some("local/eileen")),
    ("no HOME", &[("XDG_DATA_HOME", "data"), ("XDG_STATE_HOME", "/state")], None, None),
    ("a relative HOME", &[("HOME", "home")], None, None),
    ("nothing set", &[], None, None),
];

#[test]
fn the_data_folder_follows_section_2_15_on_each_os() {
    let wrong: Vec<_> = CASES
        .iter()
        .filter_map(|&(case, vars, off_windows, on_windows)| {
            let expected = if cfg!(windows) { on_windows } else { off_windows };
            let expected = expected.map(PathBuf::from).ok_or(CliError::NoDataDir);
            let found = data_dir(|key| {
                vars.iter().find(|(name, _)| *name == key).map(|(_, value)| OsString::from(value))
            });
            (found != expected).then(|| format!("{case}: {found:?}, not {expected:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn every_folder_a_set_variable_gives_counts_the_one_in_use_first() {
    let (_, vars, ..) = CASES[0];
    let all =
        |key| vars.iter().find(|(name, _)| *name == key).map(|(_, value)| OsString::from(value));
    // `eileen run` keeps a stub out of each, since another terminal can lack the variable.
    let known: &[&str] = if cfg!(windows) {
        &["test", "local/eileen"]
    } else {
        &["test", "/data/eileen", "/home/sam/.local/share/eileen"]
    };
    assert!(data_dirs(all).eq(known.iter().map(PathBuf::from)));
}

#[test]
fn a_ring_dump_shows_turns_and_faults_without_personal_text() {
    let mut config = TraceConfig::new(None);
    config.console = Console::Never;
    let (subscriber, guard) = eileen_trace::build(ProcessKind::Core, &config).unwrap();
    let id = TurnId::from_parts(10, 7);
    tracing::subscriber::with_default(subscriber, || {
        let turn = tracing::info_span!(names::TURN, turn_id = %id, outcome = tracing::field::Empty);
        let _entered = turn.enter();
        tracing::info_span!(names::ROUTER_DECIDE, route = "brain").in_scope(|| {});
        turn.record("outcome", "answered");
        tracing::error!(name: names::TASK_PANICKED, task = "test", "pii.message" = "private words");
        tracing::warn!("pii.transcript" = "more private words");
        tracing::info_span!(names::SUPERVISOR_RESTART, child = "speech").in_scope(|| {});
        tracing::info_span!(names::RUNTIME_STALLED, late_ms = 730).in_scope(|| {});
        tracing::info_span!(names::INCIDENT_CAPTURE, incident_id = %ID, trigger = "watchdog_trip")
            .in_scope(|| {});
    });
    let events = guard.ring().dump(guard.redactor());
    assert!(
        String::from_utf8_lossy(&events).contains("private words"),
        "the canary reached the ring"
    );
    let report = summary(events.as_slice(), 64 * 1024).unwrap();
    assert!(!report.contains("watchdog_trip"), "the manifest supplies the trigger");
    for field in ["Turns 1", "Errors 1", "Restarts 1", "Stalls 1", "730 ms"] {
        assert!(report.contains(field), "{field} missing from {report}");
    }
    let row = report.lines().find(|line| line.contains(&id.to_string())).unwrap();
    assert!(row.contains("brain") && row.contains("answered"), "{row}");
    assert!(!report.contains("private"), "{report}");
}

#[test]
fn routes_use_process_local_parents_and_the_report_fits_one_screen() {
    let mut lines = String::new();
    for n in 1..=30 {
        let turn = TurnId::from_parts(n, 0);
        let open = json!({"t":"open", "process":"eileen", "id":n, "name":names::TURN,
                          "at_us":n, "fields":{"turn_id":turn}});
        writeln!(lines, "{open}").unwrap();
    }
    lines.push_str(
        r#"{"t":"open","id":31,"process":"eileen","parent":30,"name":"router.decide","fields":{"route":"fast_path"}}
{"t":"open","id":31,"process":"other","parent":30,"name":"router.decide","fields":{"route":"brain"}}
{"t":"record","id":30,"process":"eileen","fields":{"outcome":"private\n\u001b[2J"}}
{"t":"event","process":"other","level":"ERROR","fields":{"message":"private error"}}
{"t":"open","id":32,"name":"incident.capture","fields":{"incident_id":"inc_00000000000000000000000000","trigger":"panic"}}
broken
"#,
    );
    let report = summary(lines.as_bytes(), 64 * 1024).unwrap();
    assert!(report.contains("Turns 30") && report.contains("Errors 1"), "{report}");
    assert!(report.contains("Skipped 1") && report.lines().count() < 24, "{report}");
    let last = TurnId::from_parts(30, 0).to_string();
    assert!(
        report.lines().any(|line| line.contains(&last) && line.contains("fast_path")),
        "{report}"
    );
    assert!(!report.contains(&TurnId::from_parts(1, 0).to_string()), "{report}");
    assert!(!report.contains("brain") && !report.contains("panic"), "{report}");
    assert!(!report.contains("private") && !report.contains('\u{1b}'), "{report}");
}

#[test]
fn replay_and_worker_are_safe_routes_and_outcomes() {
    for (route, shown) in [("replay", "replay"), ("worker", "worker"), ("private\n\u{1b}", "-")] {
        let turn = TurnId::from_parts(10, 7);
        let open = json!({"t":"open", "process":"eileen", "id":1, "name":names::TURN,
                          "fields":{"turn_id":turn}});
        let router = json!({"t":"open", "process":"eileen", "id":2, "parent":1,
                            "name":names::ROUTER_DECIDE, "fields":{"route":route}});
        let record = json!({"t":"record", "process":"eileen", "id":1, "fields":{"outcome":route}});
        let events = format!("{open}\n{router}\n{record}");
        let report = summary(events.as_bytes(), 4096).unwrap();
        let row = report.lines().last().unwrap();
        assert_eq!(
            row.split_whitespace().collect::<Vec<_>>(),
            [turn.to_string().as_str(), shown, shown]
        );
    }
}

#[test]
fn invalid_utf8_only_loses_the_damaged_lines() {
    let events = b"{\"t\":\"event\",\"level\":\"ERROR\"}\r\n\
                   {\"t\":\"event\",\"level\":\"ERROR\",\"text\":\"\xff\"}\n\
                   broken\n{\"t\":\"event\",\"level\":\"ERROR\"}\n\
                   {\"t\":\"event\",\"text\":\"\xe2\x82";
    let report = summary(events.as_slice(), 4096).unwrap();
    assert!(report.contains("Errors 2"), "{report}");
    assert!(report.contains("Skipped 3 unreadable lines."), "{report}");
    assert_eq!(summary(b"\xff".as_slice(), 1), Err(CliError::NoDiagnostics));
}

#[test]
fn an_oversized_or_unreadable_dump_never_reports_a_clean_run() {
    let data = br#"{"t":"event","level":"ERROR"}"#;
    let size = u64::try_from(data.len()).unwrap();
    assert!(summary(data.as_slice(), size).is_ok(), "at the limit");
    assert_eq!(summary(data.as_slice(), size - 1), Err(CliError::IncidentTooLarge(super::EVENTS)));
    let lines = "\n".repeat(super::MAX_LINES + 1);
    assert_eq!(
        summary(lines.as_bytes(), super::MAX_BYTES),
        Err(CliError::IncidentTooLarge(super::EVENTS))
    );
    assert_eq!(summary([].as_slice(), size), Err(CliError::NoDiagnostics));
    assert_eq!(summary("broken".as_bytes(), size), Err(CliError::NoDiagnostics));
}

#[test]
fn only_trigger_names_the_contract_knows_leave_the_manifest() {
    for trigger in [
        "user_report",
        "explain",
        "panic",
        "crash",
        "watchdog_trip",
        "supervisor_kill",
        "soft_assertion",
    ] {
        let text = manifest(ID, trigger);
        assert_eq!(manifest_trigger(ID, text.as_bytes()), Ok(Some(trigger.to_owned())));
    }
    // Only `IncidentTrigger`'s names are shown. Other text, the note's included, stays out.
    for unknown in ["private note", "Panic", "panic\\n\\u001b[2J", ""] {
        let text = manifest(ID, unknown);
        assert_eq!(manifest_trigger(ID, text.as_bytes()), Ok(None), "{unknown:?}");
    }
}

#[test]
fn a_manifest_for_another_incident_or_past_the_limit_is_refused() {
    let other = manifest(IncidentId::from_parts(2, 2), "crash");
    assert_eq!(manifest_trigger(ID, other.as_bytes()), Err(CliError::InvalidManifest));
    assert_eq!(manifest_trigger(ID, "note = 'private".as_bytes()), Err(CliError::InvalidManifest));
    let mut padded = manifest(ID, "crash");
    let fill = usize::try_from(MAX_MANIFEST_BYTES).unwrap() - padded.len();
    padded.push_str(&" ".repeat(fill));
    assert_eq!(manifest_trigger(ID, padded.as_bytes()), Ok(Some("crash".to_owned())));
    padded.push(' ');
    assert_eq!(manifest_trigger(ID, padded.as_bytes()), Err(CliError::IncidentTooLarge(MANIFEST)));
}
