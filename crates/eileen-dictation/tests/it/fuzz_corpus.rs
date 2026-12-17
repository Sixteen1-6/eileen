//! Replay the `dictation_cleanup` seeds and any minimised crashes on every OS (BUILD.md section
//! 4.7).

use std::path::{Path, PathBuf};

use eileen_dictation::fuzz_entry;

const MAX_SEED_BYTES: u64 = 4096;

fn fuzz_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz")
}

fn files(folder: &Path) -> Vec<PathBuf> {
    if !folder.try_exists().unwrap() {
        return Vec::new();
    }
    let mut paths: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    paths
}

#[test]
fn dictation_cleanup_corpus_replays() {
    let corpus = files(&fuzz_dir().join("corpus/dictation_cleanup"));
    assert!(!corpus.is_empty(), "fuzz/corpus/dictation_cleanup/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    let regressions = files(&fuzz_dir().join("regressions/dictation_cleanup"));
    for input in corpus.iter().chain(&regressions) {
        if let Err(broken) = fuzz_entry::dictation_cleanup(&std::fs::read(input).unwrap()) {
            panic!("{}: {broken}", input.display());
        }
    }
}
