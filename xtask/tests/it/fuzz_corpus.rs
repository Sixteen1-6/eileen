//! The seed corpus of the `job_log` fuzz target replays as an ordinary test on every OS (BUILD.md
//! section 4.7), with `fuzz/regressions/job_log/` when it exists.

use std::path::{Path, PathBuf};

/// The largest seed the corpus may hold: a log is thousands of lines, of which these few matter.
const MAX_SEED_BYTES: u64 = 4096;

/// Every file of a folder, sorted; none when the folder does not exist.
fn files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut files: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    files.sort();
    files
}

#[test]
fn job_log_corpus_replays() {
    let fuzz = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../fuzz");
    let corpus = files(&fuzz.join("corpus/job_log"));
    assert!(!corpus.is_empty(), "fuzz/corpus/job_log/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    // The input that a fuzzer tries first.
    xtask::fuzz_entry::job_log(b"").unwrap();
    for seed in corpus.iter().chain(&files(&fuzz.join("regressions/job_log"))) {
        if let Err(broken) = xtask::fuzz_entry::job_log(&std::fs::read(seed).unwrap()) {
            panic!("{}: {broken}", seed.display());
        }
    }
}
