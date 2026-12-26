//! Every command form of BUILD.md section 3.5 parses, every one not built yet reaches a crate
//! that says so, and `eileen run` wires every component.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use std::sync::Arc;

use clap::Parser as _;
use eileen_cli::wiring::sound::Sound;
use eileen_cli::wiring::speech::Speech;
use eileen_cli::{Cli, run, wiring};
use eileen_contracts::config::{BackendChoice, RoutingConfig};
use eileen_contracts::core_io::EffectFamily;
use eileen_contracts::ids::SessionId;
use eileen_contracts::jobs::Route;
#[cfg(target_os = "linux")]
use eileen_core::LocalOffset;
use eileen_core::{CoreConfig, LocalTime, MuteKey};
use eileen_harness::{BrainModel, BrainSetup, Doing};
use eileen_runtime::cli::{OWNER_PIPE, Root, RunArgs};
use eileen_runtime::dispatch::catalogue::core_tools;
use eileen_runtime::sessions::{OsRandom, Sessions};
use eileen_stdx::clock::{Clock, SystemClock};
use eileen_supervisor::ipc::Jobs;
use eileen_trace::Redactor;

use crate::support;

/// Whether `eileen doctor audio` is built here: on a Mac it is (`wiring::sound::check`).
const AUDIO_CHECK: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

/// One invocation of every form section 3.5 lists, flags included.
const COMMANDS: &[&[&str]] = &[
    &["run", "--console", "--test-harness", "--audio-sink", "capture:never-made.wav"],
    &["run", "--replay-models", "models", "--muted", "--no-hud", "--audio-sink", "capture:x.wav"],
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
/// reads this PC's machine-wide files, `eileen voice` gives its place to `eileen-speech`
/// (`process::a_voice_command_is_the_speech_process_s`), and the crate that implements each one tests it.
const BUILT: &[&[&str]] = &[
    &["run"],
    &["run", "--data-dir", "d", "--no-hud"],
    &["run", "--muted", "--console"],
    &["run", "--audio-source", "wav:in.wav", "--audio-sink", "capture:out.wav"],
    &["run", "--data-dir", "d", "--audio-source", "wav:in.wav", "--stub-speech", "said.txt"],
    &["run", "--data-dir", "d", "--stub-harness", "script.ndjson"],
    &["doctor", "claude"],
    &["doctor", "machine"],
    &["incident", "show"],
    &["incident", "show", "last"],
    &["mesh", "serve"],
    &["mesh", "serve", "--listen", "192.0.2.7:46371"],
    &["mesh", "pair"],
    &["mesh", "pair", "--listen", "[::]:46371"],
    &["mesh", "join"],
    &["mesh", "join", "192.0.2.7:4070"],
    &["mesh", "list"],
    &["mesh", "forget", "laptop"],
    &["mesh", "mcp"],
    &["voice", "list"],
    &["voice", "learn"],
    &["voice", "use", "nova", "--engine", "chatterbox-turbo"],
    &["voice", "delete"],
    &["voice", "render", "hello", "--voice", "nova", "--out", "hello.wav"],
    &["voice", "check-mark", "hello.wav"],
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
        if AUDIO_CHECK && line == "doctor audio" {
            continue;
        }
        support::no_real_device(args.iter().copied());
        let cli = Cli::try_parse_from(std::iter::once("eileen").chain(args.iter().copied()))
            .unwrap_or_else(|error| panic!("`eileen {line}` does not parse: {error}"));
        let Err(error) = run(cli) else { panic!("`eileen {line}` should not be built yet") };
        let message = error.to_string();
        assert!(message.contains("is not built yet"), "`eileen {line}` said: {message}");
    }
}

#[test]
fn a_computer_to_join_is_a_host_and_a_port_and_never_a_pairing_code() {
    let join = |place: &str| Cli::try_parse_from(["eileen", "mesh", "join", place]).is_ok();
    assert!(join("192.0.2.7:4070") && join("laptop.local:4070") && join("[2001:db8::7]:4070"));
    let code = "ABCDE-FGHJK-MNPQR-STVWX";
    let codes = [code, "ABCDEFGHJKMNPQRSTVWX"];
    // The last one cannot be dialled.
    for wrong in codes.into_iter().chain(["laptop", ":4070", "laptop:", "laptop:0", "büro:4070"]) {
        assert!(!join(wrong), "{wrong}");
    }
}

#[test]
fn a_node_listens_at_an_address_and_a_port() {
    let listens = |form, at| Cli::try_parse_from(["eileen", "mesh", form, "--listen", at]).is_ok();
    for form in ["serve", "pair"] {
        assert!(listens(form, "0.0.0.0:46370") && listens(form, "[2001:db8::7]:4070"), "{form}");
        for wrong in ["46370", "0.0.0.0", "192.0.2.7:0", "laptop.local:4070", ""] {
            assert!(!listens(form, wrong), "{form} {wrong}");
        }
    }
}

