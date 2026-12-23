//! Replay the corpora of the shim's handshake and of the dispatcher pipe's lines on every OS
//! (BUILD.md section 4.7), together with each target's `fuzz/regressions/` when it exists.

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

/// Runs every seed and regression of `target` through `entry`.
fn replay(target: &str, entry: fn(&[u8]) -> Result<(), &'static str>) -> Result<(), String> {
    let corpus = files(&fuzz_dir().join("corpus").join(target))?;
    assert!(!corpus.is_empty(), "fuzz/corpus/{target}/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).map_err(|e| format!("{}: {e}", seed.display()))?.len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    let regressions = files(&fuzz_dir().join("regressions").join(target))?;
    for seed in corpus.iter().chain(&regressions) {
        let bytes = std::fs::read(seed).map_err(|e| format!("{}: {e}", seed.display()))?;
        entry(&bytes).map_err(|broken| format!("{}: {broken}", seed.display()))?;
    }
    Ok(())
}

#[test]
fn mcp_handshake_corpus_replays() -> Result<(), String> {
    replay("mcp_handshake", fuzz_entry::mcp_handshake)
}

#[test]
fn dispatch_line_corpus_replays() -> Result<(), String> {
    replay("dispatch_line", fuzz_entry::dispatch_line)
}
