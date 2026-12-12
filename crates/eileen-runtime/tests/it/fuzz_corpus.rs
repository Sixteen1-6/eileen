//! Replay the incident seeds and any minimised failures on every OS (BUILD.md section 4.7).

use std::fs;
use std::path::Path;

use eileen_runtime::fuzz_entry;

#[test]
fn incident_bundle_corpus_replays() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
    let corpus = root.join("corpus/incident_bundle");
    let regressions = root.join("regressions/incident_bundle");
    let mut inputs: Vec<_> = fs::read_dir(&corpus).unwrap().map(|e| e.unwrap().path()).collect();
    assert!(!inputs.is_empty(), "incident_bundle has no seeds");
    for seed in &inputs {
        assert!(fs::metadata(seed).unwrap().len() <= 4096, "oversized seed {}", seed.display());
    }
    if regressions.try_exists().unwrap() {
        inputs.extend(fs::read_dir(regressions).unwrap().map(|e| e.unwrap().path()));
    }
    inputs.sort();
    for path in inputs {
        if let Err(broken) = fuzz_entry::incident_bundle(&fs::read(&path).unwrap()) {
            panic!("{}: {broken}", path.display());
        }
    }
}
