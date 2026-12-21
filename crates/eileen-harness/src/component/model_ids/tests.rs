//! A full id needs nothing, a name goes through its alias, and the CLI is asked only for an
//! alias not resolved yet.

use std::collections::BTreeMap;

use eileen_contracts::harness::ResolvedModels;

use super::ModelIds;
use crate::HarnessConfig;
use crate::locate::ClaudeVersion;
use crate::locate::tests::Scratch;
use crate::models::{ModelError, store};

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

#[tokio::test]
async fn a_name_resolves_from_the_file_of_the_installed_cli_without_a_probe() {
    let scratch = Scratch::new();
    let cfg = cfg(&scratch, Some(CLI));
    let cached = [("haiku", "claude-haiku-5-5"), ("sonnet", "claude-sonnet-5-5")]
        .map(|(alias, id)| (alias.to_owned(), id.to_owned()));
    let file = ResolvedModels { cli_version: CLI.to_string(), models: BTreeMap::from(cached) };
    store(&cfg.data_dir, &file).await.unwrap();
    let ids = ModelIds::new(&cfg);
    assert_eq!(ids.full_id("fast").await, Ok("claude-haiku-5-5".to_owned()), "fast is haiku");
    assert_eq!(ids.full_id("mid").await, Ok("claude-sonnet-5-5".to_owned()), "kept for the run");
}

#[tokio::test]
async fn an_alias_that_cannot_be_resolved_names_why_and_is_asked_again() {
    let scratch = Scratch::new();
    let ids = ModelIds::new(&cfg(&scratch, None));
    assert_eq!(ids.full_id("fast").await, Err(ModelError::NoExecutable), "no CLI located");
    assert_eq!(ids.full_id("fast").await, Err(ModelError::NoExecutable), "asked again");
}
