//! The `speech_frame` seed corpus replays as an ordinary test on every OS (BUILD.md section
//! 4.7), with `fuzz/regressions/speech_frame/` when it exists. A second test reads each seed as
//! its name says it reads, so a seed that stopped being the frame it was made as shows here and
//! not as a corpus that quietly covers less.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use eileen_contracts::speech::{Frame, FrameError, FrameKind, FrameReader};
use eileen_speech::fuzz_entry;

/// The largest seed the corpus may hold.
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

fn corpus() -> Vec<PathBuf> {
    let corpus = files(&fuzz_dir().join("corpus/speech_frame"));
    assert!(!corpus.is_empty(), "fuzz/corpus/speech_frame/ has no seeds");
    corpus
}

/// The frames `reader` reads from a whole seed, and the error that stopped it.
fn read(mut reader: FrameReader, mut bytes: &[u8]) -> (Vec<Frame>, Option<FrameError>) {
    let mut frames = Vec::new();
    while !bytes.is_empty() {
        match reader.feed(bytes) {
            Ok((taken, frame)) => {
                frames.extend(frame);
                bytes = &bytes[taken..];
            }
            Err(error) => return (frames, Some(error)),
        }
    }
    (frames, None)
}

#[test]
fn speech_frame_corpus_replays() {
    let corpus = corpus();
    for seed in &corpus {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    let regressions = files(&fuzz_dir().join("regressions/speech_frame"));
    for seed in corpus.iter().chain(&regressions) {
        if let Err(broken) = fuzz_entry::speech_frame(&std::fs::read(seed).unwrap()) {
            panic!("{}: {broken}", seed.display());
        }
    }
}

/// A seed's name says what it holds: `core-` what the core sends, which the speech process's
/// reader takes with no error; `speech-` what the speech process sends, `Hello` first, which the
/// core's reader takes with no error; `bad-` bytes every reader refuses.
#[test]
fn the_seeds_read_as_their_names_say_and_hold_a_frame_of_every_kind() {
    let mut kinds = BTreeSet::new();
    let mut refusals = BTreeSet::new();
    for seed in corpus() {
        let name = seed.file_name().unwrap().to_str().unwrap().to_owned();
        let bytes = std::fs::read(&seed).unwrap();
        let reader = if name.starts_with("core-") {
            FrameReader::for_speech()
        } else if name.starts_with("speech-") {
            FrameReader::for_core()
        } else {
            assert!(name.starts_with("bad-"), "{name}: a seed is core-, speech- or bad-");
            let readers = [
                FrameReader::for_core(),
                FrameReader::for_core_after_hello(),
                FrameReader::for_speech(),
            ];
            for reader in readers {
                let (_, error) = read(reader, &bytes);
                let error = error.unwrap_or_else(|| panic!("{name}: a reader took it whole"));
                refusals.insert(format!("{error:?}").split([' ', '(']).next().unwrap().to_owned());
            }
            continue;
        };
        let (frames, error) = read(reader, &bytes);
        assert_eq!(error, None, "{name}");
        kinds.extend(frames.iter().map(|frame| frame.body.kind().code()));
    }
    let every_kind: BTreeSet<u8> = FrameKind::ALL.iter().map(|kind| kind.code()).collect();
    assert_eq!(kinds, every_kind, "the kinds the good seeds hold");
    let every_refusal = [
        "BadFlags",
        "BadJson",
        "BadLength",
        "BeforeHello",
        "MissingPcmTerminator",
        "OddSamples",
        "SecondHello",
        "UnknownKind",
        "WrongDirection",
    ];
    let every_refusal: BTreeSet<String> = every_refusal.map(str::to_owned).into();
    assert_eq!(refusals, every_refusal, "the refusals the bad seeds reach");
}
