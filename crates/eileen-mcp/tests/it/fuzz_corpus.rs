//! Replay the shim's handshake corpus on every OS (BUILD.md section 4.7), together with
//! `fuzz/regressions/mcp_handshake/` when it exists.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use eileen_mcp::fuzz_entry;

/// The largest seed a corpus may hold.
const MAX_SEED_BYTES: u64 = 4096;

fn fuzz_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz")
}

/// Regressions are optional. A failure to list an existing directory must fail replay.
fn files(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let problem = |error| format!("cannot read {}: {error}", folder.display());
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(problem(error)),
    };
    let mut files = Vec::new();
    for entry in entries {
        files.push(entry.map_err(problem)?.path());
    }
    files.sort();
    Ok(files)
}

#[test]
fn only_a_missing_regression_directory_can_be_skipped() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(files(&root.join("missing-directory")).unwrap().is_empty(), "no regressions");
    let file = root.join("Cargo.toml");
    let error = files(&file).unwrap_err();
    assert!(error.contains(&file.display().to_string()), "missing path in {error}");
}

#[test]
fn mcp_handshake_corpus_replays() -> Result<(), String> {
    let corpus = files(&fuzz_dir().join("corpus/mcp_handshake"))?;
    assert!(!corpus.is_empty(), "fuzz/corpus/mcp_handshake/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).map_err(|e| format!("{}: {e}", seed.display()))?.len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    let regressions = files(&fuzz_dir().join("regressions/mcp_handshake"))?;
    for seed in corpus.iter().chain(&regressions) {
        let bytes = std::fs::read(seed).map_err(|e| format!("{}: {e}", seed.display()))?;
        fuzz_entry::mcp_handshake(&bytes)
            .map_err(|broken| format!("{}: {broken}", seed.display()))?;
    }
    Ok(())
}
