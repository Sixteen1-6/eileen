//! Replay the shim's handshake corpus on every OS (BUILD.md section 4.7), together with
//! `fuzz/regressions/mcp_handshake/` when it exists.

use std::path::{Path, PathBuf};

use eileen_mcp::fuzz_entry;

/// The largest seed a corpus may hold.
const MAX_SEED_BYTES: u64 = 4096;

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
fn mcp_handshake_corpus_replays() {
    let corpus = files(&fuzz_dir().join("corpus/mcp_handshake"));
    assert!(!corpus.is_empty(), "fuzz/corpus/mcp_handshake/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    for seed in corpus.iter().chain(&files(&fuzz_dir().join("regressions/mcp_handshake"))) {
        if let Err(broken) = fuzz_entry::mcp_handshake(&std::fs::read(seed).unwrap()) {
            panic!("{}: {broken}", seed.display());
        }
    }
}
