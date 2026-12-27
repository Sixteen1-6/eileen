use std::collections::BTreeMap;
use std::path::PathBuf;

use super::{
    LIST_REQUEST_ID, MAX_FILE_BYTES, MAX_MODEL_BYTES, ModelError, PROBE_FOLDER, Resolution,
    ResolvedModels, full_id, is_alias, is_full_id, list_argv, listed, load, models_path, probe,
    probe_argv, probe_list, read_list, resolve, store, to_probe,
};
use crate::HarnessConfig;
use crate::locate::ClaudeVersion;
use crate::locate::tests::Scratch;
use crate::session::{
    BRAIN_ALLOWLIST, CLAUDE_FLAGS, HostEnv, SessionError, probe_env, session_files,
};

const CLI: ClaudeVersion = ClaudeVersion { major: 2, minor: 1, patch: 316 };
const NEXT_CLI: ClaudeVersion = ClaudeVersion { major: 2, minor: 1, patch: 317 };

/// The default config's names, plus one already given as a full id.
fn routing() -> BTreeMap<String, String> {
    [("fast", "haiku"), ("mid", "sonnet"), ("strong", "opus"), ("pinned", "claude-opus-5-5")]
        .map(|(name, model)| (name.to_owned(), model.to_owned()))
        .into()
}

fn resolved(cli: ClaudeVersion, models: &[(&str, &str)]) -> ResolvedModels {
    ResolvedModels {
        cli_version: cli.to_string(),
        models: models.iter().map(|(alias, id)| ((*alias).to_owned(), (*id).to_owned())).collect(),
    }
}

fn cfg(data_dir: PathBuf) -> HarnessConfig {
    HarnessConfig { data_dir, ..HarnessConfig::default() }
}

#[test]
fn only_a_claude_prefixed_id_is_full_and_nothing_flag_like_passes() {
    for model in ["claude-haiku-5-5", "claude-sonnet-4-5-20250929", "claude-sonnet-5-5[1m]"] {
        assert!(is_full_id(model), "{model} is a full id");
        assert!(!is_alias(model), "{model} is not an alias");
    }
    for alias in ["haiku", "sonnet", "opus", "sonnet[1m]", "opusplan", "best"] {
        assert!(is_alias(alias), "{alias} is an alias");
        assert!(!is_full_id(alias), "{alias} is not a full id");
    }
    let long = format!("claude-{}", "a".repeat(MAX_MODEL_BYTES));
    for unsafe_text in [
        "",
        "claude-",
        "--dangerously-skip-permissions",
        "-p",
        "haiku --verbose",
        "claude-haiku-5-5 --tools Bash",
        "claude-haiku/../x",
        "haiku\n",
        "ha\u{0131}ku",
        long.as_str(),
    ] {
        assert!(!is_full_id(unsafe_text), "{unsafe_text:?} is no full id");
        assert!(!is_alias(unsafe_text), "{unsafe_text:?} is no alias");
    }
}

#[test]
fn a_name_resolves_through_its_alias_to_the_probed_full_id() {
    let routing = routing();
    let resolved = resolved(CLI, &[("haiku", "claude-haiku-5-5")]);
    assert_eq!(full_id("fast", &routing, &resolved), Ok("claude-haiku-5-5".to_owned()), "alias");
    assert_eq!(full_id("pinned", &routing, &resolved), Ok("claude-opus-5-5".to_owned()), "a name");
    assert_eq!(
        full_id("claude-sonnet-5-5", &routing, &resolved),
        Ok("claude-sonnet-5-5".to_owned()),
        "a full id stays as it is"
    );
}

