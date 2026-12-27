//! Replay the Mesh corpora on every OS (BUILD.md section 4.7), the daemon's frames, the
//! WebSocket under them, the encrypted link, the messages over it and what they say about agents,
//! together with their `fuzz/regressions/` folders when they exist.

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

/// Replays `target`'s corpus and regressions through `entry`, with every seed within the cap.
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
fn mesh_daemon_line_corpus_replays() -> Result<(), String> {
    replay("mesh_daemon_line", fuzz_entry::mesh_daemon_line)
}

#[test]
fn mesh_websocket_corpus_replays() -> Result<(), String> {
    replay("mesh_websocket", fuzz_entry::mesh_websocket)
}

#[test]
fn mesh_link_corpus_replays() -> Result<(), String> {
    replay("mesh_link", fuzz_entry::mesh_link)
}

#[test]
fn mesh_node_corpus_replays() -> Result<(), String> {
    replay("mesh_node", fuzz_entry::mesh_node)
}

#[test]
fn mesh_agents_corpus_replays() -> Result<(), String> {
    replay("mesh_agents", fuzz_entry::mesh_agents)
}
