//! Replay the Mesh daemon frame corpus on every OS (BUILD.md section 4.7), together with
//! `fuzz/regressions/mesh_daemon_line/` when it exists.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use eileen_mesh::fuzz_entry;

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
fn mesh_daemon_line_corpus_replays() -> Result<(), String> {
    let corpus = files(&fuzz_dir().join("corpus/mesh_daemon_line"))?;
    assert!(!corpus.is_empty(), "fuzz/corpus/mesh_daemon_line/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).map_err(|e| format!("{}: {e}", seed.display()))?.len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    let regressions = files(&fuzz_dir().join("regressions/mesh_daemon_line"))?;
    for seed in corpus.iter().chain(&regressions) {
        let bytes = std::fs::read(seed).map_err(|e| format!("{}: {e}", seed.display()))?;
        fuzz_entry::mesh_daemon_line(&bytes)
            .map_err(|broken| format!("{}: {broken}", seed.display()))?;
    }
    Ok(())
}
