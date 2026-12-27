//! The seed corpus of this crate's fuzz target replays as an ordinary test (BUILD.md section
//! 4.7), with `fuzz/regressions/audioserver_packet/` when it exists, and the entry runs under
//! property tests: on any bytes, and on its seeds mutated, so that cases get past a valid
//! descriptor into the tagged values. They run on stable in `logic-linux`, 256 cases each, and
//! are no substitute for fuzzing the target for 10 minutes (BUILD.md section 6.12, acceptance
//! 4). The crate builds only on Linux, so they run only there.

use std::path::{Path, PathBuf};

use eileen_audioserver_linux::fuzz_entry;
use proptest::prelude::*;
use proptest::sample::{Index, select};

/// The target's name, its corpus folder's.
const TARGET: &str = "audioserver_packet";

/// The largest seed the corpus may hold, and the longest case a mutated seed makes.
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

#[test]
fn audioserver_packet_corpus_replays() {
    let corpus = files(&fuzz_dir().join("corpus").join(TARGET));
    assert!(!corpus.is_empty(), "fuzz/corpus/{TARGET}/ has no seeds");
    for seed in &corpus {
        let size = std::fs::metadata(seed).unwrap().len();
        assert!(size <= MAX_SEED_BYTES, "{} is {size} bytes, over the cap", seed.display());
    }
    for seed in corpus.iter().chain(&files(&fuzz_dir().join("regressions").join(TARGET))) {
        if let Err(broken) = fuzz_entry::audioserver_packet(&std::fs::read(seed).unwrap()) {
            panic!("{}: {broken}", seed.display());
        }
    }
}

/// One change to a seed, at a place chosen among the bytes it has by then.
#[derive(Debug, Clone)]
enum Edit {
    /// A byte with the bits of a mask that is not zero flipped.
    Flip(Index, u8),
    /// A byte put in before the one at the place, or at the end.
    Insert(Index, u8),
    /// The byte at the place taken out.
    Delete(Index),
}

impl Edit {
    fn apply(&self, bytes: &mut Vec<u8>) {
        let len = bytes.len();
        match *self {
            Self::Flip(at, mask) if len > 0 => bytes[at.index(len)] ^= mask,
            Self::Insert(at, byte) => bytes.insert(at.index(len + 1), byte),
            Self::Delete(at) if len > 0 => {
                let _ignored = bytes.remove(at.index(len));
            }
            Self::Flip(..) | Self::Delete(_) => {}
        }
    }
}

/// One to eight edits, or a cut at a place chosen among the seed's bytes.
fn mutation() -> impl Strategy<Value = (Vec<Edit>, Option<Index>)> {
    let edit = prop_oneof![
        (any::<Index>(), 1..=u8::MAX).prop_map(|(at, mask)| Edit::Flip(at, mask)),
        (any::<Index>(), any::<u8>()).prop_map(|(at, byte)| Edit::Insert(at, byte)),
        any::<Index>().prop_map(Edit::Delete),
    ];
    prop_oneof![
        3 => proptest::collection::vec(edit, 1..=8).prop_map(|edits| (edits, None)),
        1 => any::<Index>().prop_map(|at| (Vec::new(), Some(at))),
    ]
}

/// A seed of the corpus, mutated, then cut to the cap a seed has.
fn mutated_seed() -> impl Strategy<Value = Vec<u8>> {
    let seeds: Vec<Vec<u8>> = files(&fuzz_dir().join("corpus").join(TARGET))
        .iter()
        .map(|seed| std::fs::read(seed).unwrap())
        .collect();
    assert!(!seeds.is_empty(), "fuzz/corpus/{TARGET}/ has no seeds");
    (select(seeds), mutation()).prop_map(|(mut bytes, (edits, cut))| {
        for edit in &edits {
            edit.apply(&mut bytes);
        }
        if let Some(at) = cut {
            bytes.truncate(at.index(bytes.len() + 1));
        }
        bytes.truncate(usize::try_from(MAX_SEED_BYTES).unwrap());
        bytes
    })
}

proptest! {
    #[test]
    fn audioserver_packet_holds_for_any_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
        prop_assert_eq!(fuzz_entry::audioserver_packet(&bytes), Ok(()));
    }

    #[test]
    fn audioserver_packet_holds_for_mutated_seeds(bytes in mutated_seed()) {
        prop_assert_eq!(fuzz_entry::audioserver_packet(&bytes), Ok(()));
    }
}