#[test]
fn a_stub_needs_a_data_folder_of_its_own_and_scripted_words_a_recording() {
    let recording = ["--audio-source", "wav:in.wav"];
    let folder = ["--data-dir", "d"];
    let speech = ["--stub-speech", "said.txt"];
    let harness = ["--stub-harness", "script.ndjson"];
    let refused = [
        // Beside a live microphone, any noise would speak the script's next line.
        [speech, folder].concat(),
        // In the user's own folder, a scripted conversation would become one of theirs.
        [speech, recording].concat(),
        harness.to_vec(),
        // Two stand-ins for one part.
        [harness, folder, ["--replay-models", "models"]].concat(),
    ];
    for flags in refused {
        let parsed = Cli::try_parse_from(["eileen", "run"].into_iter().chain(flags.clone()));
        assert!(parsed.is_err(), "{flags:?} is refused");
    }
}

#[test]
fn an_unknown_command_is_refused() {
    assert!(Cli::try_parse_from(["eileen", "dance"]).is_err(), "no such command");
}

#[test]
fn eileen_run_wires_the_core_and_brings_the_servers_their_parts() {
    let platform = platform();
    let wired = wiring::core(
        &platform,
        wiring::core_config(),
        eileen_harness::unwired(),
        Speech::default(),
        Sound::default(),
    );
    let names: Vec<&str> = wired.components.iter().map(|component| component.name()).collect();
    let alone: Vec<&str> = wiring::components(
        &platform,
        eileen_harness::unwired(),
        Speech::default(),
        Sound::default(),
    )
    .iter()
    .map(|component| component.name())
    .collect();
    assert_eq!(names, alone);
    let hotkey = names.contains(&"shell").then_some(MuteKey::Hotkey);
    assert_eq!(wired.config.mute_key, hotkey, "what ends a mute, which only a shell brings");
    let zone_reader =
        cfg!(any(windows, target_os = "linux", all(target_os = "macos", target_arch = "aarch64")));
    if !zone_reader {
        assert_eq!(wired.config.local_time, LocalTime::default(), "UTC with no zone reader");
    }
    assert_eq!(
        wired.config.config,
        CoreConfig::default().config,
        "the defaults until settings load"
    );

    // The servers themselves are made by the runtime's tests, over pipes of their own.
    with_root(|root| {
        let (parts, _doing) = wiring::server_parts(root, &platform).unwrap();
        assert_eq!(parts.owner_pipe, OWNER_PIPE, "one owner's pipe per machine");
        assert_eq!(parts.tools, core_tools().unwrap(), "the tools the core answers, all of them");
        assert_eq!(parts.session_file, None, "it has no tools for the user's own sessions yet");
    });
}

#[test]
fn eileen_run_wires_every_component() {
    let platform = platform();
    let names = wiring::components(
        &platform,
        eileen_harness::unwired(),
        Speech::default(),
        Sound::default(),
    )
    .iter()
    .map(|component| component.name())
    .collect::<Vec<_>>();
    let mut expected = vec!["harness", "audio", "learn"];
    // Each OS with a shell crate starts its shell: `eileen-shell-win`'s on Windows,
    // `eileen-shell-linux`'s on Linux.
    if cfg!(any(windows, target_os = "linux")) {
        expected.push("shell");
    }
    assert_eq!(names, expected, "the components of a normal run");

    // Where the system can say what other programs do with sound, one more tells the core.
    let sound = Sound { elsewhere: Some(Arc::new(|| None)), ..Sound::default() };
    let with = wiring::components(&platform, eileen_harness::unwired(), Speech::default(), sound);
    assert_eq!(with.len(), names.len() + 1);
    assert!(with.iter().any(|component| component.name() == "elsewhere"), "it is not started");

    // The harness itself reads the machine (its CLI, its folders), so only the responder is
    // made here; `wiring::endpoints` and `harness::config` are tested on their own.
    with_root(|root| {
        let sessions = Sessions::new(0, "eileen-dispatch-test".to_owned(), Arc::new(OsRandom));
        let replay = RunArgs { replay_models: Some("models".into()), ..RunArgs::default() };
        let routing = RoutingConfig::default();
        let probe = Arc::new(eileen_runtime::cli::NoProbe);
        let registry = wiring::endpoints::Registry { sessions, probe };
        let replay = wiring::models(&replay, root, registry, &routing, &Doing::default(), None);
        assert_eq!(replay.name(), "responder", "the responder stands in for the harness");
    });
}

/// The driver refuses to start a run in which two components claim one family. On Linux, where
/// no HUD runs, the shell claims the HUD's snapshots too, to show the core's mute on its tray.
#[test]
fn eileen_run_claims_each_effect_family_once() {
    let platform = platform();
    let responder = eileen_replay::responder(Path::new("models"));
    for models in [eileen_harness::unwired(), responder] {
        let mut claimed = BTreeMap::new();
        let components = wiring::components(&platform, models, Speech::default(), Sound::default());
        for component in components {
            let name = component.name();
            for family in component.accepts() {
                let first = claimed.insert(*family, name);
                assert!(first.is_none(), "{name} claims {family:?}, already claimed: {first:?}");
            }
        }
        if cfg!(any(windows, target_os = "linux")) {
            assert_eq!(claimed.get(&EffectFamily::Notify), Some(&"shell"), "the toasts");
        }
        if cfg!(target_os = "linux") {
            assert_eq!(claimed.get(&EffectFamily::Hud), Some(&"shell"), "the mute on the tray");
        }
    }
}

