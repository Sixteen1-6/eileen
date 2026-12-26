//! Replay WP2's fuzz seeds (`incident_bundle`, `windows_path`, `worker_hook_payload`,
//! `http_request`, `shell_facts`) and any minimised failures on
//! every OS (BUILD.md section 4.7).

use std::path::{Path, PathBuf};

use eileen_runtime::fuzz_entry;

const MAX_SEED_BYTES: u64 = 4096;

fn files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<_> =
        std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
    files.sort();
    files
}

/// The target's seeds, each under the size cap, then its regressions if there are any.
fn inputs(target: &str) -> Vec<PathBuf> {
    let fuzz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
    let mut inputs = files(&fuzz.join("corpus").join(target));
    assert!(!inputs.is_empty(), "fuzz/corpus/{target}/ has no seeds");
    for seed in &inputs {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    let regressions = fuzz.join("regressions").join(target);
    if regressions.try_exists().unwrap() {
        inputs.extend(files(&regressions));
    }
    inputs
}

#[test]
fn incident_bundle_corpus_replays() {
    for input in inputs("incident_bundle") {
        if let Err(broken) = fuzz_entry::incident_bundle(&std::fs::read(&input).unwrap()) {
            panic!("{}: {broken}", input.display());
        }
    }
}

#[test]
fn windows_path_corpus_replays() {
    for input in inputs("windows_path") {
        if let Err(broken) = fuzz_entry::windows_path(&std::fs::read(&input).unwrap()) {
            panic!("{}: {broken}", input.display());
        }
    }
}

#[test]
fn worker_hook_payload_corpus_replays() {
    for input in inputs("worker_hook_payload") {
        if let Err(broken) = fuzz_entry::worker_hook_payload(&std::fs::read(&input).unwrap()) {
            panic!("{}: {broken}", input.display());
        }
    }
}

#[test]
fn http_request_corpus_replays() {
    for input in inputs("http_request") {
        if let Err(broken) = fuzz_entry::http_request(&std::fs::read(&input).unwrap()) {
            panic!("{}: {broken}", input.display());
        }
    }
}

#[test]
fn shell_facts_corpus_replays() {
    for input in inputs("shell_facts") {
        if let Err(broken) = fuzz_entry::shell_facts(&std::fs::read(&input).unwrap()) {
            panic!("{}: {broken}", input.display());
        }
    }
}
