//! The list as shipped, and files that do and do not match an entry.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use eileen_contracts::machine::ModelRole;
use eileen_contracts::speech::LanguageSupport;
use sha2::{Digest as _, Sha256};

use super::{Checked, Model, ModelError, Residency, SILERO_VAD, SMART_TURN, hex, list, listed};

/// An entry for a file that holds `abc`, whose hash is the first example of FIPS 180-4.
fn abc() -> Model {
    Model {
        role: ModelRole::Vad,
        file: "vad/abc.onnx".to_owned(),
        url: String::new(),
        redirects: Vec::new(),
        size: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_owned(),
        license: "MIT".to_owned(),
        terms: None,
        languages: LanguageSupport::Any,
        residency: Residency::Always,
    }
}

/// What reading [`abc`] gives when its file holds `content`, or when there is none.
pub(crate) fn read(content: Option<&[u8]>) -> Result<Checked, ModelError> {
    with_abc(content, Model::read)
}

/// The path checking [`abc`] gives when its file holds `content`, or when there is none.
fn check(content: Option<&[u8]>) -> Result<PathBuf, ModelError> {
    with_abc(content, |model, models| Ok(model.check(models)?.path().to_owned()))
}

/// Calls `then` with [`abc`] and a models folder where its file holds `content`, if any.
pub(crate) fn with_abc<T>(content: Option<&[u8]>, then: impl FnOnce(&Model, &Path) -> T) -> T {
    static READS: AtomicU32 = AtomicU32::new(0);
    let nth = READS.fetch_add(1, Ordering::Relaxed);
    let models = std::env::temp_dir().join(format!("eileen-models-{}-{nth}", std::process::id()));
    fs::create_dir_all(models.join("vad")).unwrap();
    if let Some(content) = content {
        fs::write(models.join("vad/abc.onnx"), content).unwrap();
    }
    let given = then(&abc(), &models);
    fs::remove_dir_all(models).unwrap();
    given
}

#[test]
fn the_list_pins_the_voice_activity_model_of_the_plan() {
    let model = listed(SILERO_VAD).unwrap();
    assert_eq!((model.role, model.size), (ModelRole::Vad, 2_327_524));
    assert_eq!(model.sha256, "1a153a22f4509e292a94e67d6f9b85e8deb25b4988682b7e174c65279d8788e3");
    assert_eq!((model.languages, model.residency), (LanguageSupport::Any, Residency::Always));
    assert!(model.url.starts_with("https://"), "{}", model.url);
    assert!(
        matches!(listed("no-such-model"), Err(ModelError::Unlisted(name)) if name == "no-such-model")
    );
}

/// What `eileen-speech setup` takes from the list without checking it again.
#[test]
fn every_entry_names_plain_https_hosts_a_full_hash_and_a_file_of_its_own() {
    let host = |name: &str| {
        name.contains('.')
            && name.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-'))
    };
    let models = list().unwrap();
    let mut files = std::collections::BTreeSet::new();
    for (name, model) in &models {
        let rest = model.url.strip_prefix("https://").unwrap();
        assert!(host(rest.split_once('/').unwrap().0), "{name}: {}", model.url);
        assert!(model.redirects.iter().all(|to| host(to)), "{name}: {:?}", model.redirects);
        assert!(model.terms.iter().all(|terms| terms.starts_with("https://")), "{name}");
        let digit = |b| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        assert!(model.sha256.len() == 64 && model.sha256.bytes().all(digit), "{name}");
        let plain = |part: &str| {
            part.starts_with(|c: char| c.is_ascii_alphanumeric())
                && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-".contains(&b))
        };
        assert!(model.file.split('/').all(plain), "{name}: {}", model.file);
        assert!(files.insert(model.file.to_ascii_lowercase()), "{name}: {} twice", model.file);
        assert!(model.size > 0 && !model.license.is_empty(), "{name}");
    }
}

#[test]
fn the_list_pins_the_end_of_turn_model_of_the_plan() {
    let model = listed(SMART_TURN).unwrap();
    assert_eq!((model.role, model.size), (ModelRole::Turn, 8_679_182));
    assert_eq!(model.sha256, "2bb026316b14a660486a75b1733cd3fbab8c2fd0314dc9af7be49f8cca967e4f");
    assert_eq!((model.license.as_str(), model.residency), ("BSD-2-Clause", Residency::Always));
    assert!(model.file.ends_with("/smart-turn-v3.2-cpu.onnx"), "{}", model.file);
    // A commit, which cannot be moved to another file as a branch or a tag can.
    assert!(model.url.contains("/f766f81d3cfdf7737ac64aad813d91bbfd56bf93/"), "{}", model.url);
    let LanguageSupport::Listed(languages) = model.languages else { panic!("any language") };
    assert_eq!(languages.len(), 23);
    assert!(languages.is_sorted() && languages.contains(&"en".to_owned()), "{languages:?}");
}

#[test]
fn a_file_that_matches_its_entry_is_handed_over() {
    assert_eq!(read(Some(b"abc")).unwrap().bytes(), b"abc");
}

#[test]
fn a_changed_short_long_or_missing_file_is_refused() {
    assert!(matches!(read(Some(b"abd")), Err(ModelError::WrongHash { .. })));
    assert!(matches!(read(Some(b"ab")), Err(ModelError::WrongSize { size: 3, .. })));
    assert!(matches!(read(Some(b"abcd")), Err(ModelError::WrongSize { size: 3, .. })));
    assert!(matches!(read(None), Err(ModelError::Unreadable { .. })));
}

