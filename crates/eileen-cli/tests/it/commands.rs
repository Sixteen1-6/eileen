//! Every command form of BUILD.md section 3.5 parses, every one not built yet reaches a crate
//! that says so, and `eileen run` wires every component.

use std::path::Path;
use std::sync::Arc;

use clap::Parser as _;
use eileen_cli::{Cli, run, wiring};
use eileen_contracts::ids::SessionId;
use eileen_core::{CoreConfig, LocalTime};
use eileen_runtime::cli::{CliError, Root, RunArgs};
use eileen_stdx::clock::{Clock, SystemClock};
use eileen_supervisor::ipc::Jobs;
use eileen_trace::Redactor;

/// One invocation of every form section 3.5 lists, flags included.
const COMMANDS: &[&[&str]] = &[
    &["run", "--data-dir", "d", "--audio-source", "wav:in.wav", "--audio-sink", "capture:out.wav"],
    &["run", "--stub-harness", "s.ndjson", "--replay-models", "models", "--muted", "--no-hud"],
    &["run", "--console", "--test-harness"],
    &["run", "--muted"],
    &["run", "--replay-models", "models"],
    &["say", "what time is it"],
    &["bench", "brain", "--backend", "claude"],
    &["status"],
    &["jobs"],
    &["jobs", "list"],
    &["jobs", "tail", "job_1"],
    &["jobs", "cancel", "job_1"],
    &["about"],
    &["setup"],
    &["doctor"],
    &["doctor", "audio"],
    &["doctor", "resolve"],
    &["doctor", "resolve", "--route", "mcp"],
    &["doctor", "resolve", "--route", "bridge"],
    &["doctor", "desktop"],
    &["doctor", "machine", "--bench"],
    &["config"],
    &["config", "explain"],
    &["config", "edit"],
    &["config", "undo"],
    &["config", "profiles"],
    &["config", "export"],
    &["config", "import"],
    &["skills"],
    &["skills", "list"],
    &["skills", "show"],
    &["skills", "history"],
    &["skills", "rollback"],
    &["skills", "forget"],
    &["skills", "distill"],
    &["skills", "distill", "--job", "job_1", "--wait"],
    &["facts", "list"],
    &["facts", "forget"],
    &["apps", "proposals"],
    &["apps", "add-mcp", "resolve", "io.example/resolve"],
    &["notes"],
    &["notes", "list"],
    &["notes", "show"],
    &["notes", "forget"],
    &["notes", "keep"],
    &["notes", "drop"],
    &["voice", "list"],
    &["voice", "learn"],
    &["voice", "use", "nova", "--engine", "chatterbox-turbo"],
    &["voice", "delete"],
    &["voice", "render", "hello", "--voice", "nova", "--out", "hello.wav"],
    &["voice", "check-mark", "hello.wav"],
    &["scenario"],
    &["scenario", "save"],
    &["scenario", "list"],
    &["scenario", "show", "core/example"],
    &["scenario", "share", "core/example"],
    &["scenario", "submit", "core/example"],
    &["scenario", "run", "core/example"],
    &["scenario", "replay", "core/example"],
    &["scenario", "bless", "core/example"],
    &["scenario", "stale", "core/example", "--issue", "https://example.com/1", "--days", "7"],
    &["scenario", "check"],
    &["test", "--fleet", "--once", "--filter", "core", "--mode", "recorded"],
    &["test", "--fleet", "--nightly", "--mode", "live"],
    &["test", "--fleet", "--arm-tonight"],
    &["test", "--fleet", "--submit", "--push"],
    &["test", "--fleet", "--submit", "--file", "results.jsonl"],
    &["trace", "turn_1"],
    &["trace", "last"],
    &["logs"],
    &["incident"],
    &["incident", "list"],
    &["incident", "capture"],
    &["incident", "pack"],
    &["record", "start"],
    &["record", "stop"],
    &["record", "list"],
    &["record", "trim"],
    &["replay", "rec_1"],
    &["replay", "rec_1", "--level", "core", "--mode", "strict"],
    &["replay", "rec_1", "--mode", "scenario"],
    &["debug", "stats"],
    &["debug", "tasks"],
    &["debug", "dump"],
    &["claude"],
    &["claude", "install"],
    &["claude", "uninstall"],
    &["claude", "update-window"],
    &["mcp-probe"],
    &["bench"],
];