/// The platform of a run over the data folder `data`, as `wire` starts it first.
fn platform() -> wiring::Platform {
    wiring::platform(Path::new("data")).unwrap()
}

/// On Linux the core's local time is what `eileen-shell-linux`'s zone reader reads from
/// `/etc/localtime` for this year and the next, as `wire` gives it through `core_config`. On a
/// UTC host, such as CI's, the reader's answer is UTC's too, so this tells them apart only on
/// another zone; `wiring`'s unit test `local_time_reads_the_roots_localtime` checks the reader
/// is called.
#[cfg(target_os = "linux")]
#[test]
fn eileen_run_gives_the_core_the_linux_zones_offsets() {
    let year = || eileen_stdx::clock::system().wall().date().y;
    let before = year();
    let local = wiring::core_config().local_time;
    let after = year();
    // A year that turned while the core was wired leaves the offsets of either year.
    if local != linux_local_time(before) {
        assert_eq!(local, linux_local_time(after), "the zone reader's offsets, converted");
    }
}

/// The zone reader's offsets from the start of `year` as the core's `LocalTime`, or UTC when
/// it reads none.
#[cfg(target_os = "linux")]
fn linux_local_time(year: u16) -> LocalTime {
    match eileen_shell_linux::zone::local_offsets(year) {
        Ok(zone) => LocalTime {
            initial_offset_min: zone.initial_min,
            changes: zone
                .changes
                .into_iter()
                .map(|(from, offset_min)| LocalOffset { from, offset_min })
                .collect(),
        },
        Err(_) => LocalTime::default(),
    }
}

#[test]
fn the_harness_is_configured_from_the_run_and_the_environment() {
    let data = std::env::temp_dir().join("eileen-data");
    let vars = [("PATH", ""), ("EILEEN_TEST_VAR", "1")]
        .map(|(name, value)| (OsString::from(name), OsString::from(value)));
    // Not the defaults, so a config built from anything but this routing fails.
    let mut routing = RoutingConfig::default();
    routing.brain.model = "mid".to_owned();
    routing.models.insert("tiny".to_owned(), "claude-tiny-1".to_owned());
    let jobs = Jobs::new();
    let doing = Doing::default();
    let config = wiring::harness::config(data.clone(), vars, &routing, &jobs, &doing, None);
    assert_eq!(config.doing, doing, "the record the dispatcher reads, not another one");
    assert_eq!(config.jobs, Some(jobs), "the run's registry, the one the servers check");
    assert_eq!(config.data_dir, data, "the data folder the registry places paths with");
    let brain = |model: &str| BrainModel { route: Route::CLAUDE, model: model.to_owned() };
    let expected = BrainSetup { primary: brain("mid"), fallback: Some(brain("fast")) };
    assert_eq!(config.brain, Some(expected), "the core's brain");
    assert_eq!(config.models.get("tiny").map(String::as_str), Some("claude-tiny-1"));
    assert_eq!(config.models, routing.models, "the names sessions are resolved through");
    assert!(config.claude_exe.as_os_str().is_empty(), "no claude on an empty PATH");
    assert_eq!(config.claude_version, None, "no version without a CLI");
    let shim = format!("eileen-shim{}", std::env::consts::EXE_SUFFIX);
    if cfg!(any(windows, target_os = "linux", target_os = "macos")) {
        assert!(config.shim_exe.ends_with(shim), "beside eileen, as the OS names its image");
    } else {
        assert!(config.shim_exe.as_os_str().is_empty(), "this OS names no process's image");
    }
    assert!(config.host.vars.iter().any(|(name, _)| name == "EILEEN_TEST_VAR"));
    assert_eq!(config.host.names_ignore_case, cfg!(windows));
}

#[test]
fn the_brain_is_the_routings_and_a_fallback_only_when_it_differs() {
    let mut routing = RoutingConfig::default();
    let fast = BrainModel { route: Route::CLAUDE, model: "fast".to_owned() };
    let same = wiring::harness::brain(&routing);
    assert_eq!(same, BrainSetup { primary: fast.clone(), fallback: None }, "the defaults");
    routing.fallback_brain.model = "claude-haiku-5-5".to_owned();
    let other = BrainModel { route: Route::CLAUDE, model: "claude-haiku-5-5".to_owned() };
    let differs = wiring::harness::brain(&routing);
    let expected = BrainSetup { primary: fast.clone(), fallback: Some(other) };
    assert_eq!(differs, expected, "its own model");
    routing.fallback_brain = BackendChoice { backend: Route::CODEX, model: "fast".to_owned() };
    let codex = BrainModel { route: Route::CODEX, model: "fast".to_owned() };
    let route = wiring::harness::brain(&routing);
    assert_eq!(route, BrainSetup { primary: fast, fallback: Some(codex) }, "its own route");
}

/// A run's root over the data folder `data`.
fn with_root(use_root: impl FnOnce(&Root<'_>)) {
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
    use_root(&root);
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