#[test]
fn an_unknown_name_or_an_unresolved_alias_never_becomes_a_model() {
    let mut routing = routing();
    routing.insert("odd".to_owned(), "--verbose".to_owned());
    let resolved = resolved(CLI, &[("haiku", "claude-haiku-5-5"), ("sonnet", "not-a-full-id")]);
    assert_eq!(full_id("mid", &routing, &resolved), Err(ModelError::Unresolved), "a bad entry");
    assert_eq!(full_id("strong", &routing, &resolved), Err(ModelError::Unresolved), "missing");
    assert_eq!(full_id("haiku", &routing, &resolved), Err(ModelError::UnknownName), "an alias");
    assert_eq!(full_id("fastest", &routing, &resolved), Err(ModelError::UnknownName), "no name");
    assert_eq!(full_id("odd", &routing, &resolved), Err(ModelError::BadModel), "a flag");
}

#[test]
fn only_the_aliases_not_yet_resolved_are_probed_once_each() {
    let mut routing = routing();
    routing.insert("cheap".to_owned(), "haiku".to_owned());
    routing.insert("odd".to_owned(), "--verbose".to_owned());
    let resolved = resolved(CLI, &[("haiku", "claude-haiku-5-5")]);
    assert_eq!(to_probe(&routing, &resolved).into_iter().collect::<Vec<_>>(), ["opus", "sonnet"]);
}

#[test]
fn a_session_whose_model_is_not_a_full_id_is_refused() {
    let mut spec = crate::session::tests::coding_worker();
    let data = PathBuf::from(if cfg!(windows) { r"C:\data\eileen" } else { "/data/eileen" });
    let cfg = HarnessConfig { shim_exe: data.join("eileen-shim"), ..cfg(data) };
    let host = HostEnv::default();
    for model in ["haiku", "fast", "", "--dangerously-skip-permissions", "claude-"] {
        spec.model = model.to_owned();
        assert_eq!(
            session_files(&spec, &cfg, &host).err(),
            Some(SessionError::ModelNotResolved),
            "{model:?} never reaches a command line"
        );
    }
    spec.model = "claude-haiku-5-5".to_owned();
    let files = session_files(&spec, &cfg, &host).unwrap();
    let at = files.argv.iter().position(|arg| arg == "--model").unwrap();
    assert_eq!(files.argv.get(at + 1).map(String::as_str), Some("claude-haiku-5-5"), "the id");
}

#[test]
fn the_probe_starts_with_no_tools_no_servers_no_settings_and_memory_off() {
    let argv = probe_argv("haiku");
    for flag in argv.iter().filter(|arg| arg.starts_with('-')) {
        assert!(CLAUDE_FLAGS.contains(&flag.as_str()), "{flag} is in the drift job's list");
    }
    let value = |flag: &str| {
        let at = argv.iter().position(|arg| arg == flag).unwrap();
        argv.get(at + 1).cloned().unwrap()
    };
    assert_eq!(value("--model"), "haiku", "the alias under probe");
    assert_eq!(value("--tools"), "", "no built-in tool exists");
    assert_eq!(value("--setting-sources"), "", "none of the user's settings load");
    assert_eq!(value("--disallowedTools"), "Task,Agent,Workflow", "the subagent tools");
    assert_eq!(value("--permission-mode"), "dontAsk", "nothing asks");
    for flag in ["--strict-mcp-config", "--no-session-persistence", "--no-chrome"] {
        assert!(argv.iter().any(|arg| arg == flag), "{flag}");
    }
    for flag in ["--mcp-config", "--settings", "--allowedTools", "--plugin-dir", "--resume"] {
        assert!(!argv.iter().any(|arg| arg == flag), "no {flag}");
    }

    let host = HostEnv {
        vars: [
            ("PATH", "/usr/bin"),
            ("USERPROFILE", r"C:\Users\someone"),
            ("ANTHROPIC_API_KEY", "not-a-real-key"),
            ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "0"),
            ("EDITOR", "notepad"),
        ]
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .into(),
        ..HostEnv::default()
    };
    let env = probe_env(&host, PROBE_FOLDER);
    let set = [
        ("ENABLE_CLAUDEAI_MCP_SERVERS", "false"),
        ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
        ("CLAUDE_CODE_DISABLE_FILE_CHECKPOINTING", "1"),
        ("CLAUDE_CODE_DISABLE_WORKFLOWS", "1"),
        ("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS", "1"),
        ("CLAUDE_CODE_PLUGIN_DIR_WATCH", "0"),
        ("MAX_MCP_OUTPUT_TOKENS", "25000"),
        ("EILEEN_SESSION_ID", PROBE_FOLDER),
    ];
    for (name, value) in set {
        assert_eq!(env.get(name), Some(value), "{name}");
    }
    for name in env.names() {
        assert!(
            BRAIN_ALLOWLIST.contains(&name) || set.iter().any(|(set, _)| *set == name),
            "{name} is on the brain's allowlist or set by Eileen"
        );
    }
    assert_eq!(env.get("PATH"), Some("/usr/bin"), "the allowlist keeps PATH");
}

