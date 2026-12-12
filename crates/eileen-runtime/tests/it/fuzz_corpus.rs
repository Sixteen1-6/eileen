//! Replay WP2's Windows path seeds and any minimised crashes on every OS (BUILD.md section 4.7).

use std::path::{Path, PathBuf};

use eileen_runtime::fuzz_entry;

const MAX_SEED_BYTES: u64 = 4096;

fn files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> =
        std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
    files.sort();
    files
}

#[test]
fn windows_path_corpus_replays() {
    let fuzz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
    let mut inputs = files(&fuzz.join("corpus/windows_path"));
    assert!(!inputs.is_empty(), "fuzz/corpus/windows_path/ has no seeds");
    for seed in &inputs {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    let regressions = fuzz.join("regressions/windows_path");
    if regressions.try_exists().unwrap() {
        inputs.extend(files(&regressions));
    }
    for input in inputs {
        if let Err(broken) = fuzz_entry::windows_path(&std::fs::read(&input).unwrap()) {
            panic!("{}: {broken}", input.display());
        }
    }
}
