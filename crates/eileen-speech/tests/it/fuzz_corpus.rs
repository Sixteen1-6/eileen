use std::path::Path;

use eileen_speech::fuzz_entry::speech_frame;

#[test]
fn speech_frame_corpus_replays() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz");
    for dir in ["corpus", "regressions"] {
        let folder = root.join(dir).join("speech_frame");
        if dir == "regressions" && !folder.exists() {
            continue;
        }
        let mut paths: Vec<_> =
            folder.read_dir().unwrap().map(|entry| entry.unwrap().path()).collect();
        paths.sort();
        assert!(!paths.is_empty(), "empty {}", folder.display());
        for path in paths {
            let bytes = std::fs::read(&path).unwrap();
            assert!(dir != "corpus" || bytes.len() <= 4096, "large seed {}", path.display());
            if let Err(broken) = speech_frame(&bytes) {
                panic!("{}: {broken}", path.display());
            }
        }
    }
}