#[tokio::test]
async fn the_file_keeps_aliases_per_cli_version_and_reads_nothing_it_cannot_trust() {
    let scratch = Scratch::new();
    let data = scratch.path().join("data");
    assert_eq!(load(&data, CLI).await, resolved(CLI, &[]), "no file yet");
    let written = resolved(CLI, &[("haiku", "claude-haiku-5-5"), ("sonnet", "claude-sonnet-5-5")]);
    store(&data, &written).await.unwrap();
    assert_eq!(load(&data, CLI).await, written, "read back under the same version");
    assert_eq!(load(&data, NEXT_CLI).await, resolved(NEXT_CLI, &[]), "another CLI version");
    assert!(!models_path(&data).with_extension("json.partial").exists(), "no partial file left");

    let path = models_path(&data);
    let hand_edited = r#"{"cli_version":"2.1.316","models":{"haiku":"--verbose","opus":"claude-opus-5-5","-p":"claude-x-1"}}"#;
    std::fs::write(&path, hand_edited).unwrap();
    assert_eq!(load(&data, CLI).await, resolved(CLI, &[("opus", "claude-opus-5-5")]), "entries");
    std::fs::write(&path, b"{\"cli_version\":").unwrap();
    assert_eq!(load(&data, CLI).await, resolved(CLI, &[]), "a malformed file");
    let padded = format!(
        r#"{{"cli_version":"2.1.316","models":{{"opus":"claude-opus-5-5"}}}}{}"#,
        " ".repeat(usize::try_from(MAX_FILE_BYTES).unwrap())
    );
    std::fs::write(&path, padded).unwrap();
    assert_eq!(load(&data, CLI).await, resolved(CLI, &[]), "a file over the cap");

    for refused in [PathBuf::from("data"), scratch.path().join(".claude").join("eileen")] {
        assert_eq!(store(&refused, &written).await, Err(ModelError::DataDir), "{refused:?}");
        assert_eq!(load(&refused, CLI).await, resolved(CLI, &[]), "{refused:?}");
    }
    assert!(!scratch.path().join(".claude").exists(), "nothing written under .claude");
}

#[tokio::test]
async fn a_cached_version_needs_no_probe_and_drops_aliases_the_config_no_longer_names() {
    let scratch = Scratch::new();
    let data = scratch.path().join("data");
    let cached = resolved(
        CLI,
        &[
            ("haiku", "claude-haiku-5-5"),
            ("sonnet", "claude-sonnet-5-5"),
            ("opus", "claude-opus-5-5"),
            ("retired", "claude-retired-1"),
        ],
    );
    store(&data, &cached).await.unwrap();
    // No executable: a probe would fail with `NoExecutable`.
    let cfg = cfg(data.clone());
    let got = resolve(&cfg, &routing(), Some(CLI), &none(), None).await;
    let mut expected = cached.clone();
    expected.models.remove("retired");
    assert_eq!(
        got,
        Resolution { models: expected.clone(), error: None },
        "every alias from the file, without the retired one"
    );
    assert_eq!(load(&data, CLI).await, expected, "the file follows the config");
    assert_eq!(
        resolve(&cfg, &routing(), Some(NEXT_CLI), &none(), None).await,
        Resolution { models: resolved(NEXT_CLI, &[]), error: Some(ModelError::NoExecutable) },
        "a new CLI version needs a probe"
    );
}

