//! Replay the `speech_frame` seeds and any minimised crashes on every OS (BUILD.md section 4.7).

use std::path::{Path, PathBuf};

use eileen_contracts::speech::{Frame, FrameError, FrameHeader, FrameKind};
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

#[test]
fn speech_frame_corpus_replays() {
    let corpus = files(&fuzz_dir().join("corpus/speech_frame"));
    assert!(!corpus.is_empty(), "fuzz/corpus/speech_frame/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    let regressions = files(&fuzz_dir().join("regressions/speech_frame"));
    for input in corpus.iter().chain(&regressions) {
        if let Err(broken) = fuzz_entry::speech_frame(&std::fs::read(input).unwrap()) {
            panic!("{}: {broken}", input.display());
        }
    }
}

// A rejected input is an ordinary fuzz case. Check the named valid seeds separately so
// a wire format change cannot silently leave a kind without a decodable example.
#[test]
fn every_kind_has_a_valid_seed() {
    let corpus = fuzz_dir().join("corpus/speech_frame");
    for kind in FrameKind::ALL {
        let seed = corpus.join(format!("{kind:?}").to_ascii_lowercase());
        let bytes = std::fs::read(&seed).unwrap();
        let (header, body) = bytes.split_first_chunk().unwrap();
        let (found, header) = FrameHeader::decode(header).unwrap();
        assert_eq!(found, kind, "{}", seed.display());
        let frame = Frame::decode(&header, body).unwrap();
        assert_eq!(frame.encode().unwrap(), bytes, "{kind:?} seed changed on the wire");
    }
}

fn array_hello(token_len: usize) -> (Frame, Vec<u8>) {
    let body = format!(r#"["{}"]"#, "x".repeat(token_len));
    let header = FrameHeader {
        kind: FrameKind::Hello.code(),
        flags: 0,
        source: 0,
        len: u32::try_from(body.len()).unwrap(),
        seq: 0,
        turn: [0; 16],
    };
    let frame = Frame::decode(&header, body.as_bytes()).unwrap();
    (frame, [header.encode().as_slice(), body.as_bytes()].concat())
}

#[test]
fn the_entry_reports_a_hello_that_outgrows_its_limit() {
    // Serde reads both arrays. The writer adds the field name when it writes an object.
    let (fits, bytes) = array_hello(244);
    assert_eq!(fits.encode().unwrap().len(), FrameHeader::SIZE + 256, "at the limit");
    assert_eq!(fuzz_entry::speech_frame(&bytes), Ok(()), "244-byte token");

    // FIXME(#227): Update these expectations when every decoded Hello can be written.
    let (longer, bytes) = array_hello(245);
    assert_eq!(
        longer.encode(),
        Err(FrameError::BadLength { kind: FrameKind::Hello, len: 257 }),
        "the 249-byte array grows by eight bytes"
    );
    assert_eq!(
        fuzz_entry::speech_frame(&bytes),
        Err("a decoded speech frame did not encode"),
        "245-byte token"
    );
}