/// The forms whose command is built. They are parsed here and not run: `eileen run` runs until
/// Ctrl+C, `eileen doctor claude` starts the installed claude CLI, `eileen doctor machine`
/// reads this PC's machine-wide files, and the crate that implements each one tests it.
const BUILT: &[&[&str]] = &[
    &["run"],
    &["run", "--data-dir", "d", "--no-hud"],
    &["doctor", "claude"],
    &["doctor", "machine"],
    &["incident", "show"],
    &["incident", "show", "last"],
];

#[test]
fn every_built_command_parses() {
    for args in BUILT {
        let line = args.join(" ");
        let parsed = Cli::try_parse_from(std::iter::once("eileen").chain(args.iter().copied()));
        assert!(parsed.is_ok(), "`eileen {line}` does not parse: {:?}", parsed.err());
    }
    assert!(Cli::try_parse_from(["eileen", "incident", "show", "../other"]).is_err());
}

#[test]
fn every_command_of_section_3_5_says_not_built_yet() {
    for args in COMMANDS {
        let line = args.join(" ");
        let cli = Cli::try_parse_from(std::iter::once("eileen").chain(args.iter().copied()))
            .unwrap_or_else(|error| panic!("`eileen {line}` does not parse: {error}"));
        let Err(error) = run(cli) else { panic!("`eileen {line}` should not be built yet") };
        let message = error.to_string();
        assert!(message.contains("is not built yet"), "`eileen {line}` said: {message}");
    }
}

#[test]
fn an_unknown_command_is_refused() {
    assert!(Cli::try_parse_from(["eileen", "dance"]).is_err(), "no such command");
}

#[tokio::test]
async fn eileen_run_wires_the_core_the_components_and_the_servers() {
    let redactor = Arc::new(Redactor::new());
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let jobs = Jobs::new();
    let root = Root {
        data_dir: Path::new("data"),
        session: SessionId::from_parts(0, 1),
        redactor: &redactor,
        clock: &clock,
        jobs: &jobs,
    };
    let args = RunArgs::default();
    let wired = match wiring::wire(&args, &root) {
        Ok(wired) => wired,
        // This OS has no pipes for Eileen, or a running Eileen holds the owner's pipe: the
        // runtime's own tests make the servers with a pipe of their own.
        Err(CliError::Wiring(why))
            if !cfg!(any(windows, target_os = "linux")) || why.starts_with("the owner's") =>
        {
            return;
        }
        Err(error) => panic!("{error}"),
    };
    let names: Vec<&str> = wired.components.iter().map(|component| component.name()).collect();
    let mut expected: Vec<&str> =
        wiring::components(&args).iter().map(|component| component.name()).collect();
    expected.extend(["loopback", "dispatcher"]);
    assert_eq!(names, expected, "the components, then the servers");
    if cfg!(not(windows)) {
        assert_eq!(wired.config.local_time, LocalTime::default(), "UTC until WP10's zone reader");
    }
    assert_eq!(
        wired.config.config,
        CoreConfig::default().config,
        "the defaults until settings load"
    );
}

#[test]
fn eileen_run_wires_every_component() {
    let names = |args: &RunArgs| -> Vec<&'static str> {
        wiring::components(args).iter().map(|component| component.name()).collect()
    };
    let mut expected = vec!["harness", "audio", "learn"];
    if cfg!(windows) {
        expected.push("shell");
    }
    assert_eq!(names(&RunArgs::default()), expected, "the components of a normal run");

    let replay = RunArgs { replay_models: Some("models".into()), ..RunArgs::default() };
    expected[0] = "responder";
    assert_eq!(names(&replay), expected, "the responder stands in for the harness");
}

#[test]
fn the_fleet_run_times_exclude_each_other() {
    for flags in
        [["--once", "--nightly"], ["--once", "--arm-tonight"], ["--nightly", "--arm-tonight"]]
    {
        let parsed = Cli::try_parse_from(["eileen", "test", "--fleet", flags[0], flags[1]]);
        assert!(parsed.is_err(), "{flags:?} together are refused");
    }
}

#[test]
fn the_users_words_stay_out_of_debug() {
    let voice = Cli::try_parse_from([
        "eileen",
        "voice",
        "render",
        "my private words",
        "--voice",
        "nova",
        "--out",
        "f.wav",
    ])
    .unwrap();
    assert!(!format!("{voice:?}").contains("private"), "voice render text: {voice:?}");
    let say = Cli::try_parse_from(["eileen", "say", "my private words"]).unwrap();
    assert!(!format!("{say:?}").contains("private"), "say text: {say:?}");
}