/// The recognizer's and the voice's files of BUILD.md section 4.2, with what each must be.
const SPEECH: [(&str, ModelRole, u64, &str, &str); 8] = [
    ("nemotron-encoder", ModelRole::Asr, 652_916_849, "7d932213491ad355", "52056fdc0709"),
    ("nemotron-decoder", ModelRole::Asr, 7_257_753, "0be9702c2f427a2b", "52056fdc0709"),
    ("nemotron-joiner", ModelRole::Asr, 1_735_862, "a35eac38a22ebceb", "52056fdc0709"),
    ("nemotron-tokens", ModelRole::Asr, 8_952, "dc0b4584ab2e4ddb", "52056fdc0709"),
    ("phonon-config", ModelRole::Tts, 4_634, "b5d0f88353638370", "a924866d9e6e"),
    ("phonon-tokenizer", ModelRole::Tts, 277_967, "691a00068fa7b989", "a924866d9e6e"),
    ("phonon-weights", ModelRole::Tts, 64_512_352, "a7d9aad2cd6dc664", "a924866d9e6e"),
    ("phonon-voice", ModelRole::Tts, 256_136, "a879938aa9a2df0a", "6eb682034a8b"),
];

#[test]
fn the_list_pins_the_recognizer_and_the_voice_of_the_plan() {
    for (name, role, size, sha256, commit) in SPEECH {
        let model = listed(name).unwrap();
        assert_eq!((model.role, model.size), (role, size), "{name}");
        assert!(model.sha256.starts_with(sha256), "{name}: {}", model.sha256);
        assert!(model.url.contains(&format!("/{commit}")), "{name}: {}", model.url);
        assert_eq!(model.languages, LanguageSupport::Listed(vec!["en".to_owned()]), "{name}");
        assert_eq!(model.residency, Residency::Always, "{name}");
    }
    let voice = listed("phonon-voice").unwrap();
    assert!(voice.file.ends_with("/hadley.safetensors"), "{}", voice.file);
}

/// Hugging Face answers a `/resolve/` address of a file it serves itself with a redirect that
/// names no host, which setup refuses; such a file is fetched from its `/raw/` address, and a
/// `/resolve/` one is sent on to a CDN that its entry names.
#[test]
fn a_hugging_face_file_comes_from_raw_or_from_a_named_cdn() {
    for (name, model) in list().unwrap() {
        let Some(path) = model.url.strip_prefix("https://huggingface.co/") else { continue };
        if path.contains("/raw/") {
            assert!(model.redirects.is_empty(), "{name}: {:?}", model.redirects);
        } else {
            assert!(path.contains("/resolve/"), "{name}: {}", model.url);
            assert!(model.redirects.contains(&"us.aws.cdn.hf.co".to_owned()), "{name}");
        }
    }
}

#[test]
fn a_large_models_file_is_checked_without_keeping_its_bytes() {
    let path = check(Some(b"abc")).unwrap();
    assert!(path.ends_with("vad/abc.onnx"), "{path:?}");
    assert!(matches!(check(Some(b"abd")), Err(ModelError::WrongHash { .. })));
    assert!(matches!(check(Some(b"ab")), Err(ModelError::WrongSize { size: 3, .. })));
    assert!(matches!(check(Some(b"abcd")), Err(ModelError::WrongSize { size: 3, .. })));
    assert!(matches!(check(None), Err(ModelError::Unreadable { .. })));
}

/// More bytes than one read takes, against the hash of them all at once.
#[test]
fn every_piece_of_a_large_models_file_counts() {
    let mut bytes = vec![7_u8; 1_000_003];
    let whole = Model { size: 1_000_003, sha256: hex(&Sha256::digest(&bytes)), ..abc() };
    let checked = with_abc(Some(&bytes), |_, models| whole.check(models).map(drop));
    assert!(checked.is_ok(), "{checked:?}");
    bytes[1_000_002] = 8;
    let changed = with_abc(Some(&bytes), |_, models| whole.check(models).map(drop));
    assert!(matches!(changed, Err(ModelError::WrongHash { .. })), "{changed:?}");
}

/// Between the check and the engine's own read of the file, Windows keeps others off it.
#[cfg(windows)]
#[test]
fn a_checked_file_cannot_be_changed_while_it_is_held() {
    with_abc(Some(b"abc"), |model, models| {
        let checked = model.check(models).unwrap();
        let (path, other) = (checked.path().to_owned(), models.join("other"));
        fs::write(&other, b"abd").unwrap();
        assert!(fs::write(&path, b"abd").is_err(), "written over");
        assert!(fs::rename(&other, &path).is_err(), "replaced");
        assert!(fs::remove_file(&path).is_err(), "deleted");
        assert_eq!(fs::read(&path).unwrap(), b"abc", "an engine can read it");
        drop(checked);
        fs::write(&path, b"abd").unwrap();
    });
}

/// Each engine reads its files from this list alone, so what setup fetches is what the engine
/// checks: an engine's entry that differed from the list's row of its name would be fetched from
/// one address and checked as another (Phonon's once pinned `/resolve/` addresses that setup
/// refuses). Every recognizer and voice entry of the list is one an engine reads.
#[test]
fn the_engines_read_the_rows_of_this_list() {
    let read = crate::nemotron::pins().unwrap().into_iter().chain(crate::phonon::pins().unwrap());
    let mut names = Vec::new();
    for (name, model) in read {
        assert_eq!(model, listed(&name).unwrap(), "{name}");
        names.push(name);
    }
    names.sort();
    let mut speech: Vec<String> = list()
        .unwrap()
        .into_iter()
        .filter_map(|(name, model)| {
            matches!(model.role, ModelRole::Asr | ModelRole::Tts).then_some(name)
        })
        .collect();
    speech.sort();
    assert_eq!(names, speech);
}
