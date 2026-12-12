//! Replay the `scenario_file` seeds, minimised crashes and repository scenarios on every OS
//! (BUILD.md section 4.7). Only open files in the tree, never a path from a scenario.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use eileen_scenarios::fuzz_entry;
use eileen_trace::privacy::MAX_TEXT_BYTES;

const MAX_SEED_BYTES: usize = 4096;

/// Areas such as `apps/resolve` can span more than one folder.
fn files(folder: &Path) -> Vec<PathBuf> {
    if !folder.try_exists().unwrap() {
        return Vec::new();
    }
    let mut paths = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(dir) = folders.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                folders.push(entry.path());
            } else if !kind.is_symlink() {
                paths.push(entry.path());
            }
        }
    }
    paths.sort();
    paths
}

fn replay(path: &Path, limit: usize) {
    let mut data = Vec::new();
    let file = std::fs::File::open(path).unwrap();
    file.take(u64::try_from(limit + 1).unwrap()).read_to_end(&mut data).unwrap();
    assert!(data.len() <= limit, "{} exceeds {limit} bytes", path.display());
    assert_eq!(fuzz_entry::scenario_file(&data), Ok(()), "{}", path.display());
}

#[test]
fn scenario_file_corpus_replays() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let corpus = files(&root.join("fuzz/corpus/scenario_file"));
    assert!(!corpus.is_empty(), "fuzz/corpus/scenario_file/ has no seeds");
    for seed in corpus {
        replay(&seed, MAX_SEED_BYTES);
    }
    for path in files(&root.join("fuzz/regressions/scenario_file")) {
        replay(&path, MAX_TEXT_BYTES + 1);
    }
    for path in files(&root.join("scenarios")) {
        if path.ends_with("scenario.toml") || path.ends_with("inputs.jsonl") {
            replay(&path, MAX_TEXT_BYTES);
        }
    }
}
