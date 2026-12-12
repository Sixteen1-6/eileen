//! The command grammar's seed corpus and any minimised regressions (BUILD.md section 4.7).

use std::path::{Path, PathBuf};

use eileen_intent::fuzz_entry;

const MAX_SEED_BYTES: u64 = 4096;

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<_> = std::fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("{}: {error}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    paths
}

#[test]
fn command_grammar_corpus_replays() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
    let mut inputs = files(&root.join("corpus/command_grammar"));
    assert!(!inputs.is_empty(), "command_grammar needs seed transcripts");
    for seed in &inputs {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    let regressions = root.join("regressions/command_grammar");
    if regressions.try_exists().unwrap() {
        inputs.extend(files(&regressions));
    }
    for input in inputs {
        if let Err(broken) = fuzz_entry::command_grammar(&std::fs::read(&input).unwrap()) {
            panic!("{}: {broken}", input.display());
        }
    }
}
