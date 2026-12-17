//! The seed corpus of the `sim` fuzz target replays as an ordinary test on every OS (BUILD.md
//! section 4.7), with `fuzz/regressions/sim/` when it exists. Each seed is the input buffer a
//! seeded run of 256 steps draws (`CoreRng` from the seed, two jumps on, as `run_seed_here`
//! fills it); together they draw every kind of input the generator makes.

use std::path::{Path, PathBuf};

use eileen_sim::fuzz_entry;

/// The largest seed the corpus may hold. The entry runs at most 256 steps of two bytes each.
const MAX_SEED_BYTES: u64 = 512;

fn fuzz_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz")
}

/// Every file of a folder, sorted; none when the folder does not exist.
fn files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut files: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    files.sort();
    files
}

#[test]
fn sim_corpus_replays() {
    let corpus = files(&fuzz_dir().join("corpus/sim"));
    assert!(!corpus.is_empty(), "fuzz/corpus/sim/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    for seed in corpus.iter().chain(&files(&fuzz_dir().join("regressions/sim"))) {
        if let Err(broken) = fuzz_entry::sim(&std::fs::read(seed).unwrap()) {
            panic!("{}: {broken}", seed.display());
        }
    }
}
