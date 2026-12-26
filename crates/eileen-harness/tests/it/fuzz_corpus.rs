//! The seed corpora of this crate's fuzz targets replay as ordinary tests on every OS
//! (BUILD.md section 4.7), with `fuzz/regressions/<target>/` when it exists. Section 6.5's
//! acceptance 7 asks for the `stream_json_line` replay on Windows; CI runs it on Windows and Linux.

use std::path::{Path, PathBuf};

use eileen_harness::fuzz_entry;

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

fn replay(target: &str, entry: fn(&[u8]) -> Result<(), &'static str>) {
    let corpus = files(&fuzz_dir().join("corpus").join(target));
    assert!(!corpus.is_empty(), "fuzz/corpus/{target}/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    for seed in corpus.iter().chain(&files(&fuzz_dir().join("regressions").join(target))) {
        if let Err(broken) = entry(&std::fs::read(seed).unwrap()) {
            panic!("{}: {broken}", seed.display());
        }
    }
}

#[test]
fn stream_json_line_corpus_replays() {
    replay("stream_json_line", fuzz_entry::stream_json_line);
}

#[test]
fn control_message_corpus_replays() {
    replay("control_message", fuzz_entry::control_message);
}

#[test]
fn codex_line_corpus_replays() {
    replay("codex_line", fuzz_entry::codex_line);
}

#[test]
fn git_answer_corpus_replays() {
    replay("git_answer", fuzz_entry::git_answer);
}

#[test]
fn cli_locate_corpus_replays() {
    replay("cli_locate", fuzz_entry::cli_locate);
}

#[test]
fn cli_locate_checks_the_small_file_limit() {
    // A seed fits in 4 KiB. Reach the 64 KiB file limit and the read past it in memory.
    let mut bytes = include_bytes!("../../../../fuzz/corpus/cli_locate/package").to_vec();
    bytes.resize(64 * 1024, b' ');
    assert_eq!(fuzz_entry::cli_locate(&bytes), Ok(()));
    bytes.extend_from_slice(b"  ");
    assert_eq!(fuzz_entry::cli_locate(&bytes), Ok(()));
}
