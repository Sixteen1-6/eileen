//! Replay the same Mesh inputs on every OS that the Linux fuzz target uses.

use std::path::Path;

use xtask::fuzz_entry;

#[test]
fn mesh_hosts_corpus_replays() {
    let fuzz = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fuzz");
    for directory in ["corpus", "regressions"] {
        let folder = fuzz.join(directory).join("mesh_hosts");
        if directory == "regressions" && !folder.try_exists().unwrap() {
            continue;
        }
        let mut inputs: Vec<_> =
            folder.read_dir().unwrap().map(|file| file.unwrap().path()).collect();
        inputs.sort();
        assert!(!inputs.is_empty(), "{} is empty", folder.display());
        for input in inputs {
            if directory == "corpus" {
                let size = input.metadata().unwrap().len();
                assert!(size <= 4096, "{} is {size} bytes, over the cap", input.display());
            }
            let result = fuzz_entry::mesh_hosts(&std::fs::read(&input).unwrap());
            assert_eq!(result, Ok(()), "{}", input.display());
        }
    }
}
