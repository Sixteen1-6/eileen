//! A command engine as a real supervised process. The `eileen-speech` binary stands in for one
//! that exits at once: argument parsing fails before it reads a frame.

use std::collections::BTreeMap;

use eileen_contracts::ids::{SpeakId, TraceCtx};
use eileen_speech::engine::{EngineError, Needs, Registry, Utterance, parse_manifest};

#[tokio::test]
async fn a_command_that_exits_is_restarted_on_demand_then_given_up() {
    let entry = format!(
        "name = 'ming-3'
runtime = 'mlx'
model = '{model}'
platforms = ['linux', 'mac_os', 'windows']
cloning = false
streaming = true
licence = 'test only'
command = ['{program}', '--invalid-engine-option']
",
        model = env!("CARGO_MANIFEST_DIR"),
        program = env!("CARGO_BIN_EXE_eileen-speech"),
    );
    let mut registry = Registry::default();
    registry.register(parse_manifest(&entry).unwrap()).unwrap();
    let engines = BTreeMap::from([("sam".to_owned(), "ming-3".to_owned())]);
    let mut synth = registry.for_voice(&engines, "sam", Needs::default()).unwrap();
    let clauses = ["Reading.".to_owned()];
    let utterance = Utterance {
        ctx: TraceCtx::default(),
        speak: SpeakId::from_parts(1, 1),
        voice: "sam",
        clauses: &clauses,
        whole_line: "Reading.",
    };
    // The sender stays alive and silent: no cancel comes.
    let (_core, cancel) = tokio::sync::watch::channel(false);
    for start in 1..=4 {
        let result = synth.speak(utterance, cancel.clone(), &mut |_| true).await;
        assert_eq!(result, Err(EngineError::Exited), "start {start}");
    }
    let result = synth.speak(utterance, cancel, &mut |_| true).await;
    assert_eq!(result, Err(EngineError::GaveUp), "three restarts in the window at most");
}