#[tokio::test]
async fn a_failed_write_keeps_every_alias_resolved() {
    let scratch = Scratch::new();
    let data = scratch.path().join("data");
    store(&data, &resolved(CLI, &[("haiku", "claude-haiku-5-5"), ("old", "claude-old-1")]))
        .await
        .unwrap();
    // A folder where the file's partial copy goes makes the write fail on every OS.
    std::fs::create_dir_all(models_path(&data).with_extension("json.partial")).unwrap();
    let routing = BTreeMap::from([("fast".to_owned(), "haiku".to_owned())]);
    let got = resolve(&cfg(data.clone()), &routing, Some(CLI), &none(), None).await;
    assert_eq!(got.models, resolved(CLI, &[("haiku", "claude-haiku-5-5")]), "still usable");
    assert!(matches!(got.error, Some(ModelError::Files { .. })), "the write: {:?}", got.error);
}

#[tokio::test]
async fn a_probe_refuses_what_it_cannot_start_safely() {
    let scratch = Scratch::new();
    let mut cfg = cfg(scratch.path().join("data"));
    assert_eq!(probe(&cfg, "haiku").await, Err(ModelError::NoExecutable), "not located");
    cfg.claude_exe = scratch.path().join(".claude").join("claude");
    assert_eq!(probe(&cfg, "haiku").await, Err(ModelError::NoExecutable), "under .claude");
    cfg.claude_exe = scratch.path().join("claude");
    assert_eq!(probe(&cfg, "--verbose").await, Err(ModelError::BadModel), "a flag");
    assert_eq!(probe(&cfg, "claude-haiku-5-5").await, Err(ModelError::BadModel), "a full id");
    cfg.data_dir = PathBuf::from("data");
    assert_eq!(probe(&cfg, "haiku").await, Err(ModelError::DataDir), "a relative data folder");
    assert_eq!(probe_list(&cfg).await, Err(ModelError::DataDir), "the list's checks are the same");
}

#[tokio::test]
async fn with_no_cli_version_nothing_is_read_or_written() {
    let scratch = Scratch::new();
    let data = scratch.path().join("data");
    store(&data, &resolved(CLI, &[("haiku", "claude-haiku-5-5")])).await.unwrap();
    let got = resolve(&cfg(data.clone()), &routing(), None, &none(), None).await;
    assert_eq!(got.models, ResolvedModels::default(), "the file is not read");
    assert_eq!(got.error, Some(ModelError::NoExecutable), "so a probe was needed");
    assert_eq!(load(&data, CLI).await, resolved(CLI, &[("haiku", "claude-haiku-5-5")]), "kept");
}

/// Nothing resolved in memory yet.
fn none() -> ResolvedModels {
    ResolvedModels::default()
}

#[tokio::test]
async fn what_the_run_knows_counts_and_only_the_alias_asked_for_is_probed() {
    let scratch = Scratch::new();
    let data = scratch.path().join("data");
    let cfg = cfg(data.clone());
    let known = resolved(CLI, &[("haiku", "claude-haiku-5-5"), ("retired", "claude-old-1")]);
    // No executable: a probe or the list would fail with `NoExecutable`.
    let got = resolve(&cfg, &routing(), None, &known, Some("haiku")).await;
    let haiku = BTreeMap::from([("haiku".to_owned(), "claude-haiku-5-5".to_owned())]);
    assert_eq!(got.models.models, haiku, "known, and nothing asked of the CLI");
    assert_eq!(got.error, None, "the other aliases were not asked for");
    let got = resolve(&cfg, &routing(), None, &known, Some("sonnet")).await;
    assert_eq!(got.models.models, haiku, "kept when another alias fails");
    assert_eq!(got.error, Some(ModelError::NoExecutable), "sonnet was asked for");
    assert!(!models_path(&data).exists(), "no version, no file");

    store(&data, &resolved(CLI, &[("sonnet", "claude-sonnet-5-5")])).await.unwrap();
    let got = resolve(&cfg, &routing(), Some(CLI), &known, Some("sonnet")).await;
    assert_eq!(got.error, None, "from the file");
    let expected = resolved(CLI, &[("haiku", "claude-haiku-5-5"), ("sonnet", "claude-sonnet-5-5")]);
    assert_eq!(got.models, expected, "the file and what the run knew");
    assert_eq!(load(&data, CLI).await, expected, "written back with what the run knew");
}

