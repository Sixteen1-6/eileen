//! Replay each target's seeds and any minimised crashes on every OS (BUILD.md section 4.7).

use std::path::{Path, PathBuf};

use eileen_contracts::speech::{
    Frame, FrameError, FrameHeader, FrameKind, FrameReader, JSON_BODY_MAX, PCM_BODY_MAX,
};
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

/// A whole frame of `kind` with `body`, its header's other fields zero.
fn whole(kind: FrameKind, body: &[u8]) -> Vec<u8> {
    let header = FrameHeader {
        kind: kind.code(),
        flags: 0,
        source: 0,
        len: u32::try_from(body.len()).unwrap(),
        seq: 0,
        turn: [0; 16],
    };
    [header.encode().as_slice(), body].concat()
}

/// A `Hello` whose body is a one-element JSON array instead of the `{"token": ...}` object.
fn array_hello(token_len: usize) -> Vec<u8> {
    whole(FrameKind::Hello, format!(r#"["{}"]"#, "x".repeat(token_len)).as_bytes())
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

/// An event, command or PCM body within its kind's limit can be one the writer writes back over
/// it: an `f32` read from `0` is written as `0.0`, and serde reads a struct from an array whose
/// object form is longer. Such frames are too big for the seed cap, so they are built here.
#[test]
fn a_body_the_reader_takes_is_written_back_within_its_limit() {
    let json_max = usize::try_from(JSON_BODY_MAX).unwrap();
    let pcm_max = usize::try_from(PCM_BODY_MAX).unwrap();
    let event = |vector: &str| {
        let event = format!(r#"{{"embedding":{{"request":0,"vector":[{vector}]}}}}"#);
        format!(r#"{{"ctx":{{"turn":null,"job":null,"call":null}},"span":0,"event":{event}}}"#)
    };
    // Each `0` takes two bytes with its comma and four once written back as `0.0`.
    let zeros = (json_max - event("").len()).div_ceil(2);
    let embedding = event(&vec!["0"; zeros].join(","));
    assert!(embedding.len() <= json_max, "the event fits: {}", embedding.len());

    let array_command =
        |word: &str| format!(r#"[[null,null,null],0,{{"set_hotwords":[["{word}"]]}}]"#);
    let hotwords = array_command(&"x".repeat(json_max - array_command("").len()));
    assert_eq!(hotwords.len(), json_max, "the command is at the limit");

    let pcm_header = r#"["speak_01K8ZQ3V2X4Y5Z6A7B8C9D0E1F",10,24000]"#;
    let samples = pcm_max - pcm_header.len() - 1;
    assert_eq!(samples % 2, 0, "whole samples");
    let pcm = [pcm_header.as_bytes(), b"\n", &vec![0; samples]].concat();
    assert_eq!(pcm.len(), pcm_max, "the PCM body is at the limit");

    // Each with the reader of the end that receives it.
    let cases = [
        (
            "an embedding of zeros",
            FrameKind::Event,
            embedding.into_bytes(),
            FrameReader::for_core_after_hello(),
        ),
        ("an array command", FrameKind::Command, hotwords.into_bytes(), FrameReader::for_speech()),
        ("an array PCM header", FrameKind::Pcm, pcm, FrameReader::for_core_after_hello()),
    ];
    for (name, kind, body, mut reader) in cases {
        let bytes = whole(kind, &body);
        assert_eq!(fuzz_entry::speech_frame(&bytes), Ok(()), "{name}: refused, nothing to write");
        let Err(FrameError::BadLength { kind: refused, len }) = reader.feed(&bytes) else {
            panic!("{name}: not refused for its length");
        };
        assert_eq!(refused, kind, "{name}");
        assert!(len > kind.max_len(), "{name}: written back in {len} bytes");
    }

    // The same command as the object the writer writes, at the limit, reads and is written back
    // byte for byte.
    let object_command = |word: &str| {
        let cmd = format!(r#"{{"set_hotwords":{{"words":["{word}"]}}}}"#);
        format!(r#"{{"ctx":{{"turn":null,"job":null,"call":null}},"span":0,"cmd":{cmd}}}"#)
    };
    let body = object_command(&"x".repeat(json_max - object_command("").len()));
    assert_eq!(body.len(), json_max, "the object is at the limit");
    let bytes = whole(FrameKind::Command, body.as_bytes());
    assert_eq!(fuzz_entry::speech_frame(&bytes), Ok(()), "the object round trips");
    let (taken, frame) = FrameReader::for_speech().feed(&bytes).unwrap();
    assert_eq!(taken, bytes.len(), "the whole frame");
    assert_eq!(frame.unwrap().encode().unwrap(), bytes, "written back as it was read");
}
