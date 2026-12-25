//! A full id needs nothing, a name goes through its alias, and the CLI is asked only for an
//! alias not resolved yet.

use std::time::Duration;

use eileen_contracts::harness::ResolvedModels;
use tokio::time::timeout;

use super::ModelIds;
use crate::HarnessConfig;
use crate::locate::ClaudeVersion;
use crate::locate::tests::Scratch;
use crate::models::{ModelError, models_path, store};

const CLI: ClaudeVersion = ClaudeVersion { major: 2, minor: 1, patch: 316 };

/// The default names over a data folder in `scratch`, with no CLI located, so any probe fails
/// with `NoExecutable`.
fn cfg(scratch: &Scratch, version: Option<ClaudeVersion>) -> HarnessConfig {
    HarnessConfig {
        data_dir: scratch.path().join("data"),
        claude_version: version,
        ..HarnessConfig::default()
    }
}

#[tokio::test]
async fn a_full_id_or_an_unknown_name_needs_no_probe() {
    let scratch = Scratch::new();
    let ids = ModelIds::new(&cfg(&scratch, Some(CLI)));
    assert_eq!(ids.full_id("claude-haiku-5-5").await, Ok("claude-haiku-5-5".to_owned()));
    assert_eq!(ids.full_id("fastest").await, Err(ModelError::UnknownName), "not in the config");
    assert_eq!(ids.full_id("haiku").await, Err(ModelError::UnknownName), "an alias, not a name");
    assert!(!scratch.path().join("data").exists(), "nothing probed or written");
}

/// The file's contents under [`CLI`].
fn file(pairs: &[(&str, &str)]) -> ResolvedModels {
    let models = pairs.iter().map(|(alias, id)| ((*alias).to_owned(), (*id).to_owned()));
    ResolvedModels { cli_version: CLI.to_string(), models: models.collect() }
}

#[tokio::test]
async fn a_name_resolves_from_the_file_of_the_installed_cli_without_a_probe() {
    let scratch = Scratch::new();
    let cfg = cfg(&scratch, Some(CLI));
    let cached = file(&[("haiku", "claude-haiku-5-5"), ("sonnet", "claude-sonnet-5-5")]);
    store(&cfg.data_dir, &cached).await.unwrap();
    let ids = ModelIds::new(&cfg);
    assert_eq!(ids.full_id("fast").await, Ok("claude-haiku-5-5".to_owned()), "fast is haiku");
    assert_eq!(ids.full_id("mid").await, Ok("claude-sonnet-5-5".to_owned()), "kept for the run");
}

#[tokio::test]
async fn an_alias_that_cannot_be_resolved_names_why_and_is_asked_again() {
    let scratch = Scratch::new();
    let cfg = cfg(&scratch, Some(CLI));
    let ids = ModelIds::new(&cfg);
    assert_eq!(ids.full_id("fast").await, Err(ModelError::NoExecutable), "no CLI located");
    store(&cfg.data_dir, &file(&[("haiku", "claude-haiku-5-5")])).await.unwrap();
    assert_eq!(ids.full_id("fast").await, Ok("claude-haiku-5-5".to_owned()), "asked again");
}

#[tokio::test(start_paused = true)]
async fn a_name_resolved_once_stays_and_never_waits_on_another_resolution() {
    let scratch = Scratch::new();
    let cfg = cfg(&scratch, Some(CLI));
    store(&cfg.data_dir, &file(&[("haiku", "claude-haiku-5-5")])).await.unwrap();
    let ids = ModelIds::new(&cfg);
    assert_eq!(ids.full_id("fast").await, Ok("claude-haiku-5-5".to_owned()));
    std::fs::remove_file(models_path(&cfg.data_dir)).unwrap();
    assert_eq!(ids.full_id("mid").await, Err(ModelError::NoExecutable), "sonnet fails");
    assert_eq!(ids.full_id("fast").await, Ok("claude-haiku-5-5".to_owned()), "fast kept");
    let resolving = ids.resolving.lock().await;
    let fast = timeout(Duration::from_secs(1), ids.full_id("fast")).await;
    assert_eq!(fast, Ok(Ok("claude-haiku-5-5".to_owned())), "read while another resolves");
    let mid = timeout(Duration::from_secs(1), ids.full_id("mid")).await;
    assert!(mid.is_err(), "an unresolved name waits its turn: {mid:?}");
    drop(resolving);
}

/// Each resolution before it can take a whole deadline when the CLI hangs, and a session that
/// waited for them all would be told only after the last.
#[tokio::test(start_paused = true)]
async fn a_name_waits_no_longer_for_other_resolutions_than_for_one_of_its_own() {
    let scratch = Scratch::new();
    let cfg = cfg(&scratch, Some(CLI));
    let ids = ModelIds::new(&cfg);
    let _hangs = ids.resolving.lock().await;
    let name = timeout(cfg.init_deadline * 2, ids.full_id("fast")).await;
    let late = ModelError::Deadline { secs: cfg.init_deadline.as_secs() };
    assert_eq!(name, Ok(Err(late)));
}
