//! The seed corpora of this crate's fuzz targets replay as ordinary tests (BUILD.md section
//! 4.7), each with `fuzz/regressions/<target>/` when it exists, and each entry runs under
//! property tests: on any bytes, and on its seeds mutated, so that cases get past each format's
//! first line (a desktop entry's group header, PNG's signature, the `xbel` root of a bookmark
//! file). They run on stable in `logic-linux`, 256 cases each, and are no substitute for fuzzing
//! a target for 10 minutes (BUILD.md section 6.12, acceptance 4). The crate builds only on Linux,
//! so they run only there.

use std::path::{Path, PathBuf};

use eileen_apps_linux::fuzz_entry;
use proptest::prelude::*;
use proptest::sample::{Index, select};

/// The largest seed a corpus may hold, and the longest case a mutated seed makes.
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
fn desktop_entry_corpus_replays() {
    replay("desktop_entry", fuzz_entry::desktop_entry);
}

#[test]
fn thumbnail_text_corpus_replays() {
    replay("thumbnail_text", fuzz_entry::thumbnail_text);
}

#[test]
fn recent_xbel_corpus_replays() {
    replay("recent_xbel", fuzz_entry::recent_xbel);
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

/// What a case does to the seed it starts from.
#[derive(Debug, Clone)]
enum Mutation {
    /// One to eight edits, in turn.
    Edits(Vec<Edit>),
    /// The seed cut at a place chosen among its bytes.
    Cut(Index),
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

impl Mutation {
    fn apply(&self, bytes: &mut Vec<u8>) {
        match self {
            Self::Edits(edits) => {
                for edit in edits {
                    edit.apply(bytes);
                }
            }
            Self::Cut(at) => bytes.truncate(at.index(bytes.len() + 1)),
        }
    }
}

/// Edits in three cases of four, a cut in the fourth.
fn mutation() -> impl Strategy<Value = Mutation> {
    let edit = prop_oneof![
        (any::<Index>(), 1..=u8::MAX).prop_map(|(at, mask)| Edit::Flip(at, mask)),
        (any::<Index>(), any::<u8>()).prop_map(|(at, byte)| Edit::Insert(at, byte)),
        any::<Index>().prop_map(Edit::Delete),
    ];
    prop_oneof![
        3 => proptest::collection::vec(edit, 1..=8).prop_map(Mutation::Edits),
        1 => any::<Index>().prop_map(Mutation::Cut),
    ]
}

/// A seed of `target`'s corpus, mutated, then cut to the cap a seed has.
fn mutated_seed(target: &str) -> impl Strategy<Value = Vec<u8>> {
    let seeds: Vec<Vec<u8>> = files(&fuzz_dir().join("corpus").join(target))
        .iter()
        .map(|seed| std::fs::read(seed).unwrap())
        .collect();
    assert!(!seeds.is_empty(), "fuzz/corpus/{target}/ has no seeds");
    (select(seeds), mutation()).prop_map(|(mut bytes, mutation)| {
        mutation.apply(&mut bytes);
        bytes.truncate(usize::try_from(MAX_SEED_BYTES).unwrap());
        bytes
    })
}

// `desktop_entry` looks up an absolute `TryExec` on the machine the tests run on
// (src/fuzz_entry.rs), which can only move an entry between listed and hidden: on another machine
// a case can take another path through the entry, and it holds on each.
proptest! {
    #[test]
    fn desktop_entry_holds_for_any_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
        prop_assert_eq!(fuzz_entry::desktop_entry(&bytes), Ok(()));
    }

    #[test]
    fn desktop_entry_holds_for_mutated_seeds(bytes in mutated_seed("desktop_entry")) {
        prop_assert_eq!(fuzz_entry::desktop_entry(&bytes), Ok(()));
    }

    #[test]
    fn thumbnail_text_holds_for_any_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
        prop_assert_eq!(fuzz_entry::thumbnail_text(&bytes), Ok(()));
    }

    #[test]
    fn thumbnail_text_holds_for_mutated_seeds(bytes in mutated_seed("thumbnail_text")) {
        prop_assert_eq!(fuzz_entry::thumbnail_text(&bytes), Ok(()));
    }

    #[test]
    fn recent_xbel_holds_for_any_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..1024)) {
        prop_assert_eq!(fuzz_entry::recent_xbel(&bytes), Ok(()));
    }

    #[test]
    fn recent_xbel_holds_for_mutated_seeds(bytes in mutated_seed("recent_xbel")) {
        prop_assert_eq!(fuzz_entry::recent_xbel(&bytes), Ok(()));
    }
}
