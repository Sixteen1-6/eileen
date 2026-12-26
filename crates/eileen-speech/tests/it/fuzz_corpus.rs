//! Replay each target's seeds and any minimised crashes on every OS (BUILD.md section 4.7).

use std::path::{Path, PathBuf};

use eileen_contracts::speech::{Frame, FrameError, FrameHeader, FrameKind, FrameReader};
use eileen_speech::fuzz_entry;

const MAX_SEED_BYTES: u64 = 4096;

fn fuzz_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fuzz")
}

fn files(folder: &Path) -> Vec<PathBuf> {
    if !folder.try_exists().unwrap() {
        return Vec::new();
    }
    let mut paths: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).collect();
    paths.sort();
    paths
}

/// Runs `entry` on the seeds and the regressions of `target`.
fn replay(target: &str, entry: fn(&[u8]) -> Result<(), &'static str>) {
    let corpus = files(&fuzz_dir().join("corpus").join(target));
    assert!(!corpus.is_empty(), "fuzz/corpus/{target}/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    let regressions = files(&fuzz_dir().join("regressions").join(target));
    for input in corpus.iter().chain(&regressions) {
        if let Err(broken) = entry(&std::fs::read(input).unwrap()) {
            panic!("{}: {broken}", input.display());
        }
    }
}

#[test]
fn speech_frame_corpus_replays() {
    replay("speech_frame", fuzz_entry::speech_frame);
}

#[test]
fn download_head_corpus_replays() {
    replay("download_head", fuzz_entry::download_head);
}

// A rejected input is an ordinary fuzz case. Check the named valid seeds separately so
// a wire format change cannot silently leave a kind without a decodable example.
#[test]
fn every_kind_has_a_valid_seed() {
    let corpus = fuzz_dir().join("corpus/speech_frame");
    let kinds = FrameKind::ALL.map(|kind| (format!("{kind:?}").to_ascii_lowercase(), kind));
    for (name, kind) in kinds.into_iter().chain([("event-voice-lost".into(), FrameKind::Event)]) {
        let seed = corpus.join(name);
        let bytes = std::fs::read(&seed).unwrap();
        let (header, body) = bytes.split_first_chunk().unwrap();
        let (found, header) = FrameHeader::decode(header).unwrap();
        assert_eq!(found, kind, "{}", seed.display());
        let frame = Frame::decode(&header, body).unwrap();
        assert_eq!(frame.encode().unwrap(), bytes, "{kind:?} seed changed on the wire");
    }
}

/// A `Hello` whose body is a one-element JSON array instead of the `{"token": ...}` object.
fn array_hello(token_len: usize) -> Vec<u8> {
    let body = format!(r#"["{}"]"#, "x".repeat(token_len));
    let header = FrameHeader {
        kind: FrameKind::Hello.code(),
        flags: 0,
        source: 0,
        len: u32::try_from(body.len()).unwrap(),
        seq: 0,
        turn: [0; 16],
    };
    [header.encode().as_slice(), body.as_bytes()].concat()
}

#[test]
fn the_reader_refuses_an_array_hello_the_writer_could_not_write_back() {
    // With a 245-byte token the array takes 249 bytes and the object the writer writes 257, one
    // over the limit. The reader refuses every array, so no Hello it accepts outgrows the limit.
    let regression = fuzz_dir().join("regressions/speech_frame/hello-array-245");
    assert_eq!(std::fs::read(&regression).unwrap(), array_hello(245), "the minimised input");
    for len in [244, 245] {
        let bytes = array_hello(len);
        assert_eq!(
            FrameReader::for_core().feed(&bytes),
            Err(FrameError::BadJson { kind: FrameKind::Hello }),
            "{len}-byte token"
        );
        assert_eq!(fuzz_entry::speech_frame(&bytes), Ok(()), "{len}-byte token");
    }
}
