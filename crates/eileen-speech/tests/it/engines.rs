use std::collections::BTreeMap;

use eileen_contracts::ids::TraceCtx;
use eileen_speech::engine::{EngineError, EngineManifest, Registry};

#[tokio::test]
async fn selects_a_command_by_voice_and_reports_its_exit() {
    // A real supervised Rust process. Argument parsing exits before the speech binary starts.
    let program = toml::Value::String(env!("CARGO_BIN_EXE_eileen-speech").to_owned());
    let entry = format!(
        r#"
        name = "ming-3.0"
        runtime = "mlx"
        model = "test"
        platforms = ["linux", "macos", "windows"]
        cloning = false
        streaming = true
        licence = "test only"
        command = [{program}, "--invalid-engine-option"]
        "#
    );
    let mut registry = Registry::default();
    registry.register(EngineManifest::parse(&entry).unwrap()).unwrap();
    let engines = BTreeMap::from([("Sam".to_owned(), "ming-3.0".to_owned())]);
    assert!(matches!(registry.for_voice(&engines, "Sammy"), Err(EngineError::Unknown)));
    let mut synth = registry.for_voice(&engines, "Sam").unwrap();
    let result = synth.synthesize(TraceCtx::default(), "Sam", "Reading.", &mut |_| true).await;
    assert!(matches!(result, Err(EngineError::Exited)), "{result:?}");
}