#[test]
fn the_model_list_starts_as_the_probe_does_with_no_model() {
    let mut expected = probe_argv("haiku");
    let at = expected.iter().position(|arg| arg == "--model").unwrap();
    expected.drain(at..=at + 1);
    assert_eq!(list_argv(), expected, "every other flag the same");
}

#[test]
fn the_list_keeps_each_alias_row_with_a_full_id_and_nothing_else() {
    let response = serde_json::json!({
        "models": [
            { "value": "haiku", "resolvedModel": "claude-haiku-5-5", "displayName": "Haiku" },
            { "value": "opus", "resolvedModel": "claude-opus-5-5" },
            { "value": "sonnet" },
            { "value": "--verbose", "resolvedModel": "claude-x-1" },
            { "value": "odd", "resolvedModel": "--model" },
            { "value": "claude-fable-5-2", "resolvedModel": "claude-fable-5-2" },
            "not a row",
        ],
        "account": { "email": "someone@example.com" },
    });
    let expected = [("haiku", "claude-haiku-5-5"), ("opus", "claude-opus-5-5")]
        .map(|(alias, id)| (alias.to_owned(), id.to_owned()));
    assert_eq!(listed(&response), BTreeMap::from(expected));
    assert_eq!(listed(&serde_json::json!({})), BTreeMap::new(), "no rows");
    assert_eq!(listed(&serde_json::json!({ "models": "none" })), BTreeMap::new(), "no array");
}

#[tokio::test]
async fn the_list_is_read_from_the_initialize_reply_alone() {
    let reply = |body: serde_json::Value| format!("{body}\n");
    let ours = |subtype: &str| {
        serde_json::json!({ "type": "control_response", "response": {
            "subtype": subtype, "request_id": LIST_REQUEST_ID,
            "response": { "models": [{ "value": "haiku", "resolvedModel": "claude-haiku-5-5" }] },
        }})
    };
    let other = serde_json::json!({ "type": "control_response", "response": {
        "subtype": "success", "request_id": "eileen_other",
        "response": { "models": [{ "value": "haiku", "resolvedModel": "claude-wrong-1" }] },
    }});
    let stdout = [
        "{\"type\":\"system\",\"subtype\":\"status\"}\n".to_owned(),
        "not json\n".to_owned(),
        reply(other),
        reply(ours("success")),
    ]
    .concat();
    let mut stdin = Vec::new();
    let got = read_list(&mut stdin, stdout.as_bytes()).await;
    assert_eq!(got, Ok(BTreeMap::from([("haiku".to_owned(), "claude-haiku-5-5".to_owned())])));
    let written: serde_json::Value = serde_json::from_slice(&stdin).unwrap();
    assert_eq!(written["request"]["subtype"], "initialize");
    assert_eq!(written["request_id"], LIST_REQUEST_ID);

    let refused = reply(ours("error"));
    assert_eq!(read_list(&mut Vec::new(), refused.as_bytes()).await, Err(ModelError::ListRefused));
    assert_eq!(read_list(&mut Vec::new(), &b"{}\n"[..]).await, Err(ModelError::Ended), "closed");
    let long = format!("{}\n", "x".repeat(2 * 1024 * 1024));
    assert_eq!(read_list(&mut Vec::new(), long.as_bytes()).await, Err(ModelError::LineTooLong));
}
